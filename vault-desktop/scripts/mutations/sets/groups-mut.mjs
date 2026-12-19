// Набор мутаций: groups-mut — загрузка/классификация групповых сообщений.
// Смоук groups-smoke.mjs должен ловить каждую поломку.
export default {
  id: 'groups-mut',
  file: 'src/features/groups.js',
  smoke: 'groups-smoke.mjs',
  mutations: [
    { name: 'ключ группы не догружается при гонке инициализации',
      pattern: '        if (!groupKey && deps.cryptoReady) {',
      replacement: '        if (false) {' },
    { name: 'сообщение заблокированного участника расшифровывается и попадает в чат',
      pattern: '            if (!deps.isOwnSender(msg.sender_id) && deps.isIgnored(msg.sender_id)) continue;',
      replacement: '            if (false) continue;' },
    { name: 'реакция рендерится как обычное сообщение (не уходит в applyReactions)',
      pattern: "            if (sig && sig.kind === 'reaction') {",
      replacement: "            if (false && sig && sig.kind === 'reaction') {" },
    { name: 'presence не отмечает активность участника',
      pattern: "            if (sig && sig.kind === 'presence') {",
      replacement: "            if (false && sig && sig.kind === 'presence') {" },
    { name: 'gavatar из конверта не восстанавливает аватар группы',
      pattern: '              if (env.gavatar) await deps.healGroupAvatarFromMessage(groupId, env.gavatar);',
      replacement: '              if (false) await deps.healGroupAvatarFromMessage(groupId, env.gavatar);' },
  ],
};
