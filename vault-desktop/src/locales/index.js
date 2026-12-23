// Реестр локалей: единственное место, где перечислены языки.
//
// Как добавить язык:
//   1) создайте `src/locales/<код>.js` с `export default { … }` (ключи как в en.js);
//   2) в нём обязательны `language_self` (название на своём языке) и остальные ключи;
//   3) `npm run build` — гейт `locale-parity` сам скажет, чего не хватает.
// Ничего больше править не нужно: список языков в настройках, выбор перевода и
// переключение берутся из этого реестра.
//
// Почему автоподхват, а не список: список в двух местах (файлы + массив) — это
// гарантированная рассинхронизация: файл есть, язык не появился в настройках,
// или наоборот. Здесь источник один — каталог `src/locales`.
// `import.meta.glob` есть только у сборщика: тесты и гейты работают в Node.
// Без запасного списка `LOCALES` там пустой и приложение стартовало бы с
// английского при русском интерфейсе (так и случилось в Sfera).
import ruStatic from './ru.js';
import enStatic from './en.js';
import zhStatic from './zh.js';

const STATIC_FALLBACK = { ru: ruStatic, en: enStatic, zh: zhStatic };
const modules =
  typeof import.meta.glob === 'function' ? import.meta.glob('./*.js', { eager: true }) : {};

/** Код локали → сообщения. */
export const LOCALES = {};
/** Порядок и метаданные для интерфейса. */
export const LOCALE_META = [];

for (const [file, mod] of Object.entries(modules)) {
  const code = file.replace(/^\.\//, '').replace(/\.js$/, '');
  if (code === 'index') continue;
  const messages = mod.default || mod;
  if (!messages || typeof messages !== 'object') continue;
  LOCALES[code] = messages;
  LOCALE_META.push({
    code,
    // Название языка показываем на нём же — так его узнаёт носитель.
    name: messages.language_self || code.toUpperCase(),
    dir: messages.language_dir === 'rtl' ? 'rtl' : 'ltr',
  });
}

if (!LOCALE_META.length) {
  for (const [code, messages] of Object.entries(STATIC_FALLBACK)) {
    LOCALES[code] = messages;
    LOCALE_META.push({ code, name: messages.language_self || code.toUpperCase(), dir: 'ltr' });
  }
}

LOCALE_META.sort((a, b) => a.code.localeCompare(b.code));

/** Запасной язык: на нём ищем ключ, если в текущем языке его нет. */
export const DEFAULT_LOCALE = 'en';

/** Язык интерфейса, если сохранённый больше не существует. */
export function normalizeLocale(code) {
  return LOCALES[code] ? code : DEFAULT_LOCALE;
}

/**
 * Первый поддерживаемый язык из системных предпочтений (`navigator.languages`).
 * Код может прийти с регионом (`ru-RU`, `zh-CN`, `zh_Hans`): берём язык, а не
 * регион. Если ни один не поддержан — английский (язык по умолчанию).
 */
export function localeFromPreferences(prefs) {
  for (const raw of prefs || []) {
    const full = String(raw || '').replace('_', '-').toLowerCase();
    if (LOCALES[full]) return full;
    const base = full.split('-')[0];
    if (LOCALES[base]) return base;
  }
  return DEFAULT_LOCALE;
}
