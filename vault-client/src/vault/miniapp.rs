//! M3.2: мини-приложения в переписке — правила ядра.
//!
//! Здесь только правила, без ввода-вывода: как выглядит метаданные пакета в
//! конверте, что считается валидным, какой отпечаток сверять и когда состояние
//! из чата можно применить. Файлы, окна и протокол `applet://` — в
//! `vault-desktop` (`applets.rs`, `applets_host.rs`).
//!
//! Правило ADR-005: решение «принять / отклонить» принимает ядро, а UI лишь
//! показывает результат. Поэтому лимиты и проверки живут здесь.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Тип конверта: апплет приезжает в чат как сообщение этого типа.
pub const MINIAPP_TYPE: &str = "miniapp";
/// Тип конверта: короткое состояние апплета (опрос, счёт и т.п.).
pub const MINIAPP_UPDATE_TYPE: &str = "miniapp_update";

/// Максимальный размер пакета апплета — совпадает с лимитом вложений и валидатора.
pub const MAX_PACKAGE_BYTES: u64 = 2 * 1024 * 1024;
/// Максимальный размер состояния: это сообщение в чате, а не файл.
pub const MAX_STATE_BYTES: usize = 64 * 1024;

/// Метаданные пакета, которые едут в тексте конверта.
///
/// Сам архив передаётся вложением (armored-конверт файла), а здесь — только то,
/// что нужно для проверки и отображения карточки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiniAppMeta {
    /// Обратный домен, например `vault.polls`.
    pub id: String,
    pub name: String,
    /// Версия в формате `1.2.3`.
    pub version: String,
    /// Точка входа внутри пакета.
    #[serde(default = "default_entry")]
    pub entry: String,
    /// SHA-256 архива, hex в нижнем регистре.
    pub sha256: String,
    /// Размер архива в байтах.
    pub size: u64,
}

fn default_entry() -> String {
    "index.html".to_string()
}

/// Идентификатор апплета: обратный домен строчными буквами.
pub fn is_valid_applet_id(id: &str) -> bool {
    if id.len() < 3 || id.len() > 64 {
        return false;
    }
    if !id.contains('.') {
        return false;
    }
    if id.starts_with('.') || id.ends_with('.') || id.contains("..") {
        return false;
    }
    id.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
}

/// Версия: ровно три числовых части.
pub fn is_valid_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() != 3 {
        return false;
    }
    parts
        .iter()
        .all(|p| !p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Отпечаток архива в том виде, в каком он едет в конверте.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Проверка метаданных перед отправкой и перед приёмом.
///
/// Одна функция на обе стороны — так отправитель не может собрать конверт,
/// который получатель обязан отклонить.
pub fn validate_meta(meta: &MiniAppMeta) -> Result<(), String> {
    if !is_valid_applet_id(&meta.id) {
        return Err(format!(
            "id «{}»: нужен обратный домен строчными буквами",
            meta.id
        ));
    }
    if meta.name.trim().is_empty() || meta.name.len() > 64 {
        return Err("название: пустое или длиннее 64 символов".to_string());
    }
    if !is_valid_version(&meta.version) {
        return Err(format!("версия «{}»: ожидается 1.2.3", meta.version));
    }
    if meta.entry.trim().is_empty() || meta.entry.contains("..") || meta.entry.starts_with('/') {
        return Err(format!("точка входа «{}» недопустима", meta.entry));
    }
    if meta.sha256.len() != 64 || !meta.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("sha256: ожидаются 64 hex-символа".to_string());
    }
    if meta.sha256 != meta.sha256.to_ascii_lowercase() {
        return Err("sha256: hex должен быть в нижнем регистре".to_string());
    }
    if meta.size == 0 || meta.size > MAX_PACKAGE_BYTES {
        return Err(format!(
            "размер пакета {} байт вне допустимого (1…{MAX_PACKAGE_BYTES})",
            meta.size
        ));
    }
    Ok(())
}

/// Собирает текст конверта из метаданных (с проверкой).
pub fn build_meta(meta: &MiniAppMeta) -> Result<String, String> {
    validate_meta(meta)?;
    serde_json::to_string(meta).map_err(|e| format!("не собрать метаданные: {e}"))
}

/// Разбирает текст конверта в метаданные (с проверкой).
pub fn parse_meta(text: &str) -> Result<MiniAppMeta, String> {
    let meta: MiniAppMeta =
        serde_json::from_str(text).map_err(|e| format!("метаданные не разбираются: {e}"))?;
    validate_meta(&meta)?;
    Ok(meta)
}

/// Состояние апплета, которое расходится по чату.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MiniAppState {
    pub applet_id: String,
    /// Номер ревизии, растёт монотонно у автора состояния.
    pub rev: u64,
    /// Произвольное состояние апплета (ограничение по размеру — ниже).
    pub state: serde_json::Value,
}

/// Разбирает состояние из текста конверта.
pub fn parse_state(text: &str) -> Result<MiniAppState, String> {
    if text.len() > MAX_STATE_BYTES {
        return Err(format!(
            "состояние больше {} КиБ",
            MAX_STATE_BYTES / 1024
        ));
    }
    let st: MiniAppState =
        serde_json::from_str(text).map_err(|e| format!("состояние не разбирается: {e}"))?;
    if !is_valid_applet_id(&st.applet_id) {
        return Err(format!("состояние: id «{}» недопустим", st.applet_id));
    }
    Ok(st)
}

/// Собирает текст конверта состояния (с проверкой размера).
pub fn build_state(st: &MiniAppState) -> Result<String, String> {
    if !is_valid_applet_id(&st.applet_id) {
        return Err(format!("состояние: id «{}» недопустим", st.applet_id));
    }
    let text = serde_json::to_string(st).map_err(|e| format!("не собрать состояние: {e}"))?;
    if text.len() > MAX_STATE_BYTES {
        return Err(format!(
            "состояние больше {} КиБ",
            MAX_STATE_BYTES / 1024
        ));
    }
    Ok(text)
}

/// Применять ли пришедшее состояние: только если оно новее текущего.
///
/// Ничьи и «равные» ревизии игнорируются — иначе два участника будут
/// перетирать состояние друг друга бесконечно.
pub fn should_apply_state(current_rev: Option<u64>, incoming_rev: u64) -> bool {
    match current_rev {
        Some(cur) => incoming_rev > cur,
        None => true,
    }
}

/// Является ли тип конверта апплетным (пакет или состояние).
pub fn is_applet_message(msg_type: &str) -> bool {
    msg_type == MINIAPP_TYPE || msg_type == MINIAPP_UPDATE_TYPE
}

/// Тип конверта для отправки: пакет или состояние.
pub fn msg_type_for_state() -> &'static str {
    MINIAPP_UPDATE_TYPE
}

/// Проверка «это обновление того же апплета, а не подмена»: id совпадает,
/// версия не ниже уже установленной.
pub fn is_acceptable_update(installed_id: &str, installed_version: &str, meta: &MiniAppMeta) -> bool {
    meta.id == installed_id && !is_older(&meta.version, installed_version)
}

/// Сравнение версий: true, если `a` старше `b`.
fn is_older(a: &str, b: &str) -> bool {
    let parse = |v: &str| -> (u32, u32, u32) {
        let mut it = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
        (
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
        )
    };
    parse(a) < parse(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> MiniAppMeta {
        MiniAppMeta {
            id: "vault.polls".into(),
            name: "Голосовалка".into(),
            version: "1.0.0".into(),
            entry: "index.html".into(),
            sha256: "a".repeat(64),
            size: 3184,
        }
    }

    #[test]
    fn valid_meta_roundtrip() {
        let text = build_meta(&meta()).expect("метаданные должны собираться");
        let back = parse_meta(&text).expect("и разбираться");
        assert_eq!(back, meta());
    }

    #[test]
    fn bad_id_rejected() {
        for bad in ["Vault.Polls", "vault", "vault..polls", ".vault", "vault.", "ab"] {
            let mut m = meta();
            m.id = bad.into();
            assert!(validate_meta(&m).is_err(), "id «{bad}» должен быть отклонён");
        }
    }

    #[test]
    fn bad_version_rejected() {
        for bad in ["1.0", "1.0.0.0", "1.0.x", "1..0"] {
            let mut m = meta();
            m.version = bad.into();
            assert!(validate_meta(&m).is_err(), "версия «{bad}» должна быть отклонена");
        }
    }

    #[test]
    fn bad_sha_rejected() {
        let mut m = meta();
        m.sha256 = "ZZ".repeat(32);
        assert!(validate_meta(&m).is_err());
        let mut m2 = meta();
        m2.sha256 = "A".repeat(64);
        assert!(validate_meta(&m2).is_err(), "верхний регистр hex недопустим");
    }

    #[test]
    fn size_limits_enforced() {
        let mut m = meta();
        m.size = 0;
        assert!(validate_meta(&m).is_err());
        let mut m2 = meta();
        m2.size = MAX_PACKAGE_BYTES + 1;
        assert!(validate_meta(&m2).is_err());
        let mut m3 = meta();
        m3.size = MAX_PACKAGE_BYTES;
        assert!(validate_meta(&m3).is_ok());
    }

    #[test]
    fn entry_traversal_rejected() {
        for bad in ["../index.html", "/etc/passwd", ""] {
            let mut m = meta();
            m.entry = bad.into();
            assert!(validate_meta(&m).is_err(), "entry «{bad}» должен быть отклонён");
        }
    }

    #[test]
    fn sha256_matches_known_value() {
        // Значение посчитано независимо: sha256("") = e3b0c442...
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn state_newer_wins_and_ties_ignored() {
        assert!(should_apply_state(None, 1));
        assert!(should_apply_state(Some(1), 2));
        assert!(!should_apply_state(Some(2), 2), "равная ревизия не применяется");
        assert!(!should_apply_state(Some(5), 4), "старая ревизия не применяется");
    }

    #[test]
    fn state_size_limit() {
        let big = MiniAppState {
            applet_id: "vault.polls".into(),
            rev: 1,
            state: serde_json::json!({ "blob": "x".repeat(MAX_STATE_BYTES) }),
        };
        assert!(build_state(&big).is_err(), "состояние больше лимита не собирается");
        let ok = MiniAppState {
            applet_id: "vault.polls".into(),
            rev: 1,
            state: serde_json::json!({ "votes": 3 }),
        };
        let text = build_state(&ok).expect("маленькое состояние собирается");
        let back = parse_state(&text).expect("и разбирается");
        assert_eq!(back.rev, 1);
    }

    #[test]
    fn applet_message_types() {
        assert!(is_applet_message(MINIAPP_TYPE));
        assert!(is_applet_message(MINIAPP_UPDATE_TYPE));
        assert!(!is_applet_message("call_offer"));
        assert!(!is_applet_message(""));
    }

    #[test]
    fn downgrade_is_rejected_but_same_version_allowed() {
        let mut m = meta();
        m.version = "0.9.0".into();
        assert!(!is_acceptable_update("vault.polls", "1.0.0", &m), "даунгрейд недопустим");
        m.version = "1.0.0".into();
        assert!(is_acceptable_update("vault.polls", "1.0.0", &m), "переустановка той же версии — да");
        m.version = "1.1.0".into();
        assert!(is_acceptable_update("vault.polls", "1.0.0", &m), "обновление — да");
        m.id = "vault.other".into();
        assert!(!is_acceptable_update("vault.polls", "1.0.0", &m), "другой апплет — нет");
    }
}
