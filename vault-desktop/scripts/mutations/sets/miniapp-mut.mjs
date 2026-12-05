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
  ],
};
