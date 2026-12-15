// Набор мутаций: rust-applet-signing — ключ подписи апплетов устройства.
//
// ЗАЧЕМ. Этим ключом подписываются собранные на устройстве пакеты апплетов;
// ядро (vault_client::vault::miniapp) проверяет подпись при приёме. Если ключ
// перестаёт переиспользоваться, подпись не сходится, или права файла открыты —
// это либо потеря доверия к своим же пакетам, либо утечка приватного ключа.
// Единственный тест модуля (`sign_and_verify_roundtrip`) держит все эти
// свойства; набор проверяет, что он действительно их ловит.
export default {
  id: 'rust-applet-signing',
  crate: 'vault-desktop/src-tauri',
  pkg: 'vault-desktop',
  kind: 'lib',
  file: 'vault-desktop/src-tauri/src/applet_signing.rs',
  smoke: 'cargo test -p vault-desktop --lib applet_signing::tests',
  timeoutMs: 900_000,
  mutations: [
    { name: 'ключ подписи не переиспользуется (каждый вызов создаёт новый — чужие подписи не сходятся)',
      pattern: '            if kf.private_hex.len() == 64 && kf.public_hex.len() == 64 {\n                return Ok((kf.private_hex, kf.public_hex));\n            }',
      replacement: '            if kf.private_hex.len() == 64 && kf.public_hex.len() == 64 {\n                let _ = (&kf.private_hex, &kf.public_hex);\n            }' },
    { name: 'файл ключа доступен всем (0600 → 0644)',
      pattern: '        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));',
      replacement: '        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644));' },
    { name: 'вместо приватного ключа в файл пишется открытый (подпись не сходится с public_hex)',
      pattern: '        private_hex: hex::encode(seed),',
      replacement: '        private_hex: hex::encode(sk.verifying_key().to_bytes()),' },
    { name: 'поля подписи переставлены (id и version — местами; ядро отвергает свою же подпись)',
      pattern: '    let sig = sk.sign(signing_input(id, version, sha256).as_bytes());',
      replacement: '    let sig = sk.sign(signing_input(version, id, sha256).as_bytes());' },
  ],
};
