//! B2: кнопки бота в переписке — правила ядра.
//!
//! Здесь только правила, без ввода-вывода: как выглядит сообщение с кнопками,
//! что считается валидным и как выглядит обратный конверт нажатия. Рендер —
//! в `vault-desktop` (`MessageItem.vue`), отправка — тем же путём, что и обычное
//! сообщение, с типом конверта `bot_callback`.
//!
//! Правило ADR-005: решение «принять / отклонить» принимает ядро, UI только
//! показывает результат. Поэтому лимиты и проверки живут здесь, а не в шаблоне.
//!
//! Почему конверт, а не «серверный callback», как у Telegram: у нас нет сервера,
//! которому бот мог бы доверить приём нажатий. Нажатие кнопки — это обычное
//! E2E-сообщение от пользователя боту, поэтому оно проверяется как сообщение:
//! ограниченный размер, известный тип, никакой автоматической реакции.

use serde::{Deserialize, Serialize};

/// Тип конверта: сообщение бота с кнопками.
pub const BOT_UI_TYPE: &str = "bot_ui";
/// Тип конверта: нажатие кнопки пользователем в ответ боту.
pub const BOT_CALLBACK_TYPE: &str = "bot_callback";

/// Больше 12 кнопок в одном сообщении не помещается на телефоне и превращает
/// чат в пульт управления. Ограничение проверяется, а не «надеемся на бота».
pub const MAX_BUTTONS: usize = 12;
/// Подпись кнопки: 40 символов хватает на «Показать ещё» в любом языке.
pub const MAX_LABEL_CHARS: usize = 40;
/// Идентификатор кнопки внутри сообщения.
pub const MAX_BUTTON_ID_CHARS: usize = 16;
/// Данные нажатия: это сообщение в чате, а не файл. 64 байта — как в Telegram.
pub const MAX_DATA_BYTES: usize = 64;
/// Текст сообщения: 4096 символов, как у Telegram.
pub const MAX_TEXT_CHARS: usize = 4096;

/// Назначение кнопки. Пока поддержано только `callback`: кнопка-ссылка отправила
/// бы пользователя в браузер мимо E2E, поэтому её добавление — отдельное решение,
/// а не «ещё одно значение enum по умолчанию».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ButtonKind {
    /// Нажатие отправляет обратный конверт с `data`.
    #[default]
    Callback,
}

/// Кнопка под сообщением бота.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotButton {
    pub id: String,
    pub label: String,
    /// Данные, которые бот получит обратно. Не секрет: уходит в E2E-конверте,
    /// но бот не должен класть сюда то, что нельзя показать в логе устройства.
    #[serde(default)]
    pub data: String,
    #[serde(default)]
    pub kind: ButtonKind,
}

/// Сообщение бота с кнопками.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotUi {
    pub text: String,
    #[serde(default)]
    pub buttons: Vec<BotButton>,
}

/// Обратный конверт нажатия.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotCallback {
    /// Идентификатор кнопки (не данные) — боту удобно маршрутизировать.
    pub id: String,
    #[serde(default)]
    pub data: String,
    /// id сообщения, к которому относилась кнопка (для контекста).
    #[serde(default)]
    pub msg_id: String,
}

/// Тип конверта, который бот вправе отправить сам.
///
/// `bot_callback` сюда не входит: это нажатие пользователя, и бот, отправляющий
/// его от своего имени, выглядел бы как человек, нажимающий кнопки у себя.
/// Пустая строка — обычное сообщение без типа.
pub fn is_sendable_type(msg_type: &str) -> bool {
    msg_type.is_empty()
        || msg_type == BOT_UI_TYPE
        || msg_type == crate::vault::bot_commands::BOT_COMMANDS_TYPE
}

/// Тип конверта относится к ботовым сообщениям.
pub fn is_bot_message(msg_type: &str) -> bool {
    msg_type == BOT_UI_TYPE
        || msg_type == BOT_CALLBACK_TYPE
        || msg_type == crate::vault::bot_commands::BOT_COMMANDS_TYPE
}

fn bad_code(code: &str) -> String {
    format!("bot.invalid_ui|{code}")
}

fn check_text(text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err(bad_code("text_empty"));
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(bad_code("text_too_long"));
    }
    Ok(())
}

fn check_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err(bad_code("button_id_empty"));
    }
    if id.chars().count() > MAX_BUTTON_ID_CHARS {
        return Err(bad_code("button_id_too_long"));
    }
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(bad_code("button_id_charset"));
    }
    Ok(())
}

fn check_data(data: &str) -> Result<(), String> {
    if data.len() > MAX_DATA_BYTES {
        return Err(bad_code("data_too_long"));
    }
    if data.chars().any(|c| c.is_control()) {
        return Err(bad_code("data_control_chars"));
    }
    Ok(())
}

/// Проверка сообщения бота: текст, число кнопок, подписи, идентификаторы.
pub fn validate_ui(ui: &BotUi) -> Result<(), String> {
    check_text(&ui.text)?;
    if ui.buttons.len() > MAX_BUTTONS {
        return Err(bad_code("too_many_buttons"));
    }
    let mut seen = std::collections::BTreeSet::new();
    for b in &ui.buttons {
        check_id(&b.id)?;
        if b.label.trim().is_empty() {
            return Err(bad_code("label_empty"));
        }
        if b.label.chars().count() > MAX_LABEL_CHARS {
            return Err(bad_code("label_too_long"));
        }
        check_data(&b.data)?;
        if b.kind != ButtonKind::Callback {
            return Err(bad_code("kind_unsupported"));
        }
        if !seen.insert(b.id.as_str()) {
            return Err(bad_code("button_id_duplicate"));
        }
    }
    Ok(())
}

/// Разобрать текст конверта в сообщение бота. Ошибка — код `bot.invalid_ui|…`.
pub fn parse_ui(json: &str) -> Result<BotUi, String> {
    let ui: BotUi = serde_json::from_str(json).map_err(|e| format!("bot.invalid_ui|parse: {e}"))?;
    validate_ui(&ui)?;
    Ok(ui)
}

/// Собрать текст конверта из сообщения бота (компактный JSON: конверт
/// ограничен по размеру, лишние пробелы там ни к чему).
pub fn ui_to_json(ui: &BotUi) -> Result<String, String> {
    validate_ui(ui)?;
    serde_json::to_string(ui).map_err(|e| format!("bot.invalid_ui|serialize: {e}"))
}

/// Проверка обратного конверта: нажатие не может быть «каким угодно».
pub fn validate_callback(cb: &BotCallback) -> Result<(), String> {
    check_id(&cb.id).map_err(|e| e.replace("button_id", "callback_id"))?;
    check_data(&cb.data)?;
    if cb.msg_id.len() > 128 {
        return Err("bot.invalid_ui|msg_id_too_long".to_string());
    }
    if cb.msg_id.chars().any(|c| c.is_control()) {
        return Err("bot.invalid_ui|msg_id_control_chars".to_string());
    }
    Ok(())
}

/// Разобрать нажатие кнопки из текста конверта.
pub fn parse_callback(json: &str) -> Result<BotCallback, String> {
    let cb: BotCallback =
        serde_json::from_str(json).map_err(|e| format!("bot.invalid_ui|callback_parse: {e}"))?;
    validate_callback(&cb)?;
    Ok(cb)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn btn(id: &str, label: &str) -> BotButton {
        BotButton {
            id: id.into(),
            label: label.into(),
            data: format!("d:{id}"),
            kind: ButtonKind::Callback,
        }
    }

    #[test]
    fn valid_ui_roundtrips() {
        let ui = BotUi {
            text: "Выберите действие".into(),
            buttons: vec![btn("yes", "Да"), btn("no", "Нет")],
        };
        let json = ui_to_json(&ui).unwrap();
        assert_eq!(parse_ui(&json).unwrap(), ui);
    }

    #[test]
    fn rejects_too_many_buttons() {
        let ui = BotUi {
            text: "x".into(),
            buttons: (0..13).map(|i| btn(&format!("b{i}"), "к")).collect(),
        };
        assert_eq!(validate_ui(&ui).unwrap_err(), "bot.invalid_ui|too_many_buttons");
    }

    #[test]
    fn rejects_long_label_and_empty_text() {
        let long = BotUi {
            text: "x".into(),
            buttons: vec![btn("a", &"ж".repeat(41))],
        };
        assert_eq!(validate_ui(&long).unwrap_err(), "bot.invalid_ui|label_too_long");
        let empty = BotUi { text: "   ".into(), buttons: vec![] };
        assert_eq!(validate_ui(&empty).unwrap_err(), "bot.invalid_ui|text_empty");
    }

    #[test]
    fn rejects_bad_ids_and_duplicates() {
        let bad = BotUi { text: "x".into(), buttons: vec![btn("имя", "к")] };
        assert_eq!(validate_ui(&bad).unwrap_err(), "bot.invalid_ui|button_id_charset");
        let dup = BotUi { text: "x".into(), buttons: vec![btn("a", "1"), btn("a", "2")] };
        assert_eq!(validate_ui(&dup).unwrap_err(), "bot.invalid_ui|button_id_duplicate");
    }

    #[test]
    fn rejects_long_or_control_data() {
        let mut b = btn("a", "к");
        b.data = "x".repeat(65);
        let ui = BotUi { text: "x".into(), buttons: vec![b.clone()] };
        assert_eq!(validate_ui(&ui).unwrap_err(), "bot.invalid_ui|data_too_long");

        b.data = "a\nb".into();
        let ui = BotUi { text: "x".into(), buttons: vec![b] };
        assert_eq!(validate_ui(&ui).unwrap_err(), "bot.invalid_ui|data_control_chars");
    }

    #[test]
    fn callback_validation() {
        let ok = BotCallback { id: "yes".into(), data: "d".into(), msg_id: "m1".into() };
        assert!(validate_callback(&ok).is_ok());
        let bad = BotCallback { id: "плохой id".into(), data: String::new(), msg_id: String::new() };
        assert!(validate_callback(&bad).is_err());
        let parsed: BotCallback = parse_callback(r#"{"id":"yes","data":"1","msg_id":"m1"}"#).unwrap();
        assert_eq!(parsed.id, "yes");
    }

    #[test]
    fn sendable_types_exclude_callback() {
        assert!(is_sendable_type(""), "обычное сообщение разрешено");
        assert!(is_sendable_type(BOT_UI_TYPE));
        assert!(is_sendable_type(crate::vault::bot_commands::BOT_COMMANDS_TYPE));
        assert!(!is_sendable_type(BOT_CALLBACK_TYPE), "бот не нажимает кнопки за человека");
        assert!(!is_sendable_type("miniapp"), "чужие типы бот отправлять не должен");
        assert!(!is_sendable_type("call_request"));
    }

    #[test]
    fn type_predicate() {
        assert!(is_bot_message(BOT_UI_TYPE));
        assert!(is_bot_message(BOT_CALLBACK_TYPE));
        assert!(!is_bot_message("miniapp"));
        assert!(!is_bot_message(""));
    }
}
