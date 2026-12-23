// ЗАЧЕМ. `email.rs::normalize_host` и `EmailConfig::normalized` — граница
// ввода пользователя: человек вставляет URL из панели хостинга целиком
// (`https://mail.example.com/`, `imap.example.com:993`), а IMAP-клиент ждёт
// имя хоста. Без срезания схемы/пути/порта DNS не находит адрес, и вход
// падал сырым «Failed to connect: …» (разбор 23.12.2026, заказчик office).
//
// СОЗНАТЕЛЬНО НЕ МУТИРУЕТСЯ: вызов `config.normalized()?` в
// `email_connect` (lib.rs) — команда требует Tauri State и сеть, в изоляции
// не наблюдается; само правило проверяется здесь на чистых функциях.
export default {
  id: 'rust-bridge-mail-host',
  crate: 'vault-desktop/src-tauri',
  pkg: 'vault-desktop',
  kind: 'lib',
  file: 'vault-desktop/src-tauri/src/email.rs',
  smoke: 'cargo test -p vault-desktop --lib normalize_host',
  timeoutMs: 900_000,
  mutations: [
    { name: 'схема URL не срезается',
      pattern: '    if let Some(pos) = s.find("://") {\n        s = s[pos + 3..].to_string();\n    }',
      replacement: '    if let Some(pos) = s.find("://") {\n        let _ = pos;\n    }' },
    { name: 'порт в хосте не срезается',
      pattern: '        if pos + 1 < s.len() && s[pos + 1..].chars().all(|c| c.is_ascii_digit()) {\n            s.truncate(pos);\n        }',
      replacement: '        if false {\n            s.truncate(pos);\n        }' },
    { name: 'хост с пробелом считается допустимым',
      pattern: '        && !host.contains(char::is_whitespace)',
      replacement: '        && true' },
  ],
};
