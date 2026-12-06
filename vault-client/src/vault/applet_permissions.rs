//! Права апплетов (M3.3): что мини-приложение вправе просить и что ему выдано.
//!
//! Зачем отдельный модуль. Манифест пакета — это заявление автора, а не решение
//! пользователя. Смешивать их нельзя: пакет говорит «мне нужен мост в чат», а
//! выдать мост может только человек, и только явно. Поэтому здесь три вещи:
//!
//!  * закрытый список прав — неизвестное право не «игнорируется», а отклоняется:
//!    иначе автор будет думать, что получил возможность, которой нет, а
//!    пользователь не увидит, о чём его просили;
//!  * слияние заявки и выдачи — вычисляем, чего не хватает, не теряя ранее
//!    выданное (обновление пакета не должно молча снимать права);
//!  * формат хранилища выдач с версией — чужие/битые файлы не принимаются,
//!    иначе один испорченный ключ открывает всё.
//!
//! Проверка при установке и хранение файла — в приложении: здесь только правила.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Версия формата хранилища выдач.
pub const GRANTS_VERSION: u32 = 1;

/// Максимум прав у одного апплета: защита от «проси всё».
pub const MAX_PERMISSIONS: usize = 8;

/// Право: мост «апплет → чат» (`/__vault/send`).
///
/// ЕДИНСТВЕННОЕ право, которое платформа реально принуждает: без него мост
/// отвечает 403. Список прав намеренно короткий.
///
/// Чего здесь СОЗНАТЕЛЬНО нет:
///  * «сохранение состояния» — хранилище апплета принадлежит его собственному
///    origin, и хост не может ни разрешить, ни запретить запись в него. Право,
///    которое нельзя проверить, — это обещание, а не ограничение;
///  * «открытие внешних ссылок» — выход в сеть закрыт CSP апплета, а не
///    разрешением; если однажды появится мост для ссылок, право появится вместе
///    с проверкой в этом же файле.
pub const CHAT_SEND: &str = "chat.send";

/// Все права, которые платформа понимает. Список закрытый и упорядоченный.
pub const KNOWN_PERMISSIONS: &[&str] = &[CHAT_SEND];

/// Разобранное право. Отдельный тип нужен, чтобы «строка из манифеста»
/// не ходила по коду: сравнение и хранение идут по известным значениям.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    #[serde(rename = "chat.send")]
    ChatSend,
}

impl Permission {
    pub fn as_str(self) -> &'static str {
        match self {
            Permission::ChatSend => CHAT_SEND,
        }
    }

    /// Разбор строки из манифеста или файла выдач.
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim() {
            CHAT_SEND => Ok(Permission::ChatSend),
            other => Err(format!(
                "applet.invalid_permissions|неизвестное право «{other}»: платформа понимает {}",
                KNOWN_PERMISSIONS.join(", ")
            )),
        }
    }
}

/// Разбирает список прав из манифеста.
///
/// Дубликаты схлопываются, порядок приводится к порядку платформы: манифест,
/// отличающийся только порядком или повторами, не должен давать другую подпись.
pub fn normalize(requested: &[String]) -> Result<Vec<Permission>, String> {
    if requested.len() > MAX_PERMISSIONS + 8 {
        // до схлопывания: защита от манифеста-простыни
        return Err(format!(
            "applet.invalid_permissions|в манифесте {} пунктов прав — это больше разумного",
            requested.len()
        ));
    }
    let mut seen: Vec<Permission> = Vec::new();
    for raw in requested {
        let perm = Permission::parse(raw)?;
        if !seen.contains(&perm) {
            seen.push(perm);
        }
    }
    if seen.len() > MAX_PERMISSIONS {
        return Err(format!(
            "applet.invalid_permissions|апплет просит {} прав, максимум {MAX_PERMISSIONS}",
            seen.len()
        ));
    }
    seen.sort();
    Ok(seen)
}

/// Что осталось выдать, чтобы заявка была удовлетворена.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    /// Права из заявки, которых у апплета ещё нет.
    pub missing: Vec<Permission>,
    /// Права, которые пользователь выдал раньше, но в новой версии они не нужны.
    /// Не отзываем сами — показываем, чтобы человек мог убрать.
    pub unused: Vec<Permission>,
}

impl Decision {
    pub fn is_satisfied(&self) -> bool {
        self.missing.is_empty()
    }
}

/// Сравнивает заявку манифеста с выданным набором.
pub fn decide(requested: &[Permission], granted: &[Permission]) -> Decision {
    let missing = requested
        .iter()
        .filter(|p| !granted.contains(p))
        .copied()
        .collect();
    let unused = granted
        .iter()
        .filter(|p| !requested.contains(p))
        .copied()
        .collect();
    Decision { missing, unused }
}

/// Хранилище выданных прав: `{"version":1,"applets":{"vault.polls":["chat.send"]}}`.
///
/// Идентификатор апплета — ключ, права — список строк. BTreeMap, чтобы файл на
/// диске не переписывался целиком при каждом сохранении в другом порядке.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grants {
    version: u32,
    #[serde(default)]
    applets: BTreeMap<String, Vec<String>>,
}

impl Default for Grants {
    fn default() -> Self {
        Self {
            version: GRANTS_VERSION,
            applets: BTreeMap::new(),
        }
    }
}

impl Grants {
    /// Разбор файла выдач. Неизвестная версия или неизвестное право — отказ:
    /// «понять как-нибудь» здесь означало бы выдать лишнее.
    pub fn parse(json: &str) -> Result<Self, String> {
        let raw: Grants = serde_json::from_str(json).map_err(|e| format!("файл прав не читается: {e}"))?;
        if raw.version != GRANTS_VERSION {
            return Err(format!(
                "applet.invalid_permissions|версия файла прав {} не поддерживается (ожидается {GRANTS_VERSION})",
                raw.version
            ));
        }
        let mut applets = BTreeMap::new();
        for (id, perms) in &raw.applets {
            let parsed = normalize(perms)?;
            applets.insert(id.clone(), parsed.iter().map(|p| p.as_str().to_string()).collect());
        }
        Ok(Self { version: GRANTS_VERSION, applets })
    }

    pub fn to_json(&self) -> String {
        // to_string не может упасть на этой структуре: только строки и числа.
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{\"version\":1,\"applets\":{}}".into())
    }

    /// Выданные права апплета (в порядке платформы).
    pub fn granted(&self, id: &str) -> Vec<Permission> {
        self.applets
            .get(id)
            .map(|perms| {
                perms
                    .iter()
                    .filter_map(|raw| Permission::parse(raw).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Выдаёт права. Возвращает новый набор апплета.
    pub fn grant(&mut self, id: &str, perms: &[Permission]) -> Vec<Permission> {
        let mut current = self.granted(id);
        for perm in perms {
            if !current.contains(perm) {
                current.push(*perm);
            }
        }
        current.sort();
        self.applets
            .insert(id.to_string(), current.iter().map(|p| p.as_str().to_string()).collect());
        current
    }

    /// Снимает все права апплета (запись не остаётся пустой).
    pub fn revoke_all(&mut self, id: &str) {
        self.applets.remove(id);
    }

    /// Право выдано?
    pub fn has(&self, id: &str, perm: Permission) -> bool {
        self.granted(id).contains(&perm)
    }

    /// Убирает записи апплетов, которых больше нет на диске.
    ///
    /// Нужно, чтобы файл не копил права удалённых пакетов: иначе переустановка
    /// «чужого» апплета с тем же id получила бы старые выдачи без вопроса.
    pub fn retain_only(&mut self, installed_ids: &[String]) {
        self.applets
            .retain(|id, _| installed_ids.iter().any(|known| known == id));
    }

    pub fn is_empty(&self) -> bool {
        self.applets.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perms(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn normalize_rejects_unknown_permission() {
        let err = normalize(&perms(&["chat.send", "filesystem.write"])).unwrap_err();
        assert!(err.contains("filesystem.write"), "ошибка должна называть право: {err}");
        assert!(err.contains("chat.send"), "и перечислять известные: {err}");
    }

    #[test]
    fn normalize_collapses_duplicates() {
        let out = normalize(&perms(&["chat.send", "chat.send", " chat.send "])).unwrap();
        assert_eq!(out, vec![Permission::ChatSend], "три записи одного права — одно право");
    }

    /// Права, которые платформа не принуждает, не должны приниматься:
    /// «выдали, но ничего не проверили» хуже, чем «такого права нет».
    #[test]
    fn unenforceable_permissions_are_rejected() {
        for raw in ["state.persist", "links.open"] {
            let err = normalize(&perms(&[raw])).unwrap_err();
            assert!(err.contains(raw), "ошибка должна называть право: {err}");
            assert!(err.contains("chat.send"), "и перечислять известные: {err}");
        }
    }

    #[test]
    fn normalize_accepts_empty_request() {
        assert!(normalize(&[]).unwrap().is_empty());
    }

    #[test]
    fn normalize_limits_count() {
        let many: Vec<String> = (0..40).map(|i| format!("custom.{i}")).collect();
        assert!(normalize(&many).is_err());
    }

    #[test]
    fn decide_reports_missing_and_unused() {
        // Не хватает: пакет просит мост, выдачи нет.
        let d = decide(&[Permission::ChatSend], &[]);
        assert_eq!(d.missing, vec![Permission::ChatSend]);
        assert!(d.unused.is_empty());
        assert!(!d.is_satisfied());

        // Лишнее: право выдано, но новая версия пакета его не просит.
        let d = decide(&[], &[Permission::ChatSend]);
        assert!(d.missing.is_empty());
        assert_eq!(d.unused, vec![Permission::ChatSend]);
        assert!(d.is_satisfied(), "заявка пуста — выдавать нечего");
    }

    #[test]
    fn decide_satisfied_when_all_granted() {
        let requested = vec![Permission::ChatSend];
        let d = decide(&requested, &requested);
        assert!(d.is_satisfied());
        assert!(d.unused.is_empty());
    }

    #[test]
    fn grants_roundtrip() {
        let mut g = Grants::default();
        g.grant("vault.polls", &[Permission::ChatSend]);
        let text = g.to_json();
        let back = Grants::parse(&text).unwrap();
        assert_eq!(back, g);
        assert!(back.has("vault.polls", Permission::ChatSend));
        // Право, которого не выдавали, файл не «додумывает».
        assert!(!back.has("vault.other", Permission::ChatSend));
    }

    #[test]
    fn grant_is_idempotent() {
        let mut g = Grants::default();
        g.grant("vault.polls", &[Permission::ChatSend]);
        let after = g.grant("vault.polls", &[Permission::ChatSend]);
        assert_eq!(after, vec![Permission::ChatSend]);
        assert_eq!(g.granted("vault.polls").len(), 1, "повторная выдача не удваивает");
    }

    #[test]
    fn revoke_removes_record() {
        let mut g = Grants::default();
        g.grant("vault.polls", &[Permission::ChatSend]);
        g.revoke_all("vault.polls");
        assert!(g.granted("vault.polls").is_empty());
        assert!(g.is_empty());
    }

    #[test]
    fn parse_rejects_wrong_version() {
        let err = Grants::parse(r#"{"version":2,"applets":{}}"#).unwrap_err();
        assert!(err.contains("версия"), "{err}");
    }

    #[test]
    fn parse_rejects_unknown_permission_inside_file() {
        let err = Grants::parse(r#"{"version":1,"applets":{"vault.polls":["root"]}}"#).unwrap_err();
        assert!(err.contains("root"), "{err}");
    }

    #[test]
    fn parse_accepts_missing_applets_key() {
        let g = Grants::parse(r#"{"version":1}"#).unwrap();
        assert!(g.is_empty());
    }

    #[test]
    fn retain_only_drops_unknown_ids() {
        let mut g = Grants::default();
        g.grant("vault.polls", &[Permission::ChatSend]);
        g.grant("vault.gone", &[Permission::ChatSend]);
        g.retain_only(&["vault.polls".to_string()]);
        assert!(g.has("vault.polls", Permission::ChatSend));
        assert!(g.granted("vault.gone").is_empty());
    }

    #[test]
    fn permission_parse_trim_tolerant_but_strict_otherwise() {
        assert_eq!(Permission::parse(" chat.send ").unwrap(), Permission::ChatSend);
        assert!(Permission::parse("CHAT.SEND").is_err());
    }
}
