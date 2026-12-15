// Набор мутаций: rust-bridge-applets-host — правила host-части мини-приложений.
//
// ЗАЧЕМ. Host связывает пакет апплета с Tauri: вставляет CSP и контекст в
// HTML, определяет id апплета по хосту протокола, выбирает имя по языку,
// строит label окна, проверяет язык интерфейса. Ошибка в inject_head — это
// апплет без CSP; ошибка в window_label — окно с чужим label; ошибка в языке —
// пользователь видит не тот язык. Тесты модуля (14) держат это; набор
// проверяет, что они ловят поломку.
export default {
  id: 'rust-bridge-applets-host',
  crate: 'vault-desktop/src-tauri',
  pkg: 'vault-desktop',
  kind: 'lib',
  file: 'vault-desktop/src-tauri/src/applets_host.rs',
  smoke: 'cargo test -p vault-desktop --lib applets_host::tests',
  timeoutMs: 900_000,
  mutations: [
    { name: 'CSP вставляется после </head> вместо <head> (мета оказывается вне head)',
      pattern: '    if let Some(pos) = lower.find("<head") {',
      replacement: '    if let Some(pos) = lower.find("</head") {' },
    { name: 'точка в id не кодируется в label (Tauri отвергает окно апплета)',
      pattern: '    format!("applet-{}", id.replace(\'.\', "_"))',
      replacement: '    format!("applet-{}", id.replace(\'_\', "."))' },
    { name: 'пустой перевод «съедает» имя апплета (вместо запасного имени пусто)',
      pattern: '    m.names\n        .get(locale)\n        .map(|s| s.trim().to_string())\n        .filter(|s| !s.is_empty())\n        .unwrap_or_else(|| m.name.clone())',
      replacement: '    m.names\n        .get(locale)\n        .map(|s| s.trim().to_string())\n        .filter(|_s| true)\n        .unwrap_or_else(|| m.name.clone())' },
    { name: 'пробельный перевод не обрезается и считается пустым значением',
      pattern: '    m.names\n        .get(locale)\n        .map(|s| s.trim().to_string())\n        .filter(|s| !s.is_empty())\n        .unwrap_or_else(|| m.name.clone())',
      replacement: '    m.names\n        .get(locale)\n        .map(|s| s.to_string())\n        .filter(|s| !s.is_empty())\n        .unwrap_or_else(|| m.name.clone())' },
    { name: 'на mobile префикс "applet." снимается и с пустого id (апплет не находится)',
      pattern: '        (true, Some(rest)) if !rest.is_empty() => rest.to_string(),',
      replacement: '        (true, Some(rest)) => rest.to_string(),' },
    { name: 'неизвестный язык интерфейса принимается (в контекст апплета попадает что угодно)',
      pattern: '    if !applets::is_known_locale(&lang) {\n        return Err(format!("applet.bad_locale|неизвестная локаль «{locale}»"));\n    }',
      replacement: '    if false {\n        return Err(format!("applet.bad_locale|неизвестная локаль «{locale}»"));\n    }' },
    { name: 'регистр языка не нормализуется (ZH отклоняется как неизвестный)',
      pattern: '    let lang = locale.trim().to_ascii_lowercase();',
      replacement: '    let lang = locale.trim().to_string();' },
  ],
};
