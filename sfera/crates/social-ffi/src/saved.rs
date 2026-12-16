//! Избранные записи (закладки) — на диске (`.vault`-совместимый keys_dir).
//!
//! Зачем отдельный файл: книга контактов в `SferaApp` живёт в памяти, а требование
//! магазинов к приложениям с пользовательским контентом — блокировка автора, которая
//! работает и после перезапуска. Формат общий с приглашениями (см. `invites.rs`):
//! версия, атомарная запись, битый файл — ошибка, а не тихое «пусто».

use std::collections::BTreeSet;
use std::path::Path;

pub const FILE: &str = "saved_posts.json";
const FORMAT_VERSION: u8 = 1;

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Wire {
    v: u8,
    /// ID записей в канонической строковой форме.
    posts: Vec<String>,
}

/// Прочитать набор. Нет файла — пустой набор (первый запуск, не потеря данных).
pub fn load_at(keys_dir: &Path) -> Result<BTreeSet<String>, String> {
    let path = keys_dir.join(FILE);
    if !path.exists() {
        return Ok(BTreeSet::new());
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("saved read: {e}"))?;
    let wire: Wire = serde_json::from_str(&raw).map_err(|e| format!("saved parse: {e}"))?;
    if wire.v != FORMAT_VERSION {
        return Err(format!("saved version {}", wire.v));
    }
    Ok(wire.posts.into_iter().collect())
}

/// Записать набор целиком (атомарно, как приглашения).
pub fn save_at(keys_dir: &Path, posts: &BTreeSet<String>) -> Result<(), String> {
    std::fs::create_dir_all(keys_dir).map_err(|e| format!("saved dir: {e}"))?;
    let wire = Wire {
        v: FORMAT_VERSION,
        posts: posts.iter().cloned().collect(),
    };
    let json = serde_json::to_string_pretty(&wire).map_err(|e| format!("saved ser: {e}"))?;
    let tmp = keys_dir.join(format!("{FILE}.tmp"));
    std::fs::write(&tmp, json).map_err(|e| format!("saved write: {e}"))?;
    std::fs::rename(&tmp, keys_dir.join(FILE)).map_err(|e| format!("saved rename: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("sfera-saved-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn roundtrip_keeps_posts() {
        let d = dir("round");
        let mut set = BTreeSet::new();
        set.insert("aa:bb:cc:dd:ee:ff:00:11".to_string());
        set.insert("11:22:33:44:55:66:77:88".to_string());
        save_at(&d, &set).unwrap();
        assert_eq!(load_at(&d).unwrap(), set);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn missing_file_is_empty() {
        let d = dir("empty");
        std::fs::create_dir_all(&d).unwrap();
        assert!(load_at(&d).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn corrupted_or_foreign_version_is_error() {
        let d = dir("bad");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(FILE), "не json").unwrap();
        assert!(load_at(&d).is_err());
        std::fs::write(d.join(FILE), r#"{"v":7,"posts":[]}"#).unwrap();
        assert!(load_at(&d).unwrap_err().contains("version"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
