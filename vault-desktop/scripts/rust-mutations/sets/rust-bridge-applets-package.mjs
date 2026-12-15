// Набор мутаций: rust-bridge-applets-package — разбор и проверка пакета апплета.
//
// ЗАЧЕМ. Пакет приходит из сети (каталог, чат) и распаковывается на диск
// пользователя. Здесь граница безопасности: путь внутри архива, расширение
// файла, размер, цена, локаль, точка входа. Мутация каждого из этих правил —
// это реальный способ записать файл вне каталога апплета или принять
// подменённый пакет. Тесты модуля (14) держат эти правила; набор проверяет,
// что они ловят поломку.
export default {
  id: 'rust-bridge-applets-package',
  crate: 'vault-desktop/src-tauri',
  pkg: 'vault-desktop',
  kind: 'lib',
  file: 'vault-desktop/src-tauri/src/applets.rs',
  smoke: 'cargo test -p vault-desktop --lib applets::tests',
  timeoutMs: 900_000,
  mutations: [
    { name: 'минимальная цена не проверяется (цена 99 копеек проходит как платная)',
      pattern: '    if price < 100 {',
      replacement: '    if false {' },
    { name: 'потолок цены не проверяется (рубли вместо копеек принимаются)',
      pattern: '    if price > MAX_APPLET_PRICE_KOPECKS {',
      replacement: '    if false {' },
    { name: 'id без точки принимается (обратный домен больше не требуется)',
      pattern: "    if !id.contains('.') {",
      replacement: '    if false {' },
    { name: 'версия не обязана иметь три части (1.0 проходит)',
      pattern: '    if parts.len() != 3 {',
      replacement: '    if false {' },
    { name: 'выход за пределы пакета (..) считается нормальным компонентом пути',
      pattern: '                depth -= 1;',
      replacement: '                depth += 1;' },
    { name: 'любое расширение разрешено (.sh, .exe попадают в пакет)',
      pattern: '        Some((_, ext)) => ALLOWED_EXT.contains(&ext.to_ascii_lowercase().as_str()),',
      replacement: '        Some((_, _ext)) => true,' },
    { name: 'слишком большой ZIP не проверяется по размеру',
      pattern: '    if zip_bytes.len() > MAX_ZIP_BYTES {',
      replacement: '    if false {' },
    { name: 'расширение файла пакета не проверяется перед записью',
      pattern: '        if !ext_allowed(&name) {',
      replacement: '        if false {' },
    { name: 'неизвестная локаль в names принимается (ключ ложится в интерфейс как есть)',
      pattern: '        if !is_known_locale(lang) {',
      replacement: '        if false {' },
    { name: 'отсутствие точки входа в пакете не проверяется',
      pattern: '    if !files.iter().any(|(n, _)| n == &entry) {',
      replacement: '    if false {' },
  ],
};
