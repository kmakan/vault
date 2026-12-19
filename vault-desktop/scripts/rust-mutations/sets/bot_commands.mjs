// Набор мутаций: rust-bot_commands — тесты vault-client::vault::bot_commands ловят поломки.
export default {
  id: 'rust-bot_commands',
  file: 'vault-client/src/vault/bot_commands.rs',
  smoke: 'cargo test -p vault-client --lib bot_commands',
  crate: 'vault-client', pkg: 'vault-client', kind: 'lib',
  mutations: [
    { name: "дубликат команды пропускается",
      pattern: "        if !seen.insert(c.cmd.as_str()) {",
      replacement: "        if false {" },
  ],
};
