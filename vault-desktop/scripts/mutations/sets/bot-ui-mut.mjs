// Набор мутаций: bot-ui-mut
// Цель: убедиться, что смоук bot-ui-smoke.mjs ЛОВИТ эти поломки.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).

export default {
  id: 'bot-ui-mut',
  file: 'src/features/bot-ui.js',
  smoke: 'bot-ui-smoke.mjs',
  mutations: [
    { name: "нажатие уходит без msg_id",
      pattern: "    msgId: String(msgId ?? ''),",
      replacement: "    msgId: ''," },
    { name: "в группе нажатие шлётся одиночным транспортом",
      pattern: "    await api.sendGroupReact(currentGroup.id, content);",
      replacement: "    await api.sendReaction(activeChat, content);" },
    { name: "нажатие отправляется без ключа собеседника",
      pattern: "  if (!peerKey) throw new Error('bot.no_peer_key');",
      replacement: "  if (!peerKey) return false;" },
    { name: "вместо шифротекста уходит открытый JSON",
      pattern: "  const content = await crypto.encryptVault(text);",
      replacement: "  const content = text;" },
  ],
};
