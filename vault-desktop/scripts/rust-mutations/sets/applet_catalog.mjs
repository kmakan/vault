// Набор мутаций: rust-applet_catalog — тесты vault-client::vault::applet_catalog ловят поломки.
export default {
  id: 'rust-applet_catalog',
  file: 'vault-client/src/vault/applet_catalog.rs',
  smoke: 'cargo test -p vault-client --lib applet_catalog',
  crate: 'vault-client', pkg: 'vault-client', kind: 'lib',
  mutations: [
    { name: "дубликат записи каталога пропускается",
      pattern: "        if !seen.insert((e.id.clone(), e.version.clone())) {",
      replacement: "        if false {" },
    { name: "недоверенный издатель считается доверенным",
      pattern: "    let trusted = trusted_catalog_keys\n        .iter()\n        .any(|k| k.eq_ignore_ascii_case(&catalog.pub_key));",
      replacement: "    let trusted = true;" },
  ],
};
