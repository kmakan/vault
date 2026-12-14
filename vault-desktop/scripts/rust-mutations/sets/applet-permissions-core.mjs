// Набор мутаций: applet-permissions-core
// Цель: убедиться, что тесты ядра прав ЛОВЯТ поломки, а не просто зелёные.
//
// Каждая мутация — вопрос к тесту: «если правило испортить так, тест это
// заметит?» Выжившая мутация означает, что тест ничего не проверяет.
//
// Мутации выбраны по цене ошибки, а не по красоте:
//  * неизвестное право принимается — автор думает, что получил возможность;
//  * дубликаты не схлопываются — манифест и подпись расходятся;
//  * версия хранилища не проверяется — чужой файл открывает всё;
//  * отзыв не работает — «снял права», а мост пишет в чат;
//  * выдачи удалённых апплетов не чистятся — переиспользованный id наследует права;
//  * сравнение права регистронезависимо — «Chat.Send» становится валидным;
//  * has() всегда истинно — отказ моста исчезает целиком.

export default {
  id: 'applet-permissions-core',
  file: 'vault-client/src/vault/applet_permissions.rs',
  // Поле обязательное для реестра: показывает, чем набор проверяется.
  smoke: 'cargo test -p vault-client --lib applet_permissions',
  crate: 'vault-client',
  pkg: 'vault-client',
  kind: 'lib',
  mutations: [
    {
      name: 'неизвестное право принимается за chat.send',
      pattern: `            other => Err(format!(
                "applet.invalid_permissions|неизвестное право «{other}»: платформа понимает {}",
                KNOWN_PERMISSIONS.join(", ")
            )),`,
      replacement: '            _ => Ok(Permission::ChatSend),',
    },
    {
      name: 'дубликаты прав не схлопываются',
      pattern: '        if !seen.contains(&perm) {',
      replacement: '        if true || !seen.contains(&perm) {',
    },
    {
      name: 'версия файла прав не проверяется',
      pattern: '        if raw.version != GRANTS_VERSION {',
      replacement: '        if false && raw.version != GRANTS_VERSION {',
    },
    {
      name: 'отзыв прав ничего не делает',
      pattern: '        self.applets.remove(id);',
      replacement: '        let _ = id;',
    },
    {
      name: 'выдачи удалённых апплетов остаются',
      pattern: '            .retain(|id, _| installed_ids.iter().any(|known| known == id));',
      replacement: '            .retain(|_id, _| true);',
    },
    {
      name: 'право сравнивается без учёта регистра',
      pattern: '        match raw.trim() {',
      replacement: '        match raw.trim().to_lowercase().as_str() {',
    },
    {
      name: 'has() всегда разрешает',
      pattern: '        self.granted(id).contains(&perm)',
      replacement: '        true || self.granted(id).contains(&perm)',
    },
  ],
};
