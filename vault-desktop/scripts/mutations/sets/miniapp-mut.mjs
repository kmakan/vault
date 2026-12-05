// Набор мутаций: miniapp-mut
// Цель: убедиться, что miniapp-smoke.mjs ЛОВИТ поломки обёртки конвертов.
//
// Выбранные мутации — не «красивые», а те, что тихо ломают фичу: лимит уехал
// в мост, имя аргумента перестало быть camelCase (ядро отклонит конверт),
// null превратился в 0 (состояние с ревизией 0 «выиграет» у пустого),
// пустой тип начал падать.

export default {
  id: 'miniapp-mut',
  file: 'src/features/miniapp.js',
  smoke: 'miniapp-smoke.mjs',
  mutations: [
    {
      name: 'лимит пакета не проверяется до IPC',
      pattern: '  if (file.size > MAX_PACKAGE_BYTES) {',
      replacement: '  if (false) {',
    },
    {
      name: 'metaJson не передаётся в мост (ядро получит пустоту)',
      pattern: "  return invoke('vault_miniapp_build_meta', { metaJson: JSON.stringify(meta) });",
      replacement: "  return invoke('vault_miniapp_build_meta', {});",
    },
    {
      name: 'null-ревизия превращается в 0',
      pattern: '    currentRev: currentRev == null ? null : Number(currentRev),',
      replacement: '    currentRev: Number(currentRev || 0),',
    },
    {
      name: 'строки не приводятся к числам (Tauri ждёт u64)',
      pattern: '    incomingRev: Number(incomingRev),',
      replacement: '    incomingRev: incomingRev,',
    },
    {
      name: 'пустой тип конверта роняет вызов',
      pattern: "  return invoke('vault_miniapp_is_message', { msgType: msgType || '' });",
      replacement: "  if (!msgType) throw new Error('no type');\n  return invoke('vault_miniapp_is_message', { msgType });",
    },
    {
      name: 'установленная версия не передаётся (проверка даунгрейда слепая)',
      pattern: '    installedVersion,',
      replacement: "    installedVersion: '',",
    },
    {
      name: 'без ключа группы состояние уходит открытым текстом',
      pattern: "    if (!groupKey) throw new Error('нет ключа группы');",
      replacement: '    if (false) throw new Error();',
    },
    {
      name: 'время конверта не передаётся (получатель не отличит старое от нового)',
      pattern: '    tsMs: Number(ts) || 0,',
      replacement: '    tsMs: 0,',
    },
    {
      name: 'равная и старая ревизия применяются (состояние перетирается)',
      pattern: '  if (!apply) return false;',
      replacement: '  if (false) return false;',
    },
    {
      name: 'применённая ревизия не запоминается (одно состояние применяется дважды)',
      pattern: '  lastAppliedRev.set(st.applet_id, Number(st.rev) || 0);',
      replacement: '  void 0;',
    },
    {
      name: 'состояние уходит не в тот чат',
      pattern: '    await d.sendMessage(d.activeChat, wire);',
      replacement: "    await d.sendMessage('', wire);",
    },
    {
      name: 'пакет отправляется без подписи',
      pattern: '    buildPackageSigned(meta, {',
      replacement: '    buildPackage(meta, {',
    },
    {
      name: 'при отказе вердикта доверия пакет считается своим (доверенным)',
      pattern: "    trust = { trust: 'unsigned', fingerprint: '' };",
      replacement: "    trust = { trust: 'self', fingerprint: '' };",
    },
    {
      name: 'роль ключа не передаётся при добавлении доверия',
      pattern: "  return invoke('applets_trust_add', { keyHex, label: label || '', role });",
      replacement: "  return invoke('applets_trust_add', { keyHex, label: label || '' });",
    },
    {
      name: 'https-проверка ссылки отключена (каталог по http)',
      pattern: "  if (!/^https:\\/\\//i.test(String(url || ''))) {",
      replacement: '  if (false) {',
    },
    {
      name: 'размер скачанного пакета не проверяется',
      pattern: '  if (buf.length > MAX_PACKAGE_BYTES) {',
      replacement: '  if (false) {',
    },
    {
      name: 'размер файла каталога не проверяется',
      pattern: "  if (text.length > 256 * 1024) throw new Error('файл каталога больше 256 КБ');",
      replacement: '  void 0;',
    },
    {
      name: 'текст каталога не передаётся на разбор',
      pattern: "  return invoke('vault_applet_catalog_parse', { text });",
      replacement: "  return invoke('vault_applet_catalog_parse', { text: '' });",
    },
    {
      name: 'вердикт доверия не запрашивается вовсе',
      pattern: "    trust = await invoke('vault_miniapp_trust', {",
      replacement: "    trust = await Promise.resolve({ trust: 'self', fingerprint: '' }); void ({",
    },
  ],
};
