//! Тонкий FFI видео-эфиров (план `docs/design/video-streaming.md`, L4):
//! свои DTO и свой store `<keys_dir>/video-live/` (0600, каталог 0700).
//!
//! Решения о правах, ключах, подписях и форматах живут в `video-live`
//! (чистые правила); транспорт — в `video-live-net`. Здесь только:
//! - хранение своих эфиров (`lives.json`), грантов (`grants.json`),
//!   принятых эфиров (`inbox.json`) и блокировок (`blocked.json`);
//! - выдача/приём грантов через `video-live` (public/link/password);
//! - чтение `session` и расшифровка сегмента релея по запросу плеера
//!   (`sfera-live://.../live/<live_id>/<seq|init>`).
//!
//! Ключи (`root_key`) никогда не покидают Rust: в DTO их нет.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde::{Deserialize, Serialize};
use social_contacts::ContactBook;
use social_delivery::{RecipientKeyMaterial, SenderKeyMaterial};
use social_link::LinkedContact;
use social_model::Fingerprint;
use social_paid::ChannelBook;
use video_live::{
    check_grant, clamp_dvr_seconds, compose_grant, compose_manifest, decode_root_key,
    epoch_for_seq, evaluate, generate_link_secret, generate_root_key_hex, link_id,
    live_id as manifest_live_id, open_segment_at, relay_quota_bytes, replica_blob_ok,
    sign_report,
    unlock_grant_key, verify_grant, verify_manifest, verify_report, wrap_key_link,
    wrap_key_password, wrap_key_pq, wrap_key_public, GrantSubjectKind, KeyWrap, LiveConstraints,
    LiveDeny, LiveError, LivePolicy, LiveRendition, LiveVisibility, ViewerContext,
    DEFAULT_EPOCH_SEGMENTS, DEFAULT_SEGMENT_MS, MAX_DVR_SECONDS,
};
pub use video_live::{LiveReportReason, LiveReportV1, SignedLiveGrant, SignedLiveManifest};
use video_live_net::{
    fetch_from_peers, start_bridge_server, BridgeServer, LiveNet, LiveNetConfig, LiveNetError,
    PeerEndpoint,
};
use video_live_pipeline::{
    open_init, run_segmenter, seal_init_at, seal_media_at, write_index, LiveIndex, LiveSource,
    LocalRecorder, SegmenterConfig, LIVE_INDEX_VERSION,
};

use crate::{check, CommandError, API_VERSION};

pub const LIVE_DIR: &str = "video-live";
/// Схема WebView для сегментов эфира: `sfera-live://localhost/live/<live_id>/<seq|init>`.
pub const LIVE_SCHEME: &str = "sfera-live";
/// Адрес релея по умолчанию для эфиров (переопределяется `relay_url` в запросе).
pub const DEFAULT_RELAY_URL: &str = "https://vault-msg.ru";
const LIVES_FILE: &str = "lives.json";
const GRANTS_FILE: &str = "grants.json";
const INBOX_FILE: &str = "inbox.json";
const BLOCKED_FILE: &str = "blocked.json";
const COMPLAINTS_FILE: &str = "complaints.json";
const PUBLISH_DIR: &str = "publish";
const RECORDING_FILE: &str = "recording.mp4";
const REPLICA_DIR: &str = "replica";
const PEERS_FILE: &str = "peers.json";
const MAX_BRIDGE_PEERS: usize = 8;
const DEFAULT_BRIDGE_BIND: &str = "127.0.0.1:0";
static BRIDGE: Mutex<Option<BridgeServer>> = Mutex::new(None);
const STORE_VERSION: u8 = 1;
const DEFAULT_DVR_SECONDS: u32 = 120;
const DEFAULT_RELAY_STORE_ID: &str = "relay";
const DEFAULT_CODEC: &str = "avc1.42E01F+mp4a.40.2";

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn live_err(e: LiveError) -> CommandError {
    CommandError::input(format!("live: {e}"))
}

fn net_err(e: LiveNetError) -> CommandError {
    CommandError::new("transport", format!("live relay: {e}"))
}

fn store_dir(keys_dir: &Path) -> PathBuf {
    keys_dir.join(LIVE_DIR)
}

fn ensure_private_dir(dir: &Path) -> Result<(), CommandError> {
    std::fs::create_dir_all(dir)
        .map_err(|e| CommandError::backend(format!("video-live dir: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<(), CommandError> {
    let parent = path
        .parent()
        .ok_or_else(|| CommandError::backend("video-live path has no parent"))?;
    ensure_private_dir(parent)?;
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|e| CommandError::backend(format!("video-live json: {e}")))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let tmp = parent.join(format!(
        ".{name}.tmp-{}-{}",
        std::process::id(),
        TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| CommandError::backend(format!("video-live tmp: {e}")))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
        f.write_all(&bytes)
            .and_then(|_| f.sync_all())
            .map_err(|e| CommandError::backend(format!("video-live write: {e}")))?;
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        CommandError::backend(format!("video-live rename: {e}"))
    })
}

fn load_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> Result<T, CommandError> {
    if !path.exists() {
        return Ok(T::default());
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| CommandError::backend(format!("video-live read: {e}")))?;
    serde_json::from_str(&text)
        .map_err(|e| CommandError::input(format!("video-live store is corrupt: {e}")))
}

fn default_v() -> u8 {
    STORE_VERSION
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredLive {
    live_id: String,
    owner_fp: String,
    manifest: SignedLiveManifest,
    root_key_hex: String,
    state: String,
    started_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ended_at_ms: Option<u64>,
    #[serde(default)]
    last_seq: Option<u64>,
    recording: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    init_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relay_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    publish_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct LivesFile {
    #[serde(default = "default_v")]
    v: u8,
    #[serde(default)]
    lives: Vec<StoredLive>,
}

impl Default for LivesFile {
    fn default() -> Self {
        Self {
            v: STORE_VERSION,
            lives: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredGrant {
    live_id: String,
    grant: SignedLiveGrant,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link_secret_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    link_id: Option<String>,
    created_at_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct GrantsFile {
    #[serde(default = "default_v")]
    v: u8,
    #[serde(default)]
    grants: Vec<StoredGrant>,
}

impl Default for GrantsFile {
    fn default() -> Self {
        Self {
            v: STORE_VERSION,
            grants: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct JoinedLive {
    live_id: String,
    owner_fp: String,
    manifest: SignedLiveManifest,
    grant: SignedLiveGrant,
    root_key_hex: String,
    joined_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    init_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relay_url: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct InboxFile {
    #[serde(default = "default_v")]
    v: u8,
    #[serde(default)]
    lives: Vec<JoinedLive>,
}

impl Default for InboxFile {
    fn default() -> Self {
        Self {
            v: STORE_VERSION,
            lives: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct BlockedFile {
    #[serde(default = "default_v")]
    v: u8,
    #[serde(default)]
    lives: Vec<String>,
    #[serde(default)]
    owners: Vec<String>,
}

impl Default for BlockedFile {
    fn default() -> Self {
        Self {
            v: STORE_VERSION,
            lives: Vec::new(),
            owners: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ComplaintsFile {
    #[serde(default = "default_v")]
    v: u8,
    #[serde(default)]
    reports: Vec<LiveReportV1>,
}

impl Default for ComplaintsFile {
    fn default() -> Self {
        Self {
            v: STORE_VERSION,
            reports: Vec::new(),
        }
    }
}

fn load_complaints(keys_dir: &Path) -> Result<ComplaintsFile, CommandError> {
    let file: ComplaintsFile = load_json(&store_dir(keys_dir).join(COMPLAINTS_FILE))?;
    if file.v != STORE_VERSION {
        return Err(CommandError::input(format!(
            "unsupported video-live complaints version {}",
            file.v
        )));
    }
    Ok(file)
}

fn load_lives(keys_dir: &Path) -> Result<LivesFile, CommandError> {
    let file: LivesFile = load_json(&store_dir(keys_dir).join(LIVES_FILE))?;
    if file.v != STORE_VERSION {
        return Err(CommandError::input(format!(
            "unsupported video-live store version {}",
            file.v
        )));
    }
    Ok(file)
}

fn load_grants(keys_dir: &Path) -> Result<GrantsFile, CommandError> {
    let file: GrantsFile = load_json(&store_dir(keys_dir).join(GRANTS_FILE))?;
    if file.v != STORE_VERSION {
        return Err(CommandError::input(format!(
            "unsupported video-live grants version {}",
            file.v
        )));
    }
    Ok(file)
}

fn load_inbox(keys_dir: &Path) -> Result<InboxFile, CommandError> {
    let file: InboxFile = load_json(&store_dir(keys_dir).join(INBOX_FILE))?;
    if file.v != STORE_VERSION {
        return Err(CommandError::input(format!(
            "unsupported video-live inbox version {}",
            file.v
        )));
    }
    Ok(file)
}

fn load_blocked(keys_dir: &Path) -> Result<BlockedFile, CommandError> {
    let file: BlockedFile = load_json(&store_dir(keys_dir).join(BLOCKED_FILE))?;
    if file.v != STORE_VERSION {
        return Err(CommandError::input(format!(
            "unsupported video-live blocked version {}",
            file.v
        )));
    }
    Ok(file)
}

// ─────────────────────────── DTO ───────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveStartRequest {
    pub v: u8,
    pub title: String,
    pub now: u64,
    pub visibility: LiveVisibility,
    #[serde(default)]
    pub segment_ms: Option<u32>,
    #[serde(default)]
    pub epoch_segments: Option<u32>,
    #[serde(default)]
    pub password_required: Option<bool>,
    #[serde(default)]
    pub dvr_seconds: Option<u32>,
    #[serde(default)]
    pub selected: Vec<String>,
    #[serde(default)]
    pub subscribers_channel: Option<String>,
    #[serde(default)]
    pub recording: Option<bool>,
    #[serde(default)]
    pub relay_store_id: Option<String>,
    #[serde(default)]
    pub rendition: Option<LiveRendition>,
    #[serde(default)]
    pub init_base64: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveStartDto {
    pub v: u8,
    pub live_id: String,
    pub manifest: SignedLiveManifest,
    pub segment_ms: u32,
    pub epoch_segments: u32,
    pub dvr_seconds: u32,
    /// Квота релея на эфир по тарифу (байты): бесплатный/Pro.
    #[serde(default)]
    pub relay_quota_bytes: u64,
    pub recording: bool,
    pub state: String,
    pub started_at_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveStopRequest {
    pub v: u8,
    pub live_id: String,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveStopDto {
    pub v: u8,
    pub live_id: String,
    pub state: String,
    pub ended_at_ms: u64,
    pub recording: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveStateDto {
    pub v: u8,
    pub live_id: String,
    pub title: String,
    pub owner_fp: String,
    pub state: String,
    pub started_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at_ms: Option<u64>,
    pub segment_ms: u32,
    pub epoch_segments: u32,
    pub dvr_seconds: u32,
    pub recording: bool,
    #[serde(default)]
    pub latest_seq: Option<u64>,
    #[serde(default)]
    pub publishing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publish_error: Option<String>,
    /// Есть локальная запись `recording.mp4` (готова к публикации в VOD).
    #[serde(default)]
    pub has_recording: bool,
    pub manifest: SignedLiveManifest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveGrantRequest {
    pub v: u8,
    pub live_id: String,
    pub subject_kind: GrantSubjectKind,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub expires_at: Option<u64>,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveGrantDto {
    pub v: u8,
    pub live_id: String,
    pub grant: SignedLiveGrant,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_secret_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveJoinRequest {
    pub v: u8,
    pub manifest: SignedLiveManifest,
    pub grant: SignedLiveGrant,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub link_secret_hex: Option<String>,
    #[serde(default)]
    pub init_base64: Option<String>,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveJoinedDto {
    pub v: u8,
    pub live_id: String,
    pub title: String,
    pub owner_fp: String,
    pub state: String,
    pub segment_ms: u32,
    pub epoch_segments: u32,
    pub dvr_seconds: u32,
    pub recording: bool,
    pub joined_at_ms: u64,
    pub has_init: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveBlockRequest {
    pub v: u8,
    pub live_id: String,
    pub blocked: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveBlockDto {
    pub v: u8,
    pub live_id: String,
    pub blocked: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveWatchRequest {
    pub v: u8,
    pub live_id: String,
    pub relay_url: String,
    #[serde(default)]
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct VideoLiveSegmentDto {
    pub seq: u64,
    pub size: u64,
    pub uploaded_at_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveWatchDto {
    pub v: u8,
    pub live_id: String,
    pub segments: Vec<VideoLiveSegmentDto>,
    #[serde(default)]
    pub latest_seq: Option<u64>,
    pub ttl_ms: u64,
}

/// Флаги зрителя, которые FFI вычисляет по книгам Rust (контакты/подписки).
#[derive(Clone, Debug, Default)]
pub struct ViewerFlags {
    pub is_contact: bool,
    pub subscribed_channels: Vec<String>,
    pub has_entitlement: bool,
}

// ─────────────────────────── операции ───────────────────────────

/// Запустить эфир: подписать манифест, вывести `live_id`, сохранить корневой
/// ключ в Rust-only store. В DTO ключей нет.
pub fn start_at(
    keys_dir: &Path,
    seed_hex: &str,
    owner_fp: &str,
    req: VideoLiveStartRequest,
) -> Result<VideoLiveStartDto, CommandError> {
    start_with_plan_at(keys_dir, seed_hex, owner_fp, false, req)
}

/// Старт эфира с учётом тарифа: бесплатному DVR-окно урезается до
/// `FREE_DVR_SECONDS`, Pro — до `MAX_DVR_SECONDS`; квота релея — по тарифу.
pub fn start_with_plan_at(
    keys_dir: &Path,
    seed_hex: &str,
    owner_fp: &str,
    pro: bool,
    req: VideoLiveStartRequest,
) -> Result<VideoLiveStartDto, CommandError> {
    check(req.v)?;
    let segment_ms = req.segment_ms.unwrap_or(DEFAULT_SEGMENT_MS);
    let epoch_segments = req.epoch_segments.unwrap_or(DEFAULT_EPOCH_SEGMENTS);
    let requested_dvr = req.dvr_seconds.unwrap_or(DEFAULT_DVR_SECONDS);
    if requested_dvr > MAX_DVR_SECONDS {
        return Err(CommandError::input(format!(
            "dvr_seconds {requested_dvr} exceeds {MAX_DVR_SECONDS}"
        )));
    }
    let dvr_seconds = clamp_dvr_seconds(requested_dvr, pro);
    let recording = req.recording.unwrap_or(true);
    let relay_store_id = req
        .relay_store_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_RELAY_STORE_ID.to_string());
    let rendition = req.rendition.unwrap_or_else(|| LiveRendition {
        name: "src".into(),
        codec: DEFAULT_CODEC.into(),
        width: 640,
        height: 360,
        bitrate_bps: 800_000,
    });
    let password_required = req
        .password_required
        .unwrap_or(matches!(req.visibility, LiveVisibility::Password));
    let policy = LivePolicy {
        visibility: req.visibility,
        constraints: LiveConstraints {
            password: password_required,
            paid: matches!(req.visibility, LiveVisibility::Entitlement),
            expires_at: None,
        },
        dvr_seconds,
        selected: req.selected,
        subscribers_channel: req.subscribers_channel,
    };
    let ts = (req.now / 1000).max(1);
    let signed = compose_manifest(
        seed_hex,
        ts,
        req.title,
        segment_ms,
        epoch_segments,
        policy,
        vec![rendition],
        recording,
        relay_store_id,
    )
    .map_err(live_err)?;
    let live_id = manifest_live_id(&signed.manifest).map_err(live_err)?;
    let root_key_hex = generate_root_key_hex();

    let mut file = load_lives(keys_dir)?;
    if file.lives.iter().any(|l| l.live_id == live_id) {
        return Err(CommandError::input("live already exists"));
    }
    file.lives.push(StoredLive {
        live_id: live_id.clone(),
        owner_fp: owner_fp.to_string(),
        manifest: signed.clone(),
        root_key_hex,
        state: "live".into(),
        started_at_ms: req.now,
        ended_at_ms: None,
        last_seq: None,
        recording,
        init_base64: req.init_base64,
        relay_url: None,
        publish_error: None,
    });
    save_json(&store_dir(keys_dir).join(LIVES_FILE), &file)?;
    Ok(VideoLiveStartDto {
        v: API_VERSION,
        live_id,
        manifest: signed,
        segment_ms,
        epoch_segments,
        dvr_seconds,
        relay_quota_bytes: relay_quota_bytes(pro),
        recording,
        state: "live".into(),
        started_at_ms: req.now,
    })
}

/// Остановить свой эфир: состояние `ended`, время конца.
pub fn stop_at(
    keys_dir: &Path,
    owner_fp: &str,
    req: VideoLiveStopRequest,
) -> Result<VideoLiveStopDto, CommandError> {
    check(req.v)?;
    let mut file = load_lives(keys_dir)?;
    let live = file
        .lives
        .iter_mut()
        .find(|l| l.live_id == req.live_id)
        .ok_or_else(|| CommandError::input("live not found"))?;
    if live.owner_fp != owner_fp {
        return Err(CommandError::input("only the owner can stop the live"));
    }
    if live.state == "ended" {
        return Err(CommandError::input("live already ended"));
    }
    if let Some(flag) = stop_flag_for(&req.live_id) {
        flag.store(true, Ordering::SeqCst);
    }
    live.publish_error = None;
    live.state = "ended".into();
    live.ended_at_ms = Some(req.now);
    let dto = VideoLiveStopDto {
        v: API_VERSION,
        live_id: live.live_id.clone(),
        state: live.state.clone(),
        ended_at_ms: req.now,
        recording: live.recording,
    };
    save_json(&store_dir(keys_dir).join(LIVES_FILE), &file)?;
    Ok(dto)
}

/// Свои эфиры (сначала свежие).
pub fn state_at(keys_dir: &Path, owner_fp: &str) -> Result<Vec<VideoLiveStateDto>, CommandError> {
    let file = load_lives(keys_dir)?;
    let mut out: Vec<VideoLiveStateDto> = file
        .lives
        .into_iter()
        .filter(|l| l.owner_fp == owner_fp)
        .map(|l| VideoLiveStateDto {
            v: API_VERSION,
            live_id: l.live_id.clone(),
            title: l.manifest.manifest.title.clone(),
            owner_fp: l.owner_fp.clone(),
            state: l.state,
            started_at_ms: l.started_at_ms,
            ended_at_ms: l.ended_at_ms,
            segment_ms: l.manifest.manifest.segment_ms,
            epoch_segments: l.manifest.manifest.epoch_segments,
            dvr_seconds: l.manifest.manifest.policy.dvr_seconds,
            recording: l.recording,
            latest_seq: l.last_seq,
            publishing: is_publishing(&l.live_id),
            publish_error: l.publish_error.clone(),
            has_recording: has_recording_at(keys_dir, &l.live_id),
            manifest: l.manifest.clone(),
        })
        .collect();
    out.sort_by(|a, b| b.started_at_ms.cmp(&a.started_at_ms));
    Ok(out)
}

/// Манифест эфира из своего store или inbox.
pub fn manifest_at(keys_dir: &Path, live_id: &str) -> Result<SignedLiveManifest, CommandError> {
    let lives = load_lives(keys_dir)?;
    if let Some(l) = lives.lives.iter().find(|l| l.live_id == live_id) {
        return Ok(l.manifest.clone());
    }
    let inbox = load_inbox(keys_dir)?;
    inbox
        .lives
        .into_iter()
        .find(|l| l.live_id == live_id)
        .map(|l| l.manifest)
        .ok_or_else(|| CommandError::input("live not found"))
}

/// Выдать грант на свой эфир: public / link / password.
pub fn grant_at(
    keys_dir: &Path,
    seed_hex: &str,
    owner_fp: &str,
    req: VideoLiveGrantRequest,
) -> Result<VideoLiveGrantDto, CommandError> {
    check(req.v)?;
    let lives = load_lives(keys_dir)?;
    let live = lives
        .lives
        .iter()
        .find(|l| l.live_id == req.live_id)
        .ok_or_else(|| CommandError::input("live not found"))?;
    if live.owner_fp != owner_fp {
        return Err(CommandError::input("only the owner can issue live grants"));
    }
    let key_gen = 1u32;
    let grant_id = format!("live:{}", &generate_link_secret()[..24]);
    let (subject_kind, subject, key_wrap, secret, link) = match req.subject_kind {
        GrantSubjectKind::Public => {
            let wrap = wrap_key_public(&live.root_key_hex).map_err(live_err)?;
            (GrantSubjectKind::Public, String::new(), wrap, None, None)
        }
        GrantSubjectKind::Link => {
            let secret = generate_link_secret();
            let lid = link_id(&secret).map_err(live_err)?;
            let wrap = wrap_key_link(&live.root_key_hex, &secret, &req.live_id, key_gen)
                .map_err(live_err)?;
            (
                GrantSubjectKind::Link,
                lid.clone(),
                wrap,
                Some(secret),
                Some(lid),
            )
        }
        GrantSubjectKind::Password => {
            let password = req
                .password
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .ok_or_else(|| CommandError::input("password is required for password grant"))?;
            let wrap = wrap_key_password(&live.root_key_hex, password, &req.live_id, key_gen)
                .map_err(live_err)?;
            (GrantSubjectKind::Password, String::new(), wrap, None, None)
        }
        GrantSubjectKind::Fingerprint | GrantSubjectKind::Entitlement => {
            return Err(CommandError::input(
                "addressed PQ/entitlement grants: use video_live_grant_addressed",
            ));
        }
    };
    let expires_at = req.expires_at.filter(|e| *e > req.now);
    let signed = compose_grant(
        seed_hex,
        grant_id,
        &req.live_id,
        key_gen,
        subject_kind,
        subject,
        req.now,
        expires_at,
        key_wrap,
    )
    .map_err(live_err)?;
    let mut grants = load_grants(keys_dir)?;
    grants.grants.push(StoredGrant {
        live_id: req.live_id.clone(),
        grant: signed.clone(),
        link_secret_hex: secret.clone(),
        link_id: link.clone(),
        created_at_ms: req.now,
    });
    save_json(&store_dir(keys_dir).join(GRANTS_FILE), &grants)?;
    let url = secret
        .as_ref()
        .map(|s| format!("sfera://live/{}#{}", req.live_id, s));
    Ok(VideoLiveGrantDto {
        v: API_VERSION,
        live_id: req.live_id,
        grant: signed,
        link_secret_hex: secret,
        link_id: link,
        url,
    })
}

/// Принять эфир (грант + манифест): проверить подпись/права, развернуть
/// корневой ключ, сохранить в inbox. Ключ остаётся в Rust.
#[allow(clippy::too_many_arguments)]
pub fn join_at(
    keys_dir: &Path,
    viewer_fp: &str,
    flags: &ViewerFlags,
    req: VideoLiveJoinRequest,
) -> Result<VideoLiveJoinedDto, CommandError> {
    join_with_keys(keys_dir, viewer_fp, flags, None, req)
}

/// Как `join_at`, но умеет развернуть PQ-hybrid грант (`Fingerprint`/
/// `Entitlement`) приватными ключами получателя (Rust-side, из
/// `EncryptionIdentity`). Ключи не покидают этот вызов.
pub fn join_with_keys(
    keys_dir: &Path,
    viewer_fp: &str,
    flags: &ViewerFlags,
    viewer_keys: Option<(&str, &str)>,
    req: VideoLiveJoinRequest,
) -> Result<VideoLiveJoinedDto, CommandError> {
    check(req.v)?;
    if !verify_manifest(&req.manifest) {
        return Err(CommandError::input("live manifest signature is invalid"));
    }
    if !verify_grant(&req.grant) {
        return Err(CommandError::input("live grant signature is invalid"));
    }
    let live_id = manifest_live_id(&req.manifest.manifest).map_err(live_err)?;
    check_grant(&req.grant, &live_id, req.now).map_err(live_err)?;
    let manifest = &req.manifest.manifest;
    let owner_fp = manifest.issuer.fp.as_str().to_string();

    let blocked = load_blocked(keys_dir)?;
    if blocked.lives.iter().any(|l| l == &live_id) || blocked.owners.iter().any(|o| o == &owner_fp)
    {
        return Err(CommandError::input("live is blocked"));
    }

    // Права: пароль/ссылка/PQ-грант подтверждаются попыткой развернуть ключ.
    let grant_kind = req.grant.grant.subject_kind;
    if grant_kind == GrantSubjectKind::Fingerprint && req.grant.grant.subject.as_str() != viewer_fp
    {
        return Err(CommandError::input("grant is addressed to another viewer"));
    }
    if grant_kind == GrantSubjectKind::Entitlement && req.grant.grant.subject.trim().is_empty() {
        return Err(CommandError::input("entitlement grant has no subject"));
    }
    let (recipient_x, recipient_pq) = match viewer_keys {
        Some((x, pq)) => (Some(x), Some(pq)),
        None => (None, None),
    };
    let unlocked = unlock_grant_key(
        &req.grant,
        &live_id,
        req.now,
        req.password.as_deref(),
        req.link_secret_hex.as_deref(),
        recipient_x,
        recipient_pq,
    );
    if matches!(req.grant.grant.key_wrap, KeyWrap::PqHybrid { .. })
        && (recipient_x.is_none() || recipient_pq.is_none())
    {
        return Err(CommandError::input(
            "addressed grant: recipient keys are required",
        ));
    }
    let password_ok =
        matches!(req.grant.grant.key_wrap, KeyWrap::Password { .. }) && unlocked.is_ok();
    let has_link = matches!(req.grant.grant.key_wrap, KeyWrap::LinkHkdf { .. }) && unlocked.is_ok();
    let has_entitlement =
        flags.has_entitlement || (grant_kind == GrantSubjectKind::Entitlement && unlocked.is_ok());
    let is_owner = req.manifest.manifest.issuer.fp.as_str() == viewer_fp;
    let ctx = ViewerContext {
        viewer_fp: Some(viewer_fp.to_string()),
        is_owner,
        is_contact: flags.is_contact,
        subscribed_channels: flags.subscribed_channels.clone(),
        has_entitlement,
        has_link,
        password_ok,
        blocked: false,
        now: req.now,
    };
    if let Err(deny) = evaluate(&manifest.policy, &ctx) {
        let reason = match deny {
            LiveDeny::Blocked => "blocked",
            LiveDeny::Expired => "expired",
            LiveDeny::PaymentRequired => "payment required",
            LiveDeny::LinkRequired => "link required",
            LiveDeny::PasswordRequired => "password required",
            LiveDeny::ContactsOnly => "contacts only",
            LiveDeny::SelectedOnly => "selected only",
            LiveDeny::SubscribersOnly => "subscribers only",
            LiveDeny::EntitlementRequired => "entitlement required",
            LiveDeny::Private => "private",
        };
        return Err(CommandError::input(format!("access denied: {reason}")));
    }
    let root_key = match unlocked {
        Ok(k) => k,
        Err(e) => return Err(CommandError::input(format!("access denied: {e}"))),
    };
    let root_key_hex = hex::encode(root_key);

    let mut inbox = load_inbox(keys_dir)?;
    if let Some(existing) = inbox.lives.iter_mut().find(|l| l.live_id == live_id) {
        existing.manifest = req.manifest.clone();
        existing.grant = req.grant.clone();
        existing.root_key_hex = root_key_hex;
        existing.joined_at_ms = req.now;
        if req.init_base64.is_some() {
            existing.init_base64 = req.init_base64.clone();
        }
    } else {
        inbox.lives.push(JoinedLive {
            live_id: live_id.clone(),
            owner_fp: owner_fp.clone(),
            manifest: req.manifest.clone(),
            grant: req.grant.clone(),
            root_key_hex,
            joined_at_ms: req.now,
            init_base64: req.init_base64.clone(),
            relay_url: None,
        });
    }
    save_json(&store_dir(keys_dir).join(INBOX_FILE), &inbox)?;
    Ok(VideoLiveJoinedDto {
        v: API_VERSION,
        live_id,
        title: req.manifest.manifest.title.clone(),
        owner_fp,
        state: "joined".into(),
        segment_ms: req.manifest.manifest.segment_ms,
        epoch_segments: req.manifest.manifest.epoch_segments,
        dvr_seconds: req.manifest.manifest.policy.dvr_seconds,
        recording: req.manifest.manifest.recording,
        joined_at_ms: req.now,
        has_init: req
            .init_base64
            .as_deref()
            .map(|s| !s.is_empty())
            .unwrap_or(false),
    })
}

/// Принятые эфиры (из inbox), заблокированные скрываются.
pub fn list_at(keys_dir: &Path) -> Result<Vec<VideoLiveJoinedDto>, CommandError> {
    let inbox = load_inbox(keys_dir)?;
    let blocked = load_blocked(keys_dir)?;
    let mut out: Vec<VideoLiveJoinedDto> = inbox
        .lives
        .into_iter()
        .filter(|l| {
            !blocked.lives.iter().any(|b| b == &l.live_id)
                && !blocked.owners.iter().any(|b| b == &l.owner_fp)
        })
        .map(|l| VideoLiveJoinedDto {
            v: API_VERSION,
            live_id: l.live_id,
            title: l.manifest.manifest.title.clone(),
            owner_fp: l.owner_fp,
            state: "joined".into(),
            segment_ms: l.manifest.manifest.segment_ms,
            epoch_segments: l.manifest.manifest.epoch_segments,
            dvr_seconds: l.manifest.manifest.policy.dvr_seconds,
            recording: l.manifest.manifest.recording,
            joined_at_ms: l.joined_at_ms,
            has_init: l
                .init_base64
                .as_deref()
                .map(|s| !s.is_empty())
                .unwrap_or(false),
        })
        .collect();
    out.sort_by(|a, b| b.joined_at_ms.cmp(&a.joined_at_ms));
    Ok(out)
}

/// Заблокировать/разблокировать принятый эфир (или владельца).
pub fn block_at(
    keys_dir: &Path,
    req: VideoLiveBlockRequest,
) -> Result<VideoLiveBlockDto, CommandError> {
    check(req.v)?;
    let inbox = load_inbox(keys_dir)?;
    if !inbox.lives.iter().any(|l| l.live_id == req.live_id) {
        return Err(CommandError::input("live not in inbox"));
    }
    let mut blocked = load_blocked(keys_dir)?;
    if req.blocked {
        if !blocked.lives.iter().any(|l| l == &req.live_id) {
            blocked.lives.push(req.live_id.clone());
        }
    } else {
        blocked.lives.retain(|l| l != &req.live_id);
    }
    save_json(&store_dir(keys_dir).join(BLOCKED_FILE), &blocked)?;
    Ok(VideoLiveBlockDto {
        v: API_VERSION,
        live_id: req.live_id,
        blocked: req.blocked,
    })
}

fn live_meta(
    keys_dir: &Path,
    live_id: &str,
) -> Result<(SignedLiveManifest, [u8; 32], Option<String>), CommandError> {
    let lives = load_lives(keys_dir)?;
    if let Some(l) = lives.lives.iter().find(|l| l.live_id == live_id) {
        let key = decode_root_key(&l.root_key_hex).map_err(live_err)?;
        return Ok((l.manifest.clone(), key, l.relay_url.clone()));
    }
    let inbox = load_inbox(keys_dir)?;
    if let Some(l) = inbox.lives.iter().find(|l| l.live_id == live_id) {
        let key = decode_root_key(&l.root_key_hex).map_err(live_err)?;
        return Ok((l.manifest.clone(), key, l.relay_url.clone()));
    }
    Err(CommandError::input("live not found"))
}

/// Запомнить адрес релея, которым пользуется плеер этого эфира.
pub fn remember_relay_url(keys_dir: &Path, live_id: &str, url: &str) -> Result<(), CommandError> {
    let url = url.trim();
    if url.is_empty() {
        return Ok(());
    }
    let mut lives = load_lives(keys_dir)?;
    if let Some(l) = lives.lives.iter_mut().find(|l| l.live_id == live_id) {
        if l.relay_url.as_deref() != Some(url) {
            l.relay_url = Some(url.to_string());
            save_json(&store_dir(keys_dir).join(LIVES_FILE), &lives)?;
        }
        return Ok(());
    }
    let mut inbox = load_inbox(keys_dir)?;
    if let Some(l) = inbox.lives.iter_mut().find(|l| l.live_id == live_id) {
        if l.relay_url.as_deref() != Some(url) {
            l.relay_url = Some(url.to_string());
            save_json(&store_dir(keys_dir).join(INBOX_FILE), &inbox)?;
        }
    }
    Ok(())
}

/// Листинг сессии эфира на релее по `watch`-тикету (read-токен — из лицензии).
pub async fn watch_at(
    keys_dir: &Path,
    relay_url: &str,
    token: &str,
    req: VideoLiveWatchRequest,
) -> Result<VideoLiveWatchDto, CommandError> {
    check(req.v)?;
    let (_manifest, _key, _relay) = live_meta(keys_dir, &req.live_id)?;
    remember_relay_url(keys_dir, &req.live_id, relay_url)?;
    let net = LiveNet::new(
        LiveNetConfig::new(relay_url, token, &req.live_id)
            .with_retries(1)
            .with_timeout_ms(8_000),
    )
    .map_err(net_err)?;
    let watch = net.ticket_watch().await.map_err(net_err)?;
    let info = net.session(&watch).await.map_err(net_err)?;
    Ok(VideoLiveWatchDto {
        v: API_VERSION,
        live_id: req.live_id,
        segments: info
            .segments
            .into_iter()
            .map(|s| VideoLiveSegmentDto {
                seq: s.seq,
                size: s.size,
                uploaded_at_ms: s.uploaded_at_ms,
            })
            .collect(),
        latest_seq: info.latest_seq,
        ttl_ms: info.ttl_ms,
    })
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ReplicaIndex {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    init: Option<String>,
    #[serde(default)]
    segments: BTreeMap<u64, String>,
}

fn replica_live_dir(keys_dir: &Path, live_id: &str) -> PathBuf {
    store_dir(keys_dir).join(REPLICA_DIR).join(live_id)
}

fn replica_blob_path(keys_dir: &Path, live_id: &str, blob_id: &str) -> PathBuf {
    replica_live_dir(keys_dir, live_id)
        .join("blobs")
        .join(blob_id)
}

fn replica_index_path(keys_dir: &Path, live_id: &str) -> PathBuf {
    replica_live_dir(keys_dir, live_id).join("index.json")
}

fn load_replica_index(keys_dir: &Path, live_id: &str) -> ReplicaIndex {
    std::fs::read_to_string(replica_index_path(keys_dir, live_id))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save_replica_index(keys_dir: &Path, live_id: &str, index: &ReplicaIndex) -> Result<(), CommandError> {
    save_json(&replica_index_path(keys_dir, live_id), index)
}

/// Контекст гранта: кешировать/отдавать шифротекст можно только для эфира,
/// который есть у зрителя в inbox (вход по гранту) или это его собственный.
fn replica_context_at(keys_dir: &Path, live_id: &str) -> Result<(), CommandError> {
    if load_lives(keys_dir)?.lives.iter().any(|l| l.live_id == live_id) {
        return Ok(());
    }
    if load_inbox(keys_dir)?.lives.iter().any(|l| l.live_id == live_id) {
        return Ok(());
    }
    Err(CommandError::input(
        "live is not in own store or joined inbox",
    ))
}

/// Прочитать блоб из локального кеша реплики; битый/подменённый файл
/// удаляется и не отдаётся (SHA-256 == blob_id проверяется при каждом чтении).
fn replica_read_blob(keys_dir: &Path, live_id: &str, blob_id: &str) -> Option<Vec<u8>> {
    let path = replica_blob_path(keys_dir, live_id, blob_id);
    let bytes = std::fs::read(&path).ok()?;
    if !replica_blob_ok(blob_id, &bytes) {
        let _ = std::fs::remove_file(&path);
        return None;
    }
    Some(bytes)
}

fn replica_write_blob(
    keys_dir: &Path,
    live_id: &str,
    blob_id: &str,
    bytes: &[u8],
) -> Result<(), CommandError> {
    if !replica_blob_ok(blob_id, bytes) {
        return Err(CommandError::input("replica blob hash or size mismatch"));
    }
    let path = replica_blob_path(keys_dir, live_id, blob_id);
    let parent = path
        .parent()
        .ok_or_else(|| CommandError::backend("replica blob path has no parent"))?;
    ensure_private_dir(parent)?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)
        .map_err(|e| CommandError::backend(format!("replica blob write: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &path)
        .map_err(|e| CommandError::backend(format!("replica blob rename: {e}")))?;
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveReplicaPutRequest {
    pub v: u8,
    pub live_id: String,
    pub blob_id: String,
    #[serde(default)]
    pub seq: Option<u64>,
    #[serde(default)]
    pub is_init: bool,
    pub data_base64: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveReplicaPutDto {
    pub v: u8,
    pub live_id: String,
    pub blob_id: String,
    pub size: u64,
    pub stored: bool,
}

/// L6: принять шифрованный сегмент от пира/релея в локальный кеш реплики.
/// Ключи не нужны: только SHA-256(bytes) == blob_id, лимит сегмента и контекст гранта.
pub fn replica_put_at(
    keys_dir: &Path,
    req: VideoLiveReplicaPutRequest,
) -> Result<VideoLiveReplicaPutDto, CommandError> {
    check(req.v)?;
    replica_context_at(keys_dir, &req.live_id)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(req.data_base64.as_bytes())
        .map_err(|e| CommandError::input(format!("replica base64: {e}")))?;
    replica_write_blob(keys_dir, &req.live_id, &req.blob_id, &bytes)?;
    let mut index = load_replica_index(keys_dir, &req.live_id);
    let mut changed = false;
    if req.is_init && index.init.as_deref() != Some(req.blob_id.as_str()) {
        index.init = Some(req.blob_id.clone());
        changed = true;
    }
    if let Some(seq) = req.seq {
        if index.segments.get(&seq) != Some(&req.blob_id) {
            index.segments.insert(seq, req.blob_id.clone());
            changed = true;
        }
    }
    if changed {
        save_replica_index(keys_dir, &req.live_id, &index)?;
    }
    Ok(VideoLiveReplicaPutDto {
        v: API_VERSION,
        live_id: req.live_id,
        blob_id: req.blob_id,
        size: bytes.len() as u64,
        stored: true,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveReplicaGetRequest {
    pub v: u8,
    pub live_id: String,
    pub blob_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveReplicaBlobDto {
    pub v: u8,
    pub live_id: String,
    pub blob_id: String,
    pub size: u64,
    pub data_base64: String,
}

/// L6: отдать шифрованный сегмент из кеша реплики (только в контексте гранта,
/// без ключей: получатель всё равно не расшифрует чужое без своего гранта).
pub fn replica_get_at(
    keys_dir: &Path,
    req: VideoLiveReplicaGetRequest,
) -> Result<VideoLiveReplicaBlobDto, CommandError> {
    check(req.v)?;
    replica_context_at(keys_dir, &req.live_id)?;
    let bytes = replica_read_blob(keys_dir, &req.live_id, &req.blob_id)
        .ok_or_else(|| CommandError::input("replica blob is not cached"))?;
    Ok(VideoLiveReplicaBlobDto {
        v: API_VERSION,
        live_id: req.live_id,
        blob_id: req.blob_id,
        size: bytes.len() as u64,
        data_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredPeer {
    url: String,
    token: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PeersFile {
    #[serde(default = "default_v")]
    v: u8,
    #[serde(default)]
    peers: Vec<StoredPeer>,
}

impl Default for PeersFile {
    fn default() -> Self {
        Self {
            v: STORE_VERSION,
            peers: Vec::new(),
        }
    }
}

fn load_peers(keys_dir: &Path) -> Result<PeersFile, CommandError> {
    let file: PeersFile = load_json(&store_dir(keys_dir).join(PEERS_FILE))?;
    if file.v != STORE_VERSION {
        return Err(CommandError::input(format!(
            "unsupported video-live peers version {}",
            file.v
        )));
    }
    Ok(file)
}

fn normalize_peer_url(url: &str) -> Result<String, CommandError> {
    let u = url.trim().trim_end_matches('/').to_string();
    let ok = (u.starts_with("http://") || u.starts_with("https://"))
        && u.len() <= 300
        && !u.chars().any(|c| c.is_whitespace());
    if !ok {
        return Err(CommandError::input(
            "peer url must be http(s), without spaces, <= 300 chars",
        ));
    }
    Ok(u)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLivePeerRequest {
    pub v: u8,
    pub url: String,
    pub token: String,
}

/// Пир-мост в DTO: только адрес; общий секрет остаётся в Rust-store.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLivePeerDto {
    pub v: u8,
    pub url: String,
}

fn peer_dtos(file: &PeersFile) -> Vec<VideoLivePeerDto> {
    file.peers
        .iter()
        .map(|p| VideoLivePeerDto {
            v: API_VERSION,
            url: p.url.clone(),
        })
        .collect()
}

pub fn add_peer_at(
    keys_dir: &Path,
    req: VideoLivePeerRequest,
) -> Result<Vec<VideoLivePeerDto>, CommandError> {
    check(req.v)?;
    let url = normalize_peer_url(&req.url)?;
    if !video_live_net::valid_bridge_token(&req.token) {
        return Err(CommandError::input(
            "bridge token must be 16..=128 chars without spaces",
        ));
    }
    let mut file = load_peers(keys_dir)?;
    if let Some(existing) = file.peers.iter_mut().find(|p| p.url == url) {
        existing.token = req.token;
    } else {
        if file.peers.len() >= MAX_BRIDGE_PEERS {
            return Err(CommandError::input("too many bridge peers"));
        }
        file.peers.push(StoredPeer {
            url,
            token: req.token,
        });
    }
    save_json(&store_dir(keys_dir).join(PEERS_FILE), &file)?;
    Ok(peer_dtos(&file))
}

pub fn list_peers_at(keys_dir: &Path) -> Result<Vec<VideoLivePeerDto>, CommandError> {
    Ok(peer_dtos(&load_peers(keys_dir)?))
}

pub fn remove_peer_at(keys_dir: &Path, url: &str) -> Result<Vec<VideoLivePeerDto>, CommandError> {
    let url = url.trim().trim_end_matches('/');
    let mut file = load_peers(keys_dir)?;
    file.peers.retain(|p| p.url != url);
    save_json(&store_dir(keys_dir).join(PEERS_FILE), &file)?;
    Ok(peer_dtos(&file))
}

fn peer_endpoints_at(keys_dir: &Path) -> Vec<PeerEndpoint> {
    load_peers(keys_dir)
        .map(|f| {
            f.peers
                .into_iter()
                .map(|p| PeerEndpoint::new(p.url, p.token))
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveBridgeStartRequest {
    pub v: u8,
    #[serde(default)]
    pub bind: Option<String>,
    pub token: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveBridgeDto {
    pub v: u8,
    pub url: String,
    pub sharing: bool,
}

/// L6: поднять локальный мост раздачи закешированных шифрованных сегментов.
/// Секрет моста задаёт пользователь (в DTO не возвращается).
pub async fn bridge_start_at(
    keys_dir: &Path,
    req: VideoLiveBridgeStartRequest,
) -> Result<VideoLiveBridgeDto, CommandError> {
    check(req.v)?;
    let bind = req
        .bind
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_BRIDGE_BIND.to_string());
    let keys = keys_dir.to_path_buf();
    let source = move |live_id: &str, blob_id: &str| -> Option<Vec<u8>> {
        if replica_context_at(&keys, live_id).is_err() || !video_live_net::valid_bridge_id(blob_id)
        {
            return None;
        }
        replica_read_blob(&keys, live_id, blob_id)
    };
    let server = start_bridge_server(&bind, req.token, source)
        .await
        .map_err(|e| CommandError::input(format!("live bridge: {e}")))?;
    let url = server.url.clone();
    if let Ok(mut guard) = BRIDGE.lock() {
        if let Some(old) = guard.take() {
            old.stop();
        }
        *guard = Some(server);
    }
    Ok(VideoLiveBridgeDto {
        v: API_VERSION,
        url,
        sharing: true,
    })
}

pub fn bridge_stop_at() -> bool {
    match BRIDGE.lock() {
        Ok(mut guard) => match guard.take() {
            Some(server) => {
                server.stop();
                true
            }
            None => false,
        },
        Err(_) => false,
    }
}

pub fn bridge_status_at() -> Option<String> {
    BRIDGE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|s| s.url.clone()))
}

/// Расшифрованный init-сегмент эфира (из store; пусто, если не передан).
pub fn live_init_bytes(keys_dir: &Path, live_id: &str) -> Result<Option<Vec<u8>>, CommandError> {
    let b64 = {
        let lives = load_lives(keys_dir)?;
        if let Some(l) = lives.lives.iter().find(|l| l.live_id == live_id) {
            l.init_base64.clone()
        } else {
            let inbox = load_inbox(keys_dir)?;
            inbox
                .lives
                .iter()
                .find(|l| l.live_id == live_id)
                .and_then(|l| l.init_base64.clone())
        }
    };
    match b64 {
        None => Ok(None),
        Some(s) if s.is_empty() => Ok(None),
        Some(s) => base64::engine::general_purpose::STANDARD
            .decode(s.as_bytes())
            .map(Some)
            .map_err(|e| CommandError::input(format!("live init base64: {e}"))),
    }
}

/// Расшифровать сегмент `seq` из релея: `session` → `GET chunk` → проверка
/// SHA-256/заголовка/AAD (в `video-live::open_segment_at`) → открытый fMP4.
pub async fn serve_live_segment(
    keys_dir: &Path,
    relay_url: &str,
    token: &str,
    live_id: &str,
    seq: u64,
) -> Result<Vec<u8>, CommandError> {
    let (manifest, root_key, stored_relay) = live_meta(keys_dir, live_id)?;
    let _ = stored_relay;
    let epoch_segments = manifest.manifest.epoch_segments;
    let _ = epoch_for_seq(seq, epoch_segments).map_err(live_err)?;
    // Сначала локальный кеш реплики (L6): шифротекст из сети/от пира уже лежит
    // под SHA-256-именем — релей для повторного просмотра не нужен.
    let index = load_replica_index(keys_dir, live_id);
    if let Some(blob_id) = index.segments.get(&seq) {
        if let Some(chunk) = replica_read_blob(keys_dir, live_id, blob_id) {
            let (_header, plain) = open_segment_at(&root_key, live_id, epoch_segments, seq, &chunk)
                .map_err(live_err)?;
            return Ok(plain);
        }
    }
    let net = LiveNet::new(
        LiveNetConfig::new(relay_url, token, live_id)
            .with_retries(1)
            .with_timeout_ms(8_000),
    )
    .map_err(net_err)?;
    let watch = net.ticket_watch().await.map_err(net_err)?;
    let info = net.session(&watch).await.map_err(net_err)?;
    let seg = info
        .segments
        .into_iter()
        .find(|s| s.seq == seq)
        .ok_or_else(|| CommandError::input("live segment not found"))?;
    // Сначала пиры-мосты (L6): они отдают только проверенный шифротекст,
    // поэтому трафик релея уменьшается; при неудаче — обычный GET chunk.
    let peers = peer_endpoints_at(keys_dir);
    let chunk_bytes = if !peers.is_empty() {
        match fetch_from_peers(&peers, live_id, &seg.blob_id, 3_000).await {
            Ok(bytes) => bytes,
            Err(_) => net
                .get_segment(&watch, &seg.blob_id)
                .await
                .map_err(net_err)?
                .bytes,
        }
    } else {
        net.get_segment(&watch, &seg.blob_id)
            .await
            .map_err(net_err)?
            .bytes
    };
    if replica_write_blob(keys_dir, live_id, &seg.blob_id, &chunk_bytes).is_ok() {
        let mut idx = load_replica_index(keys_dir, live_id);
        idx.segments.insert(seq, seg.blob_id.clone());
        let _ = save_replica_index(keys_dir, live_id, &idx);
    }
    let (_header, plain) =
        open_segment_at(&root_key, live_id, epoch_segments, seq, &chunk_bytes).map_err(live_err)?;
    Ok(plain)
}

/// Ответ `sfera-live://localhost/live/<live_id>/<seq|init>` для WebView:
/// протокол только отдаёт байты, решения и ключи — в Rust.
pub async fn serve_live_part(
    state: &crate::SferaState,
    live_id: &str,
    part: &str,
) -> crate::MediaResponse {
    let not_found = |msg: &str| crate::MediaResponse {
        status: 404,
        mime: "text/plain".into(),
        bytes: msg.as_bytes().to_vec(),
        content_range: None,
    };
    if live_id.len() != 64 {
        return not_found("bad live_id");
    }
    if part == "init" {
        if let Ok(Some(bytes)) = live_init_bytes(state.keys_dir(), live_id) {
            return crate::MediaResponse {
                status: 200,
                mime: "video/mp4".into(),
                bytes,
                content_range: None,
            };
        }
        let (relay_url, token) = match crate::live_relay_access(state, live_id).await {
            Ok(v) => v,
            Err(e) => return not_found(&e.message),
        };
        return match serve_live_init(state.keys_dir(), &relay_url, &token, live_id).await {
            Ok(bytes) => crate::MediaResponse {
                status: 200,
                mime: "video/mp4".into(),
                bytes,
                content_range: None,
            },
            Err(e) => not_found(&e.message),
        };
    }
    let Ok(seq) = part.parse::<u64>() else {
        return not_found("bad live part");
    };
    let (relay_url, token) = match crate::live_relay_access(state, live_id).await {
        Ok(v) => v,
        Err(e) => {
            let status = if e.code == "license" { 403 } else { 404 };
            return crate::MediaResponse {
                status,
                mime: "text/plain".into(),
                bytes: e.message.as_bytes().to_vec(),
                content_range: None,
            };
        }
    };
    match serve_live_segment(state.keys_dir(), &relay_url, &token, live_id, seq).await {
        Ok(bytes) => crate::MediaResponse {
            status: 200,
            mime: "video/mp4".into(),
            bytes,
            content_range: None,
        },
        Err(e) => not_found(&e.message),
    }
}

/// Прочитать init-сегмент эфира из релея и расшифровать его.
pub async fn serve_live_init(
    keys_dir: &Path,
    relay_url: &str,
    token: &str,
    live_id: &str,
) -> Result<Vec<u8>, CommandError> {
    let (_manifest, root_key, _) = live_meta(keys_dir, live_id)?;
    let index = load_replica_index(keys_dir, live_id);
    if let Some(blob_id) = index.init.as_deref() {
        if let Some(chunk) = replica_read_blob(keys_dir, live_id, blob_id) {
            return open_init(&root_key, live_id, &chunk)
                .map_err(|e| CommandError::input(format!("live init: {e}")));
        }
    }
    let net = LiveNet::new(
        LiveNetConfig::new(relay_url, token, live_id)
            .with_retries(1)
            .with_timeout_ms(8_000),
    )
    .map_err(net_err)?;
    let watch = net.ticket_watch().await.map_err(net_err)?;
    let info = net.session(&watch).await.map_err(net_err)?;
    let init = info
        .init
        .ok_or_else(|| CommandError::input("live init is not uploaded"))?;
    let peers = peer_endpoints_at(keys_dir);
    let chunk_bytes = if !peers.is_empty() {
        match fetch_from_peers(&peers, live_id, &init.blob_id, 3_000).await {
            Ok(bytes) => bytes,
            Err(_) => net
                .get_segment(&watch, &init.blob_id)
                .await
                .map_err(net_err)?
                .bytes,
        }
    } else {
        net.get_segment(&watch, &init.blob_id)
            .await
            .map_err(net_err)?
            .bytes
    };
    if replica_write_blob(keys_dir, live_id, &init.blob_id, &chunk_bytes).is_ok() {
        let mut idx = load_replica_index(keys_dir, live_id);
        idx.init = Some(init.blob_id.clone());
        let _ = save_replica_index(keys_dir, live_id, &idx);
    }
    open_init(&root_key, live_id, &chunk_bytes)
        .map_err(|e| CommandError::input(format!("live init: {e}")))
}

// ───────────────────── гранты адресату / аудитории (PQ, Entitlement) ─────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveAudienceRequest {
    pub v: u8,
    pub live_id: String,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveAudienceIssuedDto {
    pub fingerprint: String,
    pub grant_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveAudienceSkippedDto {
    pub fingerprint: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveAudienceDto {
    pub v: u8,
    pub live_id: String,
    pub issued: Vec<VideoLiveAudienceIssuedDto>,
    pub skipped: Vec<VideoLiveAudienceSkippedDto>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveAddressedGrantRequest {
    pub v: u8,
    pub live_id: String,
    pub recipient_fp: String,
    pub subject_kind: GrantSubjectKind,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub expires_at: Option<u64>,
    pub now: u64,
}

/// Ключевой материал получателя для PQ-конверта: по цепочке linked-контакта
/// (fp, затем адрес контакта), как у адресных видео-грантов.
fn find_recipient_material(
    recipient_fp: &str,
    contacts: &ContactBook,
    linked: &[LinkedContact],
) -> Result<RecipientKeyMaterial, &'static str> {
    let contact = contacts.contacts().find(|c| c.fp.as_str() == recipient_fp);
    let lc = linked
        .iter()
        .find(|lc| lc.fp.as_str() == recipient_fp)
        .or_else(|| {
            contact
                .filter(|c| !c.address.is_empty())
                .and_then(|c| linked.iter().find(|lc| lc.address == c.address))
        })
        .ok_or("no_keys")?;
    let delivery_fp = Fingerprint::from_public_key_hex(&lc.x25519_pub).map_err(|_| "bad_keys")?;
    let mut material = RecipientKeyMaterial::from_linked(lc);
    material.fp = delivery_fp;
    if !material.can_seal() {
        return Err("missing_keys");
    }
    Ok(material)
}

fn store_grant(
    keys_dir: &Path,
    live_id: &str,
    signed: &SignedLiveGrant,
    now_ms: u64,
) -> Result<(), CommandError> {
    let mut grants = load_grants(keys_dir)?;
    grants.grants.push(StoredGrant {
        live_id: live_id.to_string(),
        grant: signed.clone(),
        link_secret_hex: None,
        link_id: None,
        created_at_ms: now_ms,
    });
    save_json(&store_dir(keys_dir).join(GRANTS_FILE), &grants)
}

fn compose_pq_grant(
    keys_dir: &Path,
    seed_hex: &str,
    live: &StoredLive,
    recipient_fp: &str,
    kind: GrantSubjectKind,
    subject: &str,
    expires_at: Option<u64>,
    now: u64,
    sender: &SenderKeyMaterial,
    material: &RecipientKeyMaterial,
) -> Result<SignedLiveGrant, CommandError> {
    let wrap = wrap_key_pq(&live.root_key_hex, sender, material).map_err(live_err)?;
    let grant_id = format!("live:{}", &generate_link_secret()[..24]);
    let signed = compose_grant(
        seed_hex,
        grant_id,
        &live.live_id,
        1,
        kind,
        subject.to_string(),
        now,
        expires_at.filter(|e| *e > now),
        wrap,
    )
    .map_err(live_err)?;
    if kind == GrantSubjectKind::Fingerprint && signed.grant.subject != recipient_fp {
        return Err(CommandError::backend("grant subject mismatch"));
    }
    store_grant(keys_dir, &live.live_id, &signed, now)?;
    Ok(signed)
}

/// Адресный PQ-грант одному получателю (Fingerprint или Entitlement).
#[allow(clippy::too_many_arguments)]
pub fn grant_addressed_at(
    keys_dir: &Path,
    seed_hex: &str,
    owner_fp: &str,
    sender: &SenderKeyMaterial,
    contacts: &ContactBook,
    linked: &[LinkedContact],
    req: VideoLiveAddressedGrantRequest,
) -> Result<VideoLiveGrantDto, CommandError> {
    check(req.v)?;
    if !matches!(
        req.subject_kind,
        GrantSubjectKind::Fingerprint | GrantSubjectKind::Entitlement
    ) {
        return Err(CommandError::input(
            "addressed grant supports fingerprint and entitlement only",
        ));
    }
    let lives = load_lives(keys_dir)?;
    let live = lives
        .lives
        .iter()
        .find(|l| l.live_id == req.live_id)
        .ok_or_else(|| CommandError::input("live not found"))?;
    if live.owner_fp != owner_fp {
        return Err(CommandError::input("only the owner can issue live grants"));
    }
    let _ = decode_root_key(&live.root_key_hex).map_err(live_err)?;
    let recipient_fp = req.recipient_fp.trim();
    if recipient_fp.is_empty() {
        return Err(CommandError::input("recipient_fp is required"));
    }
    let material = find_recipient_material(recipient_fp, contacts, linked)
        .map_err(|why| CommandError::input(format!("recipient keys unavailable: {why}")))?;
    let subject = if req.subject_kind == GrantSubjectKind::Fingerprint {
        recipient_fp.to_string()
    } else {
        let s = req.subject.trim();
        if s.is_empty() {
            recipient_fp.to_string()
        } else {
            s.to_string()
        }
    };
    let signed = compose_pq_grant(
        keys_dir,
        seed_hex,
        live,
        recipient_fp,
        req.subject_kind,
        &subject,
        req.expires_at,
        req.now,
        sender,
        &material,
    )?;
    Ok(VideoLiveGrantDto {
        v: API_VERSION,
        live_id: req.live_id,
        grant: signed,
        link_secret_hex: None,
        link_id: None,
        url: None,
    })
}

/// PQ-гранты всей аудитории политики эфира: Contacts / Selected / Subscribers.
#[allow(clippy::too_many_arguments)]
pub fn grant_audience_at(
    keys_dir: &Path,
    seed_hex: &str,
    owner_fp: &str,
    sender: &SenderKeyMaterial,
    contacts: &ContactBook,
    linked: &[LinkedContact],
    paid_book: Option<&ChannelBook>,
    req: VideoLiveAudienceRequest,
) -> Result<VideoLiveAudienceDto, CommandError> {
    check(req.v)?;
    let lives = load_lives(keys_dir)?;
    let live = lives
        .lives
        .iter()
        .find(|l| l.live_id == req.live_id)
        .ok_or_else(|| CommandError::input("live not found"))?;
    if live.owner_fp != owner_fp {
        return Err(CommandError::input("only the owner can issue live grants"));
    }
    let _ = decode_root_key(&live.root_key_hex).map_err(live_err)?;
    let policy = &live.manifest.manifest.policy;
    let mut candidates: Vec<String> = match policy.visibility {
        LiveVisibility::Contacts => contacts
            .contacts()
            .map(|c| c.fp.as_str().to_string())
            .collect(),
        LiveVisibility::Selected => policy.selected.clone(),
        LiveVisibility::Subscribers => {
            let ch = policy.subscribers_channel.as_deref().ok_or_else(|| {
                CommandError::input("subscribers policy needs subscribers_channel")
            })?;
            let book =
                paid_book.ok_or_else(|| CommandError::backend("paid channel book unavailable"))?;
            let channel = book
                .get(ch)
                .ok_or_else(|| CommandError::input("subscribers channel not found"))?;
            if channel.creator().as_str() != owner_fp {
                return Err(CommandError::input(
                    "subscribers channel belongs to another creator",
                ));
            }
            channel
                .subscribers()
                .filter(|fp| *fp != owner_fp)
                .map(str::to_string)
                .collect()
        }
        _ => {
            return Err(CommandError::input(
                "this visibility does not use audience grants",
            ));
        }
    };
    candidates.sort();
    candidates.dedup();
    let mut issued = Vec::new();
    let mut skipped = Vec::new();
    for fp in candidates {
        if fp == owner_fp {
            continue;
        }
        let material = match find_recipient_material(&fp, contacts, linked) {
            Ok(m) => m,
            Err(why) => {
                skipped.push(VideoLiveAudienceSkippedDto {
                    fingerprint: fp,
                    reason: why.to_string(),
                });
                continue;
            }
        };
        match compose_pq_grant(
            keys_dir,
            seed_hex,
            live,
            &fp,
            GrantSubjectKind::Fingerprint,
            &fp,
            None,
            req.now,
            sender,
            &material,
        ) {
            Ok(signed) => issued.push(VideoLiveAudienceIssuedDto {
                fingerprint: fp,
                grant_id: signed.grant.grant_id.clone(),
            }),
            Err(e) => skipped.push(VideoLiveAudienceSkippedDto {
                fingerprint: fp,
                reason: e.message,
            }),
        }
    }
    Ok(VideoLiveAudienceDto {
        v: API_VERSION,
        live_id: req.live_id,
        issued,
        skipped,
    })
}

// ───────────────────── публикация эфира в релей (ffmpeg → VAULTLIVE1) ─────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLivePublishRequest {
    pub v: u8,
    pub live_id: String,
    /// `test` (testsrc, по умолчанию) | `file` | `camera`.
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub fps: Option<u32>,
    #[serde(default)]
    pub relay_url: Option<String>,
    #[serde(default)]
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLivePublishDto {
    pub v: u8,
    pub live_id: String,
    pub source: String,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    pub segment_ms: u32,
}

static PUBLISHING: Mutex<Vec<(String, Arc<AtomicBool>)>> = Mutex::new(Vec::new());

fn publish_lock() -> std::sync::MutexGuard<'static, Vec<(String, Arc<AtomicBool>)>> {
    PUBLISHING.lock().unwrap_or_else(|e| e.into_inner())
}

fn is_publishing(live_id: &str) -> bool {
    publish_lock().iter().any(|(l, _)| l == live_id)
}

fn stop_flag_for(live_id: &str) -> Option<Arc<AtomicBool>> {
    publish_lock()
        .iter()
        .find(|(l, _)| l == live_id)
        .map(|(_, f)| f.clone())
}

fn register_publishing(live_id: &str, flag: Arc<AtomicBool>) {
    publish_lock().push((live_id.to_string(), flag));
}

fn unregister_publishing(live_id: &str) {
    publish_lock().retain(|(l, _)| l != live_id);
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Адрес релея, запомненный для эфира (из watch/join), если есть.
pub fn stored_relay_url(keys_dir: &Path, live_id: &str) -> Result<Option<String>, CommandError> {
    Ok(live_meta(keys_dir, live_id)?.2)
}

fn record_published_seq(keys_dir: &Path, live_id: &str, seq: u64) -> Result<(), CommandError> {
    let mut file = load_lives(keys_dir)?;
    let Some(live) = file.lives.iter_mut().find(|l| l.live_id == live_id) else {
        return Ok(());
    };
    live.last_seq = Some(live.last_seq.map_or(seq, |v| v.max(seq)));
    save_json(&store_dir(keys_dir).join(LIVES_FILE), &file)
}

fn set_publish_error(keys_dir: &Path, live_id: &str, err: Option<&str>) {
    let Ok(mut file) = load_lives(keys_dir) else {
        return;
    };
    let Some(live) = file.lives.iter_mut().find(|l| l.live_id == live_id) else {
        return;
    };
    live.publish_error = err.map(str::to_string);
    let _ = save_json(&store_dir(keys_dir).join(LIVES_FILE), &file);
}

fn finish_publish(keys_dir: &Path, live_id: &str, now: u64) {
    let Ok(mut file) = load_lives(keys_dir) else {
        return;
    };
    let Some(live) = file.lives.iter_mut().find(|l| l.live_id == live_id) else {
        return;
    };
    if live.state == "live" {
        live.state = "ended".into();
        live.ended_at_ms = Some(now);
    }
    let _ = save_json(&store_dir(keys_dir).join(LIVES_FILE), &file);
}

/// Разобрать источник из запроса и проверить границы (решения — здесь, не в JS).
fn parse_source(
    req: &VideoLivePublishRequest,
) -> Result<(LiveSource, String, Option<u64>), CommandError> {
    let kind = req.source.trim().to_ascii_lowercase();
    let kind = if kind.is_empty() {
        "test".to_string()
    } else {
        kind
    };
    let width = req.width.unwrap_or(640);
    let height = req.height.unwrap_or(360);
    let fps = req.fps.unwrap_or(30);
    if width < 16
        || height < 16
        || width > 1920
        || height > 1080
        || width % 2 != 0
        || height % 2 != 0
    {
        return Err(CommandError::input(
            "width/height must be even in 16..=1920/1080",
        ));
    }
    if fps < video_live_pipeline::MIN_CAPTURE_FPS || fps > video_live_pipeline::MAX_CAPTURE_FPS {
        return Err(CommandError::input("fps out of range"));
    }
    match kind.as_str() {
        "test" | "testsrc" => {
            let duration_ms = req.duration_ms.unwrap_or(30_000);
            if duration_ms < 500 || duration_ms > video_live_pipeline::MAX_CAPTURE_DURATION_MS {
                return Err(CommandError::input("duration_ms out of range"));
            }
            Ok((
                LiveSource::TestPattern {
                    width,
                    height,
                    fps,
                    duration_ms,
                },
                kind,
                Some(duration_ms),
            ))
        }
        "camera" => {
            let duration_ms = req.duration_ms.unwrap_or(30_000);
            if duration_ms < 500 || duration_ms > video_live_pipeline::MAX_CAPTURE_DURATION_MS {
                return Err(CommandError::input("duration_ms out of range"));
            }
            let device = req
                .device
                .clone()
                .filter(|d| !d.trim().is_empty())
                .unwrap_or_else(|| "/dev/video0".to_string());
            Ok((
                LiveSource::Camera {
                    device,
                    width,
                    height,
                    fps,
                    duration_ms,
                },
                kind,
                Some(duration_ms),
            ))
        }
        "file" => {
            let path = req
                .path
                .clone()
                .filter(|p| !p.trim().is_empty())
                .ok_or_else(|| CommandError::input("file source needs path"))?;
            let p = PathBuf::from(&path);
            if !p.is_file() {
                return Err(CommandError::input("file source not found"));
            }
            Ok((LiveSource::File(p), kind, None))
        }
        _ => Err(CommandError::input("source must be test, file or camera")),
    }
}

/// Запустить публикацию эфира в фоне: ffmpeg-сегментатор → `VAULTLIVE1` →
/// загрузка init+сегментов в релей (реальное время по `segment_ms`) → запись
/// в `recording.mp4`. Возвращается сразу; `stop_at`/`stop` останавливает.
#[allow(clippy::too_many_arguments)]
pub fn start_publish_at(
    keys_dir: &Path,
    live_id: &str,
    relay_url: &str,
    token: &str,
    req: VideoLivePublishRequest,
) -> Result<VideoLivePublishDto, CommandError> {
    check(req.v)?;
    if relay_url.trim().is_empty() || token.trim().is_empty() {
        return Err(CommandError::input(
            "relay url and token are required to publish",
        ));
    }
    if req.live_id != live_id {
        return Err(CommandError::input("live_id mismatch"));
    }
    let lives = load_lives(keys_dir)?;
    let live = lives
        .lives
        .iter()
        .find(|l| l.live_id == live_id)
        .ok_or_else(|| CommandError::input("live not found"))?;
    if live.state != "live" {
        return Err(CommandError::input("live is not live"));
    }
    let root_key = decode_root_key(&live.root_key_hex).map_err(live_err)?;
    let segment_ms = live.manifest.manifest.segment_ms;
    let epoch_segments = live.manifest.manifest.epoch_segments;
    let started_at_ms = live.started_at_ms;
    let (source, kind, duration_ms) = parse_source(&req)?;
    if is_publishing(live_id) {
        return Err(CommandError::input("live publish is already running"));
    }
    let stop = Arc::new(AtomicBool::new(false));
    register_publishing(live_id, stop.clone());
    let keys_dir = keys_dir.to_path_buf();
    let live_id_owned = live_id.to_string();
    let relay_url = relay_url.trim().to_string();
    let token = token.trim().to_string();
    std::thread::spawn(move || {
        let res = publish_worker(
            &keys_dir,
            &live_id_owned,
            &root_key,
            segment_ms,
            epoch_segments,
            started_at_ms,
            &relay_url,
            &token,
            source,
            stop,
        );
        set_publish_error(
            &keys_dir,
            &live_id_owned,
            res.as_ref().err().map(|s| s.as_str()),
        );
        unregister_publishing(&live_id_owned);
        finish_publish(&keys_dir, &live_id_owned, now_ms());
    });
    Ok(VideoLivePublishDto {
        v: API_VERSION,
        live_id: live_id.to_string(),
        source: kind,
        duration_ms,
        segment_ms,
    })
}

#[allow(clippy::too_many_arguments)]
fn publish_worker(
    keys_dir: &Path,
    live_id: &str,
    root_key: &[u8; video_live::ROOT_KEY_LEN],
    segment_ms: u32,
    epoch_segments: u32,
    started_at_ms: u64,
    relay_url: &str,
    token: &str,
    source: LiveSource,
    stop: Arc<AtomicBool>,
) -> Result<(), String> {
    let work = store_dir(keys_dir).join(live_id).join("publish");
    let raw_dir = work.join("raw");
    ensure_private_dir(&work).map_err(|e| e.message)?;
    if raw_dir.exists() {
        std::fs::remove_dir_all(&raw_dir).map_err(|e| format!("raw dir: {e}"))?;
    }
    ensure_private_dir(&raw_dir).map_err(|e| e.message)?;
    let cfg = SegmenterConfig {
        segment_ms,
        ..SegmenterConfig::default()
    };
    let raw = run_segmenter("ffmpeg", &source, &cfg, &raw_dir).map_err(|e| e.to_string())?;
    let init_plain = raw.init_bytes().map_err(|e| e.to_string())?;
    let (init_blob, init_container) =
        seal_init_at(root_key, live_id, segment_ms, epoch_segments, &init_plain)
            .map_err(|e| e.to_string())?;
    let mut recorder = LocalRecorder::begin(&work.join("recording.mp4"), &init_plain)
        .map_err(|e| e.to_string())?;
    let media = raw.media.clone();
    let uploaded: Result<Vec<video_live_pipeline::SealedSegmentIndex>, String> = (|| {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("live publish runtime: {e}"))?;
        let net = LiveNet::new(
            LiveNetConfig::new(relay_url, token, live_id)
                .with_retries(2)
                .with_timeout_ms(10_000),
        )
        .map_err(|e| e.to_string())?;
        rt.block_on(net.put_init(&init_blob.blob_id, &init_container))
            .map_err(|e| e.to_string())?;
        let mut entries = Vec::new();
        for (idx, path) in media.iter().enumerate() {
            let seq = idx as u64;
            if stop.load(Ordering::SeqCst) {
                break;
            }
            // Реальное время: сегмент seq выкладывается к своему времени в эфире.
            let target_ms =
                started_at_ms.saturating_add((seq + 1).saturating_mul(segment_ms as u64));
            loop {
                if stop.load(Ordering::SeqCst) {
                    return Ok(entries);
                }
                let now = now_ms();
                if now >= target_ms {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis((target_ms - now).min(100)));
            }
            let plain = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let (entry, container) =
                seal_media_at(root_key, live_id, segment_ms, epoch_segments, seq, &plain)
                    .map_err(|e| e.to_string())?;
            rt.block_on(net.put_segment(&entry.blob.blob_id, seq, &container))
                .map_err(|e| e.to_string())?;
            recorder.append(seq, &plain).map_err(|e| e.to_string())?;
            record_published_seq(keys_dir, live_id, seq).map_err(|e| e.message)?;
            entries.push(entry);
        }
        Ok(entries)
    })();
    let finish = recorder.finish().map_err(|e| e.to_string());
    let entries = uploaded?;
    finish?;
    let index = LiveIndex {
        v: LIVE_INDEX_VERSION,
        live_id: live_id.to_string(),
        segment_ms,
        epoch_segments,
        init: init_blob,
        segments: entries,
    };
    let _ = write_index(&work, &index);
    Ok(())
}

/// Путь локальной записи эфира (внутри store; в DTO не выходит).
fn recording_path(keys_dir: &Path, live_id: &str) -> PathBuf {
    store_dir(keys_dir)
        .join(live_id)
        .join(PUBLISH_DIR)
        .join(RECORDING_FILE)
}

fn has_recording_at(keys_dir: &Path, live_id: &str) -> bool {
    std::fs::metadata(recording_path(keys_dir, live_id))
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

/// Данные записи эфира для публикации в VOD (L5): путь, заголовок, описание.
/// Проверки — здесь (владелец, эфир завершён, запись включена, файл не пуст).
#[derive(Debug)]
pub struct VodRecording {
    pub live_id: String,
    pub path: PathBuf,
    pub title: String,
    pub description: String,
}

pub fn vod_recording_at(
    keys_dir: &Path,
    owner_fp: &str,
    live_id: &str,
) -> Result<VodRecording, CommandError> {
    let file = load_lives(keys_dir)?;
    let live = file
        .lives
        .iter()
        .find(|l| l.live_id == live_id)
        .ok_or_else(|| CommandError::input("live not found"))?;
    if live.owner_fp != owner_fp {
        return Err(CommandError::input(
            "only the owner can publish the recording",
        ));
    }
    if !live.recording {
        return Err(CommandError::input("live was not recorded"));
    }
    if live.state != "ended" {
        return Err(CommandError::input(
            "stop the live before publishing the recording",
        ));
    }
    let path = recording_path(keys_dir, live_id);
    let meta = std::fs::metadata(&path)
        .map_err(|_| CommandError::input("live recording not found"))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(CommandError::input("live recording is empty"));
    }
    let title = live.manifest.manifest.title.clone();
    Ok(VodRecording {
        live_id: live_id.to_string(),
        path,
        title: format!("{title} (запись эфира)"),
        description: format!("Запись эфира «{title}»"),
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveReportRequest {
    pub v: u8,
    pub live_id: String,
    pub reason: LiveReportReason,
    #[serde(default)]
    pub detail: String,
    pub now: u64,
}

/// Подписать жалобу на принятый в inbox эфир (свой эфир жаловать нельзя).
pub fn report_at(
    keys_dir: &Path,
    seed_hex: &str,
    own_fp: &str,
    req: VideoLiveReportRequest,
) -> Result<LiveReportV1, CommandError> {
    check(req.v)?;
    let inbox = load_inbox(keys_dir)?;
    let joined = inbox
        .lives
        .iter()
        .find(|l| l.live_id == req.live_id)
        .ok_or_else(|| CommandError::input("live not in inbox"))?;
    let owner_fp = joined.owner_fp.clone();
    if owner_fp == own_fp {
        return Err(CommandError::input("cannot report own live"));
    }
    sign_report(
        seed_hex,
        &req.live_id,
        &owner_fp,
        req.reason,
        &req.detail,
        req.now,
    )
    .map_err(live_err)
}

/// Принять подписанную жалобу в очередь владельца (только свой эфир).
pub fn import_report_at(
    keys_dir: &Path,
    own_fp: &str,
    report: LiveReportV1,
) -> Result<Vec<LiveReportV1>, CommandError> {
    if !verify_report(&report) {
        return Err(CommandError::input("invalid live report signature"));
    }
    if report.owner_fp != own_fp {
        return Err(CommandError::input("report belongs to another owner"));
    }
    let lives = load_lives(keys_dir)?;
    if !lives
        .lives
        .iter()
        .any(|l| l.live_id == report.live_id && l.owner_fp == own_fp)
    {
        return Err(CommandError::input("reported live is not on this device"));
    }
    let mut file = load_complaints(keys_dir)?;
    if !file.reports.iter().any(|r| r.sig == report.sig) {
        file.reports.push(report);
        save_json(&store_dir(keys_dir).join(COMPLAINTS_FILE), &file)?;
    }
    Ok(file.reports)
}

pub fn reports_at(keys_dir: &Path) -> Result<Vec<LiveReportV1>, CommandError> {
    Ok(load_complaints(keys_dir)?.reports)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveModerationResult {
    pub v: u8,
    pub live_id: String,
    pub owner_fp: String,
    pub reports: Vec<LiveReportV1>,
}

/// Действие владельца по жалобе: `dismiss` — отклонить и убрать из очереди.
pub fn moderate_report_at(
    keys_dir: &Path,
    own_fp: &str,
    report_sig: &str,
    action: &str,
) -> Result<VideoLiveModerationResult, CommandError> {
    let mut file = load_complaints(keys_dir)?;
    let report = file
        .reports
        .iter()
        .find(|r| r.sig == report_sig)
        .cloned()
        .ok_or_else(|| CommandError::input("report not found"))?;
    if report.owner_fp != own_fp {
        return Err(CommandError::input("report belongs to another owner"));
    }
    match action {
        "dismiss" => {}
        _ => return Err(CommandError::input("unknown moderation action")),
    }
    file.reports.retain(|r| r.sig != report_sig);
    save_json(&store_dir(keys_dir).join(COMPLAINTS_FILE), &file)?;
    Ok(VideoLiveModerationResult {
        v: API_VERSION,
        live_id: report.live_id,
        owner_fp: report.owner_fp,
        reports: file.reports,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use video_live::LIVE_VERSION;

    const SEED_OWNER: &str = "0100000000000000000000000000000000000000000000000000000000000000";
    const SEED_VIEWER: &str = "0200000000000000000000000000000000000000000000000000000000000000";
    const OWNER_FP: &str = "ce:cc:15:07:dc:1d:dd:72:****";
    const VIEWER_FP: &str = "03:00:00:00:00:00:00:00:****";

    fn keys_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sfera-live-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn start_req(visibility: LiveVisibility) -> VideoLiveStartRequest {
        VideoLiveStartRequest {
            v: API_VERSION,
            title: "Тестовый эфир".into(),
            now: 1_800_000_000_000,
            visibility,
            segment_ms: None,
            epoch_segments: None,
            password_required: None,
            dvr_seconds: Some(120),
            selected: Vec::new(),
            subscribers_channel: None,
            recording: Some(true),
            relay_store_id: None,
            rendition: None,
            init_base64: None,
        }
    }

    fn joined_viewer(
        _owner_dir: &Path,
        live_id: &str,
        req: VideoLiveJoinRequest,
    ) -> Result<VideoLiveJoinedDto, CommandError> {
        let viewer_dir = keys_dir("viewer");
        join_at(&viewer_dir, VIEWER_FP, &ViewerFlags::default(), req).map(|dto| {
            assert_eq!(dto.live_id, live_id);
            dto
        })
    }

    #[test]
    fn start_signs_manifest_persists_live_and_hides_key() {
        let dir = keys_dir("start");
        let dto = start_at(
            &dir,
            SEED_OWNER,
            OWNER_FP,
            start_req(LiveVisibility::Public),
        )
        .unwrap();
        assert_eq!(dto.v, API_VERSION);
        assert_eq!(dto.state, "live");
        assert_eq!(dto.segment_ms, DEFAULT_SEGMENT_MS);
        assert_eq!(dto.epoch_segments, DEFAULT_EPOCH_SEGMENTS);
        assert_eq!(dto.dvr_seconds, 120);
        assert!(dto.recording);
        assert!(verify_manifest(&dto.manifest));
        assert_eq!(
            dto.live_id,
            manifest_live_id(&dto.manifest.manifest).unwrap()
        );
        assert_eq!(dto.manifest.manifest.title, "Тестовый эфир");
        assert_eq!(dto.manifest.manifest.issuer.fp.as_str(), OWNER_FP);
        // JSON DTO не содержит корневого ключа
        let json = serde_json::to_string(&dto).unwrap();
        assert!(!json.contains("root_key"));

        // lives.json существует, 0600, каталог 0700; ключ лежит в Rust-store
        let store = store_dir(&dir);
        assert!(store.join(LIVES_FILE).is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&store).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                std::fs::metadata(store.join(LIVES_FILE))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        let listed = state_at(&dir, OWNER_FP).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].live_id, dto.live_id);
        assert_eq!(listed[0].title, "Тестовый эфир");
        assert_eq!(listed[0].started_at_ms, 1_800_000_000_000);
        assert_eq!(state_at(&dir, "чужой-fp").unwrap().len(), 0);
        assert_eq!(manifest_at(&dir, &dto.live_id).unwrap(), dto.manifest);

        // stop меняет состояние, повторный stop — ошибка, чужой — отказ
        let stop = stop_at(
            &dir,
            OWNER_FP,
            VideoLiveStopRequest {
                v: API_VERSION,
                live_id: dto.live_id.clone(),
                now: 1_800_000_010_000,
            },
        )
        .unwrap();
        assert_eq!(stop.state, "ended");
        assert_eq!(stop.ended_at_ms, 1_800_000_010_000);
        assert!(stop.recording);
        assert!(stop_at(
            &dir,
            OWNER_FP,
            VideoLiveStopRequest {
                v: API_VERSION,
                live_id: dto.live_id.clone(),
                now: 1_800_000_020_000,
            }
        )
        .is_err());
        assert!(stop_at(
            &dir,
            "чужой-fp",
            VideoLiveStopRequest {
                v: API_VERSION,
                live_id: dto.live_id.clone(),
                now: 1_800_000_020_000,
            }
        )
        .is_err());
        let listed = state_at(&dir, OWNER_FP).unwrap();
        assert_eq!(listed[0].state, "ended");
        assert_eq!(listed[0].ended_at_ms, Some(1_800_000_010_000));
    }

    #[test]
    fn start_validates_version_policy_and_dvr() {
        let dir = keys_dir("validate");
        let mut req = start_req(LiveVisibility::Password);
        req.v = 9;
        assert!(start_at(&dir, SEED_OWNER, OWNER_FP, req).is_err());

        // Password без constraints.password → политика отклоняет
        let mut req = start_req(LiveVisibility::Password);
        req.password_required = Some(false);
        let err = start_at(&dir, SEED_OWNER, OWNER_FP, req).unwrap_err();
        assert!(
            err.message.contains("password visibility requires"),
            "{}",
            err.message
        );

        // Selected без списка → отказ
        let err = start_at(
            &dir,
            SEED_OWNER,
            OWNER_FP,
            start_req(LiveVisibility::Selected),
        )
        .unwrap_err();
        assert!(err.message.contains("selected"), "{}", err.message);

        // dvr больше максимума
        let mut req = start_req(LiveVisibility::Public);
        req.dvr_seconds = Some(MAX_DVR_SECONDS + 1);
        assert!(start_at(&dir, SEED_OWNER, OWNER_FP, req).is_err());
        assert_eq!(state_at(&dir, OWNER_FP).unwrap().len(), 0);
    }

    #[test]
    fn public_grant_join_and_room_roundtrip() {
        let owner_dir = keys_dir("owner-pub");
        let live = start_at(
            &owner_dir,
            SEED_OWNER,
            OWNER_FP,
            start_req(LiveVisibility::Public),
        )
        .unwrap();
        let g = grant_at(
            &owner_dir,
            SEED_OWNER,
            OWNER_FP,
            VideoLiveGrantRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                subject_kind: GrantSubjectKind::Public,
                subject: String::new(),
                password: None,
                expires_at: None,
                now: 1_800_000_000_500,
            },
        )
        .unwrap();
        assert_eq!(g.grant.grant.subject_kind, GrantSubjectKind::Public);
        assert!(verify_grant(&g.grant));
        assert!(g.link_secret_hex.is_none());

        let joined = joined_viewer(
            &owner_dir,
            &live.live_id,
            VideoLiveJoinRequest {
                v: API_VERSION,
                manifest: live.manifest.clone(),
                grant: g.grant.clone(),
                password: None,
                link_secret_hex: None,
                init_base64: None,
                now: 1_800_000_001_000,
            },
        )
        .unwrap();
        assert_eq!(joined.title, "Тестовый эфир");
        assert_eq!(joined.owner_fp, OWNER_FP);
        assert_eq!(joined.segment_ms, DEFAULT_SEGMENT_MS);
        assert!(!joined.has_init);

        // inbox на диске: список видит эфир
        let viewer_dir = keys_dir("viewer-pub");
        join_at(
            &viewer_dir,
            VIEWER_FP,
            &ViewerFlags::default(),
            VideoLiveJoinRequest {
                v: API_VERSION,
                manifest: live.manifest.clone(),
                grant: g.grant.clone(),
                password: None,
                link_secret_hex: None,
                init_base64: Some("AAAA".into()),
                now: 1_800_000_001_000,
            },
        )
        .unwrap();
        let inbox = list_at(&viewer_dir).unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].live_id, live.live_id);
        assert!(inbox[0].has_init);
        assert_eq!(
            manifest_at(&viewer_dir, &live.live_id).unwrap(),
            live.manifest
        );
    }

    #[test]
    fn link_grant_carries_url_and_opens_only_with_secret() {
        let owner_dir = keys_dir("owner-link");
        let mut req = start_req(LiveVisibility::UnlistedLink);
        req.title = "По ссылке".into();
        let live = start_at(&owner_dir, SEED_OWNER, OWNER_FP, req).unwrap();
        let g = grant_at(
            &owner_dir,
            SEED_OWNER,
            OWNER_FP,
            VideoLiveGrantRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                subject_kind: GrantSubjectKind::Link,
                subject: String::new(),
                password: None,
                expires_at: None,
                now: 1_800_000_000_500,
            },
        )
        .unwrap();
        let secret = g.link_secret_hex.clone().expect("link secret");
        assert!(secret.len() >= 32);
        assert_eq!(
            g.url.as_deref(),
            Some(format!("sfera://live/{}#{secret}", live.live_id).as_str())
        );
        assert_eq!(g.link_id.as_deref(), Some(g.grant.grant.subject.as_str()));

        // без секрета — отказ
        let err = joined_viewer(
            &owner_dir,
            &live.live_id,
            VideoLiveJoinRequest {
                v: API_VERSION,
                manifest: live.manifest.clone(),
                grant: g.grant.clone(),
                password: None,
                link_secret_hex: None,
                init_base64: None,
                now: 1_800_000_001_000,
            },
        )
        .unwrap_err();
        assert!(err.message.contains("link required"), "{}", err.message);

        // чужой секрет — отказ
        assert!(joined_viewer(
            &owner_dir,
            &live.live_id,
            VideoLiveJoinRequest {
                v: API_VERSION,
                manifest: live.manifest.clone(),
                grant: g.grant.clone(),
                password: None,
                link_secret_hex: Some("00".repeat(32)),
                init_base64: None,
                now: 1_800_000_001_000,
            }
        )
        .is_err());

        // верный секрет — вход
        let viewer_dir = keys_dir("viewer-link");
        let joined = join_at(
            &viewer_dir,
            VIEWER_FP,
            &ViewerFlags::default(),
            VideoLiveJoinRequest {
                v: API_VERSION,
                manifest: live.manifest.clone(),
                grant: g.grant.clone(),
                password: None,
                link_secret_hex: Some(secret),
                init_base64: None,
                now: 1_800_000_001_000,
            },
        )
        .unwrap();
        assert_eq!(joined.live_id, live.live_id);
        assert_eq!(list_at(&viewer_dir).unwrap().len(), 1);
    }

    #[test]
    fn password_grant_requires_password_to_join() {
        let owner_dir = keys_dir("owner-pw");
        let mut req = start_req(LiveVisibility::Password);
        req.title = "С паролем".into();
        let live = start_at(&owner_dir, SEED_OWNER, OWNER_FP, req).unwrap();
        let g = grant_at(
            &owner_dir,
            SEED_OWNER,
            OWNER_FP,
            VideoLiveGrantRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                subject_kind: GrantSubjectKind::Password,
                subject: String::new(),
                password: Some("open-sesame".into()),
                expires_at: None,
                now: 1_800_000_000_500,
            },
        )
        .unwrap();
        assert!(matches!(g.grant.grant.key_wrap, KeyWrap::Password { .. }));

        for wrong in [None, Some("wrong".to_string())] {
            let err = joined_viewer(
                &owner_dir,
                &live.live_id,
                VideoLiveJoinRequest {
                    v: API_VERSION,
                    manifest: live.manifest.clone(),
                    grant: g.grant.clone(),
                    password: wrong,
                    link_secret_hex: None,
                    init_base64: None,
                    now: 1_800_000_001_000,
                },
            )
            .unwrap_err();
            assert!(err.message.contains("password required"), "{}", err.message);
        }
        let viewer_dir = keys_dir("viewer-pw");
        let joined = join_at(
            &viewer_dir,
            VIEWER_FP,
            &ViewerFlags::default(),
            VideoLiveJoinRequest {
                v: API_VERSION,
                manifest: live.manifest.clone(),
                grant: g.grant.clone(),
                password: Some("open-sesame".into()),
                link_secret_hex: None,
                init_base64: None,
                now: 1_800_000_001_000,
            },
        )
        .unwrap();
        assert_eq!(joined.title, "С паролем");
    }

    #[test]
    fn contacts_and_selected_require_viewer_flags() {
        let owner_dir = keys_dir("owner-contacts");
        let live = start_at(
            &owner_dir,
            SEED_OWNER,
            OWNER_FP,
            start_req(LiveVisibility::Contacts),
        )
        .unwrap();
        let g = grant_at(
            &owner_dir,
            SEED_OWNER,
            OWNER_FP,
            VideoLiveGrantRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                subject_kind: GrantSubjectKind::Public,
                subject: String::new(),
                password: None,
                expires_at: None,
                now: 1_800_000_000_500,
            },
        )
        .unwrap();
        let req = |flags: &ViewerFlags| {
            let dir = keys_dir("v-contacts");
            join_at(
                &dir,
                VIEWER_FP,
                flags,
                VideoLiveJoinRequest {
                    v: API_VERSION,
                    manifest: live.manifest.clone(),
                    grant: g.grant.clone(),
                    password: None,
                    link_secret_hex: None,
                    init_base64: None,
                    now: 1_800_000_001_000,
                },
            )
        };
        let err = req(&ViewerFlags::default()).unwrap_err();
        assert!(err.message.contains("contacts only"), "{}", err.message);
        assert!(req(&ViewerFlags {
            is_contact: true,
            ..Default::default()
        })
        .is_ok());
        // владелец видит свой эфир всегда
        let owner_self = join_at(
            &keys_dir("v-owner"),
            OWNER_FP,
            &ViewerFlags::default(),
            VideoLiveJoinRequest {
                v: API_VERSION,
                manifest: live.manifest.clone(),
                grant: g.grant.clone(),
                password: None,
                link_secret_hex: None,
                init_base64: None,
                now: 1_800_000_001_000,
            },
        );
        assert!(owner_self.is_ok());

        // Selected: допускается только fp из политики
        let mut sel = start_req(LiveVisibility::Selected);
        sel.selected = vec!["aa:bb:cc:dd:ee:ff:00:11:****".into()];
        let live_sel = start_at(&owner_dir, SEED_OWNER, OWNER_FP, sel).unwrap();
        let gs = grant_at(
            &owner_dir,
            SEED_OWNER,
            OWNER_FP,
            VideoLiveGrantRequest {
                v: API_VERSION,
                live_id: live_sel.live_id.clone(),
                subject_kind: GrantSubjectKind::Public,
                subject: String::new(),
                password: None,
                expires_at: None,
                now: 1_800_000_000_500,
            },
        )
        .unwrap();
        let err = join_at(
            &keys_dir("v-selected"),
            VIEWER_FP,
            &ViewerFlags::default(),
            VideoLiveJoinRequest {
                v: API_VERSION,
                manifest: live_sel.manifest.clone(),
                grant: gs.grant.clone(),
                password: None,
                link_secret_hex: None,
                init_base64: None,
                now: 1_800_000_001_000,
            },
        )
        .unwrap_err();
        assert!(err.message.contains("selected only"), "{}", err.message);
    }

    #[test]
    fn expired_or_tampered_documents_are_rejected_and_block_hides() {
        let owner_dir = keys_dir("owner-bad");
        let live = start_at(
            &owner_dir,
            SEED_OWNER,
            OWNER_FP,
            start_req(LiveVisibility::Public),
        )
        .unwrap();
        let g = grant_at(
            &owner_dir,
            SEED_OWNER,
            OWNER_FP,
            VideoLiveGrantRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                subject_kind: GrantSubjectKind::Public,
                subject: String::new(),
                password: None,
                expires_at: None,
                now: 1_800_000_000_500,
            },
        )
        .unwrap();

        // подпись манифеста испорчена
        let mut bad_manifest = live.manifest.clone();
        bad_manifest.manifest.title = "Подмена".into();
        let err = join_at(
            &keys_dir("v-bad"),
            VIEWER_FP,
            &ViewerFlags::default(),
            VideoLiveJoinRequest {
                v: API_VERSION,
                manifest: bad_manifest,
                grant: g.grant.clone(),
                password: None,
                link_secret_hex: None,
                init_base64: None,
                now: 1_800_000_001_000,
            },
        )
        .unwrap_err();
        assert!(
            err.message.contains("manifest signature"),
            "{}",
            err.message
        );

        // грант на другой live_id
        let mut other_req = start_req(LiveVisibility::Public);
        other_req.title = "Второй".into();
        let other = start_at(&owner_dir, SEED_OWNER, OWNER_FP, other_req).unwrap();
        let mut wrong_grant = g.grant.clone();
        wrong_grant.grant.live_id = "b".repeat(64);
        let err = join_at(
            &keys_dir("v-other"),
            VIEWER_FP,
            &ViewerFlags::default(),
            VideoLiveJoinRequest {
                v: API_VERSION,
                manifest: other.manifest.clone(),
                grant: wrong_grant,
                password: None,
                link_secret_hex: None,
                init_base64: None,
                now: 1_800_000_001_000,
            },
        )
        .unwrap_err();
        assert!(
            err.message.contains("live") || err.message.contains("grant"),
            "{}",
            err.message
        );

        // истёкший грант: expires_at раньше now
        let exp = grant_at(
            &owner_dir,
            SEED_OWNER,
            OWNER_FP,
            VideoLiveGrantRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                subject_kind: GrantSubjectKind::Public,
                subject: String::new(),
                password: None,
                expires_at: Some(1_800_000_000_900),
                now: 1_800_000_000_500,
            },
        )
        .unwrap();
        assert!(join_at(
            &keys_dir("v-exp"),
            VIEWER_FP,
            &ViewerFlags::default(),
            VideoLiveJoinRequest {
                v: API_VERSION,
                manifest: live.manifest.clone(),
                grant: exp.grant.clone(),
                password: None,
                link_secret_hex: None,
                init_base64: None,
                now: 1_800_000_001_000,
            }
        )
        .is_err());

        // приём + блокировка: inbox скрыт и вход запрещён
        let viewer_dir = keys_dir("v-block");
        join_at(
            &viewer_dir,
            VIEWER_FP,
            &ViewerFlags::default(),
            VideoLiveJoinRequest {
                v: API_VERSION,
                manifest: live.manifest.clone(),
                grant: g.grant.clone(),
                password: None,
                link_secret_hex: None,
                init_base64: None,
                now: 1_800_000_001_000,
            },
        )
        .unwrap();
        let blk = block_at(
            &viewer_dir,
            VideoLiveBlockRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                blocked: true,
            },
        )
        .unwrap();
        assert!(blk.blocked);
        assert_eq!(list_at(&viewer_dir).unwrap().len(), 0);
        let err = join_at(
            &viewer_dir,
            VIEWER_FP,
            &ViewerFlags::default(),
            VideoLiveJoinRequest {
                v: API_VERSION,
                manifest: live.manifest.clone(),
                grant: g.grant.clone(),
                password: None,
                link_secret_hex: None,
                init_base64: None,
                now: 1_800_000_002_000,
            },
        )
        .unwrap_err();
        assert!(err.message.contains("blocked"), "{}", err.message);
        block_at(
            &viewer_dir,
            VideoLiveBlockRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                blocked: false,
            },
        )
        .unwrap();
        assert_eq!(list_at(&viewer_dir).unwrap().len(), 1);
    }

    #[tokio::test]
    async fn init_bytes_and_missing_live_for_serving() {
        let dir = keys_dir("init");
        let mut req = start_req(LiveVisibility::Public);
        req.init_base64 = Some(base64::engine::general_purpose::STANDARD.encode(b"ftyp-moov"));
        let live = start_at(&dir, SEED_OWNER, OWNER_FP, req).unwrap();
        assert_eq!(
            live_init_bytes(&dir, &live.live_id).unwrap().as_deref(),
            Some(&b"ftyp-moov"[..])
        );
        assert_eq!(live_init_bytes(&dir, &"c".repeat(64)).unwrap(), None);
        // watch/serve на несуществующий эфир — ошибка до сети
        let err = watch_at(
            &dir,
            "http://127.0.0.1:1",
            "tok",
            VideoLiveWatchRequest {
                v: API_VERSION,
                live_id: "c".repeat(64),
                relay_url: "http://127.0.0.1:1".into(),
                now: 1,
            },
        )
        .await
        .unwrap_err();
        assert!(err.message.contains("live not found"), "{}", err.message);
    }

    #[test]
    fn manifest_version_field_is_current() {
        assert_eq!(LIVE_VERSION, 1);
        assert_eq!(API_VERSION, 1);
    }

    fn account_fp(seed: &str) -> String {
        let pub_key = social_model::post::public_key_hex(seed).unwrap();
        social_model::Fingerprint::from_public_key_hex(&pub_key)
            .unwrap()
            .as_str()
            .to_string()
    }

    fn linked_for(
        seed: &str,
        enc: &social_keys::EncryptionIdentity,
        address: &str,
    ) -> LinkedContact {
        let pub_key = social_model::post::public_key_hex(seed).unwrap();
        LinkedContact {
            fp: social_model::Fingerprint::from_public_key_hex(&pub_key).unwrap(),
            pub_key,
            label: "Peer".into(),
            x25519_pub: enc.x25519_public_hex().to_string(),
            pq_ek: enc.pq_ek_b64().to_string(),
            address: address.into(),
        }
    }

    fn bob_contact(bob_fp: &str) -> ContactBook {
        use social_model::Fingerprint;
        let mut book = ContactBook::new();
        book.upsert(social_contacts::ContactRecord::contact(
            Fingerprint::from_str(bob_fp),
            social_rights::Role::Friend,
            vec![],
            false,
        ));
        book
    }

    #[test]
    fn pq_audience_grants_and_selected_join_with_recipient_keys() {
        const BOB_SEED: &str = "0200000000000000000000000000000000000000000000000000000000000000";
        let owner = account_fp(SEED_OWNER);
        let bob_fp = account_fp(BOB_SEED);
        let bob_enc = social_keys::EncryptionIdentity::generate([21u8; 32]).unwrap();
        let sender = social_keys::EncryptionIdentity::generate([55u8; 32])
            .unwrap()
            .sender_material();
        let contacts = bob_contact(&bob_fp);
        let linked = vec![linked_for(BOB_SEED, &bob_enc, "bob@example.org")];

        let owner_dir = keys_dir("owner-selected");
        let mut req = start_req(LiveVisibility::Selected);
        req.selected = vec![bob_fp.clone()];
        req.title = "Избранным".into();
        let live = start_at(&owner_dir, SEED_OWNER, &owner, req).unwrap();

        let aud = grant_audience_at(
            &owner_dir,
            SEED_OWNER,
            &owner,
            &sender,
            &contacts,
            &linked,
            None,
            VideoLiveAudienceRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                now: 1_800_000_000_500,
            },
        )
        .unwrap();
        assert_eq!(aud.issued.len(), 1, "грант выдан контакту из политики");
        assert_eq!(aud.issued[0].fingerprint, bob_fp);
        assert!(aud.skipped.is_empty());
        let grant = load_grants(&owner_dir)
            .unwrap()
            .grants
            .last()
            .unwrap()
            .grant
            .clone();
        assert!(verify_grant(&grant));
        assert_eq!(grant.grant.subject_kind, GrantSubjectKind::Fingerprint);
        assert!(matches!(grant.grant.key_wrap, KeyWrap::PqHybrid { .. }));

        // Вход без приватных ключей получателя — явная ошибка, а не тишина.
        let join_req = || VideoLiveJoinRequest {
            v: API_VERSION,
            manifest: live.manifest.clone(),
            grant: grant.clone(),
            password: None,
            link_secret_hex: None,
            init_base64: None,
            now: 1_800_000_001_000,
        };
        let err = join_at(
            &keys_dir("v-no-keys"),
            &bob_fp,
            &ViewerFlags::default(),
            join_req(),
        )
        .unwrap_err();
        assert!(
            err.message.contains("recipient keys are required"),
            "{}",
            err.message
        );

        let viewer_dir = keys_dir("v-selected-pq");
        let joined = join_with_keys(
            &viewer_dir,
            &bob_fp,
            &ViewerFlags::default(),
            Some((bob_enc.x25519_private_hex(), bob_enc.pq_seed_hex())),
            join_req(),
        )
        .unwrap();
        assert_eq!(joined.live_id, live.live_id);
        assert_eq!(joined.title, "Избранным");

        // Чужие ключи не открывают адресный грант.
        let other_enc = social_keys::EncryptionIdentity::generate([77u8; 32]).unwrap();
        let err = join_with_keys(
            &keys_dir("v-wrong-keys"),
            &bob_fp,
            &ViewerFlags::default(),
            Some((other_enc.x25519_private_hex(), other_enc.pq_seed_hex())),
            join_req(),
        )
        .unwrap_err();
        assert!(err.message.contains("access denied"), "{}", err.message);

        // Контакты без linked-ключа попадают в skipped, а не роняют выдачу.
        let aud2 = grant_audience_at(
            &owner_dir,
            SEED_OWNER,
            &owner,
            &sender,
            &bob_contact(&account_fp(
                "0300000000000000000000000000000000000000000000000000000000000000",
            )),
            &[],
            None,
            VideoLiveAudienceRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                now: 1_800_000_000_600,
            },
        )
        .unwrap();
        assert!(aud2.issued.is_empty());
        assert_eq!(aud2.skipped.len(), 1);
        assert_eq!(aud2.skipped[0].reason, "no_keys");
    }

    #[test]
    fn addressed_entitlement_grant_sets_has_entitlement() {
        const BOB_SEED: &str = "0200000000000000000000000000000000000000000000000000000000000000";
        let owner = account_fp(SEED_OWNER);
        let bob_fp = account_fp(BOB_SEED);
        let bob_enc = social_keys::EncryptionIdentity::generate([22u8; 32]).unwrap();
        let sender = social_keys::EncryptionIdentity::generate([56u8; 32])
            .unwrap()
            .sender_material();
        let contacts = bob_contact(&bob_fp);
        let linked = vec![linked_for(BOB_SEED, &bob_enc, "bob@example.org")];

        let owner_dir = keys_dir("owner-ent");
        let mut req = start_req(LiveVisibility::Entitlement);
        req.title = "По праву доступа".into();
        let live = start_at(&owner_dir, SEED_OWNER, &owner, req).unwrap();

        let grant_dto = grant_addressed_at(
            &owner_dir,
            SEED_OWNER,
            &owner,
            &sender,
            &contacts,
            &linked,
            VideoLiveAddressedGrantRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                recipient_fp: bob_fp.clone(),
                subject_kind: GrantSubjectKind::Entitlement,
                subject: "ent-1".into(),
                expires_at: None,
                now: 1_800_000_000_500,
            },
        )
        .unwrap();
        assert_eq!(
            grant_dto.grant.grant.subject_kind,
            GrantSubjectKind::Entitlement
        );
        assert_eq!(grant_dto.grant.grant.subject, "ent-1");
        assert!(matches!(
            grant_dto.grant.grant.key_wrap,
            KeyWrap::PqHybrid { .. }
        ));

        let join_req = || VideoLiveJoinRequest {
            v: API_VERSION,
            manifest: live.manifest.clone(),
            grant: grant_dto.grant.clone(),
            password: None,
            link_secret_hex: None,
            init_base64: None,
            now: 1_800_000_001_000,
        };
        // Чужой зритель без права — отказ.
        let err = join_at(
            &keys_dir("v-ent-denied"),
            VIEWER_FP,
            &ViewerFlags::default(),
            join_req(),
        )
        .unwrap_err();
        assert!(
            err.message.contains("access denied")
                || err.message.contains("recipient keys are required"),
            "{}",
            err.message
        );

        // Получатель с приватными ключами — вход (грант и есть подтверждение права).
        let joined = join_with_keys(
            &keys_dir("v-ent-ok"),
            &bob_fp,
            &ViewerFlags::default(),
            Some((bob_enc.x25519_private_hex(), bob_enc.pq_seed_hex())),
            join_req(),
        )
        .unwrap();
        assert_eq!(joined.title, "По праву доступа");
    }

    #[test]
    fn publish_request_validation_uses_rust_rules() {
        let base = || VideoLivePublishRequest {
            v: API_VERSION,
            live_id: "a".repeat(64),
            source: "test".into(),
            path: None,
            device: None,
            duration_ms: Some(10_000),
            width: None,
            height: None,
            fps: None,
            relay_url: None,
            now: 0,
        };
        let (src, kind, dur) = parse_source(&base()).unwrap();
        assert_eq!(kind, "test");
        assert_eq!(dur, Some(10_000));
        assert!(matches!(
            src,
            LiveSource::TestPattern {
                width: 640,
                height: 360,
                fps: 30,
                duration_ms: 10_000
            }
        ));

        let mut odd = base();
        odd.width = Some(641);
        assert!(parse_source(&odd).is_err(), "нечётная ширина — ошибка");

        let mut fps = base();
        fps.fps = Some(500);
        assert!(parse_source(&fps).is_err(), "fps вне границ — ошибка");

        let mut file = base();
        file.source = "file".into();
        assert!(parse_source(&file).is_err(), "file без пути — ошибка");
        file.path = Some("/nonexistent/live-source.mp4".into());
        assert!(parse_source(&file).is_err(), "несуществующий файл — ошибка");

        let mut short = base();
        short.duration_ms = Some(100);
        assert!(
            parse_source(&short).is_err(),
            "слишком короткий тест-сигнал — ошибка"
        );

        // Публикация в несуществующий эфир отклоняется до запуска потока.
        let dir = keys_dir("pub-validate");
        let mut req = base();
        req.live_id = "d".repeat(64);
        let err =
            start_publish_at(&dir, &"d".repeat(64), "http://127.0.0.1:1", "tok", req).unwrap_err();
        assert!(err.message.contains("live not found"), "{}", err.message);
        assert!(!is_publishing(&"d".repeat(64)));
    }
    #[test]
    fn vod_recording_requires_owner_ended_and_nonempty_file() {
        let dir = keys_dir("vod-rec");
        let live = start_at(&dir, SEED_OWNER, OWNER_FP, start_req(LiveVisibility::Public)).unwrap();
        let rec_path = store_dir(&dir)
            .join(&live.live_id)
            .join(PUBLISH_DIR)
            .join(RECORDING_FILE);
        std::fs::create_dir_all(rec_path.parent().unwrap()).unwrap();
        std::fs::write(&rec_path, b"mp4-data").unwrap();
        assert!(state_at(&dir, OWNER_FP).unwrap()[0].has_recording);

        // пока эфир идёт — публиковать запись нельзя
        let early = vod_recording_at(&dir, OWNER_FP, &live.live_id).unwrap_err();
        assert!(early.message.contains("stop the live"), "{}", early.message);

        stop_at(
            &dir,
            OWNER_FP,
            VideoLiveStopRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                now: 1_800_000_010_000,
            },
        )
        .unwrap();
        let rec = vod_recording_at(&dir, OWNER_FP, &live.live_id).unwrap();
        assert_eq!(rec.live_id, live.live_id);
        assert_eq!(rec.path, rec_path);
        assert!(rec.title.contains("Тестовый эфир"));
        assert!(rec.description.contains("Тестовый эфир"));
        let wrong = vod_recording_at(&dir, VIEWER_FP, &live.live_id).unwrap_err();
        assert!(wrong.message.contains("owner"), "{}", wrong.message);

        // эфир без записи
        let mut nr = start_req(LiveVisibility::Public);
        nr.title = "Без записи".into();
        nr.recording = Some(false);
        let live2 = start_at(&dir, SEED_OWNER, OWNER_FP, nr).unwrap();
        stop_at(
            &dir,
            OWNER_FP,
            VideoLiveStopRequest {
                v: API_VERSION,
                live_id: live2.live_id.clone(),
                now: 1_800_000_011_000,
            },
        )
        .unwrap();
        assert!(vod_recording_at(&dir, OWNER_FP, &live2.live_id)
            .unwrap_err()
            .message
            .contains("not recorded"));

        // пустой файл записи
        let mut zr = start_req(LiveVisibility::Public);
        zr.title = "Пустая".into();
        let live3 = start_at(&dir, SEED_OWNER, OWNER_FP, zr).unwrap();
        stop_at(
            &dir,
            OWNER_FP,
            VideoLiveStopRequest {
                v: API_VERSION,
                live_id: live3.live_id.clone(),
                now: 1_800_000_012_000,
            },
        )
        .unwrap();
        let p3 = store_dir(&dir)
            .join(&live3.live_id)
            .join(PUBLISH_DIR)
            .join(RECORDING_FILE);
        std::fs::create_dir_all(p3.parent().unwrap()).unwrap();
        std::fs::write(&p3, b"").unwrap();
        assert!(vod_recording_at(&dir, OWNER_FP, &live3.live_id)
            .unwrap_err()
            .message
            .contains("empty"));
        assert!(state_at(&dir, OWNER_FP)
            .unwrap()
            .iter()
            .all(|s| s.live_id != live3.live_id || !s.has_recording));
    }

    #[test]
    fn start_clamps_dvr_and_quota_by_plan() {
        let free_dir = keys_dir("plan-free");
        let mut r = start_req(LiveVisibility::Public);
        r.title = "Free".into();
        r.dvr_seconds = Some(MAX_DVR_SECONDS);
        let free = start_with_plan_at(&free_dir, SEED_OWNER, OWNER_FP, false, r).unwrap();
        assert_eq!(free.dvr_seconds, video_live::FREE_DVR_SECONDS);
        assert_eq!(
            free.manifest.manifest.policy.dvr_seconds,
            video_live::FREE_DVR_SECONDS
        );
        assert_eq!(free.relay_quota_bytes, video_live::FREE_RELAY_QUOTA_BYTES);

        let pro_dir = keys_dir("plan-pro");
        let mut rp = start_req(LiveVisibility::Public);
        rp.title = "Pro".into();
        rp.dvr_seconds = Some(MAX_DVR_SECONDS);
        let pro = start_with_plan_at(&pro_dir, SEED_OWNER, OWNER_FP, true, rp).unwrap();
        assert_eq!(pro.dvr_seconds, MAX_DVR_SECONDS);
        assert_eq!(pro.manifest.manifest.policy.dvr_seconds, MAX_DVR_SECONDS);
        assert_eq!(pro.relay_quota_bytes, video_live::PRO_RELAY_QUOTA_BYTES);

        let zero_dir = keys_dir("plan-zero");
        let mut rz = start_req(LiveVisibility::Public);
        rz.title = "Zero".into();
        rz.dvr_seconds = Some(0);
        let zero = start_at(&zero_dir, SEED_OWNER, OWNER_FP, rz).unwrap();
        assert_eq!(zero.dvr_seconds, 0);
    }

    #[test]
    fn live_report_import_and_dismiss_flow() {
        let owner_dir = keys_dir("rep-own");
        let live =
            start_at(&owner_dir, SEED_OWNER, OWNER_FP, start_req(LiveVisibility::Public)).unwrap();
        let g = grant_at(
            &owner_dir,
            SEED_OWNER,
            OWNER_FP,
            VideoLiveGrantRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                subject_kind: GrantSubjectKind::Public,
                subject: String::new(),
                password: None,
                expires_at: None,
                now: 1_800_000_000_500,
            },
        )
        .unwrap();
        let viewer_dir = keys_dir("rep-view");
        join_at(
            &viewer_dir,
            VIEWER_FP,
            &ViewerFlags::default(),
            VideoLiveJoinRequest {
                v: API_VERSION,
                manifest: live.manifest.clone(),
                grant: g.grant.clone(),
                password: None,
                link_secret_hex: None,
                init_base64: None,
                now: 1_800_000_001_000,
            },
        )
        .unwrap();

        let rep = report_at(
            &viewer_dir,
            SEED_VIEWER,
            VIEWER_FP,
            VideoLiveReportRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                reason: LiveReportReason::Spam,
                detail: "  спам  ".into(),
                now: 1_800_000_002_000,
            },
        )
        .unwrap();
        assert!(verify_report(&rep));
        assert_eq!(rep.owner_fp, OWNER_FP);
        assert_eq!(rep.detail, "спам");

        // свой эфир жаловать нельзя (его нет в inbox)
        assert!(report_at(
            &owner_dir,
            SEED_OWNER,
            OWNER_FP,
            VideoLiveReportRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                reason: LiveReportReason::Other,
                detail: String::new(),
                now: 1_800_000_002_000,
            },
        )
        .is_err());

        // подмена жалобы и чужая жалоба отклоняются
        let mut bad = rep.clone();
        bad.reason = LiveReportReason::Other;
        assert!(import_report_at(&owner_dir, OWNER_FP, bad).is_err());
        assert!(import_report_at(&viewer_dir, VIEWER_FP, rep.clone()).is_err());

        let list = import_report_at(&owner_dir, OWNER_FP, rep.clone()).unwrap();
        assert_eq!(list.len(), 1);
        let again = import_report_at(&owner_dir, OWNER_FP, rep.clone()).unwrap();
        assert_eq!(again.len(), 1, "повторный импорт не дублирует");
        assert_eq!(reports_at(&owner_dir).unwrap().len(), 1);

        assert!(moderate_report_at(&owner_dir, OWNER_FP, &rep.sig, "weird").is_err());
        let res = moderate_report_at(&owner_dir, OWNER_FP, &rep.sig, "dismiss").unwrap();
        assert_eq!(res.live_id, live.live_id);
        assert!(res.reports.is_empty());
        assert!(reports_at(&owner_dir).unwrap().is_empty());
    }

    #[tokio::test]
    async fn replica_cache_verifies_sha256_shares_ciphertext_and_serves_offline() {
        let owner_dir = keys_dir("rep-cache-own");
        let live = start_at(&owner_dir, SEED_OWNER, OWNER_FP, start_req(LiveVisibility::Public)).unwrap();
        let root_hex = load_lives(&owner_dir).unwrap().lives[0].root_key_hex.clone();
        let root = decode_root_key(&root_hex).unwrap();
        let epoch_segments = live.manifest.manifest.epoch_segments;
        let epoch = epoch_for_seq(0, epoch_segments).unwrap();
        let key = video_live::derive_epoch_key(&root, &live.live_id, epoch);
        let nonce = video_live::fresh_segment_nonce();
        let plain = b"plain-fmp4-segment-0".to_vec();
        let container =
            video_live::seal_segment(&live.live_id, &key, epoch, 0, 0, &plain, &nonce).unwrap();
        let blob_id = video_live::segment_blob_id(&container);
        let b64 = base64::engine::general_purpose::STANDARD.encode(&container);
        let (init_ref, init_container) = video_live_pipeline::seal_init_at(
            &root,
            &live.live_id,
            live.segment_ms,
            epoch_segments,
            b"init-mp4",
        )
        .unwrap();
        let init_b64 = base64::engine::general_purpose::STANDARD.encode(&init_container);

        let g = grant_at(
            &owner_dir,
            SEED_OWNER,
            OWNER_FP,
            VideoLiveGrantRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                subject_kind: GrantSubjectKind::Public,
                subject: String::new(),
                password: None,
                expires_at: None,
                now: 1_800_000_000_500,
            },
        )
        .unwrap();
        let join_req = || VideoLiveJoinRequest {
            v: API_VERSION,
            manifest: live.manifest.clone(),
            grant: g.grant.clone(),
            password: None,
            link_secret_hex: None,
            init_base64: None,
            now: 1_800_000_001_000,
        };

        // Зритель A получил сегмент от релея и положил шифротекст в кеш реплики.
        let a_dir = keys_dir("rep-cache-a");
        join_at(&a_dir, VIEWER_FP, &ViewerFlags::default(), join_req()).unwrap();
        let put = replica_put_at(
            &a_dir,
            VideoLiveReplicaPutRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                blob_id: blob_id.clone(),
                seq: Some(0),
                is_init: false,
                data_base64: b64.clone(),
            },
        )
        .unwrap();
        assert!(put.stored);
        assert_eq!(put.size, container.len() as u64);
        let got = replica_get_at(
            &a_dir,
            VideoLiveReplicaGetRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                blob_id: blob_id.clone(),
            },
        )
        .unwrap();
        let got_bytes = base64::engine::general_purpose::STANDARD
            .decode(got.data_base64.as_bytes())
            .unwrap();
        assert_eq!(got_bytes, container, "пир получает байт-в-байт шифротекст");

        // Пир B принял шифротекст от A (мок-пир) и отдаёт расшифрованный
        // сегмент и init из кеша БЕЗ релея (заведомо мёртвый адрес).
        let b_dir = keys_dir("rep-cache-b");
        join_at(&b_dir, VIEWER_FP, &ViewerFlags::default(), join_req()).unwrap();
        replica_put_at(
            &b_dir,
            VideoLiveReplicaPutRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                blob_id: blob_id.clone(),
                seq: Some(0),
                is_init: false,
                data_base64: b64.clone(),
            },
        )
        .unwrap();
        replica_put_at(
            &b_dir,
            VideoLiveReplicaPutRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                blob_id: init_ref.blob_id.clone(),
                seq: None,
                is_init: true,
                data_base64: init_b64,
            },
        )
        .unwrap();
        let dead = "http://127.0.0.1:1";
        let served = serve_live_segment(&b_dir, dead, "bogus", &live.live_id, 0)
            .await
            .unwrap();
        assert_eq!(served, plain, "сегмент из кеша расшифрован без релея");
        let init_plain = serve_live_init(&b_dir, dead, "bogus", &live.live_id)
            .await
            .unwrap();
        assert_eq!(init_plain, b"init-mp4", "init из кеша без релея");

        // Подмена файла в кеше: SHA-256 не сходится → файл удаляется, не отдаётся.
        let cache_path = replica_blob_path(&b_dir, &live.live_id, &blob_id);
        std::fs::write(&cache_path, b"poisoned-bytes").unwrap();
        let err = replica_get_at(
            &b_dir,
            VideoLiveReplicaGetRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                blob_id: blob_id.clone(),
            },
        )
        .unwrap_err();
        assert!(err.message.contains("not cached"), "{}", err.message);
        assert!(!cache_path.exists(), "битый блоб удалён из кеша");

        // Вне контекста гранта (эфира нет в inbox/своих) реплика запрещена.
        let stranger = keys_dir("rep-cache-stranger");
        assert!(replica_get_at(
            &stranger,
            VideoLiveReplicaGetRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                blob_id: blob_id.clone(),
            },
        )
        .is_err());
        assert!(replica_put_at(
            &stranger,
            VideoLiveReplicaPutRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                blob_id: blob_id.clone(),
                seq: Some(0),
                is_init: false,
                data_base64: b64.clone(),
            },
        )
        .is_err());

        // Неверный blob_id (хеш не сходится) не принимается.
        let bad = replica_put_at(
            &a_dir,
            VideoLiveReplicaPutRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                blob_id: "f".repeat(64),
                seq: Some(1),
                is_init: false,
                data_base64: b64,
            },
        )
        .unwrap_err();
        assert!(bad.message.contains("mismatch"), "{}", bad.message);

        // Свой эфир — тоже валидный контекст для кеша.
        assert!(replica_context_at(&owner_dir, &live.live_id).is_ok());
    }

    #[test]
    fn bridge_peers_store_validates_urls_tokens_and_hides_secrets() {
        let dir = keys_dir("peers");
        let token = "bridge-peer-secret-0123456789";
        let list = add_peer_at(
            &dir,
            VideoLivePeerRequest {
                v: API_VERSION,
                url: " http://192.168.1.10:7391/ ".into(),
                token: token.into(),
            },
        )
        .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].url, "http://192.168.1.10:7391");
        let json = serde_json::to_string(&list).unwrap();
        assert!(!json.contains(token), "DTO пира не содержит секрет моста");
        assert!(!json.contains("token"));

        // повтор того же URL обновляет секрет, не дублирует запись
        let same = add_peer_at(
            &dir,
            VideoLivePeerRequest {
                v: API_VERSION,
                url: "http://192.168.1.10:7391".into(),
                token: "another-bridge-secret-012345".into(),
            },
        )
        .unwrap();
        assert_eq!(same.len(), 1);
        let stored = load_peers(&dir).unwrap();
        assert_eq!(stored.peers[0].token, "another-bridge-secret-012345");

        assert!(add_peer_at(
            &dir,
            VideoLivePeerRequest {
                v: API_VERSION,
                url: "ftp://host".into(),
                token: token.into(),
            },
        )
        .is_err());
        assert!(add_peer_at(
            &dir,
            VideoLivePeerRequest {
                v: API_VERSION,
                url: "http://host with space".into(),
                token: token.into(),
            },
        )
        .is_err());
        assert!(add_peer_at(
            &dir,
            VideoLivePeerRequest {
                v: API_VERSION,
                url: "http://peer2:7391".into(),
                token: "short".into(),
            },
        )
        .is_err());

        // лимит пиров
        for i in 0..MAX_BRIDGE_PEERS - 1 {
            add_peer_at(
                &dir,
                VideoLivePeerRequest {
                    v: API_VERSION,
                    url: format!("http://peer{i}:7391"),
                    token: token.into(),
                },
            )
            .unwrap();
        }
        let over = add_peer_at(
            &dir,
            VideoLivePeerRequest {
                v: API_VERSION,
                url: "http://peer-overflow:7391".into(),
                token: token.into(),
            },
        )
        .unwrap_err();
        assert!(over.message.contains("too many"), "{}", over.message);

        let left = remove_peer_at(&dir, "http://192.168.1.10:7391/").unwrap();
        assert_eq!(left.len(), MAX_BRIDGE_PEERS - 1);
        assert!(list_peers_at(&dir).unwrap().iter().all(|p| p.url != "http://192.168.1.10:7391"));
    }

    #[tokio::test]
    async fn bridge_serves_cached_ciphertext_with_token_and_stops() {
        let _ = bridge_stop_at();
        let dir = keys_dir("bridge");
        let live = start_at(&dir, SEED_OWNER, OWNER_FP, start_req(LiveVisibility::Public)).unwrap();
        let blob = b"cached-cipher-blob-01".to_vec();
        let blob_id = video_live::segment_blob_id(&blob);
        let b64 = base64::engine::general_purpose::STANDARD.encode(&blob);
        replica_put_at(
            &dir,
            VideoLiveReplicaPutRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                blob_id: blob_id.clone(),
                seq: Some(0),
                is_init: false,
                data_base64: b64.clone(),
            },
        )
        .unwrap();

        let token = "bridge-secret-0123456789";
        let started = bridge_start_at(
            &dir,
            VideoLiveBridgeStartRequest {
                v: API_VERSION,
                bind: Some("127.0.0.1:0".into()),
                token: token.into(),
            },
        )
        .await
        .unwrap();
        assert!(started.sharing);
        assert!(started.url.starts_with("http://127.0.0.1:"));
        assert_eq!(bridge_status_at().as_deref(), Some(started.url.as_str()));

        let peer = PeerEndpoint::new(&started.url, token);
        let got = video_live_net::fetch_from_bridge(&peer, &live.live_id, &blob_id, 3_000)
            .await
            .unwrap();
        assert_eq!(got, blob, "мост отдаёт закешированный шифротекст");

        let bad = PeerEndpoint::new(&started.url, "wrong-bridge-secret-012345");
        assert!(matches!(
            video_live_net::fetch_from_bridge(&bad, &live.live_id, &blob_id, 3_000).await,
            Err(video_live_net::BridgeError::Unauthorized)
        ));

        // отсутствующий блоб — 404
        assert!(matches!(
            video_live_net::fetch_from_bridge(&peer, &live.live_id, &"e".repeat(64), 3_000).await,
            Err(video_live_net::BridgeError::NotFound)
        ));

        // слабый секрет отклоняется до запуска
        assert!(bridge_start_at(
            &dir,
            VideoLiveBridgeStartRequest {
                v: API_VERSION,
                bind: Some("127.0.0.1:0".into()),
                token: "short".into(),
            },
        )
        .await
        .is_err());

        assert!(bridge_stop_at());
        assert!(bridge_status_at().is_none());
        assert!(!bridge_stop_at());
        let after = video_live_net::fetch_from_bridge(&peer, &live.live_id, &blob_id, 1_000).await;
        assert!(matches!(after, Err(video_live_net::BridgeError::Network(_))));
    }

    #[tokio::test]
    async fn viewer_takes_segment_from_peer_bridge_without_relay_chunk() {
        use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
        let _ = bridge_stop_at();

        let owner_dir = keys_dir("peer-fallback-own");
        let live = start_at(&owner_dir, SEED_OWNER, OWNER_FP, start_req(LiveVisibility::Public)).unwrap();
        let root_hex = load_lives(&owner_dir).unwrap().lives[0].root_key_hex.clone();
        let root = decode_root_key(&root_hex).unwrap();
        let epoch_segments = live.manifest.manifest.epoch_segments;
        let epoch = epoch_for_seq(0, epoch_segments).unwrap();
        let key = video_live::derive_epoch_key(&root, &live.live_id, epoch);
        let nonce = video_live::fresh_segment_nonce();
        let plain = b"plain-segment-from-peer".to_vec();
        let container =
            video_live::seal_segment(&live.live_id, &key, epoch, 0, 0, &plain, &nonce).unwrap();
        let blob_id = video_live::segment_blob_id(&container);
        let size = container.len() as u64;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&container);
        let (init_ref, init_container) = video_live_pipeline::seal_init_at(
            &root,
            &live.live_id,
            live.segment_ms,
            epoch_segments,
            b"init-by-peer",
        )
        .unwrap();
        let init_size = init_container.len() as u64;
        let init_b64 = base64::engine::general_purpose::STANDARD.encode(&init_container);

        let g = grant_at(
            &owner_dir,
            SEED_OWNER,
            OWNER_FP,
            VideoLiveGrantRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                subject_kind: GrantSubjectKind::Public,
                subject: String::new(),
                password: None,
                expires_at: None,
                now: 1_800_000_000_500,
            },
        )
        .unwrap();
        let join_req = || VideoLiveJoinRequest {
            v: API_VERSION,
            manifest: live.manifest.clone(),
            grant: g.grant.clone(),
            password: None,
            link_secret_hex: None,
            init_base64: None,
            now: 1_800_000_001_000,
        };

        // Пир A: зритель, у которого сегмент уже в кеше реплики; поднимает мост.
        let a_dir = keys_dir("peer-fallback-a");
        join_at(&a_dir, VIEWER_FP, &ViewerFlags::default(), join_req()).unwrap();
        replica_put_at(
            &a_dir,
            VideoLiveReplicaPutRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                blob_id: blob_id.clone(),
                seq: Some(0),
                is_init: false,
                data_base64: b64,
            },
        )
        .unwrap();
        replica_put_at(
            &a_dir,
            VideoLiveReplicaPutRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                blob_id: init_ref.blob_id.clone(),
                seq: None,
                is_init: true,
                data_base64: init_b64,
            },
        )
        .unwrap();
        let bridge_token = "bridge-secret-0123456789";
        let bridge = bridge_start_at(
            &a_dir,
            VideoLiveBridgeStartRequest {
                v: API_VERSION,
                bind: Some("127.0.0.1:0".into()),
                token: bridge_token.into(),
            },
        )
        .await
        .unwrap();

        // Заглушка релея: отдаёт только тикет и session (зная blob_id), а GET chunk
        // считает и отвечает 503 — успех докажет, что сегмент взят у пира.
        let chunk_gets = Arc::new(AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let live_id_stub = live.live_id.clone();
        let blob_stub = blob_id.clone();
        let init_blob_stub = init_ref.blob_id.clone();
        let chunk_gets_stub = chunk_gets.clone();
        let stub_task = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let live_id = live_id_stub.clone();
                let blob = blob_stub.clone();
                let init_blob = init_blob_stub.clone();
                let gets = chunk_gets_stub.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = vec![0u8; 4096];
                    let mut used = 0usize;
                    loop {
                        let Ok(n) = sock.read(&mut buf[used..]).await else { break };
                        if n == 0 { break; }
                        used += n;
                        if buf[..used].windows(4).any(|w| w == b"\r\n\r\n") || used == buf.len() {
                            break;
                        }
                    }
                    let req = String::from_utf8_lossy(&buf[..used]);
                    let mut line = req.lines().next().unwrap_or("").split_whitespace();
                    let method = line.next().unwrap_or("");
                    let path = line.next().unwrap_or("");
                    let (status, body) = if method == "POST" && path == "/relay/live/ticket" {
                        (
                            "200 OK",
                            serde_json::json!({
                                "ok": true, "ticket": "t-stub", "action": "watch",
                                "live_id": live_id, "expires_at_ms": 1_800_120_000u64, "ttl_secs": 300
                            })
                            .to_string(),
                        )
                    } else if method == "GET" && path.starts_with("/relay/live/session/") {
                        (
                            "200 OK",
                            serde_json::json!({
                                "live_id": live_id,
                                "segments": [{"seq": 0, "blob_id": blob, "size": size, "uploaded_at_ms": 1000}],
                                "init": {"seq": u64::MAX, "blob_id": init_blob, "size": init_size, "uploaded_at_ms": 1000},
                                "latest_seq": 0, "ttl_ms": 120000
                            })
                            .to_string(),
                        )
                    } else if method == "GET" && path.starts_with("/relay/live/chunk/") {
                        gets.fetch_add(1, AtomicOrdering::SeqCst);
                        ("503 Service Unavailable", "{\"error\":\"chunk must not be used\"}".to_string())
                    } else {
                        ("404 Not Found", "{}".to_string())
                    };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });

        // Зритель B настроил пира A и получает сегмент через мост, не трогая chunk релея.
        let b_dir = keys_dir("peer-fallback-b");
        join_at(&b_dir, VIEWER_FP, &ViewerFlags::default(), join_req()).unwrap();
        add_peer_at(
            &b_dir,
            VideoLivePeerRequest {
                v: API_VERSION,
                url: bridge.url.clone(),
                token: bridge_token.into(),
            },
        )
        .unwrap();
        let relay_url = format!("http://{addr}");
        let served = serve_live_segment(&b_dir, &relay_url, "relay-token-any", &live.live_id, 0)
            .await
            .unwrap();
        assert_eq!(served, plain, "сегмент расшифрован из байт пира");
        assert_eq!(
            chunk_gets.load(AtomicOrdering::SeqCst),
            0,
            "GET chunk на релее не вызывался — трафик ушёл через пир"
        );
        // И после этого блоб B лежит в локальном кеше реплики (пир получил и сохранил).
        let cached = replica_get_at(
            &b_dir,
            VideoLiveReplicaGetRequest {
                v: API_VERSION,
                live_id: live.live_id.clone(),
                blob_id: blob_id.clone(),
            },
        )
        .unwrap();
        assert_eq!(cached.size, size);

        // init тоже берётся у пира, без chunk релея.
        let init_served = serve_live_init(&b_dir, &relay_url, "relay-token-any", &live.live_id)
            .await
            .unwrap();
        assert_eq!(init_served, b"init-by-peer".to_vec());
        assert_eq!(
            chunk_gets.load(AtomicOrdering::SeqCst),
            0,
            "init тоже не потребовал chunk релея"
        );

        stub_task.abort();
        assert!(bridge_stop_at());
    }

}
