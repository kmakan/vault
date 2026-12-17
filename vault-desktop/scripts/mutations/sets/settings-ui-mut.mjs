// Набор мутаций: settings-ui-mut
// Цель: убедиться, что смоук settings-ui-smoke.mjs ЛОВИТ эти поломки.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).

export default {
  id: 'settings-ui-mut',
  file: 'src/features/settings-ui.js',
  smoke: 'settings-ui-smoke.mjs',
  mutations: [
    {
      name: 'выбор заголовка не сохраняется в kv (после перезапуска снова умолчание)',
      pattern: "  await wd.kvSet(WINDOW_DECORATIONS_KEY, enabled ? '1' : '0');",
      replacement: '  void 0;',
    },
    {
      name: 'заголовок не применяется к окну (переключатель «не работает»)',
      pattern: "  await wd.invoke('set_window_decorations', { enabled });\n  await wd.kvSet(WINDOW_DECORATIONS_KEY, enabled ? '1' : '0');",
      replacement: "  void 0;\n  await wd.kvSet(WINDOW_DECORATIONS_KEY, enabled ? '1' : '0');",
    },
    {
      name: 'сохранённый выбор игнорируется (всегда умолчание среды)',
      pattern: "  if (raw === '1' || raw === '0') {",
      replacement: '  if (false) {',
    },

    { name: "при выборе провайдера серверы не подставляются (подключение не сработает)",
      pattern: "  uiStore.setFormField('imapServer', p.imap_server);",
      replacement: "  void 0;" },
    { name: "«вручную» не очищает поля (подключимся к чужому серверу)",
      pattern: "    uiStore.setFormField('imapServer', '');\n    uiStore.setFormField('imapPort', '');",
      replacement: "    void 0;" },
    { name: "выбранная иконка не сохраняется (сбросится при перезапуске)",
      pattern: "  if (storage) storage.setItem('vault-icon', id);",
      replacement: "  void 0;" },
    { name: "иконка не применяется к нативному окну (в таскбаре старая)",
      pattern: "  api.setAppIcon(id).catch(() => { /* ignore window icon failures */ });",
      replacement: "  void 0;" },
    { name: "эксперимент «звонки» не сохраняется (переживёт перезапуск только в памяти)",
      pattern: "  await api.settingsFlagSet(EXP_CALLS_FLAG, !!on);",
      replacement: "  void 0;" },
    { name: "эксперимент всегда выключен (переключатель не работает)",
      pattern: "  uiStore.setFormField('expCalls', !!on);",
      replacement: "  uiStore.setFormField('expCalls', false);" },
    { name: "тумблер видео пишет флаг звонков (видео не включить, звонки сломать)",
      pattern: "  await api.settingsFlagSet(EXP_VIDEO_FLAG, !!on);",
      replacement: "  await api.settingsFlagSet(EXP_CALLS_FLAG, !!on);" },
    { name: "старт читает только звонки (после рестарта тумблер видео забывается)",
      pattern: "  const video = await api.settingsFlag(EXP_VIDEO_FLAG);",
      replacement: "  const video = null;" },
    { name: "null-ответ моста фронтом трактуется как «выключено» (звонки пропадают молча)",
      pattern: "  if (calls !== null) uiStore.setFormField('expCalls', calls);",
      replacement: "  uiStore.setFormField('expCalls', calls === true);" },
  ],
};
