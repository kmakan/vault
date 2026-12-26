//! Vault Sfera — видео-специфичные настройки хранилища.
//!
//! Хранилище видео выбирается отдельно от общего `SferaApp` store: этот слой
//! не меняет чужие фичи (лента, аватары, библиотека). Файл конфигурации лежит
//! в `<keys_dir>/video/storage.json` (0600); секрет — только в OS keychain.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use storage_api::BlobStore;
use storage_factory::{build_store, Credentials};
use storage_providers::{is_deferred, preset};

pub const STORAGE_VERSION: u8 = 1;
pub const STORAGE_FILE: &str = "storage.json";
const KEYCHAIN_NAMESPACE: &str = "sfera-video-storage";
const KEYCHAIN_ACCOUNT: &str = "storage-secret";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct VideoStorageConfig {
    pub v: u8,
    pub preset: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bucket: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageConfigError {
    Io(String),
    Json(String),
    UnsupportedVersion(u8),
    UnknownPreset(String),
    DeferredPreset(String),
    Invalid(String),
    Keychain(String),
}

impl fmt::Display for StorageConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(m) => write!(f, "io: {m}"),
            Self::Json(m) => write!(f, "json: {m}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported video storage version: {v}"),
            Self::UnknownPreset(p) => write!(f, "unknown storage preset: {p}"),
            Self::DeferredPreset(p) => write!(f, "storage preset is not available: {p}"),
            Self::Invalid(m) => write!(f, "invalid video storage: {m}"),
            Self::Keychain(m) => write!(f, "keychain: {m}"),
        }
    }
}

fn storage_path(keys_dir: &Path) -> PathBuf {
    keys_dir.join("video").join(STORAGE_FILE)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), StorageConfigError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| StorageConfigError::Io(e.to_string()))?;
    }
    let tmp = path.with_extension("tmp");
    let mut file = std::fs::File::create(&tmp).map_err(|e| StorageConfigError::Io(e.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    use std::io::Write;
    file.write_all(bytes).map_err(|e| StorageConfigError::Io(e.to_string()))?;
    file.sync_all().map_err(|e| StorageConfigError::Io(e.to_string()))?;
    drop(file);
    std::fs::rename(&tmp, path).map_err(|e| StorageConfigError::Io(e.to_string()))
}

impl VideoStorageConfig {
    pub fn device() -> Self {
        Self {
            v: STORAGE_VERSION,
            preset: "device".into(),
            url: None,
            login: None,
            bucket: None,
            region: None,
        }
    }

    pub fn is_device(&self) -> bool {
        self.preset == "device"
    }

    pub fn validate(&self) -> Result<(), StorageConfigError> {
        if self.v != STORAGE_VERSION {
            return Err(StorageConfigError::UnsupportedVersion(self.v));
        }
        if self.preset.trim().is_empty() {
            return Err(StorageConfigError::Invalid("preset is empty".into()));
        }
        if is_deferred(&self.preset) {
            return Err(StorageConfigError::DeferredPreset(self.preset.clone()));
        }
        let p = preset(&self.preset)
            .ok_or_else(|| StorageConfigError::UnknownPreset(self.preset.clone()))?;
        if p.id != "device" {
            if matches!(p.id, "webdav" | "nextcloud" | "relay") && self.url.as_deref().unwrap_or("").trim().is_empty() {
                return Err(StorageConfigError::Invalid("url required".into()));
            }
            if p.id == "selectel" && self.bucket.as_deref().unwrap_or("").trim().is_empty() {
                return Err(StorageConfigError::Invalid("bucket required".into()));
            }
        }
        Ok(())
    }

    pub fn needs_secret(&self) -> bool {
        matches!(self.preset.as_str(), "webdav" | "nextcloud" | "selectel" | "relay")
    }
}

pub fn load_config(keys_dir: &Path) -> Result<Option<VideoStorageConfig>, StorageConfigError> {
    let path = storage_path(keys_dir);
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StorageConfigError::Io(e.to_string()))?;
    let cfg: VideoStorageConfig =
        serde_json::from_str(&text).map_err(|e| StorageConfigError::Json(e.to_string()))?;
    cfg.validate()?;
    Ok(Some(cfg))
}

pub fn save_config(keys_dir: &Path, cfg: &VideoStorageConfig) -> Result<(), StorageConfigError> {
    cfg.validate()?;
    let body = serde_json::to_vec(cfg).map_err(|e| StorageConfigError::Json(e.to_string()))?;
    write_atomic(&storage_path(keys_dir), &body)
}

pub fn save_secret(secret: &str) -> Result<(), StorageConfigError> {
    if secret.is_empty() {
        return Err(StorageConfigError::Invalid("secret is empty".into()));
    }
    let store = storage_keychain::SecretStore::new(KEYCHAIN_NAMESPACE)
        .map_err(|e| StorageConfigError::Keychain(e.to_string()))?;
    store
        .set(KEYCHAIN_ACCOUNT, secret)
        .map_err(|e| StorageConfigError::Keychain(e.to_string()))
}

pub fn load_secret() -> Result<Option<String>, StorageConfigError> {
    let store = storage_keychain::SecretStore::new(KEYCHAIN_NAMESPACE)
        .map_err(|e| StorageConfigError::Keychain(e.to_string()))?;
    match store.get(KEYCHAIN_ACCOUNT) {
        Ok(s) => Ok(Some(s)),
        Err(storage_keychain::KeychainError::NotFound(_)) => Ok(None),
        Err(e) => Err(StorageConfigError::Keychain(e.to_string())),
    }
}

pub fn clear_secret() -> Result<(), StorageConfigError> {
    let store = storage_keychain::SecretStore::new(KEYCHAIN_NAMESPACE)
        .map_err(|e| StorageConfigError::Keychain(e.to_string()))?;
    store
        .delete(KEYCHAIN_ACCOUNT)
        .map_err(|e| StorageConfigError::Keychain(e.to_string()))
}

/// Собрать `BlobStore` для видео по конфигурации. `secret` передаётся явно,
/// чтобы слой не ходил в keychain без нужды и легко тестировался.
pub fn build_video_store(
    cfg: Option<&VideoStorageConfig>,
    local_root: PathBuf,
    secret: Option<&str>,
) -> Result<Arc<dyn BlobStore>, StorageConfigError> {
    let Some(cfg) = cfg else {
        return storage_local::LocalStore::new(local_root)
            .map(|s| Arc::new(s) as Arc<dyn BlobStore>)
            .map_err(|e| StorageConfigError::Io(e.to_string()));
    };
    cfg.validate()?;
    if cfg.is_device() {
        return storage_local::LocalStore::new(local_root)
            .map(|s| Arc::new(s) as Arc<dyn BlobStore>)
            .map_err(|e| StorageConfigError::Io(e.to_string()));
    }
    let creds = Credentials {
        url: cfg.url.clone(),
        login: cfg.login.clone(),
        secret: secret.map(str::to_string),
        bucket: cfg.bucket.clone(),
        region: cfg.region.clone(),
        local_root: Some(local_root),
    };
    build_store(&cfg.preset, &creds).map_err(|e| StorageConfigError::Invalid(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_and_secret_is_not_in_json() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_config(dir.path()).unwrap().is_none());
        let cfg = VideoStorageConfig {
            v: STORAGE_VERSION,
            preset: "webdav".into(),
            url: Some("https://dav.example/remote.php".into()),
            login: Some("user".into()),
            bucket: None,
            region: None,
        };
        save_config(dir.path(), &cfg).unwrap();
        let text = std::fs::read_to_string(storage_path(dir.path())).unwrap();
        assert!(!text.contains("secret"));
        let loaded = load_config(dir.path()).unwrap().unwrap();
        assert_eq!(loaded, cfg);
        assert!(!loaded.is_device());
        assert!(loaded.needs_secret());
    }

    #[test]
    fn unknown_and_deferred_presets_are_rejected() {
        let mut cfg = VideoStorageConfig::device();
        cfg.preset = "nope".into();
        assert!(matches!(cfg.validate(), Err(StorageConfigError::UnknownPreset(_))));
        cfg.preset = "google".into();
        assert!(matches!(cfg.validate(), Err(StorageConfigError::DeferredPreset(_))));
    }

    #[test]
    fn device_store_builds_without_secret() {
        let dir = tempfile::tempdir().unwrap();
        let store = build_video_store(None, dir.path().join("blobs"), None).unwrap();
        assert_eq!(store.caps().kind, storage_api::StoreKind::Local);
        let cfg = VideoStorageConfig::device();
        let store = build_video_store(Some(&cfg), dir.path().join("blobs2"), None).unwrap();
        assert_eq!(store.caps().kind, storage_api::StoreKind::Local);
    }

    #[test]
    fn webdav_store_builds_with_url_and_secret() {
        let cfg = VideoStorageConfig {
            v: STORAGE_VERSION,
            preset: "webdav".into(),
            url: Some("http://127.0.0.1:1/dav".into()),
            login: Some("u".into()),
            bucket: None,
            region: None,
        };
        let store = build_video_store(Some(&cfg), PathBuf::from("/tmp/x"), Some("p")).unwrap();
        assert_eq!(store.caps().kind, storage_api::StoreKind::WebDav);
    }
}
