//! Vault Sfera — пакет доступа к видео и входящие гранты получателя
//! (ADR-013, Phase 5–6).
//!
//! Владелец отправляет получателю один самодостаточный пакет: подписанный
//! манифест, политику и подписанный грант. Получатель проверяет подписи,
//! совпадение `policy_hash`/`video_id`, права гранта (не шире политики) и
//! кладёт пакет в локальный inbox. Ключ файла в пакете только в завёрнутом
//! виде (public — осознанно открыт). Файлы inbox — 0600.

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use video_grant::{check_grant, verify_grant, GrantError, GrantSubjectKind, SignedGrant};
use video_manifest::{manifest_id, verify_manifest, SignedManifest};
use storage_api::Locator;
use video_policy::{
    evaluate, VideoCapabilities, VideoDenyReason, VideoPolicy, VideoVisibility, ViewerContext,
};

pub const PACKAGE_VERSION: u8 = 1;
pub const PACKAGE_KIND: &str = "vault_video_access";
pub const INBOX_FILE: &str = "video-inbox.json";
pub const INBOX_VERSION: u8 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackageError {
    UnsupportedVersion(u8),
    InvalidKind(String),
    InvalidManifest(String),
    InvalidGrant,
    WrongVideo,
    PolicyHashMismatch,
    WrongPolicyHash,
    CapabilitiesExceedPolicy,
    NotEligible(VideoDenyReason),
    WrongRecipient,
    GrantExpired,
    Json(String),
}

impl fmt::Display for PackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion(v) => write!(f, "unsupported video access package version: {v}"),
            Self::InvalidKind(k) => write!(f, "unsupported video access package kind: {k}"),
            Self::InvalidManifest(m) => write!(f, "invalid video manifest: {m}"),
            Self::InvalidGrant => f.write_str("video grant signature or form is invalid"),
            Self::WrongVideo => f.write_str("grant is for another video"),
            Self::PolicyHashMismatch => f.write_str("policy hash does not match manifest"),
            Self::WrongPolicyHash => f.write_str("grant policy_hash does not match policy"),
            Self::CapabilitiesExceedPolicy => f.write_str("grant capabilities exceed policy"),
            Self::NotEligible(r) => write!(f, "viewer is not eligible: {r:?}"),
            Self::WrongRecipient => f.write_str("grant is addressed to another recipient"),
            Self::GrantExpired => f.write_str("video grant has expired"),
            Self::Json(m) => write!(f, "json: {m}"),
        }
    }
}

impl std::error::Error for PackageError {}

impl From<GrantError> for PackageError {
    fn from(value: GrantError) -> Self {
        match value {
            GrantError::Expired => Self::GrantExpired,
            GrantError::WrongVideo => Self::WrongVideo,
            GrantError::WrongPolicyHash => Self::WrongPolicyHash,
            _ => Self::InvalidGrant,
        }
    }
}

/// Самодостаточный пакет доступа. `manifest` и `grant` подписаны; `policy`
/// связана с ними каноническим хешем.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoAccessPackage {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub manifest: SignedManifest,
    pub policy: VideoPolicy,
    pub grant: SignedGrant,
    /// Где лежат шифроблобы (заполняет владелец в пакете). Сервер видит
    /// только шифротекст; целостность пакета защищена конвертом/подписью.
    #[serde(default)]
    pub blob_locators: Vec<Locator>,
}

impl VideoAccessPackage {
    pub fn new(
        manifest: SignedManifest,
        policy: VideoPolicy,
        grant: SignedGrant,
    ) -> Result<Self, PackageError> {
        let pkg = Self {
            v: PACKAGE_VERSION,
            kind: PACKAGE_KIND.to_string(),
            manifest,
            policy,
            grant,
            blob_locators: Vec::new(),
        };
        pkg.validate()?;
        Ok(pkg)
    }

    /// Приложить локаторы шифроблобов (для потокового чтения у получателя).
    pub fn with_locators(mut self, locators: Vec<Locator>) -> Self {
        self.blob_locators = locators;
        self
    }

    pub fn video_id(&self) -> Result<String, PackageError> {
        manifest_id(&self.manifest.manifest).map_err(|e| PackageError::InvalidManifest(e.to_string()))
    }

    pub fn validate(&self) -> Result<(), PackageError> {
        if self.v != PACKAGE_VERSION {
            return Err(PackageError::UnsupportedVersion(self.v));
        }
        if self.kind != PACKAGE_KIND {
            return Err(PackageError::InvalidKind(self.kind.clone()));
        }
        if !verify_manifest(&self.manifest) {
            return Err(PackageError::InvalidManifest(
                "signature or form is invalid".into(),
            ));
        }
        let video_id = manifest_id(&self.manifest.manifest)
            .map_err(|e| PackageError::InvalidManifest(e.to_string()))?;
        if !verify_grant(&self.grant) {
            return Err(PackageError::InvalidGrant);
        }
        if self.grant.grant.video_id != video_id {
            return Err(PackageError::WrongVideo);
        }
        let policy_hash = self.policy.hash();
        if self.manifest.manifest.policy_hash != policy_hash {
            return Err(PackageError::PolicyHashMismatch);
        }
        if self.grant.grant.policy_hash != policy_hash {
            return Err(PackageError::WrongPolicyHash);
        }
        ensure_capabilities_within(&self.grant.grant.capabilities, &self.policy.capabilities)?;
        for loc in &self.blob_locators {
            if !manifest_has_blob(&self.manifest, &loc.blob_id.to_hex()) {
                return Err(PackageError::WrongVideo);
            }
        }
        Ok(())
    }

    pub fn to_json(&self) -> Result<String, PackageError> {
        serde_json::to_string(self).map_err(|e| PackageError::Json(e.to_string()))
    }

    pub fn parse_json(text: &str) -> Result<Self, PackageError> {
        let pkg: Self = serde_json::from_str(text).map_err(|e| PackageError::Json(e.to_string()))?;
        pkg.validate()?;
        Ok(pkg)
    }

    /// Проверить, что пакет выдан именно этому отпечатку (для адресных грантов).
    pub fn check_subject_fp(&self, fp: &str) -> Result<(), PackageError> {
        if self.grant.grant.subject_kind == GrantSubjectKind::Fingerprint
            && self.grant.grant.subject != fp
        {
            return Err(PackageError::WrongRecipient);
        }
        Ok(())
    }

    /// Проверить пакет глазами получателя: политика против контекста зрителя,
    /// адресность гранта (для fingerprint), срок гранта.
    pub fn verify_for_recipient(&self, viewer: &ViewerContext) -> Result<(), PackageError> {
        self.validate()?;
        let access = evaluate(&self.policy, viewer);
        if !access.granted {
            return Err(PackageError::NotEligible(
                access.deny.unwrap_or(VideoDenyReason::ActionDisabled),
            ));
        }
        if self.grant.grant.subject_kind == GrantSubjectKind::Fingerprint {
            match viewer.viewer_fp.as_deref() {
                Some(fp) if fp != self.grant.grant.subject => {
                    return Err(PackageError::WrongRecipient)
                }
                None => return Err(PackageError::WrongRecipient),
                _ => {}
            }
        }
        check_grant(
            &self.grant,
            &self.video_id()?,
            &self.policy.hash(),
            viewer.now,
        )?;
        Ok(())
    }
}

fn manifest_has_blob(manifest: &SignedManifest, blob_id: &str) -> bool {
    manifest.manifest.renditions.iter().any(|r| {
        r.blob_id.as_ref().map(|b| b.to_hex()).as_deref() == Some(blob_id)
            || r.playlist_blob_id.as_ref().map(|b| b.to_hex()).as_deref() == Some(blob_id)
            || r.init_blob_id.as_ref().map(|b| b.to_hex()).as_deref() == Some(blob_id)
            || r.segments.iter().any(|s| s.blob_id.to_hex() == blob_id)
    })
}

fn ensure_capabilities_within(
    granted: &VideoCapabilities,
    policy: &VideoCapabilities,
) -> Result<(), PackageError> {
    let exceeds = (granted.view && !policy.view)
        || (granted.download && !policy.download)
        || (granted.embed && !policy.embed)
        || (granted.comment && !policy.comment)
        || (granted.react && !policy.react)
        || (granted.share_link && !policy.share_link);
    if exceeds {
        return Err(PackageError::CapabilitiesExceedPolicy);
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InboxError {
    Package(PackageError),
    Io(String),
    Json(String),
    UnsupportedVersion(u8),
}

impl fmt::Display for InboxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Package(e) => write!(f, "{e}"),
            Self::Io(m) => write!(f, "io: {m}"),
            Self::Json(m) => write!(f, "json: {m}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported inbox version: {v}"),
        }
    }
}

impl std::error::Error for InboxError {}

impl From<PackageError> for InboxError {
    fn from(value: PackageError) -> Self {
        Self::Package(value)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InboxEntry {
    pub package: VideoAccessPackage,
    pub received_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredInbox {
    v: u8,
    entries: Vec<InboxEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutOutcome {
    Inserted,
    Updated,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoInboxItem {
    pub video_id: String,
    pub grant_id: String,
    pub title: String,
    pub description: String,
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub renditions: Vec<String>,
    pub visibility: VideoVisibility,
    pub subject_kind: GrantSubjectKind,
    #[serde(default)]
    pub owner_fp: String,
    pub received_at: u64,
    pub expires_at: Option<u64>,
    pub capabilities: VideoCapabilities,
}

/// Список входящих без заблокированных авторов (blocklist — локальное решение).
pub fn list_filtered_at(
    keys_dir: &Path,
    blocked_authors: &std::collections::BTreeSet<String>,
) -> Result<Vec<VideoInboxItem>, InboxError> {
    let mut items = list_at(keys_dir)?;
    items.retain(|item| !blocked_authors.contains(&item.owner_fp));
    Ok(items)
}

fn inbox_path(keys_dir: &Path) -> PathBuf {
    keys_dir.join(INBOX_FILE)
}

fn load_entries(keys_dir: &Path) -> Result<Vec<InboxEntry>, InboxError> {
    let path = inbox_path(keys_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| InboxError::Io(e.to_string()))?;
    let doc: StoredInbox = serde_json::from_str(&text).map_err(|e| InboxError::Json(e.to_string()))?;
    if doc.v != INBOX_VERSION {
        return Err(InboxError::UnsupportedVersion(doc.v));
    }
    Ok(doc.entries)
}

fn write_entries(keys_dir: &Path, entries: &[InboxEntry]) -> Result<(), InboxError> {
    let doc = StoredInbox {
        v: INBOX_VERSION,
        entries: entries.to_vec(),
    };
    let body = serde_json::to_vec(&doc).map_err(|e| InboxError::Json(e.to_string()))?;
    std::fs::create_dir_all(keys_dir).map_err(|e| InboxError::Io(e.to_string()))?;
    let path = inbox_path(keys_dir);
    let tmp = path.with_extension("tmp");
    let mut file = std::fs::File::create(&tmp).map_err(|e| InboxError::Io(e.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    file.write_all(&body).map_err(|e| InboxError::Io(e.to_string()))?;
    file.sync_all().map_err(|e| InboxError::Io(e.to_string()))?;
    drop(file);
    std::fs::rename(&tmp, &path).map_err(|e| InboxError::Io(e.to_string()))
}

/// Положить проверенный пакет в локальный inbox. Ключ — (video_id, grant_id):
/// повторная доставка обновляет запись, а не плодит копии.
pub fn put_at(
    keys_dir: &Path,
    package: VideoAccessPackage,
    received_at: u64,
) -> Result<PutOutcome, InboxError> {
    package.validate()?;
    let video_id = package.video_id()?;
    let grant_id = package.grant.grant.grant_id.clone();
    let mut entries = load_entries(keys_dir)?;
    let existing = entries.iter().position(|e| {
        e.package.video_id().map(|v| v == video_id).unwrap_or(false)
            && e.package.grant.grant.grant_id == grant_id
    });
    let outcome = if existing.is_some() {
        PutOutcome::Updated
    } else {
        PutOutcome::Inserted
    };
    if let Some(pos) = existing {
        entries[pos] = InboxEntry {
            package,
            received_at,
        };
    } else {
        entries.push(InboxEntry {
            package,
            received_at,
        });
    }
    write_entries(keys_dir, &entries)?;
    Ok(outcome)
}

pub fn load_at(keys_dir: &Path) -> Result<Vec<InboxEntry>, InboxError> {
    load_entries(keys_dir)
}

pub fn entry_at(keys_dir: &Path, video_id: &str) -> Result<Option<InboxEntry>, InboxError> {
    let mut found: Vec<InboxEntry> = load_entries(keys_dir)?
        .into_iter()
        .filter(|e| e.package.video_id().map(|v| v == video_id).unwrap_or(false))
        .collect();
    found.sort_by(|a, b| {
        b.received_at
            .cmp(&a.received_at)
            .then_with(|| a.package.grant.grant.grant_id.cmp(&b.package.grant.grant.grant_id))
    });
    Ok(found.into_iter().next())
}

/// Список для UI: без секретов и без тела гранта.
pub fn list_at(keys_dir: &Path) -> Result<Vec<VideoInboxItem>, InboxError> {
    let mut entries = load_entries(keys_dir)?;
    entries.sort_by(|a, b| {
        b.received_at
            .cmp(&a.received_at)
            .then_with(|| a.package.grant.grant.grant_id.cmp(&b.package.grant.grant.grant_id))
    });
    let mut out = Vec::with_capacity(entries.len());
    for e in entries {
        let video_id = e.package.video_id()?;
        out.push(VideoInboxItem {
            video_id,
            grant_id: e.package.grant.grant.grant_id.clone(),
            title: e.package.manifest.manifest.title.clone(),
            description: e.package.manifest.manifest.description.clone(),
            duration_ms: e.package.manifest.manifest.duration_ms,
            width: e.package.manifest.manifest.width,
            height: e.package.manifest.manifest.height,
            renditions: e
                .package
                .manifest
                .manifest
                .renditions
                .iter()
                .map(|r| r.name.clone())
                .collect(),
            visibility: e.package.policy.visibility,
            subject_kind: e.package.grant.grant.subject_kind,
            owner_fp: e.package.manifest.manifest.author.fp.as_str().to_string(),
            received_at: e.received_at,
            expires_at: e.package.grant.grant.expires_at,
            capabilities: e.package.grant.grant.capabilities,
        });
    }
    Ok(out)
}

pub fn remove_at(keys_dir: &Path, video_id: &str) -> Result<bool, InboxError> {
    let mut entries = load_entries(keys_dir)?;
    let before = entries.len();
    entries.retain(|e| e.package.video_id().map(|v| v != video_id).unwrap_or(true));
    if entries.len() == before {
        return Ok(false);
    }
    write_entries(keys_dir, &entries)?;
    Ok(true)
}
