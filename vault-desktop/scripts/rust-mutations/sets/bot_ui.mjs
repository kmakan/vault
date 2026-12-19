// Набор мутаций: rust-bot_ui — тесты vault-client::vault::bot_ui ловят поломки.
export default {
  id: 'rust-bot_ui',
  file: 'vault-client/src/vault/bot_ui.rs',
  smoke: 'cargo test -p vault-client --lib bot_ui',
  crate: 'vault-client', pkg: 'vault-client', kind: 'lib',
  mutations: [
    { name: "дубликат id кнопки пропускается",
      pattern: "        if !seen.insert(b.id.as_str()) {",
      replacement: "        if false {" },
    { name: "слишком много кнопок пропускается",
      pattern: "    if ui.buttons.len() > MAX_BUTTONS {",
      replacement: "    if false {" },
  ],
};
