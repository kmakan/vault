//! Книга приглашений в контакты на диске (`.vault`-совместимый keys_dir).
//!
//! Зачем отдельный файл: приглашение — единственное доказательство, что
//! заявку в контакты прислали «по нашему коду» (ADR-008). Без сохранения книга
//! живёт до перезапуска, и принять заявку после рестарта нечем. Отдельный файл
//! вместо общей persistence-записи — чтобы не менять её формат ради новой сущности.
//!
//! Запись атомарная: временный файл + rename, иначе падение посреди записи
//! оставит обрезанный JSON и «книга исчезла».

use std::path::Path;

use social_invite::{Invite, InviteBook};

pub const FILE: &str = "contact_invites.json";
const FORMAT_VERSION: u8 = 1;

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Wire {
    v: u8,
    invites: Vec<Invite>,
}

/// Прочитать книгу. Нет файла — пустая книга (первый запуск, а не потеря данных).
pub fn load_at(keys_dir: &Path) -> Result<InviteBook, String> {
    let path = keys_dir.join(FILE);
    if !path.exists() {
        return Ok(InviteBook::default());
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("invites read: {e}"))?;
    let wire: Wire = serde_json::from_str(&raw).map_err(|e| format!("invites parse: {e}"))?;
    if wire.v != FORMAT_VERSION {
        return Err(format!("invites version {}", wire.v));
    }
    Ok(InviteBook::from_invites(wire.invites))
}

/// Записать книгу целиком (атомарно).
pub fn save_at(keys_dir: &Path, book: &InviteBook) -> Result<(), String> {
    std::fs::create_dir_all(keys_dir).map_err(|e| format!("invites dir: {e}"))?;
    let wire = Wire {
        v: FORMAT_VERSION,
        invites: book.invites().to_vec(),
    };
    let json = serde_json::to_string_pretty(&wire).map_err(|e| format!("invites ser: {e}"))?;
    let tmp = keys_dir.join(format!("{FILE}.tmp"));
    std::fs::write(&tmp, json).map_err(|e| format!("invites write: {e}"))?;
    std::fs::rename(&tmp, keys_dir.join(FILE)).map_err(|e| format!("invites rename: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use social_model::Fingerprint;
    use std::str::FromStr;

    const PUB: &str = "0200000000000000000000000000000000000000000000000000000000000000";
    const NOW: u64 = 1_800_000_000;

    fn book() -> InviteBook {
        let fp = Fingerprint::from_str("02:00:00:00:00:00:00:00:****");
        let mut b = InviteBook::default();
        b.issue(Invite::new(b"seed-one", fp.clone(), PUB, 0).unwrap());
        let second = Invite::new(b"seed-two", fp, PUB, NOW + 86_400).unwrap();
        let code = second.code.clone();
        b.issue(second);
        assert!(b.revoke(&code));
        b
    }

    #[test]
    fn roundtrip_keeps_all_invites_and_revocation() {
        let dir = std::env::temp_dir().join(format!("sfera-invites-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let original = book();
        save_at(&dir, &original).unwrap();
        let loaded = load_at(&dir).unwrap();
        assert_eq!(loaded.invites().len(), 2);
        assert_eq!(loaded.active_count(NOW), 1, "отозванное не считается активным");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_is_empty_book_not_error() {
        let dir = std::env::temp_dir().join(format!("sfera-invites-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let loaded = load_at(&dir).unwrap();
        assert!(loaded.invites().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupted_file_is_rejected_instead_of_silently_empty() {
        let dir = std::env::temp_dir().join(format!("sfera-invites-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "{не json").unwrap();
        assert!(load_at(&dir).is_err());
        std::fs::write(dir.join(FILE), r#"{"v":9,"invites":[]}"#).unwrap();
        assert!(load_at(&dir).unwrap_err().contains("version"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
