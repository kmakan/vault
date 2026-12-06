// Набор мутаций: applet-frame-mut
// Цель: убедиться, что смоук applet-frame-smoke.mjs ЛОВИТ эти поломки.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).
//
// Мутации выбраны по цене ошибки, а не «лишь бы что-то сломать»: перепутанный
// id в доставке — утечка состояния одного апплета другому; событие без url —
// пустой оверлей поверх приложения; перевёрнутый порядок закрытия — застрявший
// интерфейс, потому что порт и привязку гасит Rust уже после.

export default {
  id: 'applet-frame-mut',
  file: 'src/features/applet-frame.js',
  smoke: 'applet-frame-smoke.mjs',
  mutations: [
    {
      name: 'доставка не сверяет id (данные одного апплета уходят другому)',
      pattern: '    if (!appletFrame.open || p.id !== appletFrame.id) return;',
      replacement: '    if (!appletFrame.open) return;',
    },
    {
      name: 'postMessage без метки source (апплет не отличит наши данные от чужих)',
      pattern: "win.postMessage({ source: 'vault', payload: entry && entry.payload }, '*');",
      replacement: "win.postMessage({ payload: entry && entry.payload }, '*');",
    },
    {
      name: 'событие без url открывает пустой оверлей',
      pattern: '    if (!p.url) return;',
      replacement: '    void 0;',
    },
    {
      name: 'закрытие не снимает оверлей (интерфейс остаётся поверх приложения)',
      pattern: "  appletFrame.open = false;\n  appletFrame.id = '';\n  appletFrame.url = '';",
      replacement: '  void 0;',
    },
    {
      name: 'демо-флаг не читается (платный апплет выглядит оплаченным)',
      pattern: '    appletFrame.paid = !!p.paid;',
      replacement: '    appletFrame.paid = true;',
    },
    {
      name: 'отписка не снимает обработчики (двойные подписки, утечка событий)',
      pattern: '  if (unlistenOpen) {\n    unlistenOpen();\n    unlistenOpen = null;\n  }',
      replacement: '  void 0;',
    },
  ],
};
