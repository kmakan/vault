// Набор мутаций: ignore-rules-mut
// Цель: убедиться, что смоук contacts-smoke.mjs ЛОВИТ эти поломки правил ignore-листа.
export default {
  id: 'ignore-rules-mut',
  file: 'src/ignore-rules.js',
  smoke: 'contacts-smoke.mjs',
  mutations: [
    { name: "блокировка по адресу не проверяется",
      pattern: "  if (ignoredUsers[key]) return true;",
      replacement: "  if (false) return true;" },
    { name: "блокировка по peer-ключу (алиасу после смены почты) не проверяется",
      pattern: "    if (peerKeys[k] === pk) return true;",
      replacement: "    void 0;" },
    { name: "блокировка пишется в исходную карту (мутация аргумента)",
      pattern: "  const out = { ...(ignoredUsers || {}) };",
      replacement: "  const out = ignoredUsers || {};" },
    { name: "снятие блокировки не снимает алиасы по ключу",
      pattern: "    if (k === key || (pk && peerKeys[k] === pk)) continue;",
      replacement: "    if (k === key) continue;" },
  ],
};
