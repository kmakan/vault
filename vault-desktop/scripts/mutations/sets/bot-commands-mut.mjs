// Набор мутаций: bot-commands-mut
// Цель: убедиться, что смоук bot-commands-smoke.mjs ЛОВИТ эти поломки.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).

export default {
  id: 'bot-commands-mut',
  file: 'src/features/bot-commands.js',
  smoke: 'bot-commands-smoke.mjs',
  mutations: [
    { name: "префикс не передаётся в ядро (подсказка не фильтруется)",
      pattern: "      prefix: String(prefix ?? ''),",
      replacement: "      prefix: ''," },
    { name: "язык подсказок подменён на русский",
      pattern: "      lang: String(lang || 'ru'),",
      replacement: "      lang: 'ru'," },
    { name: "палитра видна посреди обычного текста",
      pattern: "  if (/\\s/.test(text)) return [];",
      replacement: "  if (false) return [];" },
    { name: "кэш не обрезается до MAX_HINTS",
      pattern: "  const list = Array.isArray(hints) ? hints.slice(0, MAX_HINTS) : [];",
      replacement: "  const list = Array.isArray(hints) ? hints.slice(0, 100) : [];" },
  ],
};
