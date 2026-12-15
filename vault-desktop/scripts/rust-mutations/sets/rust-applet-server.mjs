// Набор мутаций: rust-applet-server — локальный HTTP-сервер одного апплета.
//
// ЗАЧЕМ. Сервер слушает петлю на случайном порту и отдаёт файлы апплета по
// пути с одноразовым токеном сессии; CSP заменяется на «встраивать может
// только приложение». Мутации ниже — это либо чтение файлов апплета любым
// процессом на устройстве, либо clickjacking чужой страницей, либо URL с
// IP-литералом, который WebView Android молча не грузит. Тесты модуля (6)
// держат эти свойства; набор проверяет, что они ловят поломку.
export default {
  id: 'rust-applet-server',
  crate: 'vault-desktop/src-tauri',
  pkg: 'vault-desktop',
  kind: 'lib',
  file: 'vault-desktop/src-tauri/src/applet_server.rs',
  smoke: 'cargo test -p vault-desktop --lib applet_server::tests',
  timeoutMs: 900_000,
  mutations: [
    { name: 'в CSP остаётся frame-ancestors \'none\' (приложение не может встроить апплет — iframe пуст)',
      pattern: '        applets_host::APPLET_CSP.trim_end_matches("; frame-ancestors \'none\'")',
      replacement: '        applets_host::APPLET_CSP' },
    { name: 'URL апплета с IP-литералом вместо localhost (Android WebView молча блокирует cleartext)',
      pattern: '            "http://localhost:{}/{}/{}",',
      replacement: '            "http://127.0.0.1:{}/{}/{}",' },
    { name: 'токен сессии не проверяется (файлы апплета читает любой процесс на устройстве)',
      pattern: '    let Some(rest) = target.strip_prefix(&prefix) else {\n        return respond(&mut stream, 403, "text/plain; charset=utf-8", "нет доступа".as_bytes(), false);\n    };',
      replacement: '    let rest = target.as_str();' },
    { name: 'Content-Length читается с учётом регистра (тело запроса теряется)',
      pattern: '        if name.eq_ignore_ascii_case("content-length") {',
      replacement: '        if name == "content-length" {' },
    { name: 'относительный путь в строке запроса принимается (строка запроса разбирается нестрого)',
      pattern: "    if !target.starts_with('/') {\n        return None;\n    }",
      replacement: '    let _ = target.starts_with(\'/\');' },
  ],
};
