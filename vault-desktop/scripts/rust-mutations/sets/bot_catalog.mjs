// Набор мутаций: rust-bot_catalog — тесты vault-client::vault::bot_catalog ловят поломки.
export default {
  id: 'rust-bot_catalog',
  file: 'vault-client/src/vault/bot_catalog.rs',
  smoke: 'cargo test -p vault-client --lib bot_catalog',
  crate: 'vault-client', pkg: 'vault-client', kind: 'lib',
  mutations: [
    { name: "платный featured не поднимает запись",
      pattern: "        let rank = |e: &BotCatalogEntry| e.featured.unwrap_or(i32::MAX);",
      replacement: "        let rank = |_e: &BotCatalogEntry| i32::MAX;" },
    { name: "дубликат id бота пропускается",
      pattern: "        if !seen.insert(e.id.as_str()) {",
      replacement: "        if false {" },
  ],
};
