// Мини-приложения в переписке (M3.2): конверты `miniapp` и `miniapp_update`.
//
// Логика — в ядре Rust (`vault_client::vault::miniapp`): что считается валидным
// пакетом, какой отпечаток сверять, чья ревизия состояния новее. Здесь только
// вызовы моста и подготовка данных. Ни одно правило не дублируется в JS —
// иначе фронт и ядро разойдутся в трактовке, и «принято» станет делом вкуса.
import { invoke } from '@tauri-apps/api/core';
import { fail } from '../lib/errors.js';
import api from '../api.js';
import crypto from '../crypto.js';
import { sessionStore } from '../session-state.js';
import { chatStore } from '../chat-state.js';
import { uiStore } from '../ui-store.js';
import { groupsStore } from '../groups-runtime.js';
import { identityStore } from './identity-store.js';
import { profilesState } from '../profiles-runtime.js';
import * as MsgFormat from '../message-format.js';

export function defaultAppletStateSource() {
  return {
    newMessageId: () => MsgFormat.newMessageId(),
    displayName: () => profilesState.displayName,
    publicKey: () => crypto.publicKey || '',
    activeChat: () => chatStore.state.activeChat,
    activeChatType: () => chatStore.state.activeChatType,
    currentGroup: () => chatStore.state.currentGroup,
    groupKeys: () => groupsStore.state.groupKeys,
    peerKeys: () => identityStore.state.peerKeys,
    peerPqKeys: () => identityStore.state.peerPqKeys,
    cryptoReady: () => identityStore.state.cryptoReady,
    encryptWithGroupKey: (env, k) => crypto.encryptWithGroupKey(env, k),
    encryptVault: (env) => crypto.encryptVault(env),
    sendMessage: (chat, wire) => api.sendMessage(chat, wire),
    sendGroupMessage: (id, wire, meta) => api.sendGroupMessage(id, wire, meta),
  };
}

/** Тип конверта с пакетом апплета. */
export const MINIAPP_TYPE = 'miniapp';
/** Тип конверта с состоянием апплета. */
export const MINIAPP_UPDATE_TYPE = 'miniapp_update';
/** Лимит пакета, байт (совпадает с ядром и валидатором). */
export const MAX_PACKAGE_BYTES = 2 * 1024 * 1024;
/** Лимит состояния, байт. */
export const MAX_STATE_BYTES = 64 * 1024;

function bytesToBase64(bytes) {
  let binary = '';
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

/**
 * Метаданные пакета из ZIP: id, name, version, entry, sha256, size.
 * Отпечаток и размер считает Rust — отправитель не может заявить одно,
 * а положить в архив другое.
 */
export async function metaFromZip(file) {
  if (!file) throw fail('applet.no_file');
  if (file.size > MAX_PACKAGE_BYTES) {
    throw fail('applet.too_big', { kb: Math.round(file.size / 1024) });
  }
  const bytes = new Uint8Array(await file.arrayBuffer());
  return invoke('applets_meta_of_zip', { dataB64: bytesToBase64(bytes) });
}

/** Собирает текст конверта `miniapp` (проверка — в ядре). */
export async function buildMeta(meta) {
  return invoke('vault_miniapp_build_meta', { metaJson: JSON.stringify(meta) });
}

/** Разбирает текст конверта `miniapp`. */
export async function parseMeta(text) {
  return invoke('vault_miniapp_parse_meta', { text });
}

/** SHA-256 архива по тем же правилам, что в ядре. */
export async function sha256OfFile(file) {
  const bytes = new Uint8Array(await file.arrayBuffer());
  return invoke('vault_miniapp_sha256', { bytes: Array.from(bytes) });
}

/**
 * Собирает тело конверта `miniapp`: метаданные + архив (или DoD-ссылка).
 * Согласованность размера и отпечатка проверяет ядро — фронт их не считает.
 */
export async function buildPackage(meta, { name, mime, dataB64, dod } = {}) {
  return invoke('vault_miniapp_build_package', {
    metaJson: JSON.stringify(meta),
    name: name || `applet-${meta.id}-${meta.version}.zip`,
    mime: mime || 'application/zip',
    dataB64: dataB64 || null,
    dod: dod || null,
  });
}

/**
 * Собирает ПОДПИСАННЫЙ пакет. Подпись ставит Rust ключом этого устройства
 * (~/.vault/keys/applet_signing.json); наружу уходят только открытый ключ и
 * подпись. Подпись проверяется ядром ещё при сборке — конверт, который
 * получатель обязан отклонить, просто не соберётся.
 */
export async function buildPackageSigned(meta, { name, mime, dataB64 } = {}) {
  return invoke('vault_miniapp_build_package_signed', {
    metaJson: JSON.stringify(meta),
    name: name || `applet-${meta.id}-${meta.version}.zip`,
    mime: mime || 'application/zip',
    dataB64: dataB64 || null,
  });
}

/**
 * Разбирает тело конверта `miniapp`: размер и отпечаток сверяет ядро, подпись —
 * тоже. Здесь же запрашиваем вердикт доверия, чтобы карточка показала человеку,
 * проверен ли автор.
 */
export async function parsePackage(text) {
  const pkg = await invoke('vault_miniapp_parse_package', { text });
  let trust = { trust: 'unsigned', fingerprint: '' };
  try {
    trust = await invoke('vault_miniapp_trust', {
      payloadJson: JSON.stringify(pkg),
      knownKeys: [],
    });
  } catch (e) {
    // Без вердикта доверия пакет не «доверенный по умолчанию»: помечаем как
    // неподписанный, а не скрываем проблему.
    trust = { trust: 'unsigned', fingerprint: '' };
  }
  return { ...pkg, trust: trust.trust, fingerprint: trust.fingerprint };
}

/**
 * Разбирает и проверяет каталог апплетов.
 *
 * Каталог без валидной подписи отклоняется ядром. Доверие издателю — отдельное
 * от доверия авторам пакетов: `unknown_publisher` означает «не устанавливать
 * без согласия человека», а не «наверное нормально».
 */
export async function catalogParse(text) {
  return invoke('vault_applet_catalog_parse', { text });
}

// HTTP-плагин Tauri грузится ЛЕНИВО и один раз: top-level await — это ES2022,
// а WebView на Android 7–9 такой файл не разберёт (es-target-gate).
let httpPromise = null;
function loadHttp() {
  if (!httpPromise) {
    httpPromise = import('@tauri-apps/plugin-http')
      .then((m) => m.fetch)
      .catch(() => null);
  }
  return httpPromise;
}

async function rfetch(url, opts) {
  const http = await loadHttp();
  if (http) return http(url, opts);
  return fetch(url, opts);
}

/** Каталог и архивы — только https: ссылку на каталог нельзя понижать до http. */
function assertHttps(url) {
  if (!/^https:\/\//i.test(String(url || ''))) {
    throw fail('applet.https_only');
  }
}

/**
 * Загружает файл каталога (JSON) по https. Лимит — как в ядре (256 КБ).
 * Ядро всё равно проверит размер, здесь — ранний отказ, чтобы не тянуть мусор.
 */
export async function catalogDownload(url) {
  assertHttps(url);
  const res = await rfetch(url, { method: 'GET' });
  if (!res || !res.ok) throw fail('applet.catalog_unavailable', { status: res && res.status });
  const text = await res.text();
  if (text.length > 256 * 1024) throw fail('applet.catalog_too_big');
  return text;
}

/** Скачивает архив апплета по ссылке из каталога (лимит 2 МиБ после распаковки base64). */
export async function packageDownload(url) {
  assertHttps(url);
  const res = await rfetch(url, { method: 'GET' });
  if (!res || !res.ok) throw fail('applet.package_unavailable', { status: res && res.status });
  const buf = new Uint8Array(await res.arrayBuffer());
  if (buf.length > MAX_PACKAGE_BYTES) {
    throw fail('applet.too_big', { kb: Math.round(buf.length / 1024) });
  }
  return bytesToBase64(buf);
}

/** Ключи издателей каталога и известные авторы (для настроек доверия). */
export async function catalogKeys() {
  return invoke('applets_catalog_keys');
}

/** Список доверенных авторов апплетов (ключ, метка, когда добавлен). */
export async function trustList() {
  return invoke('applets_trust_list');
}

/**
 * Доверие автору — только по явному действию человека.
 * Автоматически доверять «раз пакет пришёл в чате» нельзя: отправитель письма
 * и автор подписи — разные сущности.
 */
export async function trustAdd(keyHex, label, role = 'author') {
  if (!keyHex) throw fail('applet.no_author_key');
  return invoke('applets_trust_add', { keyHex, label: label || '', role });
}

/** Снять доверие. Возвращает true, если запись была. */
export async function trustForget(keyHex, role = 'author') {
  if (!keyHex) throw fail('applet.no_author_key');
  return invoke('applets_trust_forget', { keyHex, role });
}

/** Отпечаток ключа подписи этого устройства (для настроек и карточек). */
export async function signingFingerprint() {
  return invoke('applets_signing_fingerprint');
}

/**
 * Готовит файл и метаданные установленного апплета к отправке в чат.
 * Установленный апплет лежит распакованным, поэтому архив собирает Rust.
 */
export async function exportPackageFile(id, version) {
  const b64 = await invoke('applets_export_zip', { id, version });
  const bin = atob(b64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i += 1) bytes[i] = bin.charCodeAt(i);
  const file = new File([bytes], `${id}-${version}.zip`, { type: 'application/zip' });
  const meta = await metaFromZip(file);
  return { file, meta };
}

/**
 * payloadBuilder для handleFileSelect: тело конверта `miniapp`.
 *
 * Данные ВСЕГДА едут в конверте, даже когда файл больше порога
 * download-on-demand. Причина: без архива апплет не установить, а догрузка
 * DoD-письма для апплетов не реализована — получатель видел бы карточку без
 * кнопки. Пакет ограничен 2 МиБ (≈2.8 МиБ base64), это укладывается в лимиты
 * вложений провайдеров. Если понадобится DoD и для апплетов, сначала нужен
 * путь догрузки данных в карточке (задача t_ae78ac23).
 */
export function packagePayloadBuilder(meta) {
  return async ({ base64 }) =>
    buildPackageSigned(meta, {
      name: `${meta.id}-${meta.version}.zip`,
      mime: 'application/zip',
      dataB64: base64,
    });
}

/** Собирает текст конверта `miniapp_update` (состояние апплета). */
export async function buildState(appletId, rev, state) {
  return invoke('vault_miniapp_build_state', { appletId, rev, state });
}

/** Разбирает состояние из конверта. */
export async function parseState(text) {
  return invoke('vault_miniapp_parse_state', { text });
}

/** Применять ли пришедшее состояние: только если ревизия новее. */
export async function shouldApplyState(currentRev, incomingRev) {
  return invoke('vault_miniapp_should_apply', {
    currentRev: currentRev == null ? null : Number(currentRev),
    incomingRev: Number(incomingRev),
  });
}

/** Относится ли тип конверта к апплетам. */
export async function isAppletMessage(msgType) {
  return invoke('vault_miniapp_is_message', { msgType: msgType || '' });
}

/**
 * Собирает wire-конверт состояния. Формат — правило ядра (ADR-005 R1),
 * поэтому сборка живёт в Rust, а не здесь: иначе порядок полей и набор
 * ключей разъедутся с остальными путями отправки.
 */
export async function buildStateEnvelope({ id, text, name, key, ts }) {
  return invoke('vault_miniapp_build_state_envelope', {
    id: String(id || ''),
    text: String(text || ''),
    name: String(name || ''),
    key: String(key || ''),
    tsMs: Number(ts) || 0,
  });
}

/**
 * Отправляет состояние апплета в активный чат.
 *
 * Правила (размер, id, ревизия) проверяет ядро — здесь только шифрование и
 * отправка через переданные зависимости, как это делает голосование.
 */
export async function sendAppletState(deps, { appletId, rev, state }) {
  const d = deps || {};
  const text = await buildState(appletId, Number(rev) || 0, state);
  const id = typeof d.newMessageId === 'function' ? d.newMessageId() : String(Date.now());
  const name = typeof d.displayName === 'function' ? d.displayName() || '' : '';
  const envelope = await buildStateEnvelope({
    id, text, name, key: (d.key && d.key()) || '', ts: Date.now(),
  });

  let wire = envelope;
  if (d.activeChatType === 'group') {
    const groupKey = (d.groupKeys || {})[(d.currentGroup || {}).id];
    if (!groupKey) throw fail('applet.no_group_key');
    wire = await d.encryptWithGroupKey(envelope, groupKey);
  } else if (d.cryptoReady && (d.peerKeys || {})[d.activeChat]) {
    wire = await d.encryptVault(envelope);
  }

  if (d.activeChatType === 'group') {
    await d.sendGroupMessage((d.currentGroup || {}).id, wire, { id, text });
  } else {
    await d.sendMessage(d.activeChat, wire);
  }
  return { id, text };
}

// Последняя применённая ревизия по каждому апплету. Живёт в модуле, а не в
// компоненте: состояние приходит и когда панель закрыта.
const lastAppliedRev = new Map();

/** Для тестов и смены аккаунта: забыть применённые ревизии. */
export function resetAppliedRevs() {
  lastAppliedRev.clear();
}

/**
 * Применяет пришедшее состояние, если его ревизия новее уже применённой.
 * Возвращает true, если состояние применено и передано в апплет.
 *
 * Решение «новее или нет» принимает ядро (shouldApplyState) — здесь только
 * запоминание и вызов доставки.
 */
export async function applyIncomingState(st, deliver) {
  if (!st || !st.applet_id) return false;
  const current = lastAppliedRev.has(st.applet_id) ? lastAppliedRev.get(st.applet_id) : null;
  const apply = await shouldApplyState(current, Number(st.rev) || 0);
  if (!apply) return false;
  lastAppliedRev.set(st.applet_id, Number(st.rev) || 0);
  if (typeof deliver === 'function') {
    try {
      await deliver({ type: 'state', rev: st.rev, state: st.state });
    } catch (e) {
      // Окно апплета может быть закрыто — это не ошибка применения состояния.
    }
  }
  return true;
}

/** Допустимо ли обновление: тот же апплет и не даунгрейд. */
export async function isAcceptableUpdate(installedId, installedVersion, meta) {
  return invoke('vault_miniapp_is_acceptable_update', {
    installedId,
    installedVersion,
    metaJson: JSON.stringify(meta),
  });
}

// ── Обвязка мини-приложений (вынесено из App.vue) ──
export function appletStateDeps(src) {
  src = Object.assign(defaultAppletStateSource(), src || {});
  return {
    newMessageId: () => src.newMessageId(),
    displayName: () => src.displayName(),
    key: () => src.publicKey(),
    activeChat: src.activeChat(),
    activeChatType: src.activeChatType(),
    currentGroup: src.currentGroup(),
    groupKeys: src.groupKeys(),
    peerKeys: src.peerKeys(),
    peerPqKeys: src.peerPqKeys(),
    cryptoReady: src.cryptoReady(),
    encryptWithGroupKey: (env, k) => src.encryptWithGroupKey(env, k),
    encryptVault: (env) => src.encryptVault(env),
    sendMessage: (chat, wire) => src.sendMessage(chat, wire),
    sendGroupMessage: (id, wire, meta) => src.sendGroupMessage(id, wire, meta),
  };
}

export async function onAppletBridgeMessage(deps, m, toast, t) {
  if (!m || !m.applet_id || !m.payload) return false;
  if (m.payload.type === 'probe') return false;
  try {
    await sendAppletState(deps, {
      appletId: m.applet_id,
      rev: Date.now(),
      state: m.payload,
    });
    return true;
  } catch (e) {
    if (toast) toast(String((e && e.message) || e || t('applet_err_send_state')), 5000);
    return false;
  }
}

export async function trustMiniAppAuthor(msg, deps) {
  try {
    const pub = msg && msg.miniapp && msg.miniapp.pub;
    if (!pub) throw new Error(deps.t('applet_err_no_author_key'));
    const label = (msg.miniapp.meta && msg.miniapp.meta.name) || deps.t('applet_author_label');
    await trustAdd(pub, label);
    if (msg.miniapp) {
      msg.miniapp.trust = 'known';
      msg.miniapp.fingerprint = String(pub).slice(0, 8).toLowerCase();
    }
    deps.toast(deps.t('applet_author_trusted'), 4000);
    return true;
  } catch (e) {
    deps.toast(String((e && e.message) || e || deps.t('applet_err_trust_failed')), 6000);
    return false;
  }
}

export async function sendAppletToChat(applet, deps) {
  try {
    const { file, meta } = await exportPackageFile(applet.id, applet.version);
    await deps.sendFile(file, {
      msgType: MINIAPP_TYPE,
      payloadBuilder: packagePayloadBuilder(meta),
      displayContent: () => `🧩 ${meta.name} ${meta.version}`,
    });
    return true;
  } catch (e) {
    deps.toast(String((e && e.message) || e || deps.t('applet_err_send')), 5000);
    return false;
  }
}
