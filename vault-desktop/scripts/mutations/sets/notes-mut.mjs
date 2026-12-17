// Набор мутаций: notes-mut
// Цель: убедиться, что смоук notes-smoke.mjs ЛОВИТ эти поломки.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).

export default {
  id: 'notes-mut',
  file: 'src/features/notes.js',
  smoke: 'notes-smoke.mjs',
  mutations: [
    { name: "чат заметок не открывается (сообщения не загружены)",
      pattern: "  chatOwner.set(loadNotes());",
      replacement: "  void 0;" },
    { name: "перетаскивание не начинается (draggedNoteId не выставлен)",
      pattern: "  uiStore.setFormField('draggedNoteId', msg.id);",
      replacement: "  void 0;" },
    { name: "позиция вставки всегда «до»",
      pattern: "  uiStore.setFormField('dragOverPos', (e.clientY - rect.top) < rect.height / 2 ? 'before' : 'after');",
      replacement: "  uiStore.setFormField('dragOverPos', 'before');" },
    { name: "перетаскивание на себя не снимает подсветку",
      pattern: "  const dragged = uiStore.getFormField('draggedNoteId');\n  if (!dragged || msg.id === dragged) {",
      replacement: "  if (false) {" },
    { name: "уход с чужой цели снимает подсветку",
      pattern: "  if (uiStore.getFormField('dragOverNoteId') === msg.id) {",
      replacement: "  if (true) {" },
    { name: "заметка не переставляется (порядок не меняется)",
      pattern: "  list.splice(pos === 'after' ? to + 1 : to, 0, moved);",
      replacement: "  void 0;" },
    { name: "переставленная заметка не сохраняется",
      pattern: "  if (saveNotes(list)) chatOwner.set(list);",
      replacement: "  if (false) chatOwner.set(list);" },
    { name: "активный чат не переключается на заметки",
      pattern: "  chatStore.setActiveChat('__notes__');",
      replacement: "  void 0;" },
    { name: "группа не сбрасывается при открытии заметок",
      pattern: "  chatStore.setCurrentGroup(null);",
      replacement: "  void 0;" },
  ],
};
