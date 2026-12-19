// Набор мутаций: rust-telegram_export — тесты vault-client::vault::telegram_export ловят поломки.
export default {
  id: 'rust-telegram_export',
  file: 'vault-client/src/vault/telegram_export.rs',
  smoke: 'cargo test -p vault-client --lib telegram_export',
  crate: 'vault-client', pkg: 'vault-client', kind: 'lib',
  mutations: [
    { name: "служебные сообщения Telegram попадают в импорт",
      pattern: "        if m.get(\"action\").is_some() {\n            continue;\n        }",
      replacement: "        if false {\n            continue;\n        }" },
    { name: "слишком длинный текст сообщения импортируется",
      pattern: "        if text.chars().count() > MAX_IMPORT_TEXT_CHARS {",
      replacement: "        if false {" },
  ],
};
