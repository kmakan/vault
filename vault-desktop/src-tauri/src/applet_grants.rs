//! Хранение выданных прав апплетов и команды моста для интерфейса.
//!
//! Правила разбора и слияния — в ядре (`vault_client::vault::applet_permissions`),
//! здесь только диск и IPC: файл `permissions.json` рядом с пакетами.
//!
//! Почему отдельный файл, а не поле в манифесте: манифест принадлежит автору
//! пакета, и обновление пакета переписало бы выдачи. Выдачи принадлежат
//! пользователю и переживают обновление апплета.

use std::path::{Path, PathBuf};

use serde::Serialize;
use vault_client::vault::applet_permissions::{
    decide, normalize, Grants, Permission, CHAT_SEND, GRANTS_VERSION,
};

use crate::applets;
use crate::applets_host::{latest_version, root};

/// Имя файла выдач внутри каталога апплетов.
const GRANTS_FILE: &str = "permissions.json";

fn path_in(base: &Path) -> PathBuf {
    base.join(GRANTS_FILE)
}

/// Читает выдачи из каталога. Нет файла — пустые выдачи (это нормальный старт).
///
/// Битый файл НЕ трактуется как «прав нет и можно продолжать»: возвращаем ошибку
/// наверх, чтобы интерфейс показал проблему, а не выдал всё заново молча.
fn load_at(base: &Path) -> Result<Grants, String> {
    let path = path_in(base);
    match std::fs::read(&path) {
        Ok(raw) => {
            let text = String::from_utf8(raw).map_err(|_| "файл прав не в UTF-8".to_string())?;
            Grants::parse(&text)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Grants::default()),
        Err(e) => Err(format!("applet.store_unreadable|не прочитать файл прав: {e}")),
    }
}

/// Пишет выдачи атомарно: временный файл → rename. Оборванная запись не должна
/// оставить полфайла, из которого потом нельзя понять, что было выдано.
fn save_at(base: &Path, grants: &Grants) -> Result<(), String> {
    let path = path_in(base);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, grants.to_json()).map_err(|e| format!("не записать права: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &path).map_err(|e| format!("не заменить файл прав: {e}"))
}

/// Права, которые заявлены в манифесте установленного апплета.
///
/// Заявка автора — единственный источник, из которого можно выдать право:
/// выдать то, чего пакет не просил, значит рассинхронизировать интерфейс и диск.
pub fn requested_permissions(id: &str) -> Result<Vec<Permission>, String> {
    let base = root()?;
    requested_permissions_at(&base, id)
}

fn requested_permissions_at(base: &Path, id: &str) -> Result<Vec<Permission>, String> {
    applets::validate_id(id)?;
    let version = latest_version(base, id).ok_or_else(|| format!("апплет «{id}» не установлен"))?;
    let dir = applets::applet_dir(base, id, &version);
    let raw = std::fs::read(dir.join("manifest.json"))
        .map_err(|e| format!("не прочитать манифест «{id}»: {e}"))?;
    let manifest: applets::Manifest =
        serde_json::from_slice(&raw).map_err(|e| format!("манифест «{id}» не разбирается: {e}"))?;
    normalize(&manifest.permissions)
}

/// Право выдано апплету? Используется мостом и любым местом, где нужен отказ.
///
/// Ошибку чтения трактуем как «не выдано»: при сомнении запрещаем.
pub fn is_allowed(id: &str, perm: Permission) -> bool {
    root()
        .and_then(|base| load_at(&base))
        .map(|g| g.has(id, perm))
        .unwrap_or(false)
}

/// Что показать пользователю: что просит пакет, что выдано, чего не хватает.
#[derive(Debug, Serialize)]
pub struct PermissionStatus {
    pub id: String,
    /// Версия формата файла выдач — интерфейсу полезно знать, с чем он работает.
    pub version: u32,
    pub requested: Vec<String>,
    pub granted: Vec<String>,
    pub missing: Vec<String>,
    /// Выдано раньше, но в текущем манифесте не заявлено — можно убрать.
    pub unused: Vec<String>,
    /// Апплет пытался писать в чат без права. Для пакетов, которые право не
    /// заявляют вовсе, это единственный сигнал: выдать нечего, нужна новая
    /// версия пакета — и человек должен видеть именно это, а не пустоту.
    pub bridge_denied: bool,
}

fn status_at(base: &Path, id: &str) -> Result<PermissionStatus, String> {
    let requested = requested_permissions_at(base, id)?;
    let grants = load_at(base)?;
    let granted = grants.granted(id);
    let decision = decide(&requested, &granted);
    Ok(PermissionStatus {
        id: id.to_string(),
        version: GRANTS_VERSION,
        bridge_denied: base.join(format!("{id}.bridge-denied")).exists(),
        requested: requested.iter().map(|p| p.as_str().to_string()).collect(),
        granted: granted.iter().map(|p| p.as_str().to_string()).collect(),
        missing: decision.missing.iter().map(|p| p.as_str().to_string()).collect(),
        unused: decision.unused.iter().map(|p| p.as_str().to_string()).collect(),
    })
}

/// Выдаёт права. Разрешено только то, что апплет заявил в манифесте.
fn grant_at(base: &Path, id: &str, perms: &[String]) -> Result<PermissionStatus, String> {
    let requested = requested_permissions_at(base, id)?;
    let wanted = normalize(perms)?;
    for perm in &wanted {
        if !requested.contains(perm) {
            return Err(format!(
                "applet.store_unreadable|апплет «{id}» не заявлял право «{}» — выдать его нельзя",
                perm.as_str()
            ));
        }
    }
    let mut grants = load_at(base)?;
    grants.grant(id, &wanted);
    save_at(base, &grants)?;
    status_at(base, id)
}

fn revoke_at(base: &Path, id: &str) -> Result<PermissionStatus, String> {
    let mut grants = load_at(base)?;
    grants.revoke_all(id);
    save_at(base, &grants)?;
    clear_bridge_hint(base, id);
    status_at(base, id)
}

/// Убирает выдачи апплетов, которых больше нет на диске.
///
/// Иначе «переиспользованный» id получил бы чужие выдачи без вопроса.
pub fn prune_to_installed() -> Result<(), String> {
    let base = root()?;
    let installed: Vec<String> = applets_host_ids(&base);
    let mut grants = load_at(&base)?;
    let before = grants.clone();
    grants.retain_only(&installed);
    if grants != before {
        save_at(&base, &grants)?;
    }
    Ok(())
}

fn applets_host_ids(base: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(base) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|id| applets::validate_id(id).is_ok() && latest_version(base, id).is_some())
        .collect()
}

// ---- команды для интерфейса ----

#[tauri::command]
pub fn applet_permissions_status(id: String) -> Result<PermissionStatus, String> {
    let base = root()?;
    status_at(&base, &id)
}

#[tauri::command]
pub fn applet_permissions_grant(id: String, perms: Vec<String>) -> Result<PermissionStatus, String> {
    let base = root()?;
    let status = grant_at(&base, &id, &perms)?;
    // Право выдано — подсказка «мост не разрешён» больше не актуальна.
    clear_bridge_hint(&base, &id);
    Ok(status)
}

#[tauri::command]
pub fn applet_permissions_revoke(id: String) -> Result<PermissionStatus, String> {
    let base = root()?;
    revoke_at(&base, &id)
}

/// Перехват «мост нужен, но не выдан» — чтобы интерфейс мог показать запрос
/// сразу, а не только по кнопке в панели.
#[derive(Debug, Clone, Serialize)]
pub struct BridgeDenied {
    pub applet_id: String,
    pub permission: String,
}

/// Снимает подсказку «мост не разрешён» после выдачи права.
fn clear_bridge_hint(base: &Path, id: &str) {
    let _ = std::fs::remove_file(base.join(format!("{id}.bridge-denied")));
}

/// Отмечает попытку вызова моста без права и возвращает признак «нужен запрос».
pub(crate) fn note_bridge_denied(base: &Path, id: &str) {
    let path = base.join(format!("{id}.bridge-denied"));
    let _ = std::fs::write(&path, CHAT_SEND);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vault-grants-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn load_missing_file_is_empty() {
        let base = temp_base("empty");
        let g = load_at(&base).unwrap();
        assert!(g.is_empty());
    }

    #[test]
    fn save_then_load_roundtrip() {
        let base = temp_base("roundtrip");
        let mut g = Grants::default();
        g.grant("vault.polls", &[Permission::ChatSend]);
        save_at(&base, &g).unwrap();
        let back = load_at(&base).unwrap();
        assert!(back.has("vault.polls", Permission::ChatSend));
    }

    #[test]
    fn load_rejects_broken_json_instead_of_silently_empty() {
        let base = temp_base("broken");
        std::fs::write(path_in(&base), b"{not json").unwrap();
        assert!(load_at(&base).is_err());
    }

    #[test]
    fn grant_rejects_permission_not_in_manifest() {
        let base = temp_base("notinmanifest");
        // апплет не установлен → заявки нет, выдать нельзя
        let err = grant_at(&base, "vault.absent", &[CHAT_SEND.to_string()]).unwrap_err();
        assert!(err.contains("не установлен"), "{err}");
    }

    #[test]
    fn revoke_on_unknown_applet_is_harmless() {
        let base = temp_base("revoke");
        // апплет не установлен: revoke не должен падать на чтении манифеста,
        // но и статус построить не сможет — проверяем, что файл не появился
        let _ = revoke_at(&base, "vault.absent");
        assert!(!path_in(&base).exists() || load_at(&base).unwrap().is_empty());
    }

    #[test]
    fn grant_persists_to_disk() {
        let base = temp_base("grant");
        let dir = applets::applet_dir(&base, "vault.polls", "1.0.0");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"id":"vault.polls","name":"Голосовалка","version":"1.0.0","entry":"index.html","permissions":["chat.send"]}"#,
        )
        .unwrap();

        let st = grant_at(&base, "vault.polls", &[CHAT_SEND.to_string()]).unwrap();
        assert!(
            st.granted.contains(&CHAT_SEND.to_string()),
            "право должно быть в статусе: {:?}",
            st.granted
        );
        // Выдача обязана пережить перезапуск: она лежит в файле, а не в памяти.
        assert!(
            load_at(&base).unwrap().has("vault.polls", Permission::ChatSend),
            "выдача не сохранилась на диск"
        );
    }
}
