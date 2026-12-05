// Набор мутаций: applets-mut
// Цель: убедиться, что applets-smoke.mjs ЛОВИТ поломки обёртки мини-приложений.
// Если мутация выжила — смоук ничего не проверяет (урок ADR-005 §2.3).
//
// Мутации выбраны по последствиям для пользователя: слишком большой пакет
// уедет в IPC и зависнет, base64 испортит байты и Rust отвергнет архив,
// апплет привяжется не к тому чату, а подписка на мост потечёт.

export default {
  id: 'applets-mut',
  file: 'src/features/applets.js',
  smoke: 'applets-smoke.mjs',
  mutations: [
    {
      name: 'размер пакета не проверяется до IPC (2 МиБ уедут в Rust)',
      pattern: '  if (file.size > MAX_APPLET_ZIP) {',
      replacement: '  if (false) {',
    },
    {
      name: 'расширение .zip не проверяется (примем любой файл)',
      pattern: "  if (!/\\.zip$/i.test(file.name || '')) {",
      replacement: '  if (false) {',
    },
    {
      name: 'base64 теряет старший бит (бинарные байты искажены)',
      pattern:
        '    binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));',
      replacement:
        '    binary += String.fromCharCode.apply(null, Array.from(bytes.subarray(i, i + chunk)).map((b) => b & 0x7f));',
    },
    {
      name: 'chatId по умолчанию не подставляется (мост не найдёт чат)',
      pattern: "  return invoke('applet_open', { id, chatId: chatId || 'local' });",
      replacement: "  return invoke('applet_open', { id, chatId });",
    },
    {
      name: 'ожидаемый отпечаток каталога не передаётся при установке',
      pattern: '    expectedSha256: expected.sha256 || null,',
      replacement: '    expectedSha256: null,',
    },
    {
      name: 'ожидаемый размер не передаётся при установке',
      pattern: '    expectedSize: expected.size ? Number(expected.size) : null,',
      replacement: '    expectedSize: null,',
    },
    {
      name: 'отписка от моста ничего не делает (обработчик живёт вечно)',
      pattern: "  const un = await listen('applet-message', (evt) => handler(evt.payload));\n  return un;",
      replacement:
        "  await listen('applet-message', (evt) => handler(evt.payload));\n  return () => {};",
    },
  ],
};
