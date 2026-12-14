//! B3: список команд бота — правила ядра.
//!
//! Бот объявляет свои команды конвертом `bot_commands`, и приложение показывает
//! подсказку, когда пользователь начинает ввод со `/`. У Telegram это делает
//! сервер (BotFather + setMyCommands); у нас сервера нет, поэтому список
//! приходит от самого бота и кэшируется на устройстве.
//!
//! Здесь — только правила и разбор. Ни один лимит не дублируется в JS: иначе
//! UI покажет одну подсказку, а ядро примет другую.
//!
//! Описания — по языкам (`descriptions`), как у каталога апплетов: бот не знает
//! язык собеседника, поэтому присылает карту, а интерфейс выбирает нужный.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Тип конверта: объявление списка команд.
pub const BOT_COMMANDS_TYPE: &str = "bot_commands";
/// Больше 32 команд не помещается в подсказку и противоречит смыслу меню.
pub const MAX_COMMANDS: usize = 32;
/// Имя команды без слэша: `[a-z0-9_]`, как у Telegram.
pub const MAX_CMD_CHARS: usize = 32;
/// Описание команды в подсказке — одна строка.
pub const MAX_DESC_CHARS: usize = 64;

fn is_known_locale(lang: &str) -> bool {
    matches!(lang, "ru" | "en" | "zh")
}

/// Одна команда бота.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotCommand {
    /// Имя без слэша: `start`, `help`, `new_poll`.
    pub cmd: String,
    /// Описание без языковой привязки (запасной вариант).
    #[serde(default)]
    pub desc: String,
    /// Описания по языкам интерфейса.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub descriptions: BTreeMap<String, String>,
}

impl BotCommand {
    /// Описание на языке интерфейса: язык → английский → поле `desc`.
    pub fn description_for(&self, lang: &str) -> String {
        if let Some(v) = self.descriptions.get(lang) {
            if !v.trim().is_empty() {
                return v.clone();
            }
        }
        if let Some(v) = self.descriptions.get("en") {
            if !v.trim().is_empty() {
                return v.clone();
            }
        }
        self.desc.clone()
    }
}

/// Конверт со списком команд.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotCommands {
    pub commands: Vec<BotCommand>,
}

fn bad(reason: &str) -> String {
    format!("bot.invalid_commands|{reason}")
}

fn check_cmd(cmd: &str) -> Result<(), String> {
    if cmd.is_empty() {
        return Err(bad("cmd_empty"));
    }
    if cmd.chars().count() > MAX_CMD_CHARS {
        return Err(bad("cmd_too_long"));
    }
    if !cmd.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        return Err(bad("cmd_charset"));
    }
    Ok(())
}

/// Проверка списка: количество, имена, уникальность, описания по языкам.
pub fn validate_commands(list: &BotCommands) -> Result<(), String> {
    if list.commands.is_empty() {
        return Err(bad("empty"));
    }
    if list.commands.len() > MAX_COMMANDS {
        return Err(bad("too_many"));
    }
    let mut seen = std::collections::BTreeSet::new();
    for c in &list.commands {
        check_cmd(&c.cmd)?;
        if !seen.insert(c.cmd.as_str()) {
            return Err(bad("cmd_duplicate"));
        }
        if c.desc.chars().count() > MAX_DESC_CHARS {
            return Err(bad("desc_too_long"));
        }
        for (lang, value) in &c.descriptions {
            if !is_known_locale(lang) {
                return Err(bad("desc_locale"));
            }
            if value.trim().is_empty() || value.chars().count() > MAX_DESC_CHARS {
                return Err(bad("desc_locale_value"));
            }
        }
    }
    Ok(())
}

/// Разобрать текст конверта `bot_commands`.
pub fn parse_commands(json: &str) -> Result<BotCommands, String> {
    let list: BotCommands =
        serde_json::from_str(json).map_err(|e| format!("bot.invalid_commands|parse: {e}"))?;
    validate_commands(&list)?;
    Ok(list)
}

/// Собрать текст конверта (компактный JSON: конверт ограничен по размеру).
pub fn commands_to_json(list: &BotCommands) -> Result<String, String> {
    validate_commands(list)?;
    serde_json::to_string(list).map_err(|e| format!("bot.invalid_commands|serialize: {e}"))
}

/// Пары «команда → описание» на языке интерфейса — то, что показывает UI.
pub fn hints_for(list: &BotCommands, lang: &str) -> Vec<(String, String)> {
    list.commands
        .iter()
        .map(|c| (c.cmd.clone(), c.description_for(lang)))
        .collect()
}

/// Подходит ли команда под набранный префикс (без слэша).
/// Пустой префикс — показываем всё: это поведение Telegram при вводе `/`.
pub fn matches_prefix(cmd: &str, prefix: &str) -> bool {
    let p = prefix.trim_start_matches('/').to_ascii_lowercase();
    if p.is_empty() {
        return true;
    }
    cmd.to_ascii_lowercase().starts_with(&p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(name: &str, desc: &str) -> BotCommand {
        BotCommand { cmd: name.into(), desc: desc.into(), descriptions: BTreeMap::new() }
    }

    #[test]
    fn valid_list_roundtrips() {
        let list = BotCommands { commands: vec![cmd("start", "Начать"), cmd("help", "Помощь")] };
        let json = commands_to_json(&list).unwrap();
        assert_eq!(parse_commands(&json).unwrap(), list);
    }

    #[test]
    fn rejects_empty_and_too_many() {
        assert_eq!(validate_commands(&BotCommands { commands: vec![] }).unwrap_err(), "bot.invalid_commands|empty");
        let many = BotCommands { commands: (0..33).map(|i| cmd(&format!("c{i}"), "d")).collect() };
        assert_eq!(validate_commands(&many).unwrap_err(), "bot.invalid_commands|too_many");
    }

    #[test]
    fn rejects_bad_and_duplicate_names() {
        let bad_name = BotCommands { commands: vec![cmd("Start", "d")] };
        assert_eq!(validate_commands(&bad_name).unwrap_err(), "bot.invalid_commands|cmd_charset");
        let dup = BotCommands { commands: vec![cmd("start", "a"), cmd("start", "b")] };
        assert_eq!(validate_commands(&dup).unwrap_err(), "bot.invalid_commands|cmd_duplicate");
        let long = BotCommands { commands: vec![cmd(&"a".repeat(33), "d")] };
        assert_eq!(validate_commands(&long).unwrap_err(), "bot.invalid_commands|cmd_too_long");
    }

    #[test]
    fn rejects_unknown_locale_and_long_desc() {
        let mut c = cmd("start", "d");
        c.descriptions.insert("klingon".into(), "x".into());
        assert_eq!(validate_commands(&BotCommands { commands: vec![c] }).unwrap_err(),
                   "bot.invalid_commands|desc_locale");

        let long = BotCommands { commands: vec![cmd("start", &"ж".repeat(65))] };
        assert_eq!(validate_commands(&long).unwrap_err(), "bot.invalid_commands|desc_too_long");
    }

    #[test]
    fn description_falls_back_lang_then_en_then_desc() {
        let mut c = cmd("start", "fallback");
        // hygiene:cjk-begin — тест выбора языка подсказок: китайский здесь ДАННЫЕ теста
        c.descriptions.insert("zh".into(), "开始".into());
        assert_eq!(c.description_for("zh"), "开始");
        // hygiene:cjk-end
        assert_eq!(c.description_for("ru"), "fallback", "нет ru и en — берём desc");
        c.descriptions.insert("en".into(), "Start".into());
        assert_eq!(c.description_for("ru"), "Start", "нет ru — берём английский");
    }

    #[test]
    fn hints_and_prefix_filter() {
        let list = BotCommands { commands: vec![cmd("start", "Начать"), cmd("stop", "Стоп")] };
        let hints = hints_for(&list, "ru");
        assert_eq!(hints.len(), 2);
        assert_eq!(hints[0].0, "start");
        assert!(matches_prefix("start", ""));
        assert!(matches_prefix("start", "st"));
        assert!(matches_prefix("start", "/ST"), "слэш и регистр не мешают");
        assert!(!matches_prefix("stop", "sta"), "приставка не совпала — не предлагаем");
        assert!(matches_prefix("stop", "sto"));
        assert!(matches_prefix("stop", "STO"));
    }
}
