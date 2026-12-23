// Набор мутаций: i18n-mut
// Цель: убедиться, что смоук i18n-smoke.mjs ЛОВИТ эти поломки.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).

export default {
  id: 'i18n-mut',
  file: 'src/i18n.js',
  smoke: 'i18n-smoke.mjs',
  mutations: [
    { name: "непереведённый ключ показывается как сам ключ (пользователь видит «report_send»)",
      pattern: "    const raw = lookup(state.locale, key) ?? lookup(DEFAULT_LOCALE, key)",
      replacement: "    const raw = lookup(state.locale, key)" },
    { name: "английский fallback отключён (в ru ключ из en не подставляется)",
      pattern: "    const raw = lookup(state.locale, key) ?? lookup(DEFAULT_LOCALE, key)",
      replacement: "    const raw = lookup(state.locale, key) ?? ''" },
    { name: "параметры не подставляются в {плейсхолдер}",
      pattern: "    Object.prototype.hasOwnProperty.call(params, name) ? String(params[name]) : whole",
      replacement: "    whole" },
    { name: "подставляется только первый параметр (остальные висят плейсхолдерами)",
      // Второй плейсхолдер больше не подставляется: замена без флага /g.
      pattern: "  return text.replace(/\\{(\\w+)\\}/g, (whole, name) =>",
      replacement: "  return text.replace(/\\{(\\w+)\\}/, (whole, name) =>" },
    { name: "неизвестный язык переключается (интерфейс на несуществующем языке)",
      pattern: "    if (!LOCALES[locale]) return",
      replacement: "    if (false) return" },
    { name: "выбор языка не сохраняется (после перезапуска язык сбрасывается)",
      pattern: "      localStorage.setItem('vault-locale', next)",
      replacement: "      void 0;" },
    { name: "сохранённый выбор игнорируется (система перебивает выбор человека)",
      pattern: "    if (saved && LOCALES[saved]) return normalizeLocale(saved);",
      replacement: "    if (false) return normalizeLocale(saved);" },
    { name: "язык системы не определяется (русская система стартует по-английски)",
      pattern: "  return localeFromPreferences(systemPreferences());",
      replacement: "  return DEFAULT_LOCALE;" },
  ],
};
