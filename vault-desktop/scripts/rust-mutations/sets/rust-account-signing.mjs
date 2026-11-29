// Набор мутаций: rust-account-signing — ключ подписи аккаунта (ADR-009).
//
// ЗАЧЕМ. Это ключ, которым аккаунт подписывает сертификаты устройств и bundle
// связывания, — то есть корень доверия Sfera. Здесь решается, что считать
// валидным файлом ключа (версия, алфавит seed, права 0600) и что вернуть,
// если файл уже есть. Ошибка в этих правилах не видна: тест «ключ создаётся и
// читается» зеленеет и на файле с мусором в seed.
//
// Мутируем: проверку версии формата, проверку алфавита seed при чтении файла,
// права созданного файла.
//
// Что осталось неизмеримым осознанно: атомарность (tmp → rename) и fsync —
// переживание обрыва питания мутацией не проверяется, только живой машиной;
// форма отпечатка живёт в `identity.rs` и меряется набором rust-identity.
export default {
  id: 'rust-account-signing',
  crate: 'vault-core',
  pkg: 'vault-core',
  kind: 'lib',
  file: 'vault-core/src/account_signing.rs',
  smoke: 'cargo test -p vault-core --lib account_signing',
  timeoutMs: 600_000,
  mutations: [
    { name: 'версия файла ключа не проверяется (формат из будущего читается наугад)',
      pattern: '    if doc.v != 1 || !valid_seed(&doc.seed) {',
      replacement: '    if !valid_seed(&doc.seed) {' },
    { name: 'seed проверяется только по длине (мусор из 64 символов становится ключом)',
      pattern: '    seed.len() == 64 && seed.bytes().all(|b| b.is_ascii_hexdigit())',
      replacement: '    seed.len() == 64' },
    { name: 'файл ключа создаётся доступным всем (seed читается любым процессом)',
      pattern: '        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;',
      replacement: '        file.set_permissions(std::fs::Permissions::from_mode(0o644))?;' },
  ],
};
