// Набор мутаций: fingerprint-rule-mut
// Цель: убедиться, что смоук group-management-smoke.mjs ЛОВИТ поломку правила отпечатков.
export default {
  id: 'fingerprint-rule-mut',
  file: 'src/fingerprint-rule.js',
  smoke: 'group-management-smoke.mjs',
  mutations: [
    { name: "отпечатки считаются одинаковыми у разных людей (чужой пройдёт за своего)",
      pattern: "  return !!(ka && kb && ka === kb);",
      replacement: "  return !!(ka && kb);" },
  ],
};
