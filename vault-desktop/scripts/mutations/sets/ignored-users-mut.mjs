// Набор мутаций: ignored-users-mut
// Цель: убедиться, что смоук ignored-users-smoke.mjs ЛОВИТ эти поломки.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).

export default {
  id: 'ignored-users-mut',
  file: 'src/features/ignored-users.js',
  smoke: 'ignored-users-smoke.mjs',
  mutations: [
    { name: "чтение ignore-листа не из kv (список всегда пустой)",
      pattern: "    const raw = await db.kvGet(await accountNamespace(email()), 'ignored-users');",
      replacement: "    const raw = null;" },
    { name: "запись ignore-листа идёт не в пространство аккаунта (список уезжает другому)",
      pattern: "    await db.kvSet(\n      await accountNamespace(email()),",
      replacement: "    await db.kvSet(\n      'anon'," },
    { name: "свой адрес можно заблокировать (скроем собственные письма)",
      pattern: "  if (!key || key === (email() || '').toLowerCase()) return false;",
      replacement: "  if (!key) return false;" },
    { name: "адрес не нормализуется (блокировка не срабатывает на другой регистр)",
      pattern: "  const key = String(address || '').toLowerCase().trim();",
      replacement: "  const key = String(address || '').trim();" },
    { name: "заблокированный адрес не попадает в список (блокировка без эффекта)",
      pattern: "    contactsStore.setIgnored(\n      addIgnored(contactsStore.state.ignoredUsers, key, Date.now()),\n    );",
      replacement: "    void 0;" },
    { name: "снятие блокировки ничего не убирает (заблокирован навсегда)",
      pattern: "  contactsStore.setIgnored(\n    removeIgnored(contactsStore.state.ignoredUsers, address, peerKeys()),\n  );",
      replacement: "  void 0;" },
    // `  await saveIgnoredUsers(deps);` — подстрока строки с 4 отступами в
    // ignoreUser, поэтому якорь — предыдущая строка с переводом.
    { name: "блокировка не сохраняется (перезапуск — и адрес снова открыт)",
      pattern: "      addIgnored(contactsStore.state.ignoredUsers, key, Date.now()),\n    );\n    await saveIgnoredUsers();",
      replacement: "      addIgnored(contactsStore.state.ignoredUsers, key, Date.now()),\n    );" },
    { name: "снятие блокировки не сохраняется (после перезапуска блок вернётся)",
      pattern: "    removeIgnored(contactsStore.state.ignoredUsers, address, peerKeys()),\n  );\n  await saveIgnoredUsers();",
      replacement: "    removeIgnored(contactsStore.state.ignoredUsers, address, peerKeys()),\n  );" },
  ],
};
