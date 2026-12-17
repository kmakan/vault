// Набор мутаций: unread-mut
// Цель: убедиться, что смоук unread-smoke.mjs ЛОВИТ эти поломки.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).

export default {
  id: 'unread-mut',
  file: 'src/features/unread.js',
  smoke: 'unread-smoke.mjs',
  mutations: [
    { name: "счётчики не загружаются",
      pattern: "    chatComposer.setUnread(raw ? JSON.parse(raw) : {});",
      replacement: "    void 0;" },
    { name: "дедуп-отметки не загружаются",
      pattern: "    chatComposer.setProcessedUnreadIds(new Set(seenRaw ? JSON.parse(seenRaw) : []));",
      replacement: "    void 0;" },
    { name: "битый kv НЕ сбрасывает значения",
      pattern: "    chatComposer.setUnread({});\n    chatComposer.setProcessedUnreadIds(new Set());",
      replacement: "    void 0;\n    void 0;" },
    { name: "счётчики не сохраняются",
      pattern: "    await db.kvSet(ns, 'unread-counts', JSON.stringify(chatComposer.state.unreadCounts));",
      replacement: "    void 0;" },
    { name: "дедуп-отметки не сохраняются",
      pattern: "    await db.kvSet(ns, 'unread-seen', JSON.stringify(Array.from(chatComposer.state.processedUnreadIds)));",
      replacement: "    void 0;" },
    { name: "счётчик чата не сбрасывается",
      pattern: "    chatComposer.clearUnread(chatKey);",
      replacement: "    void 0;" },
    { name: "сброс без сохранения (в kv остаётся старое)",
      pattern: "    await saveUnreadCounts();",
      replacement: "    void 0;" },
    { name: "сброс без счётчика тоже сохраняет (лишняя запись)",
      pattern: "  if (chatComposer.unreadOf(chatKey) > 0) {",
      replacement: "  if (true) {" },
    { name: "флаг «без звука» игнорируется",
      pattern: "  return !!foldersStore.flagOf(String(key || '').toLowerCase()).muted;",
      replacement: "  return false;" },
  ],
};
