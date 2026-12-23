// Чистое ядро локализации: работает с переданными словарями и ничего не знает
// ни про Vite (`import.meta.glob`), ни про файловую систему.
//
// Зачем разделение. Реестр (`./index.js`) собирает словари через
// `import.meta.glob` — это умеет только сборщик. Тесты и гейты запускаются в
// обычном Node, где такого API нет, и раньше это означало «проверять нечего».
// Здесь логика перевода отделена от способа доставки словарей: приложение
// передаёт словари из Vite, тесты — прочитанные из файлов. Проверяется одна и та
// же функция, а не две похожие копии.

const pluralCache = new Map();

/** Категория множественного числа для языка (`one/few/many/other`). */
export function pluralCategory(code, n) {
  let rules = pluralCache.get(code);
  if (!rules) {
    try {
      rules = new Intl.PluralRules(code);
    } catch (e) {
      rules = null;
    }
    pluralCache.set(code, rules);
  }
  return rules ? rules.select(Number(n)) : 'other';
}

/** Подстановка `{name}` без потери неизвестных плейсхолдеров. */
export function interpolate(text, params) {
  if (!params) return text;
  return String(text).replace(/\{(\w+)\}/g, (whole, name) =>
    Object.prototype.hasOwnProperty.call(params, name) ? String(params[name]) : whole
  );
}

/** Перевод по ключу с запасным языком. Отсутствующий ключ виден как ключ. */
export function translateIn(builtin, fallback, code, key, params) {
  const dict = builtin[code] || builtin[fallback] || {};
  const base = builtin[fallback] || {};
  const text = key in dict ? dict[key] : key in base ? base[key] : key;
  return interpolate(text, params);
}

/**
 * Перевод с числом: форма выбирается по правилам языка.
 * Ключи `<key>_one/_few/_many/_other`, запасные — `<key>_other`, затем `<key>`.
 */
export function translatePluralIn(builtin, fallback, code, key, n, params) {
  const cat = pluralCategory(code, n);
  const dict = builtin[code] || builtin[fallback] || {};
  const base = builtin[fallback] || {};
  const withCount = { ...(params || {}), n };
  for (const candidate of [`${key}_${cat}`, `${key}_other`, key]) {
    const text = candidate in dict ? dict[candidate] : candidate in base ? base[candidate] : undefined;
    if (text !== undefined) return interpolate(text, withCount);
  }
  return key;
}

/** Ключи эталона, которых нет в языке. */
export function missingKeysIn(builtin, code, fallback) {
  const dict = builtin[code];
  const base = builtin[fallback] || {};
  if (!dict) return Object.keys(base);
  return Object.keys(base).filter((k) => !(k in dict));
}

/**
 * Первый поддерживаемый язык из системных предпочтений (`navigator.languages`).
 * Код с регионом (`ru-RU`, `zh-CN`, `zh_Hans`) сводится к языку. Если ни один
 * язык системы не поддержан — английский (запасной язык приложения).
 */
export function localeFromPreferences(builtin, prefs, fallback = 'en') {
  for (const raw of prefs || []) {
    const full = String(raw || '').replace('_', '-').toLowerCase();
    if (Object.prototype.hasOwnProperty.call(builtin, full)) return full;
    const base = full.split('-')[0];
    if (Object.prototype.hasOwnProperty.call(builtin, base)) return base;
  }
  return fallback;
}
