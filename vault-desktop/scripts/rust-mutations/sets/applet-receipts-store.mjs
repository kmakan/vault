// Набор мутаций: applet-receipts-store (хранение квитанций).
//
// Вопрос к тестам хранилища: поймают ли они правдоподобную поломку? Здесь
// деньги и доверие, поэтому проверяем самые опасные упрощения: квитанция
// принимается без проверки подписи, чужой applet_id проходит, битый файл
// выглядит как «покупок нет», права файла ослаблены, чтение падает.
export default {
  id: 'applet-receipts-store',
  file: 'vault-desktop/src-tauri/src/applet_receipts_store.rs',
  smoke: 'cargo test -p vault-desktop --lib applet_receipts_store',
  crate: 'vault-desktop/src-tauri',
  pkg: 'vault-desktop',
  kind: 'lib',
  mutations: [
    {
      name: 'квитанция принимается без проверки подписи',
      pattern: '    if !verified {',
      replacement: '    if false && !verified {',
    },
    {
      name: 'квитанция чужого апплета принимается',
      pattern: '    if receipt.applet_id != applet_id {',
      replacement: '    if false && receipt.applet_id != applet_id {',
    },
    {
      name: 'битый файл квитанций читается как «покупок нет»',
      pattern: `            let parsed: Vec<Receipt> =
                serde_json::from_str(&text).map_err(|e| format!("файл квитанций не читается: {e}"))?;
            Ok(parsed)`,
      replacement: '            Ok(serde_json::from_str(&text).unwrap_or_default())',
    },
    {
      name: 'права файла квитанций ослаблены до 644',
      pattern: '        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));',
      replacement: '        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644));',
    },
    {
      name: 'покупка считается всегда (has_purchase не спрашивает квитанции)',
      pattern: '    receipts.iter().any(|r| {',
      replacement: '    true || receipts.iter().any(|r| {',
    },
  ],
};
