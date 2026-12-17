// B4: пометка чата как «бот» — состояние, разбор и отображение.
//
// Бот представляется в конверте полем `bot: 1` (B1). Приложение запоминает это
// для чата, чтобы: показать бейдж в списке и шапке, открыть карточку с
// отпечатком ключа и предупреждением, предложить блокировку.
//
// Почему пометка хранится на устройстве, а не приходит «из профиля»: у нас нет
// сервера и нет реестра ботов. Признак ставит сам отправитель, поэтому это не
// удостоверение личности — в интерфейсе рядом всегда есть отпечаток ключа.
//
// Все правила — чистые функции: их проверяет смоук без запуска приложения.

/** Сколько чатов помнить: больше не нужно, а диск не должен расти бесконечно. */
export const MAX_BOT_CHATS = 200;
/** Сколько символов ключа показываем как «отпечаток». */
export const FINGERPRINT_CHARS = 16;

/** Нормализованный ключ чата: сравнение всегда по нижнему регистру. */
export function normalizeKey(chatKey) {
  return String(chatKey || '').trim().toLowerCase();
}

/** Ключ хранилища для аккаунта (чтобы боты разных аккаунтов не смешивались). */
export function storageKey(email) {
  return 'bot-chats:' + normalizeKey(email);
}

/** Похоже ли значение на публичный ключ в hex (иначе не показываем как отпечаток). */
export function isHexKey(value) {
  const v = String(value || '');
  return v.length >= 32 && v.length <= 128 && /^[0-9a-f]+$/i.test(v);
}

/** Отпечаток для показа: первые FINGERPRINT_CHARS символов ключа (или пусто). */
export function shortFingerprint(key) {
  return isHexKey(key) ? String(key).slice(0, FINGERPRINT_CHARS).toLowerCase() : '';
}

/**
 * Пометить чат ботом. `state` — обычный объект { chatKey: pubkeyHex }.
 * Ключ бота сохраняем целиком: по нему карточка показывает отпечаток, и при
 * смене ключа (другой бот с тем же именем) это видно.
 */
export function mark(state, chatKey, key = '') {
  const k = normalizeKey(chatKey);
  if (!k) return state;
  state[k] = isHexKey(key) ? String(key).toLowerCase() : '';
  // Старые записи убираем: пометка нужна для свежих чатов, а не как архив.
  const keys = Object.keys(state);
  if (keys.length > MAX_BOT_CHATS) {
    for (const old of keys.slice(0, keys.length - MAX_BOT_CHATS)) delete state[old];
  }
  return state;
}

/** Является ли чат ботом. */
export function isBot(state, chatKey) {
  return Object.prototype.hasOwnProperty.call(state || {}, normalizeKey(chatKey));
}

/** Ключ бота для чата ('' — ключ не был передан). */
export function keyOf(state, chatKey) {
  const v = (state || {})[normalizeKey(chatKey)];
  return typeof v === 'string' ? v : '';
}

/** Снять пометку (удаление контакта, блокировка). */
export function forget(state, chatKey) {
  delete (state || {})[normalizeKey(chatKey)];
  return state;
}

/** Сериализация в kv: компактный JSON. */
export function serialize(state) {
  const out = {};
  for (const [k, v] of Object.entries(state || {})) {
    if (k) out[k] = isHexKey(v) ? String(v).toLowerCase() : '';
  }
  return JSON.stringify(out);
}

/**
 * Разбор из kv. Битые данные не должны ломать список чатов: при любой ошибке
 * возвращаем пустое состояние, а не падаем.
 */
export function parse(raw) {
  if (!raw) return {};
  try {
    const data = JSON.parse(raw);
    if (!data || typeof data !== 'object' || Array.isArray(data)) return {};
    const out = {};
    for (const [k, v] of Object.entries(data)) {
      const key = normalizeKey(k);
      if (!key) continue;
      out[key] = isHexKey(v) ? String(v).toLowerCase() : '';
      if (Object.keys(out).length >= MAX_BOT_CHATS) break;
    }
    return out;
  } catch (e) {
    return {};
  }
}

// ── Обвязка хранилища чатов ботов (вынесено из App.vue) ──
export function loadBotChatsFromStorage(email, setState) {
  let state = {};
  try {
    const raw = localStorage.getItem(storageKey(email));
    state = parse(raw);
  } catch (e) {
    state = {};
  }
  if (setState) setState(state);
  return state;
}

export function saveBotChatsToStorage(email, state) {
  try {
    localStorage.setItem(storageKey(email), serialize(state));
    return true;
  } catch (e) {
    /* диск недоступен — пометки живут до перезапуска */
    return false;
  }
}

export function markChatAndSave(email, state, chatKey, key) {
  if (!chatKey) return false;
  mark(state, chatKey, key || '');
  saveBotChatsToStorage(email, state);
  return true;
}
