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
const modules = import.meta.glob('./*.js', { eager: true });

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

LOCALE_META.sort((a, b) => a.code.localeCompare(b.code));

/** Язык по умолчанию: с него начинается приложение и он же — запасной. */
export const DEFAULT_LOCALE = 'en';

/** Язык интерфейса, если сохранённый больше не существует. */
export function normalizeLocale(code) {
  return LOCALES[code] ? code : DEFAULT_LOCALE;
}
