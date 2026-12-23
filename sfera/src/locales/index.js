// Sfera UI: реестр языков с автоподхватом.
//
// Добавить язык = положить файл `./<код>.js` с `export default {…}`. Никаких
// списков править не нужно: список языков, выбор в настройках и переключение
// берутся отсюда. Так исключается классическая рассинхронизация «файл есть, а
// языка в интерфейсе нет».
//
// Проверки полноты — в гейтах сборки:
//   scripts/locale-parity-gate.mjs  — одинаковый набор ключей, подстановки, письменность;
//   scripts/locale-literals-gate.mjs — в коде нет пользовательских строк вне локалей.
import { translateIn, translatePluralIn, missingKeysIn, pluralCategory, interpolate, localeFromPreferences as localeFromPreferencesIn } from './core.js';
// Запасной статический список: `import.meta.glob` есть только у сборщика, а
// тесты и гейты запускаются в обычном Node. Без него `hasLocale('ru')` там
// возвращал бы false и приложение стартовало по-английски — уже было.
import ruStatic from './ru.js';
import enStatic from './en.js';
import zhStatic from './zh.js';

const STATIC_FALLBACK = { ru: ruStatic, en: enStatic, zh: zhStatic };

// Ядро (`./core.js`) не зависит от сборщика: здесь только доставка словарей.
const modules =
  typeof import.meta.glob === 'function' ? import.meta.glob(['./*.js', '!./core.js'], { eager: true }) : {};

/** Код языка → словарь. */
export const BUILTIN = {};
/** Метаданные для интерфейса. */
export const LOCALE_META = [];

for (const [file, mod] of Object.entries(modules)) {
  const code = file.replace(/^\.\//, '').replace(/\.js$/, '');
  if (code === 'index' || code === 'core') continue;
  const dict = mod.default || mod;
  if (!dict || typeof dict !== 'object') continue;
  BUILTIN[code] = dict;
  LOCALE_META.push({
    code,
    // Название языка — на нём самом: так его узнаёт носитель.
    name: dict.language_self || dict.language_name || code.toUpperCase(),
    dir: dict.language_dir === 'rtl' ? 'rtl' : 'ltr',
  });
}

if (!LOCALE_META.length) {
  for (const [code, dict] of Object.entries(STATIC_FALLBACK)) {
    BUILTIN[code] = dict;
    LOCALE_META.push({ code, name: dict.language_self || dict.language_name || code.toUpperCase(), dir: 'ltr' });
  }
}

LOCALE_META.sort((a, b) => a.code.localeCompare(b.code));

export const FALLBACK = 'en';
/**
 * Запасной язык: на нём ищем ключ, если в текущем его нет, и на нём стартует
 * приложение, когда язык системы не поддержан. Язык запуска при этом —
 * язык системы, если он есть среди локалей (см. localeFromPreferences).
 */
export const DEFAULT_LOCALE = 'en';

export function availableLocales() {
  return LOCALE_META.map((m) => ({ code: m.code, name: m.name }));
}

export function hasLocale(code) {
  return Object.prototype.hasOwnProperty.call(BUILTIN, code);
}

export function normalizeLocale(code) {
  return hasLocale(code) ? code : DEFAULT_LOCALE;
}

/** Язык системы из списка предпочтений; иначе английский. */
export function localeFromPreferences(prefs) {
  return localeFromPreferencesIn(BUILTIN, prefs, DEFAULT_LOCALE);
}

/** Перевод по ключу; логика в ./core.js — её проверяют тесты без сборщика. */
export function translate(code, key, params) {
  return translateIn(BUILTIN, FALLBACK, code, key, params);
}

/** Перевод с числом: форма выбирается по правилам языка (ru — три, zh — одна). */
export function translatePlural(code, key, n, params) {
  return translatePluralIn(BUILTIN, FALLBACK, code, key, n, params);
}

export function missingKeys(code, reference = FALLBACK) {
  return missingKeysIn(BUILTIN, code, reference);
}

export { pluralCategory, interpolate };
