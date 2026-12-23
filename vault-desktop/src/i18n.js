import { reactive, computed } from 'vue'
import { LOCALES, LOCALE_META, DEFAULT_LOCALE, normalizeLocale, localeFromPreferences } from './locales/index.js'

// Язык интерфейса. Источник строк — только `src/locales/*`: ни один экран не
// держит текст у себя, иначе при переключении языка он останется прежним.
// localStorage может отсутствовать (Node-смоуки, приватный режим): без
// обёртки модуль падал на импорте, и проверять логику было нечем.
//
// Язык запуска — ЯЗЫК СИСТЕМЫ, если он есть среди локализаций приложения;
// иначе английский. Явный выбор человека (vault-locale) сильнее системы и
// переживает перезапуск; язык системы в localStorage не пишем, иначе смена
// языка системы перестала бы работать. Правило владельца: русская система →
// русский экран входа, английская/немецкая → английский.
function systemPreferences() {
  try {
    const nav = typeof navigator !== 'undefined' ? navigator : null;
    if (!nav) return [];
    return Array.isArray(nav.languages) && nav.languages.length ? nav.languages : [nav.language];
  } catch (e) {
    /* не в браузерном окружении — остаётся английский */
    return [];
  }
}

function savedLocale() {
  try {
    const saved = localStorage.getItem('vault-locale');
    if (saved && LOCALES[saved]) return normalizeLocale(saved);
  } catch (e) {
    /* хранилища нет — решает язык системы */
  }
  return localeFromPreferences(systemPreferences());
}

const state = reactive({ locale: normalizeLocale(savedLocale()) })

// Кэш правил плюрализации: Intl.PluralRules не бесплатен, а вызывается часто.
const pluralRules = new Map()
function pluralCategory(locale, n) {
  let rules = pluralRules.get(locale)
  if (!rules) {
    try {
      rules = new Intl.PluralRules(locale)
    } catch (e) {
      rules = null
    }
    pluralRules.set(locale, rules)
  }
  return rules ? rules.select(Number(n)) : 'other'
}

// Предупреждаем об отсутствующем ключе один раз: иначе консоль заливается
// одинаковыми сообщениями, и настоящая дыра в переводе теряется.
const warned = new Set()

function lookup(locale, key) {
  const table = LOCALES[locale]
  if (table && Object.prototype.hasOwnProperty.call(table, key)) return table[key]
  return undefined
}

function interpolate(text, params) {
  if (!params) return text
  return text.replace(/\{(\w+)\}/g, (whole, name) =>
    Object.prototype.hasOwnProperty.call(params, name) ? String(params[name]) : whole
  )
}

export function useI18n() {
  /**
   * Перевод по ключу. `params` подставляются в `{плейсхолдеры}`.
   * Если ключа нет в выбранном языке — берём язык по умолчанию (en), затем
   * возвращаем сам ключ: пустая строка на экране хуже, чем заметный ключ.
   */
  const t = (key, params) => {
    const raw = lookup(state.locale, key) ?? lookup(DEFAULT_LOCALE, key)
    if (raw === undefined) {
      if (!warned.has(key)) {
        warned.add(key)
        // В смоуках консоль может отсутствовать — не падаем из-за предупреждения.
        if (typeof console !== 'undefined' && console.warn) {
          console.warn(`[i18n] нет перевода: ${key} (${state.locale})`)
        }
      }
      return key
    }
    return interpolate(String(raw), params)
  }

  /**
   * Перевод с числом: выбирает форму по правилам языка (в русском их три, в
   * китайском одна), поэтому «1 сообщение / 2 сообщения / 5 сообщений» не
   * приходится собирать вручную.
   *
   * Ключи: `<key>_one`, `<key>_few`, `<key>_many`, `<key>_other` — какие именно
   * нужны, решает язык; отсутствующие формы берутся как `<key>_other`, затем `<key>`.
   */
  const tn = (key, n, params) => {
    const cat = pluralCategory(state.locale, n)
    const withCount = { ...(params || {}), n }
    for (const candidate of [`${key}_${cat}`, `${key}_other`, key]) {
      const raw = lookup(state.locale, candidate) ?? lookup(DEFAULT_LOCALE, candidate)
      if (raw !== undefined) return interpolate(String(raw), withCount)
    }
    return key
  }

  /**
   * Перевод с числом для ЯВНО заданного языка. Нужен там, где язык приходит
   * параметром (например, подпись участников получает код локали от вызывающего):
   * иначе функция возвращала бы текст языка интерфейса, игнорируя аргумент.
   */
  const tnFor = (locale, key, n) => {
    // Код может прийти полным (`ru-RU`, `ru_RU`): язык тот же, и подпись должна
    // быть русской, а не английской по умолчанию.
    const short = String(locale || '').replace('_', '-').split('-')[0].toLowerCase()
    const code = LOCALES[locale] ? locale : (LOCALES[short] ? short : state.locale)
    const cat = pluralCategory(code, n)
    for (const candidate of [`${key}_${cat}`, `${key}_other`, key]) {
      const raw = lookup(code, candidate) ?? lookup(DEFAULT_LOCALE, candidate)
      if (raw !== undefined) return interpolate(String(raw), { n })
    }
    return key
  }

  const setLocale = (locale) => {
    // Неизвестный код не переключает язык: иначе опечатка в настройках молча
    // сбрасывала бы интерфейс на английский.
    if (!LOCALES[locale]) return
    const next = locale
    if (next === state.locale) return
    state.locale = next
    try {
      localStorage.setItem('vault-locale', next)
    } catch (e) {
      /* приватный режим — язык проживёт до перезапуска */
    }
    // Смена языка должна дотянуться до того, что живёт вне фронтенда: имена
    // апплетов приходят из Rust и без сигнала остались бы прежними.
    try {
      window.dispatchEvent(new CustomEvent('vault:locale-changed', { detail: { locale: next } }))
    } catch (e) {
      /* не в браузерном окружении (смоуки) — сигнал не нужен */
    }
  }

  // Список языков строится из реестра: новый файл локали появляется в настройках
  // сам, без правки этого модуля.
  const availableLocales = computed(() => LOCALE_META.map((m) => ({ code: m.code, name: m.name })))

  const currentLocale = computed(() => state.locale)

  const localeDir = computed(() => (LOCALE_META.find((m) => m.code === state.locale) || {}).dir || 'ltr')

  return { t, tn, tnFor, setLocale, availableLocales, currentLocale, localeDir };
}
