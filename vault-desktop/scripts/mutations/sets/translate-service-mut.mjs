// Набор мутаций: translate-service-mut — смоук translate-service-smoke.mjs
// ловит поломки root-адаптера перевода (глоссарий, запись, скрытие, тост).
export default {
  id: 'translate-service-mut',
  file: 'src/translate-service.js',
  smoke: 'translate-service-smoke.mjs',
  mutations: [
    { name: 'глоссарий не загружается',
      pattern: 'const glossary = parseGlossary(await loadGlossary());',
      replacement: 'const glossary = [];' },
    { name: 'перевод не сохраняется под id сообщения',
      pattern: '[msgId]: entry',
      replacement: '[msgId]: null' },
    { name: 'скрытие не удаляет перевод',
      pattern: 'delete next[msgId];',
      replacement: 'void next;' },
    { name: 'ошибка перевода молчит (нет тоста)',
      pattern: "uiStore.toast(uiStore.tr('translate_failed'));",
      replacement: "uiStore.toast('');" },
    { name: 'пустой текст уходит в перевод',
      pattern: 'if (!source) return null;',
      replacement: 'if (!source) { const r = await translateText(source, []); return { text: r, lang: \'other\' }; }' },
  ],
};
