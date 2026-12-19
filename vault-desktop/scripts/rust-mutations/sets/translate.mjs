// Набор мутаций: translate — офлайн-перевод (детект языка и глоссарий).
// Проверяется тестами vault-client::vault::translate::tests.
export default {
  id: 'rust-translate',
  file: 'vault-client/src/vault/translate.rs',
  smoke: 'cargo test -p vault-client --lib translate',
  crate: 'vault-client',
  pkg: 'vault-client',
  kind: 'lib',
  mutations: [
    { name: 'смешанный текст без явного большинства не становится Other',
      pattern: '    if count * 5 >= total * 3 {',
      replacement: '    if count * 5 >= total {' },
    { name: 'пустой текст не попадает в Other',
      pattern: '    if total == 0 {\n        return Lang::Other;\n    }',
      replacement: '    if false {\n        return Lang::Other;\n    }' },
    { name: 'выигрывает короткая фраза, а не самая длинная',
      pattern: '                    if best.map(|(_, len, _)| needle.len() > len).unwrap_or(true) {',
      replacement: '                    if best.map(|(_, len, _)| needle.len() < len).unwrap_or(true) {' },
    { name: 'глоссарий ищет без приведения текста к нижнему регистру',
      pattern: '                let needle = from.to_lowercase();',
      replacement: '                let needle = from.clone();' },
    { name: 'вхождение ищется в исходном регистре',
      pattern: '            let lower = current.to_lowercase();',
      replacement: '            let lower = current.clone();' },
  ],
};
