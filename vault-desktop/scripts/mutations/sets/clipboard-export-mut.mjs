// Набор мутаций: clipboard-export-mut
// Цель: убедиться, что смоук clipboard-export-smoke.mjs ЛОВИТ эти поломки.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).

export default {
  id: 'clipboard-export-mut',
  file: 'src/features/clipboard-export.js',
  smoke: 'clipboard-export-smoke.mjs',
  mutations: [
    { name: "сбой буфера не показывается (пользователь думает, что скопировано)",
      pattern: "  showAlert(uiStore.tr('copy_failed'));",
      replacement: "  void 0;" },
    { name: "успешное копирование не показывается (нет обратной связи)",
      pattern: "    showAlert(uiStore.tr('copied'));",
      replacement: "    void 0;" },
    { name: "копирование сообщения берёт сырой текст вместо цитаты",
      pattern: "  return copyText(null, MsgFormat.replyBody(msg.content || ''));",
      replacement: "  return copyText(null, msg.content || '');" },
    { name: "копирование целиком берёт цитату вместо сырого текста",
      pattern: "  return copyText(null, msg.content || '');",
      replacement: "  return copyText(null, MsgFormat.replyBody(msg.content || ''));" },
    { name: "копирование без сообщения копирует пустоту (в буфере «пусто»)",
      pattern: "  if (!msg) return false;\n  return copyText(null, MsgFormat.replyBody(msg.content || ''));",
      replacement: "  return copyText(null, MsgFormat.replyBody((msg && msg.content) || ''));" },
    { name: "экспорт JSON сохраняет не тот тип файла",
      pattern: "  downloadFile(json, `vault-${chat}-${Date.now()}.json`, 'application/json');",
      replacement: "  downloadFile(json, `vault-${chat}-${Date.now()}.json`, 'text/plain');" },
    { name: "экспорт TXT сохраняет не тот тип файла",
      pattern: "  downloadFile(txt, `vault-${chat}-${Date.now()}.txt`, 'text/plain');",
      replacement: "  downloadFile(txt, `vault-${chat}-${Date.now()}.txt`, 'application/json');" },
    // closeExportMenu() одинаков в exportAsJSON и exportAsTXT: без якоря
    // мутировался только JSON-сайт, TXT-путь оставался неизмеренным.
    { name: "экспорт JSON не закрывает меню (меню остаётся поверх чата)",
      pattern: "  downloadFile(json, `vault-${chat}-${Date.now()}.json`, 'application/json');\n  closeMenu();",
      replacement: "  downloadFile(json, `vault-${chat}-${Date.now()}.json`, 'application/json');\n  void 0;" },
    { name: "экспорт TXT не закрывает меню (меню остаётся поверх чата)",
      pattern: "  downloadFile(txt, `vault-${chat}-${Date.now()}.txt`, 'text/plain');\n  closeMenu();",
      replacement: "  downloadFile(txt, `vault-${chat}-${Date.now()}.txt`, 'text/plain');\n  void 0;" },
    { name: "экспорт выгружает не тот чат (имя файла не совпадает с чатом)",
      pattern: "  const json = exportChatJSON(chatStore.state.messages, chat);",
      replacement: "  const json = exportChatJSON(chatStore.state.messages, 'other');" },
  ],
};
