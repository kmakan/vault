//! Импорт истории чатов из Telegram Desktop (ChatExport JSON) — локально.
//!
//! Распределённая модель: импорт идёт **только на устройстве** пользователя,
//! ничего не отправляется на сервер. Парсим формат `result.json` Telegram
//! Desktop: `messages[]` с полями `id`, `from`/`from_id`, `date`, `text`
//! (строка или массив сущностей `{type:"plain", text}`) и `action` у служебных
//! сообщений (их пропускаем — в Vault нет «X вступил в группу»).
//! Медиа-вложения без текста пропускаются: их перенос — отдельный шаг.
//!
//! Модуль аддитивный: существующие пути Vault не изменяются.

use serde_json::Value;

/// Максимум сообщений за один импорт (защита от гигантского файла).
pub const MAX_IMPORT_MESSAGES: usize = 100_000;
/// Максимум длины текста одного импортируемого сообщения.
pub const MAX_IMPORT_TEXT_CHARS: usize = 4096;

/// Одно импортированное сообщение (уже без формата Telegram).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedMessage {
    pub id: i64,
    pub from: String,
    pub date: String,
    pub text: String,
    pub outgoing: bool,
}

/// Извлечь текст сообщения Telegram: строка или массив сущностей.
fn message_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(items) => {
            let mut out = String::new();
            for item in items {
                if let Some(t) = item.get("text").and_then(|t| t.as_str()) {
                    out.push_str(t);
                }
            }
            Some(out)
        }
        _ => None,
    }
}

/// Разобрать `result.json` Telegram Desktop в список импортируемых сообщений.
/// Ошибка — если это не экспорт Telegram или формат сломан.
pub fn parse_telegram_export(json: &str) -> Result<Vec<ImportedMessage>, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| format!("telegram export parse: {e}"))?;
    let messages = root
        .get("messages")
        .and_then(|m| m.as_array())
        .ok_or_else(|| "telegram export: messages[] not found".to_string())?;
    if messages.len() > MAX_IMPORT_MESSAGES {
        return Err(format!(
            "telegram export: too many messages ({} > {MAX_IMPORT_MESSAGES})",
            messages.len()
        ));
    }
    let mut out = Vec::new();
    for m in messages {
        // Служебные сообщения Telegram (action) в историю Vault не берём.
        if m.get("action").is_some() {
            continue;
        }
        let Some(text) = message_text(m.get("text").unwrap_or(&Value::Null)) else {
            continue;
        };
        let text = text.trim().to_string();
        if text.is_empty() {
            continue;
        }
        if text.chars().count() > MAX_IMPORT_TEXT_CHARS {
            return Err("telegram export: message text too long".to_string());
        }
        let id = m.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let from = m
            .get("from")
            .and_then(|v| v.as_str())
            .or_else(|| m.get("from_id").and_then(|v| v.as_str()))
            .unwrap_or("")
            .to_string();
        let date = m
            .get("date")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let outgoing = m.get("from_id").and_then(|v| v.as_str()) == Some("user0");
        out.push(ImportedMessage { id, from, date, text, outgoing });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_string_and_entity_text() {
        let json = r#"{
            "name": "Chat",
            "type": "personal_chat",
            "messages": [
                {"id": 1, "type": "message", "date": "2026-01-02T10:00:00", "from": "Alice", "text": "Привет"},
                {"id": 2, "type": "message", "date": "2026-01-02T10:01:00", "from_id": "user42",
                 "text": [{"type": "plain", "text": "Привет "}, {"type": "bold", "text": "мир"}]}
            ]
        }"#;
        let msgs = parse_telegram_export(json).unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].text, "Привет");
        assert_eq!(msgs[0].from, "Alice");
        assert_eq!(msgs[1].text, "Привет мир");
        assert_eq!(msgs[1].from, "user42");
        assert!(!msgs[1].outgoing);
    }

    #[test]
    fn skips_service_and_media_only_messages() {
        let json = r#"{"messages": [
            {"id": 1, "type": "service", "date": "2026-01-01", "from": "Bob", "action": "phone_call", "text": "служебное"},
            {"id": 2, "type": "message", "date": "2026-01-01", "from": "Bob", "photo": "p.jpg", "text": ""},
            {"id": 3, "type": "message", "date": "2026-01-01", "from": "Bob", "text": "  "},
            {"id": 4, "type": "message", "date": "2026-01-01", "from": "Bob", "text": "осталось"}
        ]}"#;
        let msgs = parse_telegram_export(json).unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].text, "осталось");
    }

    #[test]
    fn rejects_bad_input_and_oversized_text() {
        assert!(parse_telegram_export("not json").is_err());
        assert!(parse_telegram_export(r#"{"foo": 1}"#).is_err());
        assert!(parse_telegram_export(r#"{"messages": []}"#).unwrap().is_empty());
        let long = "я".repeat(MAX_IMPORT_TEXT_CHARS + 1);
        let json = format!(r#"{{"messages": [{{"id": 1, "date": "d", "from": "A", "text": "{long}"}}]}}"#);
        assert!(parse_telegram_export(&json).is_err());
    }
}
