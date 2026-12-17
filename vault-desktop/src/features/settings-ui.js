// Настройки: почтовый провайдер, иконка приложения, эксперименты — ADR-005 W3.
//
// Четыре маленьких обработчика, которые жили в компоненте. Собраны здесь по
// смыслу: это «ручки настроек», и у них общий контракт — значение меняется,
// затем сохраняется.
//
// ПОЧТОВЫЙ ПРОВАЙДЕР. «Другой (вручную)» очищает поля для ручного ввода —
// иначе в форме остались бы серверы предыдущего провайдера, и пользователь
// вводил бы ручные настройки, а подключался к чужому серверу.
//
// ИКОНКА ПРИЛОЖЕНИЯ. Выбор сохраняется в localStorage (переживает перезапуск)
// и применяется к favicon и к нативному окну (waybar/dock).
//
// deps (ADR-001 R3): всё, что нужно снаружи, — явными параметрами.
import { invoke } from '@tauri-apps/api/core';
import api, { db } from '../api.js';
import { findProvider, CUSTOM_PROVIDER_ID } from '../mailProviders.js';

// Имена хранимых тумблеров (один словарь на фронт; правило — в Rust).
export const EXP_CALLS_FLAG = 'exp-calls';
export const EXP_VIDEO_FLAG = 'exp-video';

// ── Заголовок окна ───────────────────────────────────────────────────────
// Пользователь выбирает сам: в тайловом Hyprland заголовок мешает, в KDE/GNOME
// без него окно нельзя свернуть мышью. Выбор хранится в kv, чтобы пережить
// перезапуск; умолчание для среды отдаёт Rust (window_decorations_default).
export const WINDOW_DECORATIONS_KEY = 'window-decorations';

export async function setWindowDecorations(deps, on) {
  const enabled = !!on;
  const wd = windowDeps(deps);
  await wd.invoke('set_window_decorations', { enabled });
  await wd.kvSet(WINDOW_DECORATIONS_KEY, enabled ? '1' : '0');
  return enabled;
}

export async function loadWindowDecorations(deps) {
  const wd = windowDeps(deps);
  let raw = null;
  try { raw = await wd.kvGet(WINDOW_DECORATIONS_KEY); } catch (e) { raw = null; }
  if (raw === '1' || raw === '0') {
    const enabled = raw === '1';
    await wd.invoke('set_window_decorations', { enabled });
    return enabled;
  }
  // Первый запуск: спрашиваем среду и запоминаем ответ как выбор пользователя.
  const def = await wd.invoke('window_decorations_default');
  await wd.invoke('set_window_decorations', { enabled: !!def });
  await wd.kvSet(WINDOW_DECORATIONS_KEY, def ? '1' : '0');
  return !!def;
}

export function applyMailProvider(deps, id) {
  deps.setMailProvider(id);
  const p = findProvider(id);
  if (!p) return; // 'custom' или пусто — поля остаются как есть
  deps.setImapServer(p.imap_server);
  deps.setImapPort(String(p.imap_port));
  deps.setSmtpServer(p.smtp_server);
  deps.setSmtpPort(String(p.smtp_port));
}

// Обработчик селекта: «Другой (вручную)» очищает поля для ручного ввода.
export function onMailProviderChange(deps) {
  if (deps.mailProvider() === CUSTOM_PROVIDER_ID) {
    deps.setImapServer('');
    deps.setImapPort('');
    deps.setSmtpServer('');
    deps.setSmtpPort('');
  } else {
    applyMailProvider(deps, deps.mailProvider());
  }
}

export function onAppIconChanged(deps, id) {
  deps.setAppIconId(id);
  // Persist so the chosen icon survives restarts and is reflected everywhere.
  deps.storage().setItem('vault-icon', id);
  const favicon = deps.document().querySelector("link[rel='icon']");
  if (favicon) favicon.href = `/icons/vault-${id}.svg`;
  // Update the native window icon (waybar/dock).
  api.setAppIcon(id).catch(() => { /* ignore window icon failures */ });
}

export async function onExperimentsCalls(deps, on) {
  deps.setExpCalls(!!on);
  await api.settingsFlagSet(EXP_CALLS_FLAG, !!on);
}

export async function onExperimentsVideo(deps, on) {
  deps.setExpVideo(!!on);
  await api.settingsFlagSet(EXP_VIDEO_FLAG, !!on);
}

// Стартовое состояние тумблеров. Дефолт «пользователь не выбирал» считает
// Rust (vault-core::settings), фронт лишь перекладывает ответ в состояние:
// раньше он был продублирован в data компонента и в перечитывании kv, и смена
// решения (звонки — по умолчанию) обязывала помнить обе строки.
export async function loadExperimentFlags(deps) {
  const calls = await api.settingsFlag(EXP_CALLS_FLAG);
  if (calls !== null) deps.setExpCalls(calls);
  const video = await api.settingsFlag(EXP_VIDEO_FLAG);
  if (video !== null) deps.setExpVideo(video);
  return { calls: deps.expCalls(), video: deps.expVideo() };
}

// ── Обвязка окна/Pro из App.vue (вынесено из монолита; App.vue — делегаты) ──
export function windowDeps(src = {}) {
  return {
    invoke: src.invoke || ((cmd, args) => invoke(cmd, args)),
    kvGet: src.kvGet || ((key) => db.kvGet('anon', key)),
    kvSet: src.kvSet || ((key, value) => db.kvSet('anon', key, value)),
  };
}

export function applyWindowDecorationsDetached(deps) {
  setTimeout(() => {
    loadWindowDecorations(deps)
      .then((on) => { if (deps.setWindowDecorations) deps.setWindowDecorations(on); })
      .catch(() => { /* не критично для запуска */ });
  }, 0);
  return true;
}

export async function onWindowDecorations(deps, on) {
  const value = await setWindowDecorations(deps, on);
  if (deps.setWindowDecorations) deps.setWindowDecorations(value);
  return value;
}

export function openProOffer(deps) {
  deps.setSettingsStartSection('privacy');
  deps.setShowSettings(true);
  return true;
}

export async function startTrial(deps) {
  if (deps.isBusy()) return false;
  deps.setBusy(true);
  try {
    const r = await deps.relayTrialStart(deps.email());
    if (r && !r.error) {
      deps.setRelayLimitReached(false);
      deps.toast(deps.t('relay_trial_ok'));
      try {
        const st = await deps.proState(deps.email());
        const info = await deps.fetchTokenInfo(deps.email());
        deps.setProState(info ? { ...st, ...info, offline: false } : st);
      } catch (e) { /* покажем при следующем открытии настроек */ }
    } else {
      const why = (r && r.error) || 'network';
      deps.toast(why === 'trial_used'
        ? deps.t('relay_trial_used')
        : deps.t('relay_trial_failed', { why }));
    }
  } finally {
    deps.setBusy(false);
  }
  return true;
}
