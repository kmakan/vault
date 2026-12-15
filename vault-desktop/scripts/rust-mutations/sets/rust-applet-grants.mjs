// Набор мутаций: rust-applet-grants — выдачи прав апплетам (файл на диске).
//
// ЗАЧЕМ. Выдачи принадлежат пользователю и переживают обновление пакета.
// Ошибка здесь — это либо апплет, получивший право без ведома человека, либо
// «файл прав повреждён — считаем, что прав нет» (тихая перевыдача при
// следующем запросе), либо потерянные выдачи. Тесты модуля (5) держат чтение,
// запись, отказ битого JSON и отказ выдать незаявленное право; набор проверяет,
// что они ловят поломку.
export default {
  id: 'rust-applet-grants',
  crate: 'vault-desktop/src-tauri',
  pkg: 'vault-desktop',
  kind: 'lib',
  file: 'vault-desktop/src-tauri/src/applet_grants.rs',
  smoke: 'cargo test -p vault-desktop --lib applet_grants::tests',
  timeoutMs: 900_000,
  mutations: [
    { name: 'битый файл прав молча считается пустым (выдачи тихо теряются)',
      pattern: '            Grants::parse(&text)',
      replacement: '            Ok(Grants::default())' },
    { name: 'заявка апплета не читается — «не установлен» перестаёт отличаться от ошибки чтения',
      pattern: '    let version = latest_version(base, id).ok_or_else(|| format!("апплет «{id}» не установлен"))?;',
      replacement: '    let version = latest_version(base, id).unwrap_or_default();' },
    { name: 'запись идёт сразу в итоговый файл, минуя временный (атомарность потеряна)',
      pattern: '    std::fs::write(&tmp, grants.to_json()).map_err(|e| format!("не записать права: {e}"))?;',
      replacement: '    std::fs::write(&path, grants.to_json()).map_err(|e| format!("не записать права: {e}"))?;' },
    { name: 'права не сохраняются на диск (выдача живёт до перезапуска)',
      pattern: '    grants.grant(id, &wanted);\n    save_at(base, &grants)?;',
      replacement: '    grants.grant(id, &wanted);\n    let _ = (&base, &grants);' },
  ],
};
