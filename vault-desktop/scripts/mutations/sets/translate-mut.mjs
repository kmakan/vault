// Набор мутаций: translate-mut — смоук translate-smoke.mjs ловит поломки адаптера.
export default {
  id: 'translate-mut',
  file: 'src/features/translate.js',
  smoke: 'translate-smoke.mjs',
  mutations: [
    { name: 'detect вызывает чужую команду',
      pattern: "return invoke('vault_translate_detect', { text: String(text ?? '') });",
      replacement: "return invoke('vault_translate_text', { text: String(text ?? '') });" },
    { name: 'detect не приводит текст к строке',
      pattern: "return invoke('vault_translate_detect', { text: String(text ?? '') });",
      replacement: "return invoke('vault_translate_detect', { text });" },
    { name: 'перевод не передаёт глоссарий',
      pattern: "    glossaryJson: JSON.stringify(glossary),",
      replacement: "    glossaryJson: '[]'," },
    { name: 'перевод не приводит текст к строке',
      pattern: "    text: String(text ?? ''),\n    glossaryJson: JSON.stringify(glossary),",
      replacement: "    text,\n    glossaryJson: JSON.stringify(glossary)," },
  ],
};
