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

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine;
use serde::{Deserialize, Serialize};
use video_live::{
    check_grant, compose_grant, compose_manifest, decode_root_key, epoch_for_seq, evaluate,
    generate_link_secret, generate_root_key_hex, link_id, live_id as manifest_live_id,
    open_segment_at, unlock_grant_key, verify_grant, verify_manifest, wrap_key_link,
    wrap_key_password, wrap_key_public, GrantSubjectKind, KeyWrap, LiveConstraints, LiveDeny,
    LiveError, LivePolicy, LiveRendition, LiveVisibility, ViewerContext, DEFAULT_EPOCH_SEGMENTS,
    DEFAULT_SEGMENT_MS, MAX_DVR_SECONDS,
};
pub use video_live::{SignedLiveGrant, SignedLiveManifest};
use video_live_net::{LiveNet, LiveNetConfig, LiveNetError};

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
    check(req.v)?;
    let segment_ms = req.segment_ms.unwrap_or(DEFAULT_SEGMENT_MS);
    let epoch_segments = req.epoch_segments.unwrap_or(DEFAULT_EPOCH_SEGMENTS);
    let dvr_seconds = req.dvr_seconds.unwrap_or(DEFAULT_DVR_SECONDS);
    if dvr_seconds > MAX_DVR_SECONDS {
        return Err(CommandError::input(format!(
            "dvr_seconds {dvr_seconds} exceeds {MAX_DVR_SECONDS}"
        )));
    }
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
    });
    save_json(&store_dir(keys_dir).join(LIVES_FILE), &file)?;
    Ok(VideoLiveStartDto {
        v: API_VERSION,
        live_id,
        manifest: signed,
        segment_ms,
        epoch_segments,
        dvr_seconds,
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
            live_id: l.live_id,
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
                "PQ/entitlement live grants are not available in this build",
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

    // Права: пароль/ссылка подтверждаются попыткой развернуть ключ.
    let grant_kind = req.grant.grant.subject_kind;
    if grant_kind == GrantSubjectKind::Fingerprint && req.grant.grant.subject.as_str() != viewer_fp
    {
        return Err(CommandError::input("grant is addressed to another viewer"));
    }
    let unlocked = unlock_grant_key(
        &req.grant,
        &live_id,
        req.now,
        req.password.as_deref(),
        req.link_secret_hex.as_deref(),
        None,
        None,
    );
    let password_ok =
        matches!(req.grant.grant.key_wrap, KeyWrap::Password { .. }) && unlocked.is_ok();
    let has_link = matches!(req.grant.grant.key_wrap, KeyWrap::LinkHkdf { .. }) && unlocked.is_ok();
    let is_owner = req.manifest.manifest.issuer.fp.as_str() == viewer_fp;
    let ctx = ViewerContext {
        viewer_fp: Some(viewer_fp.to_string()),
        is_owner,
        is_contact: flags.is_contact,
        subscribed_channels: flags.subscribed_channels.clone(),
        has_entitlement: flags.has_entitlement,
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
    let root_key = unlocked.map_err(live_err)?;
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
    let chunk = net
        .get_segment(&watch, &seg.blob_id)
        .await
        .map_err(net_err)?;
    let (_header, plain) =
        open_segment_at(&root_key, live_id, epoch_segments, seq, &chunk.bytes).map_err(live_err)?;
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
        return match live_init_bytes(state.keys_dir(), live_id) {
            Ok(Some(bytes)) => crate::MediaResponse {
                status: 200,
                mime: "video/mp4".into(),
                bytes,
                content_range: None,
            },
            Ok(None) => not_found("live init is not available"),
            Err(e) => not_found(&e.message),
        };
    }
    let Ok(seq) = part.parse::<u64>() else {
        return not_found("bad live part");
    };
    let token = match state.call(|app| Ok(app.license().map(|l| l.token.clone()))) {
        Ok(Some(t)) if !t.trim().is_empty() => t,
        _ => {
            return crate::MediaResponse {
                status: 403,
                mime: "text/plain".into(),
                bytes: b"license token required".to_vec(),
                content_range: None,
            }
        }
    };
    let relay_url = match live_meta(state.keys_dir(), live_id) {
        Ok((_, _, Some(u))) => u,
        Ok((_, _, None)) => DEFAULT_RELAY_URL.to_string(),
        Err(e) => return not_found(&e.message),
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
}
