// Набор мутаций: chat-ui-mut
// Цель: убедиться, что смоук chat-ui-smoke.mjs ЛОВИТ эти поломки.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).

export default {
  id: 'chat-ui-rules-mut',
  file: 'src/features/chat-ui-rules.js',
  smoke: 'chat-ui-rules-smoke.mjs',
  mutations: [
    // Формы слов переехали в локали (их выбирает Intl.PluralRules внутри tn),
    // поэтому старые мутации по зашитым русским строкам ничего не мерили.
    // Меряем то, что реально осталось в файле-правиле.
    { name: "язык подписи игнорируется (берётся язык интерфейса)",
      pattern: "  return useI18n().tnFor(locale, 'member', n);",
      replacement: "  return useI18n().tn('member', { n });" },
    { name: "форма выбирается всегда как для одного (5 → «участник»)",
      pattern: "  return useI18n().tnFor(locale, 'member', n);",
      replacement: "  return useI18n().tnFor(locale, 'member', 1);" },
    { name: "эмодзи перезаписывает поле вместо добавления",
      pattern: "  chatComposer.setDraft((chatComposer.state.newMessage || '') + emoji);",
      replacement: "  void 0;" },
    { name: "выбор эмодзи не закрывается (окно висит поверх чата)",
      pattern: "  uiStore.setModal('showEmojiPicker', false);",
      replacement: "  void 0;" },
    { name: "эмодзи встаёт в начало поля вместо конца (порядок текста ломается)",
      pattern: "  chatComposer.setDraft((chatComposer.state.newMessage || '') + emoji);",
      replacement: "  chatComposer.setDraft(emoji + (chatComposer.state.newMessage || ''));" },
  ],
};
