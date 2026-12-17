// Набор мутаций: group-meta-mut
// Цель: убедиться, что смоук group-meta-smoke.mjs ЛОВИТ эти поломки.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).

export default {
  id: 'group-meta-mut',
  file: 'src/features/group-meta.js',
  smoke: 'group-meta-smoke.mjs',
  mutations: [
    { name: "meta сканируется без входа",
      pattern: "      const groups = groupsStore.state.groups;\n      if (!sessionStore.state.isLoggedIn || !groups || !groups.length) return;",
      replacement: "      const groups = groupsStore.state.groups;\n      if (!groups || !groups.length) return;" },
    { name: "уже применённая meta обрабатывается повторно",
      pattern: "          if (alreadyApplied.has(appliedSig)) continue;",
      replacement: "          void 0;" },
    { name: "ключ группы не догружается",
      pattern: "                groupsStore.setGroupKey(g.id, kd.group_key);",
      replacement: "                void 0;" },
    // Мета разбирает ядро (ADR-005 W4) — мутация бьёт по ветке применения.
    { name: "аватар группы не применяется",
      pattern: "                groupsStore.setGroupAvatar(g.id, sig.avatar);",
      replacement: "                void 0;" },
    { name: "имя группы не применяется",
      pattern: "                  await invoke('groups_rename', { groupId: g.id, newName: sig.name });",
      replacement: "                  void 0;" },
  ],
};
