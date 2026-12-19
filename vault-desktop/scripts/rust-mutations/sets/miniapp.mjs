// Набор мутаций: rust-miniapp — тесты vault-client::vault::miniapp ловят поломки.
export default {
  id: 'rust-miniapp',
  file: 'vault-client/src/vault/miniapp.rs',
  smoke: 'cargo test -p vault-client --lib miniapp',
  crate: 'vault-client', pkg: 'vault-client', kind: 'lib',
  mutations: [
    { name: "равная ревизия состояния перетирает текущую",
      pattern: "        Some(cur) => incoming_rev > cur,",
      replacement: "        Some(cur) => incoming_rev >= cur," },
    { name: "понижение версии апплета принимается",
      pattern: "    meta.id == installed_id && !is_older(&meta.version, installed_version)",
      replacement: "    meta.id == installed_id && true" },
  ],
};
