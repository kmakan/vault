//! Vault Sfera — локальное хранилище видео (ADR-013, Phase 4).
//!
//! Записи манифестов/политик/грантов и зашифрованные блобы лежат в
//! `<keys_dir>/video/` (файлы 0600). Ключ файла хранится рядом, но никогда не
//! попадает в DTO и не печатается в `Debug`; Range-чтение расшифровывает
//! только запрошенный кусок и проверяет, что блоб принадлежит манифесту.

use std::fmt;
use std::io::Write;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use storage_api::{BlobId, BlobStore, Locator, Range};
use video_grant::SignedGrant;
use video_manifest::{manifest_id, verify_manifest, SignedManifest, VideoRendition};
use video_policy::VideoPolicy;
use video_sku::{verify_sku, VideoSkuV1};
use video_moderation::{BlockList, VideoReportV1};
use video_replica::{verify_replica, ReplicaOfferV1, ReplicaPermissionV1};

pub const STORE_VERSION: u8 = 1;
pub const VIDEO_DIR: &str = "video";
pub const RECORDS_FILE: &str = "videos.json";
pub const POSITIONS_FILE: &str = "positions.json";
pub const SKUS_FILE: &str = "skus.json";
pub const BLOCKLIST_FILE: &str = "blocklist.json";
pub const REPORTS_FILE: &str = "reports.json";
pub const REPLICAS_FILE: &str = "replicas.json";
pub const GRANT_RECIPIENTS_FILE: &str = "grant_recipients.json";
pub const REPLICA_OFFERS_FILE: &str = "replica_offers.json";
/// Локальный счётчик просмотров (без ПДн): video_id → сколько раз открывали плеер.
pub const VIEWS_FILE: &str = "views.json";

#[derive(Clone, Serialize, Deserialize)]
pub struct VideoRecord {
    pub v: u8,
    pub video_id: String,
    pub manifest: SignedManifest,
    pub policy: VideoPolicy,
    /// Локальный ключ файла для собственного воспроизведения (hex, 32 байта).
    /// В DTO/логи не выходит, файл на диске 0600.
    pub file_key_hex: String,
    #[serde(default)]
    pub grants: Vec<SignedGrant>,
    /// Запись получена из inbox (чужая), а не создана локально. В список
    /// «мои видео» не попадает, но плеер может открыть её по гранту.
    #[serde(default)]
    pub received: bool,
    pub imported_at: u64,
}

impl fmt::Debug for VideoRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VideoRecord")
            .field("video_id", &self.video_id)
            .field("file_key_hex", &"<redacted>")
            .field("grants", &self.grants.len())
            .field("imported_at", &self.imported_at)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    Io(String),
    Json(String),
    UnsupportedVersion(u8),
    BadKey,
    InvalidManifest(String),
    NotInManifest(String),
    InvalidBlobId(String),
    Crypto(String),
    MissingBlob(String),
    EmptyEncryptedDir(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(m) => write!(f, "io: {m}"),
            Self::Json(m) => write!(f, "json: {m}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported video store version: {v}"),
            Self::BadKey => f.write_str("video file key must be 32 bytes hex"),
            Self::InvalidManifest(m) => write!(f, "invalid video manifest: {m}"),
            Self::NotInManifest(b) => write!(f, "blob is not part of this video: {b}"),
            Self::InvalidBlobId(b) => write!(f, "invalid blob id: {b}"),
            Self::Crypto(m) => write!(f, "crypto: {m}"),
            Self::MissingBlob(b) => write!(f, "missing encrypted blob file: {b}"),
            Self::EmptyEncryptedDir(m) => write!(f, "no encrypted files: {m}"),
        }
    }
}

impl std::error::Error for StoreError {}

#[derive(Serialize, Deserialize)]
struct StoredRecords {
    v: u8,
    records: Vec<VideoRecord>,
}

pub struct OpenedVideoRange {
    pub video_id: String,
    pub blob_id: String,
    pub mime: String,
    pub size: u64,
    pub start: u64,
    pub end: u64,
    pub bytes: Vec<u8>,
}

impl fmt::Debug for OpenedVideoRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenedVideoRange")
            .field("video_id", &self.video_id)
            .field("blob_id", &self.blob_id)
            .field("size", &self.size)
            .field("start", &self.start)
            .field("end", &self.end)
            .field("bytes_len", &self.bytes.len())
            .finish()
    }
}

fn video_root(keys_dir: &Path) -> PathBuf {
    keys_dir.join(VIDEO_DIR)
}

fn records_path(keys_dir: &Path) -> PathBuf {
    video_root(keys_dir).join(RECORDS_FILE)
}

fn blobs_dir(keys_dir: &Path) -> PathBuf {
    video_root(keys_dir).join("blobs")
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| StoreError::Io(e.to_string()))?;
    }
    let tmp = path.with_extension("tmp");
    let mut file = std::fs::File::create(&tmp).map_err(|e| StoreError::Io(e.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    file.write_all(bytes).map_err(|e| StoreError::Io(e.to_string()))?;
    file.sync_all().map_err(|e| StoreError::Io(e.to_string()))?;
    drop(file);
    std::fs::rename(&tmp, path).map_err(|e| StoreError::Io(e.to_string()))
}

fn load_records(keys_dir: &Path) -> Result<Vec<VideoRecord>, StoreError> {
    let path = records_path(keys_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let doc: StoredRecords =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if doc.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(doc.v));
    }
    for r in &doc.records {
        if r.file_key_hex.len() != 64 || hex::decode(&r.file_key_hex).is_err() {
            return Err(StoreError::BadKey);
        }
    }
    Ok(doc.records)
}

fn write_records(keys_dir: &Path, records: &[VideoRecord]) -> Result<(), StoreError> {
    let doc = StoredRecords {
        v: STORE_VERSION,
        records: records.to_vec(),
    };
    let body = serde_json::to_vec(&doc).map_err(|e| StoreError::Json(e.to_string()))?;
    write_atomic(&records_path(keys_dir), &body)
}

fn check_key(key_hex: &str) -> Result<(), StoreError> {
    let raw = hex::decode(key_hex).map_err(|_| StoreError::BadKey)?;
    if raw.len() != 32 {
        return Err(StoreError::BadKey);
    }
    Ok(())
}

/// SHA-256 содержимого блоба (hex) — адрес блоба по контракту.
pub fn blob_id_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}

pub fn verify_blob_bytes(bytes: &[u8], expected_blob_id: &str) -> bool {
    blob_id_hex(bytes) == expected_blob_id.to_ascii_lowercase()
}

fn blob_path(keys_dir: &Path, blob_id: &str) -> Result<PathBuf, StoreError> {
    let parsed = BlobId::from_str(blob_id)
        .map_err(|_| StoreError::InvalidBlobId(blob_id.to_string()))?;
    Ok(blobs_dir(keys_dir).join(format!("{}.blob", parsed.to_hex())))
}

/// Сохранить запись видео (заменяет существующую с тем же `video_id`).
pub fn save_record(keys_dir: &Path, record: &VideoRecord) -> Result<(), StoreError> {
    if record.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(record.v));
    }
    check_key(&record.file_key_hex)?;
    if !verify_manifest(&record.manifest) {
        return Err(StoreError::InvalidManifest(
            "signature or form is invalid".into(),
        ));
    }
    let actual_id = manifest_id(&record.manifest.manifest)
        .map_err(|e| StoreError::InvalidManifest(e.to_string()))?;
    if actual_id != record.video_id {
        return Err(StoreError::InvalidManifest("video_id mismatch".into()));
    }
    let mut records = load_records(keys_dir)?;
    records.retain(|r| r.video_id != record.video_id);
    records.push(record.clone());
    write_records(keys_dir, &records)
}

pub fn load_records_checked(keys_dir: &Path) -> Result<Vec<VideoRecord>, StoreError> {
    load_records(keys_dir)
}

pub fn load_record(keys_dir: &Path, video_id: &str) -> Result<Option<VideoRecord>, StoreError> {
    Ok(load_records(keys_dir)?
        .into_iter()
        .find(|r| r.video_id == video_id))
}

pub fn add_grant(
    keys_dir: &Path,
    video_id: &str,
    grant: SignedGrant,
) -> Result<bool, StoreError> {
    let mut records = load_records(keys_dir)?;
    let Some(record) = records.iter_mut().find(|r| r.video_id == video_id) else {
        return Ok(false);
    };
    record.grants.push(grant);
    write_records(keys_dir, &records)?;
    Ok(true)
}

/// Убрать грант из записи (отзыв будущих выдач; уже выданный и сохранённый
/// получателем грант не отзывается — честная граница E2E).
pub fn remove_grant(
    keys_dir: &Path,
    video_id: &str,
    grant_id: &str,
) -> Result<bool, StoreError> {
    let mut records = load_records(keys_dir)?;
    let Some(record) = records.iter_mut().find(|r| r.video_id == video_id) else {
        return Ok(false);
    };
    let before = record.grants.len();
    record.grants.retain(|g| g.grant.grant_id != grant_id);
    if record.grants.len() == before {
        return Ok(false);
    }
    write_records(keys_dir, &records)?;
    let _ = remove_grant_recipients(keys_dir, &[grant_id.to_string()]);
    Ok(true)
}

/// Найти уже выданный грант по subject (idempotent выдача по заказу/праву).
pub fn grant_by_subject(
    keys_dir: &Path,
    video_id: &str,
    subject: &str,
) -> Result<Option<SignedGrant>, StoreError> {
    let records = load_records(keys_dir)?;
    Ok(records
        .into_iter()
        .find(|r| r.video_id == video_id)
        .and_then(|r| {
            r.grants
                .into_iter()
                .find(|g| {
                    g.grant.subject_kind == video_grant::GrantSubjectKind::Entitlement
                        && g.grant.subject == subject
                })
        }))
}

/// Отозвать все гранты с данным subject (например, order_id) во всех записях.
/// Действует на будущие выдачи/экспорт; уже скачанное не отзывается.
pub fn revoke_subject(keys_dir: &Path, subject: &str) -> Result<usize, StoreError> {
    let mut records = load_records(keys_dir)?;
    let mut removed = 0;
    let mut removed_ids = Vec::new();
    for record in records.iter_mut() {
        if record.received {
            continue;
        }
        let before = record.grants.len();
        let mut gone = Vec::new();
        record.grants.retain(|g| {
            let drop = g.grant.subject_kind == video_grant::GrantSubjectKind::Entitlement
                && g.grant.subject == subject;
            if drop {
                gone.push(g.grant.grant_id.clone());
            }
            !drop
        });
        removed += before - record.grants.len();
        removed_ids.extend(gone);
    }
    if removed > 0 {
        write_records(keys_dir, &records)?;
        let _ = remove_grant_recipients(keys_dir, &removed_ids);
    }
    Ok(removed)
}

/// Добавить несколько грантов одной записью (без N перезаписей файла).
pub fn add_grants(
    keys_dir: &Path,
    video_id: &str,
    grants: &[SignedGrant],
) -> Result<bool, StoreError> {
    let mut records = load_records(keys_dir)?;
    let Some(record) = records.iter_mut().find(|r| r.video_id == video_id) else {
        return Ok(false);
    };
    record.grants.extend_from_slice(grants);
    write_records(keys_dir, &records)?;
    Ok(true)
}

/// Записать шифроблоб в локальное хранилище видео.
pub fn save_blob(keys_dir: &Path, blob_id: &str, bytes: &[u8]) -> Result<(), StoreError> {
    let path = blob_path(keys_dir, blob_id)?;
    write_atomic(&path, bytes)
}

pub fn read_blob(keys_dir: &Path, blob_id: &str) -> Result<Option<Vec<u8>>, StoreError> {
    let path = blob_path(keys_dir, blob_id)?;
    if !path.exists() {
        return Ok(None);
    }
    std::fs::read(&path)
        .map(Some)
        .map_err(|e| StoreError::Io(e.to_string()))
}

fn rendition_has_blob(rendition: &VideoRendition, blob_id: &str) -> bool {
    if rendition.blob_id.as_ref().map(|b| b.to_hex()) == Some(blob_id.to_string()) {
        return true;
    }
    if rendition.playlist_blob_id.as_ref().map(|b| b.to_hex()) == Some(blob_id.to_string()) {
        return true;
    }
    if rendition.init_blob_id.as_ref().map(|b| b.to_hex()) == Some(blob_id.to_string()) {
        return true;
    }
    rendition
        .segments
        .iter()
        .any(|s| s.blob_id.to_hex() == blob_id)
}

pub fn remove_blob(keys_dir: &Path, blob_id: &str) -> Result<bool, StoreError> {
    let path = blob_path(keys_dir, blob_id)?;
    if !path.exists() {
        return Ok(false);
    }
    std::fs::remove_file(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    Ok(true)
}

pub fn blob_mime(manifest: &SignedManifest, blob_id: &str) -> Option<String> {
    for r in &manifest.manifest.renditions {
        if r.playlist_blob_id.as_ref().map(|b| b.to_hex()).as_deref() == Some(blob_id) {
            return Some("application/vnd.apple.mpegurl".into());
        }
        if r.init_blob_id.as_ref().map(|b| b.to_hex()).as_deref() == Some(blob_id) {
            return Some("video/mp4".into());
        }
        if r.blob_id.as_ref().map(|b| b.to_hex()).as_deref() == Some(blob_id) {
            return Some(r.mime.clone());
        }
        if r.segments.iter().any(|s| s.blob_id.to_hex() == blob_id) {
            return Some(r.mime.clone());
        }
    }
    None
}

pub fn blob_in_manifest(manifest: &SignedManifest, blob_id: &str) -> bool {
    manifest
        .manifest
        .renditions
        .iter()
        .any(|r| rendition_has_blob(r, blob_id))
}

fn encrypted_file_name(rendition: &VideoRendition, index: usize) -> String {
    let _ = rendition;
    format!("seg_{index:05}.blob")
}

/// Импортировать зашифрованные файлы из каталога `enc_dir` (его создаёт
/// `video-pipeline`/`encrypt_hls_rendition`) в локальное хранилище и сохранить
/// запись. Каждый блоб ищется по manifest'у; отсутствие файла — ошибка.
pub fn import_encrypted_dir(
    keys_dir: &Path,
    manifest: &SignedManifest,
    policy: &VideoPolicy,
    file_key_hex: &str,
    enc_dir: &Path,
    imported_at: u64,
    grants: Vec<SignedGrant>,
) -> Result<VideoRecord, StoreError> {
    check_key(file_key_hex)?;
    if !verify_manifest(manifest) {
        return Err(StoreError::InvalidManifest(
            "signature or form is invalid".into(),
        ));
    }
    let video_id =
        manifest_id(&manifest.manifest).map_err(|e| StoreError::InvalidManifest(e.to_string()))?;
    let mut copied = 0usize;
    for rendition in &manifest.manifest.renditions {
        let dir = enc_dir.join(&rendition.name);
        if let Some(blob_id) = &rendition.blob_id {
            let path = dir.join("single.blob");
            let bytes = std::fs::read(&path)
                .map_err(|_| StoreError::MissingBlob(blob_id.to_hex()))?;
            save_blob(keys_dir, &blob_id.to_hex(), &bytes)?;
            copied += 1;
        }
        if let Some(blob_id) = &rendition.playlist_blob_id {
            let path = dir.join("playlist.blob");
            let bytes = std::fs::read(&path)
                .map_err(|_| StoreError::MissingBlob(blob_id.to_hex()))?;
            save_blob(keys_dir, &blob_id.to_hex(), &bytes)?;
            copied += 1;
        }
        if let Some(blob_id) = &rendition.init_blob_id {
            let path = dir.join("init.blob");
            let bytes = std::fs::read(&path)
                .map_err(|_| StoreError::MissingBlob(blob_id.to_hex()))?;
            save_blob(keys_dir, &blob_id.to_hex(), &bytes)?;
            copied += 1;
        }
        for (idx, seg) in rendition.segments.iter().enumerate() {
            let path = dir.join(encrypted_file_name(rendition, idx));
            let bytes = std::fs::read(&path)
                .map_err(|_| StoreError::MissingBlob(seg.blob_id.to_hex()))?;
            save_blob(keys_dir, &seg.blob_id.to_hex(), &bytes)?;
            copied += 1;
        }
    }
    if copied == 0 {
        return Err(StoreError::EmptyEncryptedDir(enc_dir.display().to_string()));
    }
    let record = VideoRecord {
        v: STORE_VERSION,
        video_id,
        manifest: manifest.clone(),
        policy: policy.clone(),
        file_key_hex: file_key_hex.to_string(),
        grants,
        received: false,
        imported_at,
    };
    save_record(keys_dir, &record)?;
    Ok(record)
}

#[derive(Serialize, Deserialize)]
struct StoredLocators {
    v: u8,
    videos: BTreeMap<String, Vec<Locator>>,
}

fn locators_path(keys_dir: &Path) -> PathBuf {
    video_root(keys_dir).join("locators.json")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredPositions {
    v: u8,
    #[serde(default)]
    videos: BTreeMap<String, u64>,
}

fn positions_path(keys_dir: &Path) -> PathBuf {
    video_root(keys_dir).join(POSITIONS_FILE)
}

/// Локальная статистика видео (без ПДн): просмотры и досмотры.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoViewStats {
    #[serde(default)]
    pub views: u64,
    #[serde(default)]
    pub completions: u64,
}

/// Старый формат значения — просто число просмотров (до 23.12.2026).
#[derive(Deserialize)]
#[serde(untagged)]
enum ViewStatsRepr {
    Legacy(u64),
    Stats(VideoViewStats),
}

impl From<ViewStatsRepr> for VideoViewStats {
    fn from(r: ViewStatsRepr) -> Self {
        match r {
            ViewStatsRepr::Legacy(n) => VideoViewStats {
                views: n,
                completions: 0,
            },
            ViewStatsRepr::Stats(s) => s,
        }
    }
}

fn de_views<'de, D>(d: D) -> Result<BTreeMap<String, VideoViewStats>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = BTreeMap::<String, ViewStatsRepr>::deserialize(d)?;
    Ok(raw.into_iter().map(|(k, v)| (k, v.into())).collect())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredViews {
    v: u8,
    #[serde(default, deserialize_with = "de_views")]
    videos: BTreeMap<String, VideoViewStats>,
}

fn views_path(keys_dir: &Path) -> PathBuf {
    video_root(keys_dir).join(VIEWS_FILE)
}

fn load_views_doc(keys_dir: &Path) -> Result<StoredViews, StoreError> {
    let path = views_path(keys_dir);
    if !path.exists() {
        return Ok(StoredViews {
            v: STORE_VERSION,
            videos: BTreeMap::new(),
        });
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let doc: StoredViews =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if doc.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(doc.v));
    }
    Ok(doc)
}

fn save_views_doc(keys_dir: &Path, doc: &StoredViews) -> Result<(), StoreError> {
    let body = serde_json::to_vec(doc).map_err(|e| StoreError::Json(e.to_string()))?;
    write_atomic(&views_path(keys_dir), &body)
}

fn blocklist_path(keys_dir: &Path) -> PathBuf {
    video_root(keys_dir).join(BLOCKLIST_FILE)
}

pub fn load_blocklist(keys_dir: &Path) -> Result<BlockList, StoreError> {
    let path = blocklist_path(keys_dir);
    if !path.exists() {
        return Ok(BlockList::new());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let list: BlockList =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if list.v != video_moderation::BLOCKLIST_VERSION {
        return Err(StoreError::UnsupportedVersion(list.v));
    }
    Ok(list)
}

pub fn save_blocklist(keys_dir: &Path, list: &BlockList) -> Result<(), StoreError> {
    let body = serde_json::to_vec(list).map_err(|e| StoreError::Json(e.to_string()))?;
    write_atomic(&blocklist_path(keys_dir), &body)
}

pub fn block_video(keys_dir: &Path, video_id: &str) -> Result<BlockList, StoreError> {
    let mut list = load_blocklist(keys_dir)?;
    list.block_video(video_id);
    save_blocklist(keys_dir, &list)?;
    Ok(list)
}

pub fn unblock_video(keys_dir: &Path, video_id: &str) -> Result<BlockList, StoreError> {
    let mut list = load_blocklist(keys_dir)?;
    list.unblock_video(video_id);
    save_blocklist(keys_dir, &list)?;
    Ok(list)
}

pub fn block_author(keys_dir: &Path, fp: &str) -> Result<BlockList, StoreError> {
    let mut list = load_blocklist(keys_dir)?;
    list.block_author(fp);
    save_blocklist(keys_dir, &list)?;
    Ok(list)
}

pub fn unblock_author(keys_dir: &Path, fp: &str) -> Result<BlockList, StoreError> {
    let mut list = load_blocklist(keys_dir)?;
    list.unblock_author(fp);
    save_blocklist(keys_dir, &list)?;
    Ok(list)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct StoredGrantRecipients {
    #[serde(default)]
    recipients: BTreeMap<String, String>,
}

fn grant_recipients_path(keys_dir: &Path) -> PathBuf {
    video_root(keys_dir).join(GRANT_RECIPIENTS_FILE)
}

/// Запомнить получателя entitlement-гранта локально (subject — id права/заказа,
/// а не fp, поэтому доставка/повторная отправка не могут найти его по гранту).
pub fn remember_grant_recipient(
    keys_dir: &Path,
    grant_id: &str,
    recipient_fp: &str,
) -> Result<(), StoreError> {
    let path = grant_recipients_path(keys_dir);
    let mut doc = if path.exists() {
        let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?
    } else {
        StoredGrantRecipients::default()
    };
    doc.recipients.insert(grant_id.to_string(), recipient_fp.to_string());
    let body = serde_json::to_vec(&doc).map_err(|e| StoreError::Json(e.to_string()))?;
    write_atomic(&path, &body)
}

pub fn remove_grant_recipients(keys_dir: &Path, grant_ids: &[String]) -> Result<(), StoreError> {
    if grant_ids.is_empty() {
        return Ok(());
    }
    let path = grant_recipients_path(keys_dir);
    if !path.exists() {
        return Ok(());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let mut doc: StoredGrantRecipients =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    let before = doc.recipients.len();
    for id in grant_ids {
        doc.recipients.remove(id);
    }
    if doc.recipients.len() != before {
        let body = serde_json::to_vec(&doc).map_err(|e| StoreError::Json(e.to_string()))?;
        write_atomic(&path, &body)?;
    }
    Ok(())
}

pub fn grant_recipient(keys_dir: &Path, grant_id: &str) -> Result<Option<String>, StoreError> {
    let path = grant_recipients_path(keys_dir);
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let doc: StoredGrantRecipients =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    Ok(doc.recipients.get(grant_id).cloned())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredReplicaOffers {
    v: u8,
    #[serde(default)]
    offers: BTreeMap<String, ReplicaOfferV1>,
}

fn replica_offers_path(keys_dir: &Path) -> PathBuf {
    video_root(keys_dir).join(REPLICA_OFFERS_FILE)
}

pub fn save_replica_offer(keys_dir: &Path, offer: &ReplicaOfferV1) -> Result<(), StoreError> {
    if !offer.verify() {
        return Err(StoreError::InvalidManifest("invalid replica offer".into()));
    }
    let path = replica_offers_path(keys_dir);
    let mut stored = if path.exists() {
        let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
        let doc: StoredReplicaOffers =
            serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
        if doc.v != STORE_VERSION {
            return Err(StoreError::UnsupportedVersion(doc.v));
        }
        doc
    } else {
        StoredReplicaOffers { v: STORE_VERSION, offers: BTreeMap::new() }
    };
    stored.offers.insert(offer.permission.video_id.clone(), offer.clone());
    let body = serde_json::to_vec(&stored).map_err(|e| StoreError::Json(e.to_string()))?;
    write_atomic(&path, &body)
}

pub fn load_replica_offer(
    keys_dir: &Path,
    video_id: &str,
) -> Result<Option<ReplicaOfferV1>, StoreError> {
    let path = replica_offers_path(keys_dir);
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let stored: StoredReplicaOffers =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if stored.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(stored.v));
    }
    Ok(stored.offers.get(video_id).cloned().filter(|o| o.verify()))
}

pub fn load_replica_offers(keys_dir: &Path) -> Result<Vec<ReplicaOfferV1>, StoreError> {
    let path = replica_offers_path(keys_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let stored: StoredReplicaOffers =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if stored.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(stored.v));
    }
    Ok(stored.offers.into_values().filter(|o| o.verify()).collect())
}

pub fn remove_replica_offer(keys_dir: &Path, video_id: &str) -> Result<bool, StoreError> {
    let path = replica_offers_path(keys_dir);
    if !path.exists() {
        return Ok(false);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let mut stored: StoredReplicaOffers =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if stored.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(stored.v));
    }
    let removed = stored.offers.remove(video_id).is_some();
    if removed {
        let body = serde_json::to_vec(&stored).map_err(|e| StoreError::Json(e.to_string()))?;
        write_atomic(&path, &body)?;
    }
    Ok(removed)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredReplicas {
    v: u8,
    #[serde(default)]
    replicas: BTreeMap<String, ReplicaPermissionV1>,
}

fn replicas_path(keys_dir: &Path) -> PathBuf {
    video_root(keys_dir).join(REPLICAS_FILE)
}

pub fn save_replica(keys_dir: &Path, doc: &ReplicaPermissionV1) -> Result<(), StoreError> {
    if !verify_replica(doc) {
        return Err(StoreError::InvalidManifest("invalid replica permission signature".into()));
    }
    let path = replicas_path(keys_dir);
    let mut stored = if path.exists() {
        let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
        let doc: StoredReplicas =
            serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
        if doc.v != STORE_VERSION {
            return Err(StoreError::UnsupportedVersion(doc.v));
        }
        doc
    } else {
        StoredReplicas { v: STORE_VERSION, replicas: BTreeMap::new() }
    };
    stored.replicas.insert(doc.video_id.clone(), doc.clone());
    let body = serde_json::to_vec(&stored).map_err(|e| StoreError::Json(e.to_string()))?;
    write_atomic(&path, &body)
}

pub fn load_all_replicas(keys_dir: &Path) -> Result<Vec<ReplicaPermissionV1>, StoreError> {
    let path = replicas_path(keys_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let stored: StoredReplicas =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if stored.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(stored.v));
    }
    Ok(stored.replicas.into_values().filter(verify_replica).collect())
}

pub fn load_replica(keys_dir: &Path, video_id: &str) -> Result<Option<ReplicaPermissionV1>, StoreError> {
    let path = replicas_path(keys_dir);
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let stored: StoredReplicas =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if stored.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(stored.v));
    }
    Ok(stored.replicas.get(video_id).cloned().filter(verify_replica))
}

pub fn remove_replica(keys_dir: &Path, video_id: &str) -> Result<bool, StoreError> {
    let path = replicas_path(keys_dir);
    if !path.exists() {
        return Ok(false);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let mut stored: StoredReplicas =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if stored.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(stored.v));
    }
    let removed = stored.replicas.remove(video_id).is_some();
    if removed {
        let body = serde_json::to_vec(&stored).map_err(|e| StoreError::Json(e.to_string()))?;
        write_atomic(&path, &body)?;
    }
    Ok(removed)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredReports {
    v: u8,
    #[serde(default)]
    reports: Vec<VideoReportV1>,
}

fn reports_path(keys_dir: &Path) -> PathBuf {
    video_root(keys_dir).join(REPORTS_FILE)
}

pub fn load_reports(keys_dir: &Path) -> Result<Vec<VideoReportV1>, StoreError> {
    let path = reports_path(keys_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let doc: StoredReports =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if doc.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(doc.v));
    }
    Ok(doc.reports.into_iter().filter(video_moderation::verify_report).collect())
}

pub fn add_report(keys_dir: &Path, report: &VideoReportV1) -> Result<bool, StoreError> {
    if !video_moderation::verify_report(report) {
        return Err(StoreError::InvalidManifest("invalid video report signature".into()));
    }
    let path = reports_path(keys_dir);
    let mut doc = if path.exists() {
        let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
        let doc: StoredReports =
            serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
        if doc.v != STORE_VERSION {
            return Err(StoreError::UnsupportedVersion(doc.v));
        }
        doc
    } else {
        StoredReports { v: STORE_VERSION, reports: Vec::new() }
    };
    if doc.reports.iter().any(|r| r.sig == report.sig) {
        return Ok(false);
    }
    doc.reports.push(report.clone());
    let body = serde_json::to_vec(&doc).map_err(|e| StoreError::Json(e.to_string()))?;
    write_atomic(&path, &body)?;
    Ok(true)
}

pub fn remove_reports_for(keys_dir: &Path, video_id: &str) -> Result<usize, StoreError> {
    let path = reports_path(keys_dir);
    if !path.exists() {
        return Ok(0);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let mut doc: StoredReports =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if doc.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(doc.v));
    }
    let before = doc.reports.len();
    doc.reports.retain(|r| r.video_id != video_id);
    let removed = before - doc.reports.len();
    if removed > 0 {
        let body = serde_json::to_vec(&doc).map_err(|e| StoreError::Json(e.to_string()))?;
        write_atomic(&path, &body)?;
    }
    Ok(removed)
}

pub fn remove_report(keys_dir: &Path, sig: &str) -> Result<bool, StoreError> {
    let path = reports_path(keys_dir);
    if !path.exists() {
        return Ok(false);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let mut doc: StoredReports =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if doc.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(doc.v));
    }
    let before = doc.reports.len();
    doc.reports.retain(|r| r.sig != sig);
    let removed = doc.reports.len() != before;
    if removed {
        let body = serde_json::to_vec(&doc).map_err(|e| StoreError::Json(e.to_string()))?;
        write_atomic(&path, &body)?;
    }
    Ok(removed)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredSkus {
    v: u8,
    #[serde(default)]
    skus: BTreeMap<String, VideoSkuV1>,
}

fn skus_path(keys_dir: &Path) -> PathBuf {
    video_root(keys_dir).join(SKUS_FILE)
}

pub fn save_sku(keys_dir: &Path, sku: &VideoSkuV1) -> Result<(), StoreError> {
    if !verify_sku(sku) {
        return Err(StoreError::InvalidManifest("invalid video sku signature".into()));
    }
    let path = skus_path(keys_dir);
    let mut doc = if path.exists() {
        let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
        let doc: StoredSkus =
            serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
        if doc.v != STORE_VERSION {
            return Err(StoreError::UnsupportedVersion(doc.v));
        }
        doc
    } else {
        StoredSkus { v: STORE_VERSION, skus: BTreeMap::new() }
    };
    doc.skus.insert(sku.video_id.clone(), sku.clone());
    let body = serde_json::to_vec(&doc).map_err(|e| StoreError::Json(e.to_string()))?;
    write_atomic(&path, &body)
}

pub fn load_all_skus(keys_dir: &Path) -> Result<Vec<VideoSkuV1>, StoreError> {
    let path = skus_path(keys_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let doc: StoredSkus =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if doc.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(doc.v));
    }
    Ok(doc.skus.into_values().filter(verify_sku).collect())
}

pub fn load_sku(keys_dir: &Path, video_id: &str) -> Result<Option<VideoSkuV1>, StoreError> {
    let path = skus_path(keys_dir);
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let doc: StoredSkus =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if doc.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(doc.v));
    }
    Ok(doc.skus.get(video_id).cloned().filter(verify_sku))
}

pub fn remove_sku(keys_dir: &Path, video_id: &str) -> Result<bool, StoreError> {
    let path = skus_path(keys_dir);
    if !path.exists() {
        return Ok(false);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let mut doc: StoredSkus =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if doc.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(doc.v));
    }
    let removed = doc.skus.remove(video_id).is_some();
    if removed {
        let body = serde_json::to_vec(&doc).map_err(|e| StoreError::Json(e.to_string()))?;
        write_atomic(&path, &body)?;
    }
    Ok(removed)
}

/// Позиция просмотра видео (мс от начала); 0 — не сохранена.
pub fn position_for(keys_dir: &Path, video_id: &str) -> Result<u64, StoreError> {
    let path = positions_path(keys_dir);
    if !path.exists() {
        return Ok(0);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let doc: StoredPositions =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if doc.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(doc.v));
    }
    Ok(doc.videos.get(video_id).copied().unwrap_or(0))
}

pub fn save_position(keys_dir: &Path, video_id: &str, position_ms: u64) -> Result<(), StoreError> {
    let path = positions_path(keys_dir);
    let mut doc = if path.exists() {
        let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
        let doc: StoredPositions =
            serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
        if doc.v != STORE_VERSION {
            return Err(StoreError::UnsupportedVersion(doc.v));
        }
        doc
    } else {
        StoredPositions {
            v: STORE_VERSION,
            videos: BTreeMap::new(),
        }
    };
    doc.videos.insert(video_id.to_string(), position_ms);
    let body = serde_json::to_vec(&doc).map_err(|e| StoreError::Json(e.to_string()))?;
    write_atomic(&path, &body)
}

pub fn remove_position(keys_dir: &Path, video_id: &str) -> Result<bool, StoreError> {
    let path = positions_path(keys_dir);
    if !path.exists() {
        return Ok(false);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let mut doc: StoredPositions =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if doc.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(doc.v));
    }
    let removed = doc.videos.remove(video_id).is_some();
    if removed {
        let body = serde_json::to_vec(&doc).map_err(|e| StoreError::Json(e.to_string()))?;
        write_atomic(&path, &body)?;
    }
    Ok(removed)
}

/// Сколько раз видео открывали в плеере (локальный счётчик, без ПДн).
pub fn views_for(keys_dir: &Path, video_id: &str) -> Result<u64, StoreError> {
    Ok(load_views_doc(keys_dir)?
        .videos
        .get(video_id)
        .map(|s| s.views)
        .unwrap_or(0))
}

/// Сколько раз видео досмотрели до конца.
pub fn completions_for(keys_dir: &Path, video_id: &str) -> Result<u64, StoreError> {
    Ok(load_views_doc(keys_dir)?
        .videos
        .get(video_id)
        .map(|s| s.completions)
        .unwrap_or(0))
}

/// Увеличить счётчик просмотров видео на 1 и вернуть новое значение.
pub fn record_view(keys_dir: &Path, video_id: &str) -> Result<u64, StoreError> {
    let mut doc = load_views_doc(keys_dir)?;
    let stats = doc.videos.entry(video_id.to_string()).or_default();
    stats.views = stats.views.saturating_add(1);
    let next = stats.views;
    save_views_doc(keys_dir, &doc)?;
    Ok(next)
}

/// Увеличить счётчик досмотров видео на 1 и вернуть новое значение.
pub fn record_completion(keys_dir: &Path, video_id: &str) -> Result<u64, StoreError> {
    let mut doc = load_views_doc(keys_dir)?;
    let stats = doc.videos.entry(video_id.to_string()).or_default();
    stats.completions = stats.completions.saturating_add(1);
    let next = stats.completions;
    save_views_doc(keys_dir, &doc)?;
    Ok(next)
}

/// Записать счётчик просмотров значением (перенос при смене политики).
pub fn set_views(keys_dir: &Path, video_id: &str, count: u64) -> Result<(), StoreError> {
    let mut doc = load_views_doc(keys_dir)?;
    doc.videos.entry(video_id.to_string()).or_default().views = count;
    save_views_doc(keys_dir, &doc)
}

/// Записать счётчик досмотров значением (перенос при смене политики).
pub fn set_completions(keys_dir: &Path, video_id: &str, count: u64) -> Result<(), StoreError> {
    let mut doc = load_views_doc(keys_dir)?;
    doc.videos.entry(video_id.to_string()).or_default().completions = count;
    save_views_doc(keys_dir, &doc)
}

/// Суммарная локальная аналитика по переданным видео (без ПДн).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoTotals {
    pub views: u64,
    pub completions: u64,
}

/// Сложить счётчики просмотров и досмотров по списку видео.
pub fn totals_for(keys_dir: &Path, video_ids: &[String]) -> Result<VideoTotals, StoreError> {
    let doc = load_views_doc(keys_dir)?;
    let mut totals = VideoTotals::default();
    for id in video_ids {
        if let Some(stats) = doc.videos.get(id) {
            totals.views = totals.views.saturating_add(stats.views);
            totals.completions = totals.completions.saturating_add(stats.completions);
        }
    }
    Ok(totals)
}

pub fn remove_views(keys_dir: &Path, video_id: &str) -> Result<bool, StoreError> {
    let mut doc = load_views_doc(keys_dir)?;
    if doc.videos.remove(video_id).is_none() {
        return Ok(false);
    }
    save_views_doc(keys_dir, &doc)?;
    Ok(true)
}

pub fn save_locators(
    keys_dir: &Path,
    video_id: &str,
    locators: &[Locator],
) -> Result<(), StoreError> {
    let path = locators_path(keys_dir);
    let mut doc = if path.exists() {
        let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
        let doc: StoredLocators =
            serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
        if doc.v != STORE_VERSION {
            return Err(StoreError::UnsupportedVersion(doc.v));
        }
        doc
    } else {
        StoredLocators {
            v: STORE_VERSION,
            videos: BTreeMap::new(),
        }
    };
    doc.videos.insert(video_id.to_string(), locators.to_vec());
    let body = serde_json::to_vec(&doc).map_err(|e| StoreError::Json(e.to_string()))?;
    write_atomic(&path, &body)
}

pub fn locators_for(keys_dir: &Path, video_id: &str) -> Result<Vec<Locator>, StoreError> {
    let path = locators_path(keys_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let doc: StoredLocators =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if doc.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(doc.v));
    }
    Ok(doc.videos.get(video_id).cloned().unwrap_or_default())
}

/// Сбросить все locators (например, после смены хранилища видео):
/// фоновая репликация заново загрузит блобы в новое хранилище.
pub fn clear_locators(keys_dir: &Path) -> Result<usize, StoreError> {
    let path = locators_path(keys_dir);
    if !path.exists() {
        return Ok(0);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let doc: StoredLocators =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if doc.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(doc.v));
    }
    let cleared = doc.videos.len();
    let empty = StoredLocators {
        v: STORE_VERSION,
        videos: BTreeMap::new(),
    };
    let body = serde_json::to_vec(&empty).map_err(|e| StoreError::Json(e.to_string()))?;
    write_atomic(&path, &body)?;
    Ok(cleared)
}

pub fn remove_locators(keys_dir: &Path, video_id: &str) -> Result<bool, StoreError> {
    let path = locators_path(keys_dir);
    if !path.exists() {
        return Ok(false);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| StoreError::Io(e.to_string()))?;
    let mut doc: StoredLocators =
        serde_json::from_str(&text).map_err(|e| StoreError::Json(e.to_string()))?;
    if doc.v != STORE_VERSION {
        return Err(StoreError::UnsupportedVersion(doc.v));
    }
    let removed = doc.videos.remove(video_id).is_some();
    if removed {
        let body = serde_json::to_vec(&doc).map_err(|e| StoreError::Json(e.to_string()))?;
        write_atomic(&path, &body)?;
    }
    Ok(removed)
}

/// Удалить запись видео: манифест/гранты, локальные шифроблобы и locators.
/// Чужие скачанные копии это не затрагивает (E2E-граница).
pub fn delete_record(keys_dir: &Path, video_id: &str) -> Result<bool, StoreError> {
    let mut records = load_records(keys_dir)?;
    let Some(pos) = records.iter().position(|r| r.video_id == video_id) else {
        return Ok(false);
    };
    let record = records.remove(pos);
    write_records(keys_dir, &records)?;
    for id in manifest_blob_ids(&record) {
        if let Ok(path) = blob_path(keys_dir, &id) {
            let _ = std::fs::remove_file(path);
        }
    }
    let _ = remove_locators(keys_dir, video_id);
    let _ = remove_position(keys_dir, video_id);
    let _ = remove_views(keys_dir, video_id);
    let _ = remove_sku(keys_dir, video_id);
    let _ = remove_replica(keys_dir, video_id);
    let _ = remove_replica_offer(keys_dir, video_id);
    let _ = remove_reports_for(keys_dir, video_id);
    let grant_ids: Vec<String> = record.grants.iter().map(|g| g.grant.grant_id.clone()).collect();
    let _ = remove_grant_recipients(keys_dir, &grant_ids);
    Ok(true)
}

/// Сменить политику локального видео: пересобранный манифест получает новый
/// `video_id`, запись заменяется (старые гранты и ссылки инвалидируются),
/// шифроблобы остаются на диске, locators переносятся на новое имя.
/// Получательские записи (`received`) менять политику не может.
pub fn rotate_policy_record(
    keys_dir: &Path,
    old_video_id: &str,
    new_manifest: SignedManifest,
    new_policy: VideoPolicy,
) -> Result<VideoRecord, StoreError> {
    let mut records = load_records(keys_dir)?;
    let old = records
        .iter()
        .find(|r| r.video_id == old_video_id)
        .cloned()
        .ok_or_else(|| StoreError::InvalidManifest("video not found".into()))?;
    if old.received {
        return Err(StoreError::InvalidManifest(
            "received video policy cannot be changed".into(),
        ));
    }
    if !verify_manifest(&new_manifest) {
        return Err(StoreError::InvalidManifest(
            "manifest signature is invalid".into(),
        ));
    }
    if new_manifest.manifest.policy_hash != new_policy.hash() {
        return Err(StoreError::InvalidManifest(
            "manifest policy hash does not match policy".into(),
        ));
    }
    let mut old_ids = manifest_blob_ids(&old);
    old_ids.sort();
    old_ids.dedup();
    let mut new_ids: Vec<String> = Vec::new();
    for r in &new_manifest.manifest.renditions {
        if let Some(b) = &r.blob_id {
            new_ids.push(b.to_hex());
        }
        if let Some(b) = &r.playlist_blob_id {
            new_ids.push(b.to_hex());
        }
        if let Some(b) = &r.init_blob_id {
            new_ids.push(b.to_hex());
        }
        for s in &r.segments {
            new_ids.push(s.blob_id.to_hex());
        }
    }
    new_ids.sort();
    new_ids.dedup();
    if old_ids != new_ids {
        return Err(StoreError::InvalidManifest(
            "policy update cannot change video blobs".into(),
        ));
    }
    let new_video_id = manifest_id(&new_manifest.manifest)
        .map_err(|e| StoreError::InvalidManifest(e.to_string()))?;
    let record = VideoRecord {
        v: STORE_VERSION,
        video_id: new_video_id.clone(),
        manifest: new_manifest,
        policy: new_policy,
        file_key_hex: old.file_key_hex.clone(),
        grants: Vec::new(),
        received: false,
        imported_at: old.imported_at,
    };
    let locators = locators_for(keys_dir, old_video_id)?;
    records.retain(|r| r.video_id != old_video_id && r.video_id != new_video_id);
    records.push(record.clone());
    write_records(keys_dir, &records)?;
    if new_video_id != old_video_id {
        save_locators(keys_dir, &new_video_id, &locators)?;
        let _ = remove_locators(keys_dir, old_video_id);
        // Просмотры — свойство контента, не политики: переносим на новый id.
        let old_views = views_for(keys_dir, old_video_id).unwrap_or(0);
        let old_completions = completions_for(keys_dir, old_video_id).unwrap_or(0);
        if old_views > 0 {
            let _ = set_views(keys_dir, &new_video_id, old_views);
        }
        if old_completions > 0 {
            let _ = set_completions(keys_dir, &new_video_id, old_completions);
        }
        let _ = remove_views(keys_dir, old_video_id);
    }
    Ok(record)
}

/// Все blob_id манифеста (playlist/init/segments/single) в детерминированном
/// порядке — для загрузки в хранилище и проверки locators.
pub fn manifest_blob_ids(record: &VideoRecord) -> Vec<String> {
    manifest_blob_ids_for(&record.manifest)
}

/// Все blob_id подписанного манифеста в детерминированном порядке.
pub fn manifest_blob_ids_for(manifest: &SignedManifest) -> Vec<String> {
    let mut out = Vec::new();
    for r in &manifest.manifest.renditions {
        if let Some(b) = &r.blob_id {
            out.push(b.to_hex());
        }
        if let Some(b) = &r.playlist_blob_id {
            out.push(b.to_hex());
        }
        if let Some(b) = &r.init_blob_id {
            out.push(b.to_hex());
        }
        for s in &r.segments {
            out.push(s.blob_id.to_hex());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Прочитать диапазон блоба из внешнего `BlobStore` по сохранённому locator
/// (если локального файла нет). Сначала пробует локальный файл — офлайн и
/// быстрее; затем тянет шифроблоб из хранилища и расшифровывает Range.
pub async fn open_video_range_store(
    keys_dir: &Path,
    store: &dyn BlobStore,
    video_id: &str,
    blob_id: &str,
    range: Range,
) -> Result<Option<OpenedVideoRange>, StoreError> {
    let Some(record) = load_record(keys_dir, video_id)? else {
        return Ok(None);
    };
    let parsed = BlobId::from_str(blob_id)
        .map_err(|_| StoreError::InvalidBlobId(blob_id.to_string()))?;
    let canonical = parsed.to_hex();
    if !blob_in_manifest(&record.manifest, &canonical) {
        return Err(StoreError::NotInManifest(canonical));
    }
    if read_blob(keys_dir, &canonical)?.is_some() {
        return open_video_range(keys_dir, video_id, blob_id, range);
    }
    let locators = locators_for(keys_dir, video_id)?;
    let Some(loc) = locators.into_iter().find(|l| l.blob_id.to_hex() == canonical) else {
        return Ok(None);
    };
    let mut reader = store.get(&loc, None).await.map_err(|e| match e {
        storage_api::StorageError::NotFound => StoreError::MissingBlob(canonical.clone()),
        other => StoreError::Io(other.to_string()),
    })?;
    use tokio::io::AsyncReadExt;
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .await
        .map_err(|e| StoreError::Io(e.to_string()))?;
    let key_vec = hex::decode(&record.file_key_hex).map_err(|_| StoreError::BadKey)?;
    let key: [u8; 32] = key_vec.try_into().map_err(|_| StoreError::BadKey)?;
    let header = social_media::parse_header(&bytes).map_err(|e| StoreError::Crypto(e.to_string()))?;
    let total = header.total;
    let start = range.start.min(total);
    let end = range.end.unwrap_or(total).min(total);
    let mime = blob_mime(&record.manifest, &canonical)
        .ok_or_else(|| StoreError::NotInManifest(canonical.clone()))?;
    let plain = social_media::decrypt_range(&bytes, &key, range)
        .map_err(|e| StoreError::Crypto(e.to_string()))?;
    Ok(Some(OpenedVideoRange {
        video_id: video_id.to_string(),
        blob_id: canonical,
        mime,
        size: total,
        start,
        end,
        bytes: plain,
    }))
}

/// Прочитать расшифрованный диапазон блоба видео. Блоб обязан принадлежать
/// манифесту записи; чужой blob_id — ошибка, отсутствующий файл — `None`.
pub fn open_video_range(
    keys_dir: &Path,
    video_id: &str,
    blob_id: &str,
    range: Range,
) -> Result<Option<OpenedVideoRange>, StoreError> {
    let Some(record) = load_record(keys_dir, video_id)? else {
        return Ok(None);
    };
    let parsed = BlobId::from_str(blob_id)
        .map_err(|_| StoreError::InvalidBlobId(blob_id.to_string()))?;
    let canonical = parsed.to_hex();
    if !blob_in_manifest(&record.manifest, &canonical) {
        return Err(StoreError::NotInManifest(canonical));
    }
    let Some(bytes) = read_blob(keys_dir, &canonical)? else {
        return Ok(None);
    };
    let key_vec = hex::decode(&record.file_key_hex).map_err(|_| StoreError::BadKey)?;
    let key: [u8; 32] = key_vec.try_into().map_err(|_| StoreError::BadKey)?;
    let header = social_media::parse_header(&bytes).map_err(|e| StoreError::Crypto(e.to_string()))?;
    let total = header.total;
    let start = range.start.min(total);
    let end = range.end.unwrap_or(total).min(total);
    if end < start {
        return Err(StoreError::Crypto("range end < start".into()));
    }
    let mime = blob_mime(&record.manifest, &canonical)
        .ok_or_else(|| StoreError::NotInManifest(canonical.clone()))?;
    let plain = social_media::decrypt_range(&bytes, &key, range)
        .map_err(|e| StoreError::Crypto(e.to_string()))?;
    Ok(Some(OpenedVideoRange {
        video_id: video_id.to_string(),
        blob_id: canonical,
        mime,
        size: total,
        start,
        end,
        bytes: plain,
    }))
}

pub const BACKUP_VERSION: u8 = 1;
pub const BACKUP_KIND: &str = "vault_video_metadata_backup";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoMetadataBackupV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub exported_at: u64,
    #[serde(default)]
    pub skus: Vec<VideoSkuV1>,
    #[serde(default)]
    pub replicas: Vec<ReplicaPermissionV1>,
    #[serde(default)]
    pub blocklist: BlockList,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BackupImportReport {
    pub skus: usize,
    pub replicas: usize,
    pub blocked_authors: usize,
    pub blocked_videos: usize,
}

/// Экспорт НЕ-секретных метаданных: SKU, разрешения реплик, blocklist.
/// Ключи, гранты, блобы и позиции в бэкап не входят.
pub fn export_metadata(keys_dir: &Path, now: u64) -> Result<String, StoreError> {
    let doc = VideoMetadataBackupV1 {
        v: BACKUP_VERSION,
        kind: BACKUP_KIND.into(),
        exported_at: now,
        skus: load_all_skus(keys_dir)?,
        replicas: load_all_replicas(keys_dir)?,
        blocklist: load_blocklist(keys_dir)?,
    };
    serde_json::to_string(&doc).map_err(|e| StoreError::Json(e.to_string()))
}

pub fn import_metadata(keys_dir: &Path, json: &str) -> Result<BackupImportReport, StoreError> {
    let doc: VideoMetadataBackupV1 =
        serde_json::from_str(json).map_err(|e| StoreError::Json(e.to_string()))?;
    if doc.v != BACKUP_VERSION || doc.kind != BACKUP_KIND {
        return Err(StoreError::UnsupportedVersion(doc.v));
    }
    let mut report = BackupImportReport::default();
    for sku in doc.skus {
        save_sku(keys_dir, &sku)?;
        report.skus += 1;
    }
    for replica in doc.replicas {
        save_replica(keys_dir, &replica)?;
        report.replicas += 1;
    }
    let mut list = load_blocklist(keys_dir)?;
    for a in doc.blocklist.authors {
        if list.block_author(&a) {
            report.blocked_authors += 1;
        }
    }
    for v in doc.blocklist.videos {
        if list.block_video(&v) {
            report.blocked_videos += 1;
        }
    }
    save_blocklist(keys_dir, &list)?;
    Ok(report)
}

