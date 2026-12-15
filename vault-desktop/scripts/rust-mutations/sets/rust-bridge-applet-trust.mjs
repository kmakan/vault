// Набор мутаций: rust-bridge-applet-trust — список доверенных ключей апплетов.
//
// ЗАЧЕМ. Здесь решается, кому приложение верит как автору пакета и кому как
// издателю каталога. Ошибка в этой области — не косметика, а принятие чужого
// пакета за свой: роль, регистр ключа, отозванный якорь, «файл повреждён, но
// сделаем вид, что пусто». Тесты модуля (9) держат каждое из этих правил; набор
// проверяет, что они действительно ловят поломку.
export default {
  id: 'rust-bridge-applet-trust',
  crate: 'vault-desktop/src-tauri',
  pkg: 'vault-desktop',
  kind: 'lib',
  file: 'vault-desktop/src-tauri/src/applet_trust.rs',
  smoke: 'cargo test -p vault-desktop --lib applet_trust::tests',
  timeoutMs: 900_000,
  mutations: [
    { name: 'неизвестная роль ключа принимается (ключ с ролью "bogus" становится доверенным)',
      pattern: '    if role != ROLE_AUTHOR && role != ROLE_CATALOG {\n        anyhow::bail!("неизвестная роль ключа: {role}");\n    }',
      replacement: '    if false {\n        anyhow::bail!("неизвестная роль ключа: {role}");\n    }' },
    { name: 'ключ проверяется только на длину (не-hex символы проходят как валидный ключ)',
      pattern: '    key_hex.len() == 64 && key_hex.bytes().all(|b| b.is_ascii_hexdigit())',
      replacement: '    key_hex.len() == 64' },
    { name: 'длина ключа не проверяется (ключ из 63 hex-символов проходит)',
      pattern: '    key_hex.len() == 64 && key_hex.bytes().all(|b| b.is_ascii_hexdigit())',
      replacement: '    key_hex.bytes().all(|b| b.is_ascii_hexdigit())' },
    { name: 'ключ не приводится к нижнему регистру (один ключ в двух написаниях — два доверия)',
      pattern: '    let key_hex = key_hex.trim().to_ascii_lowercase();\n    if !is_valid_key(&key_hex) {',
      replacement: '    let key_hex = key_hex.trim().to_string();\n    if !is_valid_key(&key_hex) {' },
    { name: 'дубль ищется без учёта роли (автор обновляет метку ключа каталога — роли склеиваются)',
      pattern: '    if let Some(pos) = list.iter().position(|e| e.key_hex == key_hex && e.role == role) {',
      replacement: '    if let Some(pos) = list.iter().position(|e| e.key_hex == key_hex) {' },
    { name: 'повторное добавление плодит дубли вместо обновления метки',
      pattern: '        list[pos].label = entry.label.clone();',
      replacement: '        list[pos].label = entry.label.clone();\n        list.push(entry.clone());' },
    { name: 'снятие доверия роли снимает ключ во всех ролях (автор пропадает при снятии каталога)',
      pattern: '    list.retain(|e| !(e.key_hex == key_hex && e.role == role));',
      replacement: '    list.retain(|e| !(e.key_hex == key_hex || e.role == role));' },
    { name: 'повторное снятие отвечает «сняли» (true) даже когда записи не было',
      pattern: '    if list.len() == before {\n        return Ok(false);\n    }',
      replacement: '    if false {\n        return Ok(false);\n    }' },
    { name: 'повреждённый файл доверия молча считается пустым (доверие стирается без ошибки)',
      pattern: '        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),',
      replacement: '        Err(_e) => Ok(Vec::new()),' },
    { name: 'ключи фильтруются без учёта роли (ключ каталога выдаётся за доверенного автора)',
      pattern: '        .filter(|e| e.role == role)',
      replacement: '        .filter(|_e| true)' },
  ],
};
