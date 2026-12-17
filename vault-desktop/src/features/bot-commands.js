// B3: список команд бота (`bot_commands`) и подсказка в поле ввода.
//
// Бот присылает конверт со списком команд; интерфейс запоминает его для чата и
// показывает подсказку, когда черновик начинается со `/`. У Telegram это делает
// сервер, у нас — само приложение: сервера нет, список приходит от бота и
// кэшируется на устройстве.
//
// Логика — в ядре Rust (`vault_client::vault::bot_commands`): лимиты (32 команды,
// имя 32 символа, описание 64), разбор, выбор языка и фильтрация по префиксу.
// Здесь только вызовы моста и хранение: ни одного правила в JS, иначе подсказка
// начнёт предлагать то, что ядро не примет.
import { invoke } from '@tauri-apps/api/core';

/** Тип конверта: объявление списка команд бота. */
export const BOT_COMMANDS_TYPE = 'bot_commands';
/** Сколько подсказок максимум рисуем (остальное — не влезает в экран). */
export const MAX_HINTS = 8;

// Кэш «чат → подсказки» на время сессии. Источник истины — ядро, поэтому здесь
// лежат уже готовые пары «команда → описание», без повторной обработки.
const cache = new Map();

/** Ключ хранилища для чата (одинаковый для kv и для кэша). */
export function storageKey(chatKey) {
  return 'bot-commands:' + String(chatKey || '').toLowerCase();
}

/**
 * Разобрать конверт и получить подсказки под набранный префикс.
 * @returns {Promise<Array<{cmd: string, desc: string}>|null>} null — конверт не принят
 */
export async function parseHints(text, lang, prefix = '') {
  try {
    const list = await invoke('vault_bot_commands_hints', {
      text: String(text ?? ''),
      lang: String(lang || 'ru'),
      prefix: String(prefix ?? ''),
    });
    return Array.isArray(list) ? list : null;
  } catch (e) {
    return null;
  }
}

/** Запомнить подсказки для чата (в памяти и, если передан kv, на диске). */
export async function remember(chatKey, hints, kv) {
  const key = storageKey(chatKey);
  const list = Array.isArray(hints) ? hints.slice(0, MAX_HINTS) : [];
  cache.set(key, list);
  if (kv && typeof kv.set === 'function') {
    try {
      await kv.set(key, JSON.stringify(list));
    } catch (e) {
      // Диск недоступен (первый запуск, чужой аккаунт) — подсказки живут в памяти.
    }
  }
  return list;
}

/** Взять подсказки чата из памяти; при промахе — попробовать диск один раз. */
export async function hintsFor(chatKey, kv) {
  const key = storageKey(chatKey);
  if (cache.has(key)) return cache.get(key);
  if (kv && typeof kv.get === 'function') {
    try {
      const raw = await kv.get(key);
      if (raw) {
        const parsed = JSON.parse(raw);
        if (Array.isArray(parsed)) {
          cache.set(key, parsed.slice(0, MAX_HINTS));
          return cache.get(key);
        }
      }
    } catch (e) {
      // битые данные на диске не должны ломать ввод
    }
  }
  cache.set(key, []);
  return cache.get(key);
}

/** Забыть подсказки чата (например, при удалении контакта). */
export function forget(chatKey) {
  cache.delete(storageKey(chatKey));
}

/**
 * Какие подсказки показывать для текущего черновика.
 * Возвращает [] , если черновик не начинается со `/` или команд нет.
 * Черновик вида `/start аргументы` — это уже команда с аргументами, подсказку
 * не показываем: иначе панель висит поверх переписки во время набора текста.
 */
export function visibleHints(draft, hints) {
  const text = String(draft ?? '');
  if (!text.startsWith('/')) return [];
  if (/\s/.test(text)) return [];
  const prefix = text.slice(1).toLowerCase();
  return (hints || [])
    .filter((h) => h && typeof h.cmd === 'string' && h.cmd.toLowerCase().startsWith(prefix))
    .slice(0, MAX_HINTS);
}

/** Текст, который подставляется в поле ввода при выборе команды. */
export function commandDraft(cmd) {
  return '/' + String(cmd || '') + ' ';
}

// ── Обвязка команд бота из App.vue ──
export function commandsKv(email) {
  const prefix = 'vault-botcmds:' + String(email || '').toLowerCase() + ':';
  return {
    get: async (k) => localStorage.getItem(prefix + k),
    set: async (k, v) => { localStorage.setItem(prefix + k, v); },
  };
}

export async function loadHintsInto(chatKey, kv, setHints) {
  let list = [];
  if (chatKey) {
    try {
      list = await hintsFor(chatKey, kv);
    } catch (e) {
      list = [];
    }
  }
  if (setHints) setHints(list);
  return list;
}

export function applyCommandTo(deps, cmd) {
  deps.setDraft(commandDraft(cmd));
  deps.focus();
  return true;
}

export function onComposerTab(palette, apply) {
  const first = (palette || [])[0];
  if (first) { if (apply) apply(first.cmd); return true; }
  return false;
}
