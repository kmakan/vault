// Набор мутаций: rust-bot_files — тесты vault-client::vault::bot_files ловят поломки.
export default {
  id: 'rust-bot_files',
  file: 'vault-client/src/vault/bot_files.rs',
  smoke: 'cargo test -p vault-client --lib bot_files',
  crate: 'vault-client', pkg: 'vault-client', kind: 'lib',
  mutations: [
    { name: "исполняемые расширения разрешены к отправке",
      pattern: "    if !is_sendable(&name) {",
      replacement: "    if false {" },
    { name: "путь в имени файла не отклоняется",
      pattern: "    if trimmed.contains('/') || trimmed.contains('\\\\') || trimmed.contains(\"..\") {",
      replacement: "    if false {" },
  ],
};
