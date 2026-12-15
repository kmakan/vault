//! Доверенные ключи авторов апплетов.
//!
//! Зачем. Подпись доказывает, что пакет собран конкретным ключом, но не отвечает
//! на вопрос «а этому автору можно верить». Без хранилища доверия каждая чужая
//! подпись навсегда остаётся «автор не проверен», и подпись превращается в
//! красивое поле, которое никто не читает.
//!
//! Правила:
//!  * доверие ставится только человеком и только по явному действию;
//!  * ключ хранится вместе с меткой (что это за автор) и временем добавления;
//!  * снять доверие можно в любой момент — запись удаляется, а не помечается;
//!  * файл `~/.vault/applets/trusted_keys.json`, права 0600.
//!
//! Чего здесь СОЗНАТЕЛЬНО нет: автоматического доверия «раз пакет пришёл в чате».
//! Отправитель письма и автор пакета — разные вещи, и склеивать их нельзя.

use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Одна запись доверия.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrustEntry {
    /// Открытый ключ подписи, hex (64 символа).
    pub key_hex: String,
    /// Человеческая метка: имя автора или проект.
    #[serde(default)]
    pub label: String,
    /// Когда доверие поставлено, мс Unix.
    #[serde(default)]
    pub added_ms: i64,
    /// Роль ключа: `author` (подпись пакета) или `catalog` (подпись каталога).
    /// Роли не смешиваются: доверие автору апплета не даёт права раздавать
    /// каталог, и наоборот. Записи без роли (старые файлы) — авторские.
    #[serde(default = "default_role")]
    pub role: String,
}

fn default_role() -> String {
    "author".to_string()
}

/// Роль ключа подписи пакета.
pub const ROLE_AUTHOR: &str = "author";
/// Роль ключа подписи каталога.
pub const ROLE_CATALOG: &str = "catalog";

fn trust_path() -> Result<PathBuf> {
    // Тестовый шов: тесты направляют файл во временный каталог.
    if let Ok(p) = std::env::var("VAULT_APPLET_TRUST_FILE") {
        return Ok(PathBuf::from(p));
    }
    let home = dirs::home_dir().context("не определить домашний каталог")?;
    Ok(home.join(".vault").join("applets").join("trusted_keys.json"))
}

fn is_valid_key(key_hex: &str) -> bool {
    key_hex.len() == 64 && key_hex.bytes().all(|b| b.is_ascii_hexdigit())
}

fn load_raw() -> Result<Vec<TrustEntry>> {
    let path = trust_path()?;
    match std::fs::read(&path) {
        Ok(raw) => {
            let list: Vec<TrustEntry> = serde_json::from_slice(&raw)
                .with_context(|| format!("файл доверия повреждён: {}", path.display()))?;
            Ok(list)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(anyhow::anyhow!("applet.store_unreadable|не прочитать файл доверия: {e}")),
    }
}

fn save_raw(list: &[TrustEntry]) -> Result<()> {
    let path = trust_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).context("не создать каталог доверия")?;
    }
    let json = serde_json::to_vec_pretty(list)?;
    std::fs::write(&path, &json).context("не записать файл доверия")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Список доверенных авторов (для настроек и для классификации доверия).
pub fn list() -> Result<Vec<TrustEntry>> {
    load_raw()
}

/// Ключи авторов пакетов — то, что нужно проверке доверия к пакету.
pub fn known_keys() -> Vec<String> {
    keys_by_role(ROLE_AUTHOR)
}

/// Ключи издателей каталога, добавленные человеком вручную.
pub fn catalog_keys() -> Vec<String> {
    keys_by_role(ROLE_CATALOG)
}

/// Якоря доверия, ВШИТЫЕ в сборку: официальный каталог проекта.
///
/// Зачем вшивать. Обычный пользователь поставил мессенджер и хочет поставить
/// мини-приложение — он не должен знать слов «ключ издателя». Авторы и зеркала
/// сообщества при этом работают по варианту B: их ключ добавляется вручную и
/// показывается отпечатком.
///
/// Правила:
///  * список пуст, пока ключ издателя не сгенерирован — тогда доверия нет ни к
///    кому, и это честно (см. `verify` ниже);
///  * добавление ключа = изменение кода и новый релиз, то есть решение
///    осознанное, а не подгружаемое по сети;
///  * скомпрометированный якорь убирается релизом И попадает в
///    `REVOKED_CATALOG_KEYS`, иначе отзыв был бы неотличим от «ещё не добавлен».
pub const PINNED_CATALOG_KEYS: &[&str] = &[
    // Издатель официального каталога Vault. Отпечаток 8977429f.
    // Приватная часть: ~/.secrets/vault-catalog-signing.json (600), вне репозитория.
    "8977429f7915873db1c1ec3bbc2d8b8dbbb73784aa0bb8e148680e416b6d1593",
];

/// Отозванные якоря: даже если ключ ещё вшит в старую сборку, доверять ему нельзя.
pub const REVOKED_CATALOG_KEYS: &[&str] = &[];

/// Все ключи каталога, которым доверяет приложение: вшитые (минус отозванные)
/// плюс добавленные человеком.
pub fn all_catalog_keys() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for k in PINNED_CATALOG_KEYS {
        if !REVOKED_CATALOG_KEYS.iter().any(|r| r.eq_ignore_ascii_case(k)) {
            out.push((*k).to_ascii_lowercase());
        }
    }
    for k in catalog_keys() {
        if !out.iter().any(|x| x.eq_ignore_ascii_case(&k)) {
            out.push(k);
        }
    }
    out
}

fn keys_by_role(role: &str) -> Vec<String> {
    load_raw()
        .unwrap_or_default()
        .into_iter()
        .filter(|e| e.role == role)
        .map(|e| e.key_hex)
        .collect()
}

/// Добавляет доверие. Повторное добавление того же ключа обновляет метку,
/// а не плодит дубли: два разных ярлыка на один ключ — это путаница, а не история.
pub fn add(key_hex: &str, label: &str, role: &str, now_ms: i64) -> Result<TrustEntry> {
    let role = if role.is_empty() { ROLE_AUTHOR } else { role };
    if role != ROLE_AUTHOR && role != ROLE_CATALOG {
        anyhow::bail!("неизвестная роль ключа: {role}");
    }
    let key_hex = key_hex.trim().to_ascii_lowercase();
    if !is_valid_key(&key_hex) {
        anyhow::bail!("ключ автора: ожидаются 64 hex-символа");
    }
    let label = label.trim();
    if label.chars().count() > 64 {
        anyhow::bail!("метка длиннее 64 символов");
    }
    let mut list = load_raw()?;
    let entry = TrustEntry {
        key_hex: key_hex.clone(),
        label: label.to_string(),
        added_ms: now_ms,
        role: role.to_string(),
    };
    if let Some(pos) = list.iter().position(|e| e.key_hex == key_hex && e.role == role) {
        // Метка обновляется, время первого доверия сохраняется.
        list[pos].label = entry.label.clone();
    } else {
        list.push(entry.clone());
    }
    list.sort_by(|a, b| a.label.cmp(&b.label));
    save_raw(&list)?;
    Ok(entry)
}

/// Снимает доверие. Возвращает true, если запись действительно была.
pub fn remove(key_hex: &str, role: &str) -> Result<bool> {
    let key_hex = key_hex.trim().to_ascii_lowercase();
    let role = if role.is_empty() { ROLE_AUTHOR } else { role };
    let mut list = load_raw()?;
    let before = list.len();
    list.retain(|e| !(e.key_hex == key_hex && e.role == role));
    if list.len() == before {
        return Ok(false);
    }
    save_raw(&list)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_tmp<T>(name: &str, f: impl FnOnce() -> T) -> T {
        let dir = std::env::temp_dir().join(format!("applet-trust-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Замок держим ВЕСЬ тест: cargo гоняет тесты параллельно в одном
        // процессе, и снятие переменной соседним тестом ломает этот редирект.
        let _guard = crate::env_test_guard();
        crate::set_env_safe("VAULT_APPLET_TRUST_FILE", dir.join("trust.json"));
        let out = f();
        std::env::remove_var("VAULT_APPLET_TRUST_FILE");
        std::fs::remove_dir_all(&dir).ok();
        out
    }

    #[test]
    fn empty_store_has_no_keys() {
        with_tmp("empty", || {
            assert!(list().unwrap().is_empty());
            assert!(known_keys().is_empty());
        });
    }

    #[test]
    fn add_list_remove_roundtrip() {
        with_tmp("roundtrip", || {
            let key = "a".repeat(64);
            add(&key, "Анна", ROLE_AUTHOR, 1000).unwrap();
            let items = list().unwrap();
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].label, "Анна");
            assert!(known_keys().contains(&key));

            assert!(remove(&key, ROLE_AUTHOR).unwrap());
            assert!(list().unwrap().is_empty());
            // Повторное снятие — не ошибка, но и не «сняли несуществующее».
            assert!(!remove(&key, ROLE_AUTHOR).unwrap());
        });
    }

    #[test]
    fn duplicate_key_updates_label_without_duplicating() {
        with_tmp("dedupe", || {
            let key = "b".repeat(64);
            add(&key, "Анна", ROLE_AUTHOR, 1000).unwrap();
            add(&key, "Анна (проект)", ROLE_AUTHOR, 2000).unwrap();
            let items = list().unwrap();
            assert_eq!(items.len(), 1, "дубли не появляются");
            assert_eq!(items[0].label, "Анна (проект)");
        });
    }

    #[test]
    fn roles_do_not_leak_into_each_other() {
        with_tmp("roles", || {
            let key = "d".repeat(64);
            add(&key, "Издатель каталога", ROLE_CATALOG, 1).unwrap();
            assert!(known_keys().is_empty(), "ключ каталога не делает автора доверенным");
            assert_eq!(catalog_keys(), vec![key.clone()]);

            add(&key, "Анна", ROLE_AUTHOR, 2).unwrap();
            assert_eq!(known_keys(), vec![key.clone()], "теперь это и автор тоже");
            assert_eq!(catalog_keys(), vec![key.clone()]);

            assert!(remove(&key, ROLE_CATALOG).unwrap());
            assert!(known_keys().len() == 1, "снятие роли каталога не трогает авторскую");
            assert!(catalog_keys().is_empty());
        });
    }

    #[test]
    fn pinned_and_revoked_keys_are_combined_correctly() {
        // Функция читает константы сборки; проверяем правило склейки на текущем
        // (пустом) наборе и на пользовательских ключах — без сети и без файлов.
        with_tmp("pinned", || {
            let key = "e".repeat(64);
            add(&key, "Зеркало сообщества", ROLE_CATALOG, 1).unwrap();
            let all = all_catalog_keys();
            assert!(all.contains(&key), "ключ, добавленный человеком, участвует");
            assert!(
                PINNED_CATALOG_KEYS.iter().all(|p| !REVOKED_CATALOG_KEYS.contains(p)),
                "один и тот же ключ не может быть одновременно якорем и отозванным"
            );
            for k in PINNED_CATALOG_KEYS {
                assert_eq!(k.len(), 64, "якорь должен быть полноценным ключом");
                assert!(all.contains(&k.to_ascii_lowercase()), "якорь участвует в доверии");
            }
        });
    }

    /// Вшитый якорь и настоящий подписанный каталог должны сходиться.
    /// Тест держит связь «ключ в сборке ↔ артефакт, который публикуем»:
    /// если ключ пересоздадут, а каталог не переподпишут, это упадёт.
    #[test]
    fn pinned_key_accepts_repo_catalog() {
        let text = include_str!("../../../applets/catalog/index.json");
        let trusted: Vec<String> = PINNED_CATALOG_KEYS
            .iter()
            .filter(|k| !REVOKED_CATALOG_KEYS.iter().any(|r| r.eq_ignore_ascii_case(k)))
            .map(|k| k.to_ascii_lowercase())
            .collect();
        let (catalog, trust) = vault_client::vault::applet_catalog::parse_catalog(text, &trusted)
            .expect("подписанный каталог должен разбираться");
        assert_eq!(
            trust,
            vault_client::vault::applet_catalog::CatalogTrust::Trusted,
            "вшитый ключ должен доверять этому каталогу"
        );
        assert!(!catalog.entries.is_empty(), "каталог не должен быть пустым");
        assert!(
            catalog.entries.iter().any(|e| e.id == "vault.polls"),
            "в каталоге должен быть эталонный апплет"
        );
    }

    #[test]
    fn invalid_key_is_rejected() {
        with_tmp("invalid", || {
            assert!(add("zz", "x", ROLE_AUTHOR, 1).is_err());
            assert!(add(&"a".repeat(63), "x", ROLE_AUTHOR, 1).is_err());
            assert!(add(&format!("{}g", "a".repeat(63)), "x", ROLE_AUTHOR, 1).is_err());
            assert!(add(&"a".repeat(64), "x", "bogus", 1).is_err(), "неизвестная роль отклоняется");
        });
    }

    #[test]
    fn key_is_normalized_to_lowercase() {
        with_tmp("case", || {
            let key = "ABCDEF".to_string() + &"0".repeat(58);
            add(&key, "X", ROLE_AUTHOR, 1).unwrap();
            assert!(known_keys().iter().all(|k| k == &k.to_ascii_lowercase()));
            assert!(remove(&key.to_ascii_lowercase(), ROLE_AUTHOR).unwrap());
        });
    }

    #[test]
    fn corrupt_file_is_reported_not_silently_reset() {
        with_tmp("corrupt", || {
            let path = std::env::var("VAULT_APPLET_TRUST_FILE").unwrap();
            std::fs::write(&path, b"{not json").unwrap();
            assert!(list().is_err(), "повреждённый файл должен сообщать об ошибке");
            // known_keys не паникует: в худшем случае — пустой список.
            assert!(known_keys().is_empty());
            // add при повреждённом файле не должен молча перезаписать доверие.
            assert!(add(&"c".repeat(64), "x", ROLE_AUTHOR, 1).is_err());
        });
    }

    #[test]
    fn unreadable_file_is_error_not_empty() {
        with_tmp("unreadable", || {
            let path = std::env::var("VAULT_APPLET_TRUST_FILE").unwrap();
            // Каталог вместо файла: чтение падает не с NotFound, и это ОШИБКА,
            // а не «доверия нет» — иначе сбой ФС выглядит как пустой список.
            std::fs::create_dir_all(&path).unwrap();
            assert!(list().is_err(), "нечитаемый файл доверия должен сообщать об ошибке");
            assert!(known_keys().is_empty());
        });
    }
}
