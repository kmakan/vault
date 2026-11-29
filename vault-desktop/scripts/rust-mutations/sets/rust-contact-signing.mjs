// Набор мутаций: rust-contact-signing — ключи подписи контактов (ADR-009 §4).
//
// ЗАЧЕМ. Это книга публичных ключей, из которой Sfera берёт, кому доверять при
// переносе графа. Два правила держат её целой: файл с мусорным ключом обязан
// отвергаться ЦЕЛИКОМ (иначе половина контактов «подписана» случайными
// байтами), и ключ контакта считается подписью только при правильной форме.
//
// Мутируем: версию формата, проверку алфавита ключа при записи и при чтении,
// форму ключа в `has_signing_key`, права файла.
//
// Что осталось неизмеримым осознанно: атомарная запись (tmp → rename) и fsync —
// проверяются живой машиной; пустой адрес — тривиальный guard, покрытый
// обычным тестом, но не решением о доверии.
export default {
  id: 'rust-contact-signing',
  crate: 'vault-core',
  pkg: 'vault-core',
  kind: 'lib',
  file: 'vault-core/src/contact_signing.rs',
  smoke: 'cargo test -p vault-core --lib contact_signing',
  timeoutMs: 600_000,
  mutations: [
    { name: 'версия книги не проверяется (формат из будущего читается наугад)',
      pattern: '    if doc.v != 1 {',
      replacement: '    if false {' },
    { name: 'мусорный ключ в файле принимается (контакт «подписан» случайными байтами)',
      pattern: '        if !valid_hex(key) {',
      replacement: '        if false {' },
    { name: 'ключ проверяется только по длине (64 символа мусора — уже подпись)',
      pattern: '    key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())',
      replacement: '    key.len() == 64' },
    { name: 'наличие записи считается подписью (форма ключа не важна)',
      pattern: '    contacts.get(address).is_some_and(|k| valid_hex(k))',
      replacement: '    contacts.get(address).is_some()' },
    { name: 'книга ключей создаётся доступной всем (ключи контактов читает любой процесс)',
      pattern: '        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;',
      replacement: '        file.set_permissions(std::fs::Permissions::from_mode(0o644))?;' },
  ],
};
