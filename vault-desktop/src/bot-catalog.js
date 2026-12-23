// Каталог ботов (ADR-012): подписанный JSON со списком ботов платформы.
//
// Правила, которые НЕЛЬЗЯ дублировать в JS: проверка подписи, валидация записи
// и порядок показа живут в ядре (vault_client::vault::bot_catalog, команда
// `vault_bot_catalog_parse`). Здесь — загрузка и то, что видит человек:
// подписи плашек, запасное имя, признак «поднято» для честной пометки.
import { invoke } from '@tauri-apps/api/core';
import { fail } from './lib/errors.js';

/** Лимит каталога, байт (совпадает с ядром: MAX_BOT_CATALOG_BYTES). */
export const MAX_BOT_CATALOG_BYTES = 256 * 1024;

/** Адрес официального каталога: один файл, подпись проверяется на устройстве. */
export const DEFAULT_BOT_CATALOG_URL = 'https://vault-msg.ru/bots/index.json';

/** Ссылку принимаем только по https: каталог — точка входа доверия. */
export function botCatalogUrlOk(url) {
  try {
    const u = new URL(String(url || ''));
    return u.protocol === 'https:' && !!u.host;
  } catch {
    return false;
  }
}

/**
 * Строки для показа в списке.
 *
 * Порядок НЕ пересортировывается: ядро уже применило правило показа
 * (`sorted_for_display`), а второй порядок во фронте разошёлся бы с ним.
 * `badge` — 'promoted' у платного размещения: плашка обязательна, иначе
 * реклама выглядит как обычная запись (ADR-012, п.4).
 */
export function botCatalogRows(parsed) {
  const entries = (parsed && parsed.entries) || [];
  return entries.map((e) => {
    const name = String((e && e.name) || '').trim();
    const address = String((e && e.address) || '').trim();
    const description = String((e && e.description) || '').trim();
    const promoted = !!(e && e.promoted);
    return {
      id: String((e && e.id) || ''),
      address,
      // Ключ бота из подписанного каталога: по нему человек пишет боту ПЕРВОЕ
      // письмо без ручного обмена ключами (адрес подменить можно, ключ — нет).
      key: String((e && e.key) || ''),
      // Имя может отсутствовать на языке интерфейса — показываем адрес,
      // а не пустую строку: человек должен понимать, кому пишет.
      name: name || address,
      description,
      docs: String((e && e.docs) || ''),
      api: Number((e && e.api) || 0),
      promoted,
      badge: promoted ? 'promoted' : '',
    };
  });
}

/** Кому принадлежит каталог: 'trusted' | 'unknown_publisher' (решает ядро). */
export function botCatalogTrust(parsed) {
  const trust = String((parsed && parsed.trust) || 'unknown_publisher');
  return trust === 'trusted' ? 'trusted' : 'unknown_publisher';
}

/** Загружает файл каталога по https. Ранний отказ по размеру — как в ядре. */
export async function botCatalogDownload(url = DEFAULT_BOT_CATALOG_URL) {
  if (!botCatalogUrlOk(url)) throw fail('bot.catalog_https_only');
  const res = await fetch(url, { method: 'GET' });
  if (!res || !res.ok) throw fail('bot.catalog_unavailable', { status: res && res.status });
  const text = await res.text();
  if (text.length > MAX_BOT_CATALOG_BYTES) throw fail('bot.catalog_too_big');
  return text;
}

/** Разбор + проверка подписи в ядре; в UI попадает только проверенный каталог. */
export async function botCatalogParse(text) {
  return invoke('vault_bot_catalog_parse', { text: String(text || '') });
}

/** Скачать и разобрать одним шагом (официальный каталог по умолчанию). */
export async function botCatalogLoad(url = DEFAULT_BOT_CATALOG_URL) {
  const text = await botCatalogDownload(url);
  return botCatalogParse(text);
}

// ── Добавление бота из каталога (вынесено из App.vue) ──
// Запись каталога несёт `key` — публичный ключ бота, заверенный подписью
// издателя. Без него «В контакты» давало адрес без ключа, и первое письмо
// боту шифровать было нечем. Принимаем и строку (адрес), и запись каталога:
// для записи с валидным ключом ключ сохраняется (deps.setPeerKey).
export async function addFromCatalog(entry, deps) {
  const isObj = entry && typeof entry === 'object';
  const email = String(isObj ? (entry.address || '') : (entry || '')).trim();
  if (!email) return false;
  const key = isObj ? String(entry.key || '').trim().toLowerCase() : '';
  try {
    if (/^[0-9a-f]{64}$/.test(key) && typeof deps.setPeerKey === 'function') {
      deps.setPeerKey(email, key, null);
      // Взаимность: бот узнаёт НАШ ключ из контактного handshake (invite).
      // Без invite первое письмо боту он расшифровать не мог (нет нашего
      // ключа) и молчал. Ошибка приглашения не должна ломать добавление.
      const pub = String((deps.publicKey && deps.publicKey()) || '');
      if (pub && typeof deps.sendContactInvite === 'function') {
        try { await deps.sendContactInvite(email, pub); } catch (e) { /* не критично */ }
      }
    }
    await deps.addContact(email);
    deps.closePanel();
    deps.toast(deps.t('bots_catalog_added', { email }), 4000);
    return true;
  } catch (e) {
    deps.toast(String((e && e.message) || e || deps.t('bots_catalog_add_failed')), 5000);
    return false;
  }
}
