//! Тонкий FFI видео (ADR-013): только DTO и вызовы чистых правил
//! `video-policy`/`video-manifest`/`video-grant`/`video-delivery`. Никаких
//! решений о правах, ключах или форматах здесь нет.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use video_delivery::{resolve_video_blob, VideoPart};
use video_grant::SignedGrant;
use video_manifest::{manifest_id, sign_manifest, verify_manifest, SignedManifest};
use video_policy::{
    evaluate, VideoAccess, VideoCapabilities, VideoDenyReason, VideoPolicy, VideoRole,
    ViewerContext,
};

use crate::stream::video_media_url;
use video_store::load_record as load_video_record;
use video_storage::VideoStorageConfig;
use video_sku::{sign_sku, SKU_KIND, SKU_VERSION, VideoSkuV1};
use video_moderation::{sign_report, verify_report, ReportReason, VideoReportV1};
use video_replica::{sign_replica, ReplicaPermissionV1};
use video_inbox::{VideoAccessPackage};
use video_pipeline::{produce_video_with_progressive, ProduceRequest};
use video_issue::{fresh_grant_id, issue_password, issue_public, issue_recipient};
use social_contacts::ContactBook;
use social_delivery::{RecipientKeyMaterial, SenderKeyMaterial};
use sfera_billing::creator::{check_entitlement, CreatorEntitlement};
use social_link::LinkedContact;
use social_model::Fingerprint;
use social_paid::ChannelBook;
use video_transcode::TranscodeOptions;
use crate::{check, CommandError, SferaState, API_VERSION};

pub fn video_local_root(keys_dir: &Path) -> PathBuf {
    if keys_dir.file_name().map(|n| n == "keys").unwrap_or(false) {
        keys_dir.parent().unwrap_or(keys_dir).join("blobs")
    } else {
        keys_dir.join("blobs")
    }
}

/// Видео-специфичный `BlobStore` по настройкам видео (не трогает общий store
/// Sfera): по умолчанию устройство, иначе выбранный API хранилища.
pub fn video_store_handle(keys_dir: &Path) -> Result<std::sync::Arc<dyn storage_api::BlobStore>, CommandError> {
    let cfg = video_storage::load_config(keys_dir)
        .map_err(|e| CommandError::backend(format!("video storage: {e}")))?;
    let secret = if cfg.as_ref().map(|c| !c.is_device()).unwrap_or(false) {
        video_storage::load_secret().ok().flatten()
    } else {
        None
    };
    video_storage::build_video_store(cfg.as_ref(), video_local_root(keys_dir), secret.as_deref())
        .map_err(|e| CommandError::input(format!("video storage: {e}")))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoResolveRequest {
    pub v: u8,
    pub manifest: SignedManifest,
    pub grant: SignedGrant,
    pub policy_hash: String,
    pub now: u64,
    #[serde(default)]
    pub rendition: Option<String>,
    #[serde(default)]
    pub part: VideoPart,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ResolvedVideoBlobDto {
    pub v: u8,
    pub blob_id: String,
    pub content_type: String,
    pub rendition: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    pub part: VideoPart,
}

pub fn resolve(req: VideoResolveRequest) -> Result<ResolvedVideoBlobDto, CommandError> {
    check(req.v)?;
    let blob = resolve_video_blob(
        &req.manifest,
        &req.grant,
        &req.policy_hash,
        req.now,
        req.rendition.as_deref(),
        req.part,
    )
    .map_err(CommandError::input)?;
    Ok(ResolvedVideoBlobDto {
        v: API_VERSION,
        blob_id: blob.blob_id.to_hex(),
        content_type: blob.content_type,
        rendition: blob.rendition,
        size: blob.size,
        part: blob.part,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoManifestIdRequest {
    pub v: u8,
    pub manifest: SignedManifest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoManifestIdDto {
    pub v: u8,
    pub video_id: String,
}

pub fn manifest_id_checked(
    req: VideoManifestIdRequest,
) -> Result<VideoManifestIdDto, CommandError> {
    check(req.v)?;
    if !verify_manifest(&req.manifest) {
        return Err(CommandError::input("manifest signature is invalid"));
    }
    let video_id = manifest_id(&req.manifest.manifest).map_err(CommandError::input)?;
    Ok(VideoManifestIdDto {
        v: API_VERSION,
        video_id,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoPolicyRequest {
    pub v: u8,
    pub policy: VideoPolicy,
    pub viewer: ViewerContext,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoPolicyAccessDto {
    pub v: u8,
    pub granted: bool,
    pub role: VideoRole,
    pub capabilities: VideoCapabilities,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deny: Option<VideoDenyReason>,
}

pub fn policy_evaluate(req: VideoPolicyRequest) -> Result<VideoPolicyAccessDto, CommandError> {
    check(req.v)?;
    let access: VideoAccess = evaluate(&req.policy, &req.viewer);
    Ok(VideoPolicyAccessDto {
        v: API_VERSION,
        granted: access.granted,
        role: access.role,
        capabilities: access.capabilities,
        deny: access.deny,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoPublishRequest {
    pub v: u8,
    pub input_path: String,
    #[serde(default)]
    pub work_dir: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub policy: Option<VideoPolicy>,
    #[serde(default)]
    pub visibility: Option<video_policy::VideoVisibility>,
    #[serde(default)]
    pub password_required: bool,
    #[serde(default)]
    pub spheres: Vec<String>,
    #[serde(default)]
    pub selected_fps: Vec<String>,
    #[serde(default)]
    pub channel_id: Option<String>,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoRenditionDto {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub bitrate_bps: u32,
    pub size: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoPublishDto {
    pub v: u8,
    pub video_id: String,
    pub title: String,
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub renditions: Vec<VideoRenditionDto>,
    pub policy_hash: String,
    pub imported_at: u64,
}

/// Опубликовать локальный файл: сгенерировать ключ (он остаётся в Rust),
/// прогнать конвейер ffmpeg/HLS/шифрование, подписать манифест seed'ом
/// владельца и импортировать блобы в `video-store`. В DTO ключ не выходит.
pub fn check_version(v: u8) -> Result<(), CommandError> {
    check(v)
}

pub fn publish_at(
    keys_dir: &std::path::Path,
    seed_hex: &str,
    owner_fp: &str,
    req: VideoPublishRequest,
) -> Result<VideoPublishDto, CommandError> {
    check(req.v)?;
    let input = PathBuf::from(&req.input_path);
    if !input.is_file() {
        return Err(CommandError::input("video input not found"));
    }
    let policy = match req.policy {
        Some(p) => {
            if p.owner_fp != owner_fp {
                return Err(CommandError::input("policy owner does not match current identity"));
            }
            p
        }
        None => {
            let mut p = VideoPolicy::private(owner_fp, req.now);
            if let Some(vis) = req.visibility {
                p.visibility = vis;
                if vis != video_policy::VideoVisibility::Private {
                    p.capabilities = VideoCapabilities::public_read();
                }
            }
            p.constraints.password_required = req.password_required;
            p.spheres = req.spheres;
            p.selected_fps = req.selected_fps;
            p.channel_id = req.channel_id;
            p
        }
    };
    let policy_hash = policy.hash();
    let file_key = social_media::generate_file_key();
    let work = match req.work_dir {
        Some(dir) => PathBuf::from(dir).join(format!("publish-{}-{}", req.now, std::process::id())),
        None => keys_dir
            .join("video")
            .join("work")
            .join(format!("publish-{}-{}", req.now, std::process::id())),
    };
    std::fs::create_dir_all(&work).map_err(|e| CommandError::backend(format!("video work dir: {e}")))?;
    let options = TranscodeOptions::default();
    let produced = produce_video_with_progressive(
        "ffmpeg",
        "ffprobe",
        &ProduceRequest {
            input: &input,
            work_dir: &work,
            file_key: &file_key,
            seed_hex,
            title: &req.title,
            description: &req.description,
            policy_hash: &policy_hash,
            ts: req.now,
            options: &options,
        },
    )
    .map_err(|e| CommandError::backend(format!("video pipeline: {e}")))?;

    let record = video_store::import_encrypted_dir(
        keys_dir,
        &produced.manifest,
        &policy,
        &hex::encode(file_key),
        &produced.encrypted_dir,
        req.now,
        Vec::new(),
    )
    .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let _ = std::fs::remove_dir_all(&work);

    Ok(VideoPublishDto {
        v: API_VERSION,
        video_id: record.video_id,
        title: produced.manifest.manifest.title,
        duration_ms: produced.manifest.manifest.duration_ms,
        width: produced.manifest.manifest.width,
        height: produced.manifest.manifest.height,
        renditions: produced
            .manifest
            .manifest
            .renditions
            .iter()
            .map(|r| VideoRenditionDto {
                name: r.name.clone(),
                width: r.width,
                height: r.height,
                bitrate_bps: r.bitrate_bps,
                size: r.size,
            })
            .collect(),
        policy_hash,
        imported_at: record.imported_at,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoOwnerRenditionDto {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub bitrate_bps: u32,
    pub size: u64,
    pub progressive: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoOwnerItemDto {
    pub v: u8,
    pub video_id: String,
    pub title: String,
    pub description: String,
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub renditions: Vec<VideoOwnerRenditionDto>,
    pub visibility: video_policy::VideoVisibility,
    pub capabilities: VideoCapabilities,
    pub password_required: bool,
    #[serde(default)]
    pub expires_at: Option<u64>,
    pub imported_at: u64,
    pub grants_count: usize,
    /// Сколько грантов ещё действуют на момент списка (не истёк expires_at).
    pub active_grants: usize,
    /// Сколько раз видео открывали в плеере (локальный счётчик, без ПДн).
    #[serde(default)]
    pub views: u64,
    /// Сколько раз видео досмотрели до конца (событие `ended`, без ПДн).
    #[serde(default)]
    pub completions: u64,
    pub locators_count: usize,
    pub blobs_total: usize,
    /// Суммарный размер шифрованных данных рендишенов в байтах.
    pub size_bytes: u64,
    /// `device` — файлы только на устройстве, `partial` — загружены не все,
    /// `remote` — все блобы лежат в настроенном хранилище.
    pub storage_state: String,
    pub progressive_blob_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoPlayRequest {
    pub v: u8,
    pub video_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoPlayDto {
    pub v: u8,
    pub video_id: String,
    pub title: String,
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub mime: String,
    pub blob_id: String,
    pub url: String,
}

fn progressive_blob(record: &video_store::VideoRecord) -> Option<String> {
    record
        .manifest
        .manifest
        .renditions
        .iter()
        .find(|r| r.blob_id.is_some() && (r.name.ends_with("-mp4") || r.playlist_blob_id.is_none()))
        .and_then(|r| r.blob_id.as_ref().map(|b| b.to_hex()))
}

/// Список собственных видео из локального `video-store` (без ключа файла).
pub fn list_owner_at(keys_dir: &Path) -> Result<Vec<VideoOwnerItemDto>, CommandError> {
    let records = video_store::load_records_checked(keys_dir)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let records: Vec<_> = records.into_iter().filter(|r| !r.received).collect();
    let mut out = Vec::with_capacity(records.len());
    for r in records {
        out.push(VideoOwnerItemDto {
            v: API_VERSION,
            video_id: r.video_id.clone(),
            title: r.manifest.manifest.title.clone(),
            description: r.manifest.manifest.description.clone(),
            duration_ms: r.manifest.manifest.duration_ms,
            width: r.manifest.manifest.width,
            height: r.manifest.manifest.height,
            renditions: r
                .manifest
                .manifest
                .renditions
                .iter()
                .map(|x| VideoOwnerRenditionDto {
                    name: x.name.clone(),
                    width: x.width,
                    height: x.height,
                    bitrate_bps: x.bitrate_bps,
                    size: x.size,
                    progressive: x.blob_id.is_some(),
                })
                .collect(),
            visibility: r.policy.visibility,
            capabilities: r.policy.capabilities,
            password_required: r.policy.constraints.password_required,
            expires_at: r.policy.constraints.expires_at,
            imported_at: r.imported_at,
            grants_count: r.grants.len(),
            active_grants: {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                r.grants
                    .iter()
                    .filter(|g| g.grant.expires_at.map(|e| e > now).unwrap_or(true))
                    .count()
            },
            views: video_store::views_for(keys_dir, &r.video_id).unwrap_or(0),
            completions: video_store::completions_for(keys_dir, &r.video_id).unwrap_or(0),
            locators_count: video_store::locators_for(keys_dir, &r.video_id)
                .map(|v| v.len())
                .unwrap_or(0),
            blobs_total: video_store::manifest_blob_ids(&r).len(),
            size_bytes: r.manifest.manifest.renditions.iter().map(|x| x.size).sum(),
            storage_state: {
                let have = video_store::locators_for(keys_dir, &r.video_id)
                    .map(|v| v.len())
                    .unwrap_or(0);
                let total = video_store::manifest_blob_ids(&r).len();
                if have == 0 {
                    "device".to_string()
                } else if have < total {
                    "partial".to_string()
                } else {
                    "remote".to_string()
                }
            },
            progressive_blob_id: progressive_blob(&r),
        });
    }
    out.sort_by(|a, b| b.imported_at.cmp(&a.imported_at).then_with(|| a.video_id.cmp(&b.video_id)));
    Ok(out)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoCatalogRequest {
    pub v: u8,
    #[serde(default)]
    pub query: Option<String>,
    /// `own` | `inbox`; пусто/нет — все источники.
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub visibility: Option<video_policy::VideoVisibility>,
    /// `title` (по умолчанию) | `newest` | `size`.
    #[serde(default)]
    pub sort: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoCatalogItemDto {
    pub video_id: String,
    pub title: String,
    pub description: String,
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub visibility: video_policy::VideoVisibility,
    /// `own` — собственное видео, `inbox` — полученный пакет доступа.
    pub source: String,
    pub imported_at: u64,
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locators_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blobs_total: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoCatalogDto {
    pub v: u8,
    pub items: Vec<VideoCatalogItemDto>,
}

fn storage_state_of(record: &video_store::VideoRecord, keys_dir: &Path) -> (usize, usize, String) {
    let have = video_store::locators_for(keys_dir, &record.video_id)
        .map(|v| v.len())
        .unwrap_or(0);
    let total = video_store::manifest_blob_ids(record).len();
    let state = if have == 0 {
        "device"
    } else if have < total {
        "partial"
    } else {
        "remote"
    };
    (have, total, state.to_string())
}

/// Каталог доступных в приложении видео (свои + полученные пакеты) с
/// регистронезависимым поиском по названию/описанию. Веб-каталога нет.
pub fn catalog_at(
    keys_dir: &Path,
    req: VideoCatalogRequest,
) -> Result<VideoCatalogDto, CommandError> {
    check(req.v)?;
    let query = req.query.unwrap_or_default().trim().to_lowercase();
    let source = req.source.unwrap_or_default().trim().to_lowercase();
    let want_own = source.is_empty() || source == "own";
    let want_inbox = source.is_empty() || source == "inbox";
    let mut items = Vec::new();
    let records = video_store::load_records_checked(keys_dir)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    for r in records.into_iter().filter(|r| !r.received) {
        let m = &r.manifest.manifest;
        let hay = format!("{} {}", m.title, m.description).to_lowercase();
        if !query.is_empty() && !hay.contains(&query) {
            continue;
        }
        if !want_own {
            continue;
        }
        if req.visibility.is_some_and(|v| v != r.policy.visibility) {
            continue;
        }
        let (have, total, state) = storage_state_of(&r, keys_dir);
        items.push(VideoCatalogItemDto {
            video_id: r.video_id.clone(),
            title: m.title.clone(),
            description: m.description.clone(),
            duration_ms: m.duration_ms,
            width: m.width,
            height: m.height,
            visibility: r.policy.visibility,
            source: "own".into(),
            imported_at: r.imported_at,
            size_bytes: m.renditions.iter().map(|x| x.size).sum(),
            storage_state: Some(state),
            locators_count: Some(have),
            blobs_total: Some(total),
        });
    }
    let inbox = video_inbox::list_at(keys_dir)
        .map_err(|e| CommandError::backend(format!("video inbox: {e}")))?;
    for item in inbox {
        let hay = format!("{} {}", item.title, item.description).to_lowercase();
        if !query.is_empty() && !hay.contains(&query) {
            continue;
        }
        if !want_inbox {
            continue;
        }
        if req.visibility.is_some_and(|v| v != item.visibility) {
            continue;
        }
        items.push(VideoCatalogItemDto {
            video_id: item.video_id,
            title: item.title,
            description: item.description,
            duration_ms: item.duration_ms,
            width: item.width,
            height: item.height,
            visibility: item.visibility,
            source: "inbox".into(),
            imported_at: item.received_at,
            size_bytes: 0,
            storage_state: None,
            locators_count: None,
            blobs_total: None,
        });
    }
    let sort = req.sort.unwrap_or_default().trim().to_lowercase();
    items.sort_by(|a, b| match sort.as_str() {
        "newest" => b.imported_at.cmp(&a.imported_at).then_with(|| a.title.cmp(&b.title)),
        "size" => b.size_bytes.cmp(&a.size_bytes).then_with(|| a.title.cmp(&b.title)),
        _ => a
            .source
            .cmp(&b.source)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())),
    });
    Ok(VideoCatalogDto {
        v: API_VERSION,
        items,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoCompletionRequest {
    pub v: u8,
    pub video_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoCompletionDto {
    pub v: u8,
    pub video_id: String,
    pub completions: u64,
}

/// Отметить досмотр видео (событие `ended` плеера). Запись может быть и своей,
/// и полученной; счётчик локальный, без ПДн.
pub fn view_complete_at(
    keys_dir: &Path,
    req: VideoCompletionRequest,
) -> Result<VideoCompletionDto, CommandError> {
    check(req.v)?;
    let record = load_video_record(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    if record.is_none() {
        return Err(CommandError::input("video not found"));
    }
    let completions = video_store::record_completion(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(VideoCompletionDto {
        v: API_VERSION,
        video_id: req.video_id,
        completions,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoStatsRequest {
    pub v: u8,
}

/// Сводка локальной аналитики владельца: сколько видео и сколько показов.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoStatsDto {
    pub v: u8,
    pub videos: u64,
    pub views: u64,
    pub completions: u64,
}

/// Сводка просмотров и досмотров по своим видео (счётчики на устройстве, без ПДн).
pub fn stats_at(keys_dir: &Path, req: VideoStatsRequest) -> Result<VideoStatsDto, CommandError> {
    check(req.v)?;
    let records = video_store::load_records_checked(keys_dir)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let ids: Vec<String> = records.into_iter().map(|r| r.video_id).collect();
    let totals = video_store::totals_for(keys_dir, &ids)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(VideoStatsDto {
        v: API_VERSION,
        videos: ids.len() as u64,
        views: totals.views,
        completions: totals.completions,
    })
}

/// URL прогрессивного MP4 для `<video>`: Rust проверяет, что блоб есть в
/// локальном хранилище и принадлежит манифесту.
pub fn play_at(keys_dir: &Path, req: VideoPlayRequest) -> Result<VideoPlayDto, CommandError> {
    check(req.v)?;
    let record = load_issuable(keys_dir, &req.video_id)?;
    let blob_id = progressive_blob(&record)
        .ok_or_else(|| CommandError::input("progressive rendition not found; republish the video"))?;
    let mime = match video_store::open_video_range(
        keys_dir,
        &record.video_id,
        &blob_id,
        storage_api::Range { start: 0, end: Some(0) },
    )
    .map_err(|e| CommandError::backend(format!("video store: {e}")))?
    {
        Some(probe) => probe.mime,
        None => {
            let has_locator = video_store::locators_for(keys_dir, &record.video_id)
                .map_err(|e| CommandError::backend(format!("video store: {e}")))?
                .iter()
                .any(|l| l.blob_id.to_hex() == blob_id);
            if !has_locator {
                return Err(CommandError::input(
                    "video blob is neither local nor has a store locator",
                ));
            }
            "video/mp4".to_string()
        }
    };
    // Счётчик просмотров — локальный и без ПДн; ошибка записи не мешает показу.
    let _ = video_store::record_view(keys_dir, &record.video_id);
    Ok(VideoPlayDto {
        v: API_VERSION,
        video_id: record.video_id.clone(),
        title: record.manifest.manifest.title.clone(),
        duration_ms: record.manifest.manifest.duration_ms,
        width: record.manifest.manifest.width,
        height: record.manifest.manifest.height,
        mime,
        blob_id: blob_id.clone(),
        url: video_media_url(&record.video_id, &blob_id),
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoGrantsRequest {
    pub v: u8,
    pub video_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoGrantInfoDto {
    pub grant_id: String,
    pub subject_kind: video_grant::GrantSubjectKind,
    pub subject: String,
    pub capabilities: VideoCapabilities,
    pub issued_at: u64,
    pub expires_at: Option<u64>,
}

/// Метаданные выданных грантов видео (без ключей/обёрток): для экрана доступа.
pub fn grants_at(
    keys_dir: &Path,
    req: VideoGrantsRequest,
) -> Result<Vec<VideoGrantInfoDto>, CommandError> {
    check(req.v)?;
    let record = load_video_record(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .ok_or_else(|| CommandError::input("video not found"))?;
    Ok(record
        .grants
        .iter()
        .map(|g| VideoGrantInfoDto {
            grant_id: g.grant.grant_id.clone(),
            subject_kind: g.grant.subject_kind,
            subject: g.grant.subject.clone(),
            capabilities: g.grant.capabilities,
            issued_at: g.grant.issued_at,
            expires_at: g.grant.expires_at,
        })
        .collect())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoDeleteRequest {
    pub v: u8,
    pub video_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoDeleteDto {
    pub v: u8,
    pub video_id: String,
    pub deleted: bool,
}

pub fn delete_at(
    keys_dir: &Path,
    req: VideoDeleteRequest,
) -> Result<VideoDeleteDto, CommandError> {
    check(req.v)?;
    let store_deleted = video_store::delete_record(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let inbox_removed = video_inbox::remove_at(keys_dir, &req.video_id).unwrap_or(false);
    Ok(VideoDeleteDto {
        v: API_VERSION,
        video_id: req.video_id,
        deleted: store_deleted || inbox_removed,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoStoragePresetDto {
    pub id: String,
    pub label: String,
    pub hint: String,
    pub needs_url: bool,
    pub needs_login: bool,
    pub needs_secret: bool,
    pub needs_bucket: bool,
    pub needs_region: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoStorageDto {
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
    pub has_secret: bool,
    #[serde(default)]
    pub locators_cleared: usize,
    pub videos_count: usize,
    pub total_bytes: u64,
    pub device_count: usize,
    pub partial_count: usize,
    pub remote_count: usize,
    pub presets: Vec<VideoStoragePresetDto>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct VideoStorageSetRequest {
    pub v: u8,
    pub preset: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub login: Option<String>,
    #[serde(default)]
    pub secret: Option<String>,
    #[serde(default)]
    pub bucket: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
}

impl std::fmt::Debug for VideoStorageSetRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoStorageSetRequest")
            .field("v", &self.v)
            .field("preset", &self.preset)
            .field("url", &self.url)
            .field("login", &self.login)
            .field("secret", &self.secret.as_ref().map(|_| "<redacted>"))
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .finish()
    }
}

fn storage_presets() -> Vec<VideoStoragePresetDto> {
    ["device", "nextcloud", "webdav", "selectel", "relay"]
        .iter()
        .filter_map(|id| storage_providers::preset(id))
        .map(|p| VideoStoragePresetDto {
            id: p.id.to_string(),
            label: p.label.to_string(),
            hint: p.hint.to_string(),
            needs_url: matches!(p.id, "nextcloud" | "webdav" | "selectel" | "relay"),
            needs_login: matches!(p.id, "nextcloud" | "webdav" | "selectel"),
            needs_secret: matches!(p.id, "nextcloud" | "webdav" | "selectel" | "relay"),
            needs_bucket: p.id == "selectel",
            needs_region: p.id == "selectel",
        })
        .collect()
}

fn video_storage_dto(keys_dir: &Path) -> Result<VideoStorageDto, CommandError> {
    let cfg = video_storage::load_config(keys_dir)
        .map_err(|e| CommandError::backend(format!("video storage: {e}")))?
        .unwrap_or_else(VideoStorageConfig::device);
    let has_secret = video_storage::load_secret().ok().flatten().is_some();
    let (mut total_bytes, mut device_count, mut partial_count, mut remote_count) = (0u64, 0usize, 0usize, 0usize);
    let mut videos_count = 0usize;
    if let Ok(records) = video_store::load_records_checked(keys_dir) {
        for r in records.into_iter().filter(|r| !r.received) {
            videos_count += 1;
            total_bytes += r.manifest.manifest.renditions.iter().map(|x| x.size).sum::<u64>();
            let (_, _, state) = storage_state_of(&r, keys_dir);
            match state.as_str() {
                "device" => device_count += 1,
                "partial" => partial_count += 1,
                _ => remote_count += 1,
            }
        }
    }
    Ok(VideoStorageDto {
        v: API_VERSION,
        preset: cfg.preset,
        url: cfg.url,
        login: cfg.login,
        bucket: cfg.bucket,
        region: cfg.region,
        has_secret,
        locators_cleared: 0,
        videos_count,
        total_bytes,
        device_count,
        partial_count,
        remote_count,
        presets: storage_presets(),
    })
}

pub fn storage_get_at(keys_dir: &Path, v: u8) -> Result<VideoStorageDto, CommandError> {
    check(v)?;
    video_storage_dto(keys_dir)
}

pub fn storage_set_at(
    keys_dir: &Path,
    req: VideoStorageSetRequest,
) -> Result<VideoStorageDto, CommandError> {
    storage_set_with_license_at(keys_dir, req, None)
}

/// Как `storage_set_at`, но для Pro-пресета «relay» умеет взять read-токен
/// подписки из активной лицензии приложения, если секрет не введён: токен
/// секретный, руками его не копируют. Явно введённый секрет главнее лицензии;
/// для остальных пресетов параметр игнорируется.
pub fn storage_set_with_license_at(
    keys_dir: &Path,
    req: VideoStorageSetRequest,
    license_token: Option<&str>,
) -> Result<VideoStorageDto, CommandError> {
    check(req.v)?;
    let cfg = VideoStorageConfig {
        v: video_storage::STORAGE_VERSION,
        preset: req.preset.trim().to_string(),
        url: req.url.filter(|s| !s.trim().is_empty()),
        login: req.login.filter(|s| !s.trim().is_empty()),
        bucket: req.bucket.filter(|s| !s.trim().is_empty()),
        region: req.region.filter(|s| !s.trim().is_empty()),
    };
    cfg.validate()
        .map_err(|e| CommandError::input(format!("video storage: {e}")))?;
    let mut secret = req
        .secret
        .clone()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if cfg.needs_secret() {
        // Для «relay» пустой секрет заполняется токеном подписки из лицензии.
        let from_license = if cfg.preset == "relay" {
            license_token.map(str::trim).filter(|s| !s.is_empty())
        } else {
            None
        };
        let chosen = req
            .secret
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(from_license)
            .map(str::to_string);
        if let Some(chosen) = chosen {
            video_storage::save_secret(&chosen)
                .map_err(|e| CommandError::backend(format!("video storage: {e}")))?;
            secret = Some(chosen);
        } else {
            secret = video_storage::load_secret()
                .map_err(|e| CommandError::backend(format!("video storage: {e}")))?;
            if secret.is_none() {
                return Err(CommandError::input(
                    "video storage: secret is required for this preset",
                ));
            }
        }
    }
    // Проверяем, что провайдер вообще собирается с этими данными.
    video_storage::build_video_store(Some(&cfg), video_local_root(keys_dir), secret.as_deref())
        .map_err(|e| CommandError::input(format!("video storage: {e}")))?;
    let previous = video_storage::load_config(keys_dir).ok().flatten();
    video_storage::save_config(keys_dir, &cfg)
        .map_err(|e| CommandError::backend(format!("video storage: {e}")))?;
    let mut dto = video_storage_dto(keys_dir)?;
    if previous.as_ref() != Some(&cfg) {
        dto.locators_cleared = video_store::clear_locators(keys_dir)
            .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    }
    Ok(dto)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoPositionRequest {
    pub v: u8,
    pub video_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoPositionSetRequest {
    pub v: u8,
    pub video_id: String,
    pub position_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoPositionDto {
    pub v: u8,
    pub video_id: String,
    pub position_ms: u64,
}

pub fn position_get_at(
    keys_dir: &Path,
    req: VideoPositionRequest,
) -> Result<VideoPositionDto, CommandError> {
    check(req.v)?;
    let record = load_video_record(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .ok_or_else(|| CommandError::input("video not found"))?;
    let position = video_store::position_for(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(VideoPositionDto {
        v: API_VERSION,
        video_id: req.video_id,
        position_ms: position.min(record.manifest.manifest.duration_ms),
    })
}

pub fn position_set_at(
    keys_dir: &Path,
    req: VideoPositionSetRequest,
) -> Result<VideoPositionDto, CommandError> {
    check(req.v)?;
    let record = load_video_record(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .ok_or_else(|| CommandError::input("video not found"))?;
    let duration = record.manifest.manifest.duration_ms;
    let position = req.position_ms.min(duration);
    video_store::save_position(keys_dir, &req.video_id, position)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(VideoPositionDto {
        v: API_VERSION,
        video_id: req.video_id,
        position_ms: position,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoRevokeGrantRequest {
    pub v: u8,
    pub video_id: String,
    pub grant_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoRevokeGrantDto {
    pub v: u8,
    pub video_id: String,
    pub grant_id: String,
    pub revoked: bool,
}

pub fn revoke_grant_at(
    keys_dir: &Path,
    req: VideoRevokeGrantRequest,
) -> Result<VideoRevokeGrantDto, CommandError> {
    check(req.v)?;
    let revoked = video_store::remove_grant(keys_dir, &req.video_id, &req.grant_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(VideoRevokeGrantDto {
        v: API_VERSION,
        video_id: req.video_id,
        grant_id: req.grant_id,
        revoked,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoUploadRequest {
    pub v: u8,
    pub video_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoUploadDto {
    pub v: u8,
    pub video_id: String,
    pub uploaded: usize,
    pub total: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoReplicationReport {
    pub v: u8,
    pub videos: usize,
    pub uploaded: usize,
    pub failed: usize,
}

/// Фоновая репликация: обойти локальные видео с неполными locators и
/// догрузить недостающие блобы. Ошибка одного видео не останавливает остальные.
pub async fn replicate_pending_at(
    keys_dir: &Path,
    store: &dyn storage_api::BlobStore,
) -> Result<VideoReplicationReport, CommandError> {
    let records = video_store::load_records_checked(keys_dir)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let mut report = VideoReplicationReport {
        v: API_VERSION,
        videos: 0,
        uploaded: 0,
        failed: 0,
    };
    for record in records {
        if record.received {
            continue;
        }
        let ids = video_store::manifest_blob_ids(&record);
        let locs = match video_store::locators_for(keys_dir, &record.video_id) {
            Ok(v) => v,
            Err(_) => {
                report.failed += 1;
                continue;
            }
        };
        let complete = ids
            .iter()
            .all(|id| locs.iter().any(|l| &l.blob_id.to_hex() == id));
        if complete {
            continue;
        }
        report.videos += 1;
        match upload_video_blobs_progress(keys_dir, store, &record.video_id).await {
            Ok((_, uploaded, _)) => report.uploaded += uploaded,
            Err(_) => report.failed += 1,
        }
    }
    Ok(report)
}

/// Загрузить (реплицировать) шифроблобы видео в текущее хранилище по запросу
/// владельца; возвращает число блобов и сохраняет locators.
pub async fn upload_at(
    keys_dir: &Path,
    store: &dyn storage_api::BlobStore,
    req: VideoUploadRequest,
) -> Result<VideoUploadDto, CommandError> {
    check(req.v)?;
    let (locs, uploaded, total) = upload_video_blobs_progress(keys_dir, store, &req.video_id).await?;
    let _ = locs;
    Ok(VideoUploadDto {
        v: API_VERSION,
        video_id: req.video_id,
        uploaded,
        total,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoExportPackageRequest {
    pub v: u8,
    pub video_id: String,
    pub grant_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoPackageDto {
    pub v: u8,
    pub package_json: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoImportPackageRequest {
    pub v: u8,
    pub package_json: String,
    pub now: u64,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub link_secret: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoImportPackageDto {
    pub v: u8,
    pub video_id: String,
    pub grant_id: String,
    pub title: String,
    pub outcome: String,
}

/// Экспорт самодостаточного пакета доступа для выбранного гранта (владелец).
pub fn export_package_at(
    keys_dir: &Path,
    req: VideoExportPackageRequest,
) -> Result<VideoPackageDto, CommandError> {
    check(req.v)?;
    let record = load_video_record(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .ok_or_else(|| CommandError::input("video not found"))?;
    let grant = record
        .grants
        .iter()
        .find(|g| g.grant.grant_id == req.grant_id)
        .cloned()
        .ok_or_else(|| CommandError::input("video grant not found"))?;
    let locators = video_store::locators_for(keys_dir, &record.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let package = VideoAccessPackage::new(record.manifest.clone(), record.policy.clone(), grant)
        .map_err(|e| CommandError::input(format!("video package: {e}")))?
        .with_locators(locators);
    let package_json = package
        .to_json()
        .map_err(|e| CommandError::input(format!("video package: {e}")))?;
    Ok(VideoPackageDto {
        v: API_VERSION,
        package_json,
    })
}

/// Секрет ссылки: принимаем как «голый» секрет, так и полную ссылку
/// `sfera://video/<video_id>#<secret>` (ссылки открываются внутри приложения).
pub fn normalize_link_secret(input: &str) -> String {
    let text = input.trim();
    if let Some(rest) = text.strip_prefix("sfera://video/") {
        if let Some((_, secret)) = rest.split_once('#') {
            return secret.trim().to_string();
        }
    }
    text.to_string()
}

/// Импорт пакета доступа без адресного конверта (получен по ссылке/паролю/
/// файлу). Проверяет подписи, адресность и разблокирует грант нужным секретом;
/// только после этого кладёт пакет в inbox.
#[allow(clippy::too_many_arguments)]
pub fn import_package_at(
    keys_dir: &Path,
    own_fp: &str,
    x25519_private_hex: &str,
    pq_seed_hex: &str,
    req: VideoImportPackageRequest,
) -> Result<VideoImportPackageDto, CommandError> {
    check(req.v)?;
    let package = VideoAccessPackage::parse_json(&req.package_json)
        .map_err(|e| CommandError::input(format!("video package: {e}")))?;
    let video_id = package
        .video_id()
        .map_err(|e| CommandError::input(format!("video package: {e}")))?;
    package
        .check_subject_fp(own_fp)
        .map_err(|e| CommandError::input(e.to_string()))?;
    let policy_hash = package.policy.hash();
    let link_secret = req.link_secret.as_deref().map(normalize_link_secret);
    let _key = video_grant::unlock_grant_key(
        &package.grant,
        &video_id,
        &policy_hash,
        req.now,
        req.password.as_deref(),
        link_secret.as_deref(),
        Some(x25519_private_hex),
        Some(pq_seed_hex),
    )
    .map_err(|e| CommandError::input(format!("video grant: {e}")))?;
    let grant_id = package.grant.grant.grant_id.clone();
    let title = package.manifest.manifest.title.clone();
    let outcome = video_inbox::put_at(keys_dir, package, req.now)
        .map_err(|e| CommandError::backend(format!("video inbox: {e}")))?;
    let outcome = match outcome {
        video_inbox::PutOutcome::Inserted => "inserted",
        video_inbox::PutOutcome::Updated => "updated",
    };
    Ok(VideoImportPackageDto {
        v: API_VERSION,
        video_id,
        grant_id,
        title,
        outcome: outcome.to_string(),
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoInboxPlayRequest {
    pub v: u8,
    pub video_id: String,
    pub now: u64,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub link_secret: Option<String>,
}

/// Открыть полученное видео из inbox: разблокировать ключ гранта (PQ/пароль/
/// ссылка/public), материализовать запись в video-store с `received = true` и
/// вернуть URL плеера (блобы читаются из locators через BlobStore).
pub fn inbox_play_at(
    keys_dir: &Path,
    own_fp: &str,
    x25519_private_hex: &str,
    pq_seed_hex: &str,
    req: VideoInboxPlayRequest,
) -> Result<VideoPlayDto, CommandError> {
    check(req.v)?;
    let entry = video_inbox::entry_at(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video inbox: {e}")))?
        .ok_or_else(|| CommandError::input("received video not found"))?;
    let package = entry.package;
    package
        .check_subject_fp(own_fp)
        .map_err(|e| CommandError::input(e.to_string()))?;
    let policy_hash = package.policy.hash();
    let link_secret = req.link_secret.as_deref().map(normalize_link_secret);
    let key = video_grant::unlock_grant_key(
        &package.grant,
        &req.video_id,
        &policy_hash,
        req.now,
        req.password.as_deref(),
        link_secret.as_deref(),
        Some(x25519_private_hex),
        Some(pq_seed_hex),
    )
    .map_err(|e| CommandError::input(format!("video grant: {e}")))?;
    let record = video_store::VideoRecord {
        v: video_store::STORE_VERSION,
        video_id: req.video_id.clone(),
        manifest: package.manifest.clone(),
        policy: package.policy.clone(),
        file_key_hex: hex::encode(key),
        grants: vec![package.grant.clone()],
        received: true,
        imported_at: req.now,
    };
    video_store::save_record(keys_dir, &record)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    video_store::save_locators(keys_dir, &req.video_id, &package.blob_locators)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    play_at(keys_dir, VideoPlayRequest {
        v: API_VERSION,
        video_id: req.video_id,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoSkuSetRequest {
    pub v: u8,
    pub video_id: String,
    pub price_kopecks: u64,
    pub period_days: u32,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoSkuGetRequest {
    pub v: u8,
    pub video_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoSkuDto {
    pub v: u8,
    pub video_id: String,
    pub price_kopecks: u64,
    pub currency: String,
    pub period_days: u32,
    pub active: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoOfferOrderRequest {
    pub v: u8,
    pub link: String,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoOrderGrantDto {
    pub v: u8,
    pub order_id: String,
    pub video_id: String,
    pub recipient_fp: String,
    pub grant_id: String,
    pub delivery: String,
    pub delivery_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoOfferDto {
    pub v: u8,
    pub video_id: String,
    pub title: String,
    pub owner_fp: String,
    pub price_kopecks: u64,
    pub currency: String,
    pub period_days: u32,
    pub link: String,
    /// Ссылка для покупки: содержит владельца, цену и срок (их всё равно
    /// проверяет продавец по SKU при оплате).
    pub offer_link: String,
}

/// Распознанная ссылка-оффер для заказа.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoOfferLink {
    pub video_id: String,
    pub owner_fp: String,
    pub price_kopecks: u64,
    pub days: u32,
    pub sku: String,
}

/// `sfera://video/<id>?offer=<owner>:<price>:<days>` — ссылка покупки.
pub fn parse_offer_link(link: &str) -> Result<VideoOfferLink, CommandError> {
    let rest = link
        .trim()
        .strip_prefix("sfera://video/")
        .ok_or_else(|| CommandError::input("offer link must start with sfera://video/"))?;
    let (id, query) = rest
        .split_once('?')
        .ok_or_else(|| CommandError::input("offer link has no offer parameters"))?;
    if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(CommandError::input("offer link has invalid video id"));
    }
    let params = query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .collect::<std::collections::BTreeMap<_, _>>();
    let offer = params
        .get("offer")
        .ok_or_else(|| CommandError::input("offer link has no offer"))?;
    let (head, days) = offer
        .rsplit_once(':')
        .ok_or_else(|| CommandError::input("offer link has invalid offer"))?;
    let (owner_fp, price) = head
        .rsplit_once(':')
        .ok_or_else(|| CommandError::input("offer link has invalid offer"))?;
    let price_kopecks: u64 = price
        .parse()
        .map_err(|_| CommandError::input("offer link has invalid price"))?;
    let days: u32 = days
        .parse()
        .map_err(|_| CommandError::input("offer link has invalid period"))?;
    if owner_fp.trim().is_empty() || price_kopecks == 0 || days > 3650 {
        return Err(CommandError::input("offer link has invalid offer values"));
    }
    let video_id = id.to_ascii_lowercase();
    Ok(VideoOfferLink {
        sku: format!("video:{video_id}:{days}"),
        video_id,
        owner_fp: owner_fp.to_string(),
        price_kopecks,
        days,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoReportRequest {
    pub v: u8,
    pub video_id: String,
    pub reason: ReportReason,
    #[serde(default)]
    pub detail: String,
    pub now: u64,
}

/// Подписать жалобу на полученное видео; адресат — владелец из manifest.
pub fn report_at(
    keys_dir: &Path,
    seed_hex: &str,
    own_fp: &str,
    req: VideoReportRequest,
) -> Result<VideoReportV1, CommandError> {
    check(req.v)?;
    let entry = video_inbox::entry_at(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video inbox: {e}")))?
        .ok_or_else(|| CommandError::input("video is not in inbox"))?;
    let owner_fp = entry.package.manifest.manifest.author.fp.as_str().to_string();
    if owner_fp == own_fp {
        return Err(CommandError::input("cannot report own video"));
    }
    sign_report(seed_hex, &req.video_id, &owner_fp, req.reason, &req.detail, req.now)
        .map_err(CommandError::input)
}

/// Принять подписанную жалобу в очередь владельца (только своё видео).
pub fn import_report_at(
    keys_dir: &Path,
    own_fp: &str,
    report: VideoReportV1,
) -> Result<Vec<VideoReportV1>, CommandError> {
    if !verify_report(&report) {
        return Err(CommandError::input("invalid video report signature"));
    }
    if report.owner_fp != own_fp {
        return Err(CommandError::input("report belongs to another owner"));
    }
    let record = video_store::load_record(keys_dir, &report.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .ok_or_else(|| CommandError::input("reported video is not on this device"))?;
    if record.received {
        return Err(CommandError::input("reported video is not owned by this device"));
    }
    video_store::add_report(keys_dir, &report)
        .map_err(|e| CommandError::input(format!("video store: {e}")))?;
    reports_at(keys_dir)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoModerationResult {
    pub v: u8,
    pub video_id: String,
    pub deleted: bool,
    pub reports: Vec<VideoReportV1>,
}

/// Действие владельца по жалобе: `dismiss` — отклонить, `delete` — удалить
/// своё видео (запись/блобы/locators/позиция) и убрать жалобу.
pub fn moderate_report_at(
    keys_dir: &Path,
    own_fp: &str,
    report_sig: &str,
    action: &str,
) -> Result<VideoModerationResult, CommandError> {
    let reports = video_store::load_reports(keys_dir)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let report = reports
        .iter()
        .find(|r| r.sig == report_sig)
        .cloned()
        .ok_or_else(|| CommandError::input("report not found"))?;
    if report.owner_fp != own_fp {
        return Err(CommandError::input("report belongs to another owner"));
    }
    let deleted = match action {
        "dismiss" => false,
        "delete" => {
            let record = video_store::load_record(keys_dir, &report.video_id)
                .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
            if record.as_ref().map(|r| r.received).unwrap_or(true) {
                return Err(CommandError::input("reported video is not owned by this device"));
            }
            delete_at(
                keys_dir,
                VideoDeleteRequest { v: API_VERSION, video_id: report.video_id.clone() },
            )?
            .deleted
        }
        _ => return Err(CommandError::input("unknown moderation action")),
    };
    video_store::remove_report(keys_dir, report_sig)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(VideoModerationResult {
        v: API_VERSION,
        video_id: report.video_id,
        deleted,
        reports: reports_at(keys_dir)?,
    })
}

pub fn reports_at(keys_dir: &Path) -> Result<Vec<VideoReportV1>, CommandError> {
    video_store::load_reports(keys_dir)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))
}

/// Входящие видео без заблокированных авторов (blocklist — локальный фильтр).
pub fn inbox_at(keys_dir: &Path) -> Result<Vec<video_inbox::VideoInboxItem>, CommandError> {
    let list = video_store::load_blocklist(keys_dir)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let mut items = video_inbox::list_filtered_at(keys_dir, &list.authors)
        .map_err(|e| CommandError::backend(format!("video inbox: {e}")))?;
    items.retain(|item| !list.is_video_blocked(&item.video_id));
    Ok(items)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoRevokeOrderDto {
    pub v: u8,
    pub order_id: String,
    pub revoked: usize,
}

/// Отозвать доступ, выданный по заказу (возврат/решение владельца): убирает
/// entitlement-гранты с subject=order_id; новые выдачи по заказу станут
/// невозможны после возврата (video_purchase не признаёт возвращённый заказ).
pub fn revoke_order_at(
    keys_dir: &Path,
    order_id: &str,
) -> Result<VideoRevokeOrderDto, CommandError> {
    if order_id.trim().is_empty() {
        return Err(CommandError::input("order id is empty"));
    }
    let revoked = video_store::revoke_subject(keys_dir, order_id.trim())
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(VideoRevokeOrderDto {
        v: API_VERSION,
        order_id: order_id.trim().to_string(),
        revoked,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoReplicaSetRequest {
    pub v: u8,
    pub video_id: String,
    #[serde(default)]
    pub allowed: Vec<String>,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoReplicaDto {
    pub v: u8,
    pub video_id: String,
    pub allowed: Vec<String>,
    pub active: bool,
    pub created_at: u64,
}

fn replica_dto(doc: &ReplicaPermissionV1) -> VideoReplicaDto {
    VideoReplicaDto {
        v: API_VERSION,
        video_id: doc.video_id.clone(),
        allowed: doc.allowed.clone(),
        active: doc.active,
        created_at: doc.created_at,
    }
}

/// Разрешить реплики шифроблобов (6.3): только владелец; пустой список — запрет.
pub fn set_replica_at(
    keys_dir: &Path,
    seed_hex: &str,
    owner_fp: &str,
    req: VideoReplicaSetRequest,
) -> Result<VideoReplicaDto, CommandError> {
    check(req.v)?;
    let record = load_video_record(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .ok_or_else(|| CommandError::input("video not found"))?;
    if record.received || record.policy.owner_fp != owner_fp {
        return Err(CommandError::input("only the owner can set replicas"));
    }
    let active = !req.allowed.is_empty();
    let doc = sign_replica(seed_hex, &req.video_id, &req.allowed, req.now, active)
        .map_err(CommandError::input)?;
    video_store::save_replica(keys_dir, &doc)
        .map_err(|e| CommandError::input(format!("video store: {e}")))?;
    Ok(replica_dto(&doc))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoReplicaOfferDto {
    pub v: u8,
    pub video_id: String,
    pub title: String,
    pub owner_fp: String,
    pub allowed: Vec<String>,
    pub locators_count: usize,
    pub created_at: u64,
}

pub fn replica_offers_at(keys_dir: &Path) -> Result<Vec<VideoReplicaOfferDto>, CommandError> {
    let mut offers = video_store::load_replica_offers(keys_dir)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    offers.sort_by_key(|o| std::cmp::Reverse(o.permission.created_at));
    Ok(offers
        .into_iter()
        .map(|o| VideoReplicaOfferDto {
            v: API_VERSION,
            video_id: o.permission.video_id.clone(),
            title: o.manifest.manifest.title.clone(),
            owner_fp: o.manifest.manifest.author.fp.as_str().to_string(),
            allowed: o.permission.allowed.clone(),
            locators_count: o.locators.len(),
            created_at: o.permission.created_at,
        })
        .collect())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoReplicaFetchDto {
    pub v: u8,
    pub video_id: String,
    pub fetched: usize,
    pub total: usize,
}

/// Реплика забирает шифроблобы из locators оффера и складывает их локально
/// (только шифротекст; ключа и прав здесь нет).
pub async fn replica_fetch_at(
    keys_dir: &Path,
    video_id: &str,
) -> Result<VideoReplicaFetchDto, CommandError> {
    let offer = video_store::load_replica_offer(keys_dir, video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .ok_or_else(|| CommandError::input("replica offer not found"))?;
    let store = video_store_handle(keys_dir)?;
    let mut fetched = 0usize;
    let total = offer.locators.len();
    for loc in &offer.locators {
        let blob_id = loc.blob_id.to_hex();
        if video_store::read_blob(keys_dir, &blob_id)
            .map_err(|e| CommandError::backend(format!("video store: {e}")))?
            .is_some()
        {
            fetched += 1;
            continue;
        }
        let mut reader = store
            .get(loc, None)
            .await
            .map_err(|e| CommandError::backend(format!("replica fetch: {e}")))?;
        use tokio::io::AsyncReadExt;
        let mut bytes = Vec::new();
        reader
            .read_to_end(&mut bytes)
            .await
            .map_err(|e| CommandError::backend(format!("replica read: {e}")))?;
        if !video_store::verify_blob_bytes(&bytes, &blob_id) {
            return Err(CommandError::input(format!(
                "replica blob hash mismatch: {blob_id}"
            )));
        }
        video_store::save_blob(keys_dir, &blob_id, &bytes)
            .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
        fetched += 1;
    }
    let _ = video_store::save_locators(keys_dir, video_id, &offer.locators);
    Ok(VideoReplicaFetchDto {
        v: API_VERSION,
        video_id: video_id.to_string(),
        fetched,
        total,
    })
}

/// Собрать текущий оффер реплики (разрешение + manifest/policy + актуальные
/// locators). None — реплики не разрешены/не активны.
pub fn build_replica_offer_at(
    keys_dir: &Path,
    video_id: &str,
) -> Result<Option<video_replica::ReplicaOfferV1>, CommandError> {
    let Some(permission) = video_store::load_replica(keys_dir, video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .filter(|d| d.active)
    else {
        return Ok(None);
    };
    let record = load_issuable(keys_dir, video_id)?;
    let locators = video_store::locators_for(keys_dir, video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let offer = video_replica::ReplicaOfferV1 {
        v: video_replica::OFFER_VERSION,
        kind: video_replica::OFFER_KIND.into(),
        permission,
        manifest: record.manifest.clone(),
        policy: record.policy.clone(),
        locators,
    };
    if !offer.verify() {
        return Err(CommandError::input("replica offer verification failed"));
    }
    Ok(Some(offer))
}

/// Видео владельца, у которых есть активное разрешение на реплики: им нужно
/// переслать обновлённый оффер после фоновой репликации (новые/заменённые
/// шифроблобы + locators). Полученные записи (replicas) пропускаются.
pub fn replica_offer_refresh_ids(keys_dir: &Path) -> Result<Vec<String>, CommandError> {
    let records = video_store::load_records_checked(keys_dir)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let mut ids = Vec::new();
    for record in records {
        if record.received {
            continue;
        }
        let active = video_store::load_replica(keys_dir, &record.video_id)
            .map_err(|e| CommandError::backend(format!("video store: {e}")))?
            .is_some_and(|doc| doc.active);
        if active {
            ids.push(record.video_id);
        }
    }
    Ok(ids)
}

pub fn get_replica_at(
    keys_dir: &Path,
    video_id: &str,
) -> Result<Option<VideoReplicaDto>, CommandError> {
    let doc = video_store::load_replica(keys_dir, video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(doc.as_ref().map(replica_dto))
}

/// Витрина владельца: свои видео с активным SKU. Покупатель видит цену и
/// ссылку `sfera://video/<id>`; ключ/права остаются в Rust и без оплаты не уходят.
pub fn offers_at(keys_dir: &Path) -> Result<Vec<VideoOfferDto>, CommandError> {
    let records = video_store::load_records_checked(keys_dir)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let mut out = Vec::new();
    for record in records {
        if record.received || !record.policy.capabilities.view {
            continue;
        }
        let Some(sku) = video_store::load_sku(keys_dir, &record.video_id)
            .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        else {
            continue;
        };
        if !sku.active {
            continue;
        }
        out.push(VideoOfferDto {
            v: API_VERSION,
            video_id: record.video_id.clone(),
            title: record.manifest.manifest.title.clone(),
            owner_fp: record.policy.owner_fp.clone(),
            price_kopecks: sku.price_kopecks,
            currency: sku.currency.clone(),
            period_days: sku.period_days,
            link: format!("sfera://video/{}", record.video_id),
            offer_link: format!(
                "sfera://video/{}?offer={}:{}:{}",
                record.video_id,
                record.policy.owner_fp,
                sku.price_kopecks,
                sku.period_days
            ),
        });
    }
    out.sort_by(|a, b| a.title.cmp(&b.title).then(a.video_id.cmp(&b.video_id)));
    Ok(out)
}

fn sku_dto(sku: &VideoSkuV1) -> VideoSkuDto {
    VideoSkuDto {
        v: API_VERSION,
        video_id: sku.video_id.clone(),
        price_kopecks: sku.price_kopecks,
        currency: sku.currency.clone(),
        period_days: sku.period_days,
        active: sku.active,
    }
}

pub fn set_sku_at(
    keys_dir: &Path,
    seed_hex: &str,
    owner_fp: &str,
    req: VideoSkuSetRequest,
) -> Result<VideoSkuDto, CommandError> {
    check(req.v)?;
    let record = load_video_record(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .ok_or_else(|| CommandError::input("video not found"))?;
    if record.received || record.policy.owner_fp != owner_fp {
        return Err(CommandError::input("only the owner can set video price"));
    }
    let sku = sign_sku(
        seed_hex,
        VideoSkuV1 {
            v: SKU_VERSION,
            kind: SKU_KIND.into(),
            owner: record.manifest.manifest.author.clone(),
            video_id: req.video_id,
            price_kopecks: req.price_kopecks,
            currency: "RUB".into(),
            period_days: req.period_days,
            created_at: req.now,
            active: true,
            sig: String::new(),
        },
    )
    .map_err(|e| CommandError::input(format!("video sku: {e}")))?;
    video_store::save_sku(keys_dir, &sku)
        .map_err(|e| CommandError::input(format!("video store: {e}")))?;
    Ok(sku_dto(&sku))
}

/// Убрать цену с видео (сделать бесплатным/непродаваемым); только владелец.
pub fn clear_sku_at(
    keys_dir: &Path,
    owner_fp: &str,
    video_id: &str,
) -> Result<bool, CommandError> {
    let record = load_video_record(keys_dir, video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .ok_or_else(|| CommandError::input("video not found"))?;
    if record.received || record.policy.owner_fp != owner_fp {
        return Err(CommandError::input("only the owner can clear video price"));
    }
    video_store::remove_sku(keys_dir, video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))
}

pub fn get_sku_at(
    keys_dir: &Path,
    req: VideoSkuGetRequest,
) -> Result<Option<VideoSkuDto>, CommandError> {
    check(req.v)?;
    let sku = video_store::load_sku(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(sku.as_ref().map(sku_dto))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoIssueEntitlementRequest {
    pub v: u8,
    pub video_id: String,
    pub recipient_fp: String,
    pub entitlement_id: String,
    pub entitlement: CreatorEntitlement,
    pub now: u64,
}

/// Выдать грант на видео по действующему подписочному праву (paid channel
/// entitlement): владелец проверяет подпись/срок/получателя права и упаковывает
/// ключ видео адресно получателю. Сам платёж/выдача права живут в платёжном слое.
#[allow(clippy::too_many_arguments)]
pub fn issue_entitlement_grant_at(
    keys_dir: &Path,
    seed_hex: &str,
    owner_fp: &str,
    linked: &[LinkedContact],
    sender: &SenderKeyMaterial,
    req: VideoIssueEntitlementRequest,
) -> Result<VideoGrantDto, CommandError> {
    check(req.v)?;
    let record = load_issuable(keys_dir, &req.video_id)?;
    let pub_key = social_model::post::public_key_hex(seed_hex).map_err(CommandError::input)?;
    let issuer = social_model::Author::from_public_key_hex(&pub_key)
        .map_err(|e| CommandError::input(e.to_string()))?;
    let creator = Fingerprint::from_str(req.entitlement.creator.as_str());
    let subject = Fingerprint::from_str(req.entitlement.subject.as_str());
    check_entitlement(&req.entitlement, &issuer, &creator, &subject, req.now)
        .map_err(|e| CommandError::input(format!("entitlement: {e}")))?;
    if creator.as_str() != owner_fp {
        return Err(CommandError::input("entitlement belongs to another creator"));
    }
    if subject.as_str() != req.recipient_fp {
        return Err(CommandError::input("entitlement belongs to another recipient"));
    }
    if let Some(existing) =
        video_store::grant_by_subject(keys_dir, &record.video_id, &req.entitlement_id)
            .map_err(|e| CommandError::backend(format!("video store: {e}")))?
    {
        return Ok(VideoGrantDto { v: API_VERSION, grant: existing });
    }
    let grant = issue_paid_grant_for(
        keys_dir,
        seed_hex,
        owner_fp,
        linked,
        sender,
        &record,
        &req.recipient_fp,
        &req.entitlement_id,
        req.now,
        Some(req.entitlement.period_end),
    )?;
    Ok(VideoGrantDto { v: API_VERSION, grant })
}

/// Адресный грант для платного видео: получатель уже подтверждён (правом
/// подписки или оплаченным заказом), здесь только проверка платности политики
/// и упаковка ключа. Никаких новых решений о доступе JS не принимает.
#[allow(clippy::too_many_arguments)]
pub fn issue_paid_grant_for(
    keys_dir: &Path,
    seed_hex: &str,
    owner_fp: &str,
    linked: &[LinkedContact],
    sender: &SenderKeyMaterial,
    record: &video_store::VideoRecord,
    recipient_fp: &str,
    entitlement_id: &str,
    now: u64,
    expires_at: Option<u64>,
) -> Result<video_grant::SignedGrant, CommandError> {
    if record.received || record.policy.owner_fp != owner_fp {
        return Err(CommandError::input("video does not belong to this owner"));
    }
    if !record.policy.constraints.paid_required
        && record.policy.visibility != video_policy::VideoVisibility::Subscribers
    {
        return Err(CommandError::input(
            "this video policy is not paid/subscribers-only",
        ));
    }
    let lc = linked
        .iter()
        .find(|lc| lc.fp.as_str() == recipient_fp)
        .ok_or_else(|| CommandError::input("recipient has no linked keys"))?;
    let mut material = RecipientKeyMaterial::from_linked(lc);
    let delivery_fp = Fingerprint::from_public_key_hex(&lc.x25519_pub)
        .map_err(|_| CommandError::input("recipient delivery key is invalid"))?;
    material.fp = delivery_fp;
    if !material.can_seal() {
        return Err(CommandError::input("recipient has no X25519/PQ public keys"));
    }
    let mut subscribed_channels = Vec::new();
    if let Some(ch) = record.policy.channel_id.clone() {
        subscribed_channels.push(ch);
    }
    let viewer = video_policy::ViewerContext {
        viewer_fp: Some(recipient_fp.trim().to_string()),
        role: video_policy::VideoRole::Viewer,
        relation: social_rights::RelationState::Contact,
        spheres: Vec::new(),
        subscribed_channels,
        link_access: false,
        password_unlocked: false,
        paid_entitlement: true,
        now,
    };
    let grant = video_issue::issue_entitlement_with_expiry(
        seed_hex,
        fresh_grant_id("ent"),
        &record.video_id,
        &record.policy,
        &record.file_key_hex,
        entitlement_id,
        &material,
        sender,
        &viewer,
        now,
        expires_at,
    )
    .map_err(issue_err)?;
    video_store::add_grant(keys_dir, &record.video_id, grant.clone())
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let _ = video_store::remember_grant_recipient(keys_dir, &grant.grant.grant_id, recipient_fp);
    Ok(grant)
}

/// Найти SKU видео и сверить срок позиции заказа до выставления счёта.
pub fn sku_for_order_days(
    keys_dir: &Path,
    video_id: &str,
    days: u32,
) -> Result<video_sku::VideoSkuV1, CommandError> {
    let sku = video_store::load_sku(keys_dir, video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .ok_or_else(|| CommandError::input("video has no price"))?;
    if !sku.active {
        return Err(CommandError::input("video sku is inactive"));
    }
    if sku.period_days != days {
        return Err(CommandError::input("order period does not match video sku"));
    }
    Ok(sku)
}

/// Проверить SKU и оплату заказа: позиция должна совпадать с видео, срок — с
/// SKU, сумма — не меньше цены. Возвращает SKU для дальнейшей выдачи гранта.
pub fn sku_for_purchase(
    keys_dir: &Path,
    purchase: &social_app::VideoPurchase,
) -> Result<video_sku::VideoSkuV1, CommandError> {
    let sku = video_store::load_sku(keys_dir, &purchase.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .ok_or_else(|| CommandError::input("video has no price"))?;
    if !sku.active {
        return Err(CommandError::input("video sku is inactive"));
    }
    if purchase.days != sku.period_days {
        return Err(CommandError::input("order period does not match video sku"));
    }
    if purchase.paid_kopecks < sku.price_kopecks {
        return Err(CommandError::input("paid amount is less than video price"));
    }
    Ok(sku)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoSendGrantRequest {
    pub v: u8,
    pub video_id: String,
    pub grant_id: String,
    pub now: u64,
    #[serde(default)]
    pub address: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoSendGrantDto {
    pub v: u8,
    pub video_id: String,
    pub grant_id: String,
    pub delivery: String,
    pub delivery_id: String,
}

/// Подготовить адресный конверт с пакетом доступа (манифест+политика+грант).
/// Автоматическая доставка возможна только для PQ-гранта с ключами и адресом
/// получателя; ссылка/пароль/public клиент распространяет сам.
pub fn prepare_grant_delivery(
    keys_dir: &Path,
    record: &video_store::VideoRecord,
    grant_id: &str,
    sender: &SenderKeyMaterial,
    linked: &[LinkedContact],
    address_override: Option<&str>,
) -> Result<(String, String, String), CommandError> {
    prepare_grant_delivery_to(
        keys_dir,
        record,
        grant_id,
        None,
        sender,
        linked,
        address_override,
    )
}

/// Вариант с явным отпечатком получателя: у entitlement-гранта subject — id
/// права/заказа, а не fp, и по нему связанный контакт не найти.
#[allow(clippy::too_many_arguments)]
pub fn prepare_grant_delivery_to(
    keys_dir: &Path,
    record: &video_store::VideoRecord,
    grant_id: &str,
    recipient_fp: Option<&str>,
    sender: &SenderKeyMaterial,
    linked: &[LinkedContact],
    address_override: Option<&str>,
) -> Result<(String, String, String), CommandError> {
    let grant = record
        .grants
        .iter()
        .find(|g| g.grant.grant_id == grant_id)
        .cloned()
        .ok_or_else(|| CommandError::input("video grant not found"))?;
    let locators = video_store::locators_for(keys_dir, &record.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let package = VideoAccessPackage::new(record.manifest.clone(), record.policy.clone(), grant.clone())
        .map_err(|e| CommandError::input(format!("video package: {e}")))?
        .with_locators(locators);
    let subject_fp = match recipient_fp {
        Some(fp) => fp.to_string(),
        None => {
            if grant.grant.subject_kind == video_grant::GrantSubjectKind::Entitlement {
                video_store::grant_recipient(keys_dir, &grant.grant.grant_id)
                    .map_err(|e| CommandError::backend(format!("video store: {e}")))?
                    .unwrap_or_else(|| grant.grant.subject.clone())
            } else {
                grant.grant.subject.clone()
            }
        }
    };
    let lc = match linked
        .iter()
        .find(|lc| lc.fp.as_str() == subject_fp)
        .or_else(|| {
            address_override
                .map(str::trim)
                .filter(|a| !a.is_empty())
                .and_then(|a| linked.iter().find(|lc| lc.address == a))
        }) {
        Some(lc) => lc,
        None => {
            return Err(CommandError::input(
                "recipient has no linked keys for delivered grant",
            ));
        }
    };
    let address = address_override
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| lc.address.trim().to_string());
    if address.is_empty() {
        return Err(CommandError::input("recipient address is unknown"));
    }
    let mut material = RecipientKeyMaterial::from_linked(lc);
    let delivery_fp = Fingerprint::from_public_key_hex(&lc.x25519_pub)
        .map_err(|_| CommandError::input("recipient delivery key is invalid"))?;
    material.fp = delivery_fp;
    if !material.can_seal() {
        return Err(CommandError::input("recipient has no X25519/PQ public keys"));
    }
    let plaintext = package
        .to_json()
        .map_err(|e| CommandError::input(format!("video package: {e}")))?;
    let envelope = social_delivery::seal_payload(&plaintext, sender, &material)
        .map_err(|e| CommandError::input(e.to_string()))?;
    let wire = serde_json::to_string(&envelope)
        .map_err(|e| CommandError::backend(format!("video envelope: {e}")))?;
    let delivery_id = format!("video-grant:{}:{}", record.video_id, grant_id);
    Ok((delivery_id, address, wire))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoPublishLibraryRequest {
    pub v: u8,
    pub blob_id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub visibility: Option<video_policy::VideoVisibility>,
    #[serde(default)]
    pub password_required: bool,
    #[serde(default)]
    pub spheres: Vec<String>,
    #[serde(default)]
    pub selected_fps: Vec<String>,
    #[serde(default)]
    pub channel_id: Option<String>,
    pub now: u64,
}

/// Загрузить все шифроблобы записи в текущее `BlobStore` и запомнить
/// locators для потокового чтения получателем (сервер видит только шифротекст).
pub async fn upload_video_blobs_progress(
    keys_dir: &Path,
    store: &dyn storage_api::BlobStore,
    video_id: &str,
) -> Result<(Vec<storage_api::Locator>, usize, usize), CommandError> {
    let record = load_video_record(keys_dir, video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .ok_or_else(|| CommandError::input("video not found"))?;
    let ids = video_store::manifest_blob_ids(&record);
    let total = ids.len();
    let existing = video_store::locators_for(keys_dir, video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let mut locators: Vec<storage_api::Locator> = existing
        .into_iter()
        .filter(|l| ids.iter().any(|id| id == &l.blob_id.to_hex()))
        .collect();
    let existing_ids: std::collections::BTreeSet<String> =
        locators.iter().map(|l| l.blob_id.to_hex()).collect();
    let mut uploaded = 0usize;
    for id in ids {
        if existing_ids.contains(&id) {
            continue;
        }
        let bytes = video_store::read_blob(keys_dir, &id)
            .map_err(|e| CommandError::backend(format!("video store: {e}")))?
            .ok_or_else(|| CommandError::input(format!("video blob is missing locally: {id}")))?;
        let parsed = storage_api::BlobId::from_str(&id).map_err(CommandError::input)?;
        let size = bytes.len() as u64;
        let loc = store
            .put(&parsed, Box::new(std::io::Cursor::new(bytes)), size)
            .await
            .map_err(|e| CommandError::backend(format!("store upload: {e}")))?;
        locators.push(loc);
        uploaded += 1;
        // Сохраняем прогресс после каждого блоба: обрыв не требует начинать заново.
        video_store::save_locators(keys_dir, &record.video_id, &locators)
            .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    }
    if uploaded == 0 {
        video_store::save_locators(keys_dir, &record.video_id, &locators)
            .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    }
    Ok((locators, uploaded, total))
}

pub async fn upload_video_blobs(
    keys_dir: &Path,
    store: &dyn storage_api::BlobStore,
    video_id: &str,
) -> Result<Vec<storage_api::Locator>, CommandError> {
    let (locators, _, _) = upload_video_blobs_progress(keys_dir, store, video_id).await?;
    Ok(locators)
}

/// Опубликовать видео из уже зашифрованной библиотеки: расшифровать файл
/// кусками Range в потоковый temp, прогнать конвейер и импортировать в
/// `video-store`. Ключ файла остаётся в Rust, исходник удаляется.
#[allow(clippy::too_many_arguments)]
pub async fn publish_library_at(
    keys_dir: &Path,
    seed_hex: &str,
    owner_fp: &str,
    store: &dyn storage_api::BlobStore,
    req: VideoPublishLibraryRequest,
) -> Result<VideoPublishDto, CommandError> {
    check(req.v)?;
    let entry = social_library::load_at(keys_dir)
        .map_err(|e| CommandError::backend(format!("library: {e}")))?
        .into_iter()
        .find(|e| e.blob_id == req.blob_id)
        .ok_or_else(|| CommandError::input("library file not found"))?;
    if !entry.mime.starts_with("video/") {
        return Err(CommandError::input("library file is not a video"));
    }
    let probe = social_library::open_range_at(
        keys_dir,
        store,
        &req.blob_id,
        storage_api::Range { start: 0, end: Some(0) },
    )
    .await
    .map_err(|e| CommandError::backend(format!("library: {e}")))?
    .ok_or_else(|| CommandError::input("library file not found"))?;
    let total = probe.size;
    if total == 0 {
        return Err(CommandError::input("library video is empty"));
    }
    let work_root = keys_dir
        .join("video")
        .join("work")
        .join(format!("publish-lib-{}-{}", req.now, std::process::id()));
    std::fs::create_dir_all(&work_root)
        .map_err(|e| CommandError::backend(format!("video work dir: {e}")))?;
    let source_path = work_root.join("source.mp4");
    let mut source = std::fs::File::create(&source_path)
        .map_err(|e| CommandError::backend(format!("video source: {e}")))?;
    use std::io::Write as _;
    let chunk = social_library::MAX_RANGE_BYTES.max(1);
    let mut start = 0u64;
    while start < total {
        let end = (start + chunk).min(total);
        let range = storage_api::Range::new(start, Some(end)).map_err(CommandError::input)?;
        let opened = social_library::open_range_at(keys_dir, store, &req.blob_id, range)
            .await
            .map_err(|e| CommandError::backend(format!("library: {e}")))?
            .ok_or_else(|| CommandError::input("library file not found"))?;
        source
            .write_all(&opened.bytes)
            .map_err(|e| CommandError::backend(format!("video source: {e}")))?;
        if opened.bytes.is_empty() {
            return Err(CommandError::backend("library stream returned no bytes"));
        }
        start = end;
    }
    drop(source);
    let publish_req = VideoPublishRequest {
        v: API_VERSION,
        input_path: source_path.display().to_string(),
        work_dir: Some(work_root.display().to_string()),
        title: req.title,
        description: req.description,
        policy: None,
        visibility: req.visibility,
        password_required: req.password_required,
        spheres: req.spheres,
        selected_fps: req.selected_fps,
        channel_id: req.channel_id,
        now: req.now,
    };
    let seed = seed_hex.to_string();
    let owner = owner_fp.to_string();
    let keys = keys_dir.to_path_buf();
    let result = tokio::task::spawn_blocking(move || publish_at(&keys, &seed, &owner, publish_req))
        .await
        .map_err(|e| CommandError::backend(format!("video publish task: {e}")))?;
    let _ = std::fs::remove_dir_all(&work_root);
    result
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoAudienceRequest {
    pub v: u8,
    pub video_id: String,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoIssuedGrantDto {
    pub fingerprint: String,
    pub grant_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoSkippedRecipientDto {
    pub fingerprint: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoAudienceGrantDto {
    pub v: u8,
    pub video_id: String,
    pub issued: Vec<VideoIssuedGrantDto>,
    pub skipped: Vec<VideoSkippedRecipientDto>,
}

/// Выдать адресные PQ-гранты всей аудитории политики. Набор получателей
/// определяется только политикой и книгами Rust: контакты/сферы/выбранные/
/// подписчики канала; заблокированные и без ключей попадают в `skipped`.
#[allow(clippy::too_many_arguments)]
pub fn issue_audience_at(
    keys_dir: &Path,
    record: &video_store::VideoRecord,
    seed_hex: &str,
    owner_fp: &str,
    sender: &SenderKeyMaterial,
    contacts: &ContactBook,
    linked: &[LinkedContact],
    paid_book: Option<&ChannelBook>,
    req: VideoAudienceRequest,
) -> Result<VideoAudienceGrantDto, CommandError> {
    check(req.v)?;
    let policy = &record.policy;
    if policy.constraints.password_required {
        return Err(CommandError::input(
            "password policy: issue a password grant instead of audience grants",
        ));
    }
    let visibility = policy.visibility;
    let accepted: BTreeMap<String, social_contacts::ContactRecord> = contacts
        .contacts()
        .map(|c| (c.fp.as_str().to_string(), c.clone()))
        .collect();
    let mut by_fp: BTreeMap<String, &LinkedContact> = BTreeMap::new();
    let mut by_addr: BTreeMap<String, &LinkedContact> = BTreeMap::new();
    for lc in linked {
        by_fp.entry(lc.fp.as_str().to_string()).or_insert(lc);
        if !lc.address.is_empty() {
            by_addr.entry(lc.address.clone()).or_insert(lc);
        }
    }
    let subscribers_channel: Option<String> = match visibility {
        video_policy::VideoVisibility::Contacts
        | video_policy::VideoVisibility::Spheres
        | video_policy::VideoVisibility::Selected => None,
        video_policy::VideoVisibility::Subscribers => {
            let channel_id = policy
                .channel_id
                .clone()
                .ok_or_else(|| CommandError::input("subscribers policy needs channel_id"))?;
            let book = paid_book.ok_or_else(|| CommandError::backend("paid channel book unavailable"))?;
            let channel = book
                .get(&channel_id)
                .ok_or_else(|| CommandError::input("subscribers channel not found"))?;
            if channel.creator().as_str() != owner_fp {
                return Err(CommandError::input("subscribers channel belongs to another creator"));
            }
            Some(channel_id)
        }
        _ => {
            return Err(CommandError::input(
                "this policy visibility does not use addressed audience grants",
            ));
        }
    };

    let mut candidates: Vec<String> = match visibility {
        video_policy::VideoVisibility::Contacts => accepted.keys().cloned().collect(),
        video_policy::VideoVisibility::Spheres => accepted
            .iter()
            .filter(|(_, c)| {
                c.spheres
                    .iter()
                    .any(|s| policy.spheres.iter().any(|p| p == s))
            })
            .map(|(fp, _)| fp.clone())
            .collect(),
        video_policy::VideoVisibility::Selected => {
            policy.selected_fps.iter().cloned().collect()
        }
        video_policy::VideoVisibility::Subscribers => {
            let channel_id = subscribers_channel.as_deref().unwrap_or("");
            paid_book
                .and_then(|b| b.get(channel_id))
                .map(|ch| {
                    ch.subscribers()
                        .filter(|fp| *fp != owner_fp)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        }
        _ => Vec::new(),
    };
    candidates.sort();
    candidates.dedup();

    let mut grants = Vec::new();
    let mut issued = Vec::new();
    let mut skipped = Vec::new();
    for fp in candidates {
        if fp == owner_fp {
            continue;
        }
        let contact_record = accepted.get(&fp);
        let lc = by_fp.get(&fp).copied().or_else(|| {
            contact_record
                .filter(|c| !c.address.is_empty())
                .and_then(|c| by_addr.get(&c.address).copied())
        });
        let Some(lc) = lc else {
            skipped.push(VideoSkippedRecipientDto {
                fingerprint: fp,
                reason: "no_keys".into(),
            });
            continue;
        };
        let mut material = RecipientKeyMaterial::from_linked(lc);
        let Ok(delivery_fp) = Fingerprint::from_public_key_hex(&lc.x25519_pub) else {
            skipped.push(VideoSkippedRecipientDto {
                fingerprint: fp,
                reason: "bad_keys".into(),
            });
            continue;
        };
        material.fp = delivery_fp;
        if !material.can_seal() {
            skipped.push(VideoSkippedRecipientDto {
                fingerprint: fp,
                reason: "missing_keys".into(),
            });
            continue;
        }
        let parsed_fp = Fingerprint::from_str(&fp);
        let relation = contacts.state_of(&parsed_fp);
        let spheres = contact_record.map(|c| c.spheres.clone()).unwrap_or_default();
        let subscribed_channels: Vec<String> = subscribers_channel
            .as_ref()
            .map(|id| vec![id.clone()])
            .unwrap_or_default();
        let paid_entitlement = !subscribed_channels.is_empty();
        let viewer = video_policy::ViewerContext {
            viewer_fp: Some(fp.clone()),
            role: video_policy::VideoRole::Viewer,
            relation,
            spheres,
            subscribed_channels,
            link_access: false,
            password_unlocked: false,
            paid_entitlement,
            now: req.now,
        };
        match issue_recipient(
            seed_hex,
            fresh_grant_id("rcp"),
            &record.video_id,
            policy,
            &record.file_key_hex,
            fp.clone(),
            &material,
            sender,
            &viewer,
            req.now,
        ) {
            Ok(grant) => {
                issued.push(VideoIssuedGrantDto {
                    fingerprint: fp,
                    grant_id: grant.grant.grant_id.clone(),
                });
                grants.push(grant);
            }
            Err(e) => skipped.push(VideoSkippedRecipientDto {
                fingerprint: fp,
                reason: e.to_string(),
            }),
        }
    }
    if !grants.is_empty() {
        video_store::add_grants(keys_dir, &record.video_id, &grants)
            .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    }
    Ok(VideoAudienceGrantDto {
        v: API_VERSION,
        video_id: record.video_id.clone(),
        issued,
        skipped,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoIssueRequest {
    pub v: u8,
    pub video_id: String,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoIssuePasswordRequest {
    pub v: u8,
    pub video_id: String,
    pub now: u64,
    pub password: String,
}

/// DTO выданного гранта: ключ файла внутри обёртки, но не в открытом виде
/// (кроме осознанно публичного видео).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoGrantDto {
    pub v: u8,
    pub grant: video_grant::SignedGrant,
}

/// DTO ссылочного гранта: секрет ссылки возвращается владельцу один раз,
/// в грант и логи не попадает.
#[derive(Clone, Serialize, Deserialize)]
pub struct VideoLinkGrantDto {
    pub v: u8,
    pub grant: video_grant::SignedGrant,
    pub link_secret_hex: String,
    pub link_id: String,
    pub url: String,
}

pub(crate) fn load_issuable(
    keys_dir: &std::path::Path,
    video_id: &str,
) -> Result<video_store::VideoRecord, CommandError> {
    let record = load_video_record(keys_dir, video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .ok_or_else(|| CommandError::input("video not found"))?;
    if record.manifest.manifest.policy_hash != record.policy.hash() {
        return Err(CommandError::input(
            "video policy does not match manifest; republish the video",
        ));
    }
    Ok(record)
}

fn issue_err(e: video_issue::IssueError) -> CommandError {
    CommandError::input(format!("video grant: {e}"))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoUpdateVisibilityRequest {
    pub v: u8,
    pub video_id: String,
    pub visibility: video_policy::VideoVisibility,
    #[serde(default)]
    pub password_required: Option<bool>,
    /// Срок действия в секундах от `now`: `None` — не менять, `0` — снять срок.
    #[serde(default)]
    pub valid_for_seconds: Option<u64>,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoUpdateVisibilityDto {
    pub v: u8,
    pub old_video_id: String,
    pub video_id: String,
    pub visibility: video_policy::VideoVisibility,
    pub policy_hash: String,
}

/// Сменить видимость видео владельцем: политика получает предыдущий хеш,
/// манифест переподписывается, запись переезжает на новый `video_id`,
/// старые гранты и ссылки перестают действовать; блобы и locators сохраняются.
pub fn update_visibility_at(
    keys_dir: &std::path::Path,
    seed_hex: &str,
    owner_fp: &str,
    req: VideoUpdateVisibilityRequest,
) -> Result<VideoUpdateVisibilityDto, CommandError> {
    check(req.v)?;
    let record = load_video_record(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
        .ok_or_else(|| CommandError::input("video not found"))?;
    if record.received || record.policy.owner_fp != owner_fp {
        return Err(CommandError::input(
            "only the owner can change video visibility",
        ));
    }
    if record.manifest.manifest.policy_hash != record.policy.hash() {
        return Err(CommandError::input(
            "video policy does not match manifest; republish the video",
        ));
    }
    let old_hash = record.policy.hash();
    let mut policy = record.policy.clone();
    policy.previous_policy_hash = Some(old_hash);
    policy.updated_at = req.now;
    policy.visibility = req.visibility;
    if let Some(pw) = req.password_required {
        policy.constraints.password_required = pw;
    }
    if let Some(secs) = req.valid_for_seconds {
        policy.constraints.expires_at = if secs == 0 {
            None
        } else {
            Some(req.now.saturating_add(secs))
        };
    }
    if req.visibility == video_policy::VideoVisibility::Private {
        policy.capabilities = VideoCapabilities::none();
    } else {
        policy.capabilities = VideoCapabilities::public_read();
    }
    let new_hash = policy.hash();
    let mut body = record.manifest.manifest.clone();
    body.ts = req.now;
    body.policy_hash = new_hash.clone();
    let signed = sign_manifest(seed_hex, &body).map_err(CommandError::input)?;
    if !verify_manifest(&signed) {
        return Err(CommandError::input("manifest signature is invalid"));
    }
    let old_sku = video_store::load_sku(keys_dir, &req.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let rotated = video_store::rotate_policy_record(keys_dir, &req.video_id, signed, policy)
        .map_err(|e| CommandError::input(format!("video store: {e}")))?;
    if let Some(old_sku) = old_sku {
        let moved = sign_sku(
            seed_hex,
            VideoSkuV1 { video_id: rotated.video_id.clone(), ..old_sku },
        )
        .map_err(CommandError::input)?;
        video_store::save_sku(keys_dir, &moved)
            .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
        let _ = video_store::remove_sku(keys_dir, &req.video_id);
    }
    Ok(VideoUpdateVisibilityDto {
        v: API_VERSION,
        old_video_id: req.video_id,
        video_id: rotated.video_id,
        visibility: rotated.policy.visibility,
        policy_hash: new_hash,
    })
}

/// Выдать публичный грант (политика public без пароля/оплаты).
pub fn issue_public_at(
    keys_dir: &std::path::Path,
    seed_hex: &str,
    req: VideoIssueRequest,
) -> Result<VideoGrantDto, CommandError> {
    check(req.v)?;
    let record = load_issuable(keys_dir, &req.video_id)?;
    let grant = issue_public(
        seed_hex,
        fresh_grant_id("pub"),
        &record.video_id,
        &record.policy,
        &record.file_key_hex,
        req.now,
    )
    .map_err(issue_err)?;
    video_store::add_grant(keys_dir, &record.video_id, grant.clone())
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(VideoGrantDto { v: API_VERSION, grant })
}

/// Выдать свежую unlisted-ссылку и грант к ней.
pub fn issue_link_at(
    keys_dir: &std::path::Path,
    seed_hex: &str,
    req: VideoIssueRequest,
) -> Result<VideoLinkGrantDto, CommandError> {
    check(req.v)?;
    let record = load_issuable(keys_dir, &req.video_id)?;
    let issued = video_issue::generate_link_grant(
        seed_hex,
        fresh_grant_id("link"),
        &record.video_id,
        &record.policy,
        &record.file_key_hex,
        req.now,
    )
    .map_err(issue_err)?;
    video_store::add_grant(keys_dir, &record.video_id, issued.grant.clone())
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let url = format!("sfera://video/{}#{}", record.video_id, issued.link_secret_hex);
    Ok(VideoLinkGrantDto {
        v: API_VERSION,
        grant: issued.grant,
        link_secret_hex: issued.link_secret_hex,
        link_id: issued.link_id,
        url,
    })
}

/// Выдать парольный грант; пароль в гранте не сохраняется.
pub fn issue_password_at(
    keys_dir: &std::path::Path,
    seed_hex: &str,
    req: VideoIssuePasswordRequest,
) -> Result<VideoGrantDto, CommandError> {
    check(req.v)?;
    let record = load_issuable(keys_dir, &req.video_id)?;
    let grant = issue_password(
        seed_hex,
        fresh_grant_id("pw"),
        &record.video_id,
        &record.policy,
        &record.file_key_hex,
        &req.password,
        req.now,
    )
    .map_err(issue_err)?;
    video_store::add_grant(keys_dir, &record.video_id, grant.clone())
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(VideoGrantDto { v: API_VERSION, grant })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoMediaUrlRequest {
    pub v: u8,
    pub video_id: String,
    pub blob_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoMediaUrlDto {
    pub v: u8,
    pub url: String,
}

/// URL для WebView строит Rust; команда заранее проверяет, что видео есть в
/// локальном хранилище и блоб принадлежит его подписанному манифесту.
pub fn media_url(
    state: &SferaState,
    req: VideoMediaUrlRequest,
) -> Result<VideoMediaUrlDto, CommandError> {
    check(req.v)?;
    let record = video_store::load_record(state.keys_dir(), &req.video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    let Some(record) = record else {
        return Err(CommandError::input("video not found"));
    };
    if !video_store::blob_in_manifest(&record.manifest, &req.blob_id) {
        return Err(CommandError::input("blob is not part of this video"));
    }
    Ok(VideoMediaUrlDto {
        v: API_VERSION,
        url: video_media_url(&req.video_id, &req.blob_id),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;
        use storage_api::BlobId;
    use video_grant::{compose_grant, generate_file_key_hex, wrap_key_public, GrantSubjectKind};
    use video_manifest::{
        sign_manifest, VideoManifestV1, VideoRendition, VideoSegment, MANIFEST_KIND,
        MANIFEST_VERSION,
    };
    use video_policy::{VideoCapabilities, VideoVisibility};

    const SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";
    const NOW: u64 = 1_800_000_000;
    const POLICY: &str = "policy:ffi";

    fn blob(c: char) -> BlobId {
        BlobId::from_str(&c.to_string().repeat(64)).unwrap()
    }

    fn manifest() -> SignedManifest {
        let pub_key = social_model::post::public_key_hex(SEED).unwrap();
        let author = social_model::Author::from_public_key_hex(&pub_key).unwrap();
        let m = VideoManifestV1 {
            v: MANIFEST_VERSION,
            kind: MANIFEST_KIND.into(),
            author,
            ts: NOW,
            title: "FFI".into(),
            description: String::new(),
            duration_ms: 1_000,
            width: 640,
            height: 360,
            renditions: vec![VideoRendition {
                name: "360p".into(),
                mime: "video/mp4".into(),
                blob_id: None,
                playlist_blob_id: Some(blob('a')),
                init_blob_id: Some(blob('b')),
                segments: vec![VideoSegment {
                    blob_id: blob('c'),
                    size: 123,
                }],
                width: 640,
                height: 360,
                bitrate_bps: 600_000,
                size: 200,
            }],
            poster_blob_id: None,
            storyboard_blob_id: None,
            captions: Vec::new(),
            chapters: Vec::new(),
            policy_hash: POLICY.into(),
        };
        sign_manifest(SEED, &m).unwrap()
    }

    fn grant(m: &SignedManifest) -> SignedGrant {
        compose_grant(
            SEED,
            "grant:1",
            manifest_id(&m.manifest).unwrap(),
            POLICY,
            GrantSubjectKind::Public,
            "",
            VideoCapabilities::public_read(),
            NOW - 1,
            None,
            wrap_key_public(&generate_file_key_hex()).unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn resolve_returns_blob_dto() {
        let m = manifest();
        let g = grant(&m);
        let dto = resolve(VideoResolveRequest {
            v: API_VERSION,
            manifest: m,
            grant: g,
            policy_hash: POLICY.into(),
            now: NOW,
            rendition: None,
            part: VideoPart::Segment(0),
        })
        .unwrap();
        assert_eq!(dto.v, API_VERSION);
        assert_eq!(dto.blob_id, blob('c').to_hex());
        assert_eq!(dto.rendition, "360p");
        assert_eq!(dto.size, Some(123));
        assert_eq!(dto.part, VideoPart::Segment(0));
    }

    #[test]
    fn resolve_rejects_bad_version_and_forged_manifest() {
        let m = manifest();
        let g = grant(&m);
        let err = resolve(VideoResolveRequest {
            v: 2,
            manifest: m.clone(),
            grant: g.clone(),
            policy_hash: POLICY.into(),
            now: NOW,
            rendition: None,
            part: VideoPart::Auto,
        })
        .unwrap_err();
        assert_eq!(err.code, "version");

        let mut bad = m;
        bad.manifest.title = "evil".into();
        let err = resolve(VideoResolveRequest {
            v: API_VERSION,
            manifest: bad,
            grant: g,
            policy_hash: POLICY.into(),
            now: NOW,
            rendition: None,
            part: VideoPart::Auto,
        })
        .unwrap_err();
        assert_eq!(err.code, "input");
    }

    #[test]
    fn manifest_id_command_verifies_signature() {
        let m = manifest();
        let dto = manifest_id_checked(VideoManifestIdRequest {
            v: API_VERSION,
            manifest: m.clone(),
        })
        .unwrap();
        assert_eq!(dto.video_id, manifest_id(&m.manifest).unwrap());
        let mut bad = m;
        bad.manifest.title = "evil".into();
        let err = manifest_id_checked(VideoManifestIdRequest {
            v: API_VERSION,
            manifest: bad,
        })
        .unwrap_err();
        assert_eq!(err.code, "input");
    }

    #[test]
    fn policy_evaluate_returns_access_dto() {
        let policy = VideoPolicy {
            owner_fp: "owner:00".into(),
            visibility: VideoVisibility::Public,
            spheres: Vec::new(),
            selected_fps: Vec::new(),
            channel_id: None,
            capabilities: VideoCapabilities::public_read(),
            constraints: Default::default(),
            updated_at: NOW,
            previous_policy_hash: None,
        };
        let dto = policy_evaluate(VideoPolicyRequest {
            v: API_VERSION,
            policy,
            viewer: ViewerContext::anonymous(NOW),
        })
        .unwrap();
        assert!(dto.granted);
        assert!(dto.capabilities.view);
        assert!(!dto.capabilities.download);
        assert_eq!(dto.deny, None);
    }

    #[test]
    fn media_url_requires_stored_video_and_manifest_blob() {
        use std::sync::Arc;
        use storage_local::LocalStore;
        use video_manifest::{manifest_id, sign_manifest, VideoManifestV1, VideoRendition, MANIFEST_KIND, MANIFEST_VERSION};
        use video_policy::VideoPolicy;
        use video_store::{save_record, VideoRecord, STORE_VERSION};
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(LocalStore::new(dir.path().join("blobs")).unwrap());
        let app = social_app::SferaApp::new(
            social_app::Identity::from_seed(SEED).unwrap(),
            store,
            social_sync::RetryPolicy::default(),
            social_sync::Quota::new(60, 10_000, 10, 0),
        );
        let state = SferaState::new(app, None).with_keys_dir(dir.path());
        let pub_key = social_model::post::public_key_hex(SEED).unwrap();
        let author = social_model::Author::from_public_key_hex(&pub_key).unwrap();
        let manifest = VideoManifestV1 {
            v: MANIFEST_VERSION,
            kind: MANIFEST_KIND.into(),
            author,
            ts: NOW,
            title: "Media".into(),
            description: String::new(),
            duration_ms: 1_000,
            width: 640,
            height: 360,
            renditions: vec![VideoRendition {
                name: "360p".into(),
                mime: "video/mp4".into(),
                blob_id: Some(blob('a')),
                playlist_blob_id: None,
                init_blob_id: None,
                segments: Vec::new(),
                width: 640,
                height: 360,
                bitrate_bps: 600_000,
                size: 100,
            }],
            poster_blob_id: None,
            storyboard_blob_id: None,
            captions: Vec::new(),
            chapters: Vec::new(),
            policy_hash: POLICY.into(),
        };
        let signed = sign_manifest(SEED, &manifest).unwrap();
        let video_id = manifest_id(&signed.manifest).unwrap();
        save_record(dir.path(), &VideoRecord {
            v: STORE_VERSION,
            video_id: video_id.clone(),
            manifest: signed,
            policy: VideoPolicy::private("owner:00", NOW),
            file_key_hex: "11".repeat(32),
            grants: Vec::new(),
            received: false,
            imported_at: NOW,
        }).unwrap();
        let dto = media_url(&state, VideoMediaUrlRequest {
            v: API_VERSION,
            video_id: video_id.clone(),
            blob_id: blob('a').to_hex(),
        }).unwrap();
        assert_eq!(dto.v, API_VERSION);
        assert!(dto.url.ends_with(&format!("/video/{video_id}/{}", blob('a').to_hex())));
        let err = media_url(&state, VideoMediaUrlRequest {
            v: API_VERSION,
            video_id,
            blob_id: blob('b').to_hex(),
        }).unwrap_err();
        assert_eq!(err.code, "input");
        let err = media_url(&state, VideoMediaUrlRequest {
            v: API_VERSION,
            video_id: "0".repeat(64),
            blob_id: blob('a').to_hex(),
        }).unwrap_err();
        assert_eq!(err.code, "input");
    }

    #[test]
    fn publish_rejects_missing_input() {
        let dir = tempfile::tempdir().unwrap();
        let err = publish_at(
            dir.path(),
            SEED,
            "owner:me",
            VideoPublishRequest {
                v: API_VERSION,
                input_path: dir.path().join("missing.mp4").display().to_string(),
                work_dir: None,
                title: "No file".into(),
                description: String::new(),
                policy: None,
                visibility: None,
                password_required: false,
                spheres: Vec::new(),
                selected_fps: Vec::new(),
                channel_id: None,
                now: NOW,
            },
        )
        .unwrap_err();
        assert_eq!(err.code, "input");
    }

    #[test]
    fn publish_rejects_foreign_policy_owner() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("not-needed.mp4");
        std::fs::write(&input, b"x").unwrap();
        let err = publish_at(
            dir.path(),
            SEED,
            "owner:me",
            VideoPublishRequest {
                v: API_VERSION,
                input_path: input.display().to_string(),
                work_dir: None,
                title: "Bad owner".into(),
                description: String::new(),
                policy: Some(VideoPolicy::private("owner:other", NOW)),
                visibility: None,
                password_required: false,
                spheres: Vec::new(),
                selected_fps: Vec::new(),
                channel_id: None,
                now: NOW,
            },
        )
        .unwrap_err();
        assert_eq!(err.code, "input");
    }

    #[test]
    fn publish_produces_stored_video_without_leaking_key() {
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err()
            || std::process::Command::new("ffprobe").arg("-version").output().is_err()
        {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("clip.mp4");
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
                "testsrc=size=640x360:rate=25:duration=1", "-c:v", "libx264",
                "-pix_fmt", "yuv420p", "-an",
            ])
            .arg(&input)
            .status()
            .unwrap();
        assert!(status.success());
        let dto = publish_at(
            dir.path(),
            SEED,
            "owner:me",
            VideoPublishRequest {
                v: API_VERSION,
                input_path: input.display().to_string(),
                work_dir: Some(dir.path().join("work").display().to_string()),
                title: "Published clip".into(),
                description: "from test".into(),
                policy: None,
                visibility: None,
                password_required: false,
                spheres: Vec::new(),
                selected_fps: Vec::new(),
                channel_id: None,
                now: NOW,
            },
        )
        .unwrap();
        assert_eq!(dto.title, "Published clip");
        assert_eq!(dto.duration_ms, 1_000);
        assert_eq!((dto.width, dto.height), (640, 360));
        assert!(dto.renditions.iter().any(|r| r.name == "360p"));
        assert!(dto.renditions.iter().any(|r| r.name == "360p-mp4"));
        assert_eq!(dto.policy_hash.len(), 64);
        let list = list_owner_at(dir.path()).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].video_id, dto.video_id);
        assert!(list[0].progressive_blob_id.is_some());
        assert_eq!(list[0].grants_count, 0);
        assert_eq!(list[0].views, 0);
        assert_eq!(list[0].completions, 0);
        let play = play_at(dir.path(), VideoPlayRequest {
            v: API_VERSION,
            video_id: dto.video_id.clone(),
        }).unwrap();
        assert_eq!(play.mime, "video/mp4");
        // Открытие плеера — один просмотр в локальном счётчике (без ПДн).
        assert_eq!(video_store::views_for(dir.path(), &dto.video_id).unwrap(), 1);
        assert_eq!(list_owner_at(dir.path()).unwrap()[0].views, 1);
        let done = view_complete_at(dir.path(), VideoCompletionRequest {
            v: API_VERSION,
            video_id: dto.video_id.clone(),
        }).unwrap();
        assert_eq!(done.completions, 1);
        assert_eq!(list_owner_at(dir.path()).unwrap()[0].completions, 1);
        assert!(view_complete_at(dir.path(), VideoCompletionRequest {
            v: API_VERSION,
            video_id: "no-such-video".into(),
        }).is_err());
        let st = stats_at(dir.path(), VideoStatsRequest { v: API_VERSION }).unwrap();
        assert_eq!(st.videos, 1);
        assert_eq!(st.views, 1);
        assert_eq!(st.completions, 1);
        // Активное разрешение на реплики попадает в список для пересылки оффера.
        let seed = "11".repeat(32);
        let doc = sign_replica(&seed, &dto.video_id, &["bob:fp".to_string()], 1, true).unwrap();
        video_store::save_replica(dir.path(), &doc).unwrap();
        assert_eq!(replica_offer_refresh_ids(dir.path()).unwrap(), vec![dto.video_id.clone()]);
        // Неактивное разрешение (отозвано) в пересылку оффера не попадает.
        let off = sign_replica(&seed, &dto.video_id, &["bob:fp".to_string()], 2, false).unwrap();
        video_store::save_replica(dir.path(), &off).unwrap();
        assert!(replica_offer_refresh_ids(dir.path()).unwrap().is_empty());
        assert!(play.url.ends_with(&format!("/video/{}/{}", dto.video_id, play.blob_id)));
        let opened = video_store::open_video_range(
            dir.path(),
            &dto.video_id,
            &play.blob_id,
            storage_api::Range { start: 0, end: Some(16) },
        ).unwrap().unwrap();
        assert_eq!(opened.bytes.len(), 16);
        let json = serde_json::to_string(&dto).unwrap();
        assert!(!json.contains("file_key"));
        let record = video_store::load_record(dir.path(), &dto.video_id).unwrap().unwrap();
        assert_ne!(record.file_key_hex, "00".repeat(32));
        assert_eq!(record.policy.owner_fp, "owner:me");
        assert_eq!(record.policy.hash(), dto.policy_hash);
        assert_eq!(record.manifest.manifest.policy_hash, dto.policy_hash);
        let playlist_id = record.manifest.manifest.renditions[0]
            .playlist_blob_id
            .as_ref()
            .unwrap()
            .to_hex();
        let opened = video_store::open_video_range(
            dir.path(),
            &dto.video_id,
            &playlist_id,
            storage_api::Range { start: 0, end: Some(7) },
        )
        .unwrap()
        .unwrap();
        assert_eq!(opened.bytes, b"#EXTM3U");
    }

    fn fixture_record_with_policy(keys: &std::path::Path, policy: VideoPolicy) -> String {
        use video_manifest::{manifest_id, sign_manifest, VideoManifestV1, VideoRendition, MANIFEST_KIND, MANIFEST_VERSION};
        use video_store::{save_record, VideoRecord, STORE_VERSION};
        let pub_key = social_model::post::public_key_hex(SEED).unwrap();
        let author = social_model::Author::from_public_key_hex(&pub_key).unwrap();
        let policy_hash = policy.hash();
        let manifest = VideoManifestV1 {
            v: MANIFEST_VERSION,
            kind: MANIFEST_KIND.into(),
            author,
            ts: NOW,
            title: "Issue".into(),
            description: String::new(),
            duration_ms: 1_000,
            width: 640,
            height: 360,
            renditions: vec![VideoRendition {
                name: "360p".into(),
                mime: "video/mp4".into(),
                blob_id: Some(blob('a')),
                playlist_blob_id: None,
                init_blob_id: None,
                segments: Vec::new(),
                width: 640,
                height: 360,
                bitrate_bps: 600_000,
                size: 100,
            }],
            poster_blob_id: None,
            storyboard_blob_id: None,
            captions: Vec::new(),
            chapters: Vec::new(),
            policy_hash,
        };
        let signed = sign_manifest(SEED, &manifest).unwrap();
        let video_id = manifest_id(&signed.manifest).unwrap();
        save_record(keys, &VideoRecord {
            v: STORE_VERSION,
            video_id: video_id.clone(),
            manifest: signed,
            policy,
            file_key_hex: "11".repeat(32),
            grants: Vec::new(),
            received: false,
            imported_at: NOW,
        }).unwrap();
        video_id
    }

    #[test]
    fn issue_public_link_password_and_persist_grants() {
        let dir = tempfile::tempdir().unwrap();
        let mut public = VideoPolicy::private("owner:00", NOW);
        public.visibility = video_policy::VideoVisibility::Public;
        public.capabilities = VideoCapabilities::public_read();
        let id = fixture_record_with_policy(dir.path(), public.clone());
        let dto = issue_public_at(dir.path(), SEED, VideoIssueRequest {
            v: API_VERSION,
            video_id: id.clone(),
            now: NOW,
        }).unwrap();
        assert!(video_grant::verify_grant(&dto.grant));
        let key = video_grant::unlock_grant_key(
            &dto.grant, &id, &public.hash(), NOW, None, None, None, None,
        ).unwrap();
        assert_eq!(hex::encode(key), "11".repeat(32));
        assert_eq!(video_store::load_record(dir.path(), &id).unwrap().unwrap().grants.len(), 1);

        let mut unlisted = public.clone();
        unlisted.visibility = video_policy::VideoVisibility::Unlisted;
        let id2 = fixture_record_with_policy(dir.path(), unlisted.clone());
        let link = issue_link_at(dir.path(), SEED, VideoIssueRequest {
            v: API_VERSION,
            video_id: id2.clone(),
            now: NOW,
        }).unwrap();
        assert_eq!(link.link_id.len(), 64);
        assert_eq!(link.url, format!("sfera://video/{}#{}", id2, link.link_secret_hex));
        let opened = video_grant::unlock_grant_key(
            &link.grant, &id2, &unlisted.hash(), NOW, None, Some(&link.link_secret_hex), None, None,
        ).unwrap();
        assert_eq!(hex::encode(opened), "11".repeat(32));

        let mut pw = public.clone();
        pw.visibility = video_policy::VideoVisibility::Unlisted;
        pw.constraints.password_required = true;
        let id3 = fixture_record_with_policy(dir.path(), pw.clone());
        let pwg = issue_password_at(dir.path(), SEED, VideoIssuePasswordRequest {
            v: API_VERSION,
            video_id: id3.clone(),
            now: NOW,
            password: "pw".into(),
        }).unwrap();
        let opened = video_grant::unlock_grant_key(
            &pwg.grant, &id3, &pw.hash(), NOW, Some("pw"), None, None, None,
        ).unwrap();
        assert_eq!(hex::encode(opened), "11".repeat(32));
    }

    #[test]
    fn issue_refuses_policy_mismatch_and_wrong_visibility() {
        let dir = tempfile::tempdir().unwrap();
        let private = VideoPolicy::private("owner:00", NOW);
        let id = fixture_record_with_policy(dir.path(), private);
        let err = issue_public_at(dir.path(), SEED, VideoIssueRequest {
            v: API_VERSION,
            video_id: id.clone(),
            now: NOW,
        }).unwrap_err();
        assert_eq!(err.code, "input");
        // Политика в записи изменена, а манифест подписан под старый хеш.
        let mut public = VideoPolicy::private("owner:00", NOW);
        public.visibility = video_policy::VideoVisibility::Public;
        public.capabilities = VideoCapabilities::public_read();
        let id2 = fixture_record_with_policy(dir.path(), public);
        let mut rec = video_store::load_record(dir.path(), &id2).unwrap().unwrap();
        rec.policy.updated_at += 1;
        video_store::save_record(dir.path(), &rec).unwrap();
        let err = issue_public_at(dir.path(), SEED, VideoIssueRequest {
            v: API_VERSION,
            video_id: id2,
            now: NOW,
        }).unwrap_err();
        assert_eq!(err.code, "input");
        let err = issue_public_at(dir.path(), SEED, VideoIssueRequest {
            v: API_VERSION,
            video_id: "0".repeat(64),
            now: NOW,
        }).unwrap_err();
        assert_eq!(err.code, "input");
    }

    fn account_fp(seed: &str) -> String {
        let pub_key = social_model::post::public_key_hex(seed).unwrap();
        social_model::Fingerprint::from_public_key_hex(&pub_key).unwrap().as_str().to_string()
    }

    fn linked_for(seed: &str, enc: &social_keys::EncryptionIdentity, address: &str) -> LinkedContact {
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

    #[test]
    fn issue_audience_contacts_selected_and_missing_keys() {
        let dir = tempfile::tempdir().unwrap();
        let owner = account_fp(SEED);
        let bob_enc = social_keys::EncryptionIdentity::generate([21u8; 32]).unwrap();
        let bob_fp = account_fp("0200000000000000000000000000000000000000000000000000000000000000");
        let bob_obj = Fingerprint::from_str(&bob_fp);
        let mut book = ContactBook::new();
        book.upsert(social_contacts::ContactRecord::contact(
            bob_obj.clone(),
            social_rights::Role::Friend,
            vec!["family".into()],
            false,
        ));
        let linked = vec![linked_for(
            "0200000000000000000000000000000000000000000000000000000000000000",
            &bob_enc,
            "bob@example.org",
        )];
        let sender = social_keys::EncryptionIdentity::generate([31u8; 32]).unwrap().sender_material();

        let mut policy = VideoPolicy::private(owner.clone(), NOW);
        policy.visibility = video_policy::VideoVisibility::Contacts;
        policy.capabilities = VideoCapabilities::public_read();
        let id = fixture_record_with_policy(dir.path(), policy.clone());
        let record = video_store::load_record(dir.path(), &id).unwrap().unwrap();
        let dto = issue_audience_at(
            dir.path(),
            &record,
            SEED,
            &owner,
            &sender,
            &book,
            &linked,
            None,
            VideoAudienceRequest { v: API_VERSION, video_id: id.clone(), now: NOW },
        )
        .unwrap();
        assert_eq!(dto.issued.len(), 1);
        assert_eq!(dto.issued[0].fingerprint, bob_fp);
        assert!(dto.skipped.is_empty());
        let stored = video_store::load_record(dir.path(), &id).unwrap().unwrap();
        assert_eq!(stored.grants.len(), 1);
        let key = video_grant::unlock_grant_key(
            &stored.grants[0],
            &id,
            &policy.hash(),
            NOW,
            None,
            None,
            Some(bob_enc.x25519_private_hex()),
            Some(bob_enc.pq_seed_hex()),
        )
        .unwrap();
        assert_eq!(hex::encode(key), "11".repeat(32));

        // Selected: отсутствующий ключ каролины попадает в skipped.
        let mut selected = policy.clone();
        selected.visibility = video_policy::VideoVisibility::Selected;
        selected.selected_fps = vec![bob_fp.clone(), "carol:fp".into()];
        let id2 = fixture_record_with_policy(dir.path(), selected.clone());
        let rec2 = video_store::load_record(dir.path(), &id2).unwrap().unwrap();
        let dto2 = issue_audience_at(
            dir.path(), &rec2, SEED, &owner, &sender, &book, &linked, None,
            VideoAudienceRequest { v: API_VERSION, video_id: id2, now: NOW },
        )
        .unwrap();
        assert_eq!(dto2.issued.len(), 1);
        assert_eq!(dto2.skipped.len(), 1);
        assert_eq!(dto2.skipped[0].fingerprint, "carol:fp");
        assert_eq!(dto2.skipped[0].reason, "no_keys");

        // Сферы: контакт вне сферы не становится получателем.
        let mut spheres = policy.clone();
        spheres.visibility = video_policy::VideoVisibility::Spheres;
        spheres.spheres = vec!["work".into()];
        let id3 = fixture_record_with_policy(dir.path(), spheres.clone());
        let rec3 = video_store::load_record(dir.path(), &id3).unwrap().unwrap();
        let dto3 = issue_audience_at(
            dir.path(), &rec3, SEED, &owner, &sender, &book, &linked, None,
            VideoAudienceRequest { v: API_VERSION, video_id: id3, now: NOW },
        )
        .unwrap();
        assert!(dto3.issued.is_empty());
    }

    #[test]
    fn issue_audience_subscribers_channel_and_refusals() {
        let dir = tempfile::tempdir().unwrap();
        let owner = account_fp(SEED);
        let owner_obj = Fingerprint::from_str(&owner);
        let bob_enc = social_keys::EncryptionIdentity::generate([22u8; 32]).unwrap();
        let bob_seed = "0300000000000000000000000000000000000000000000000000000000000000";
        let bob_fp = account_fp(bob_seed);
        let bob_obj = Fingerprint::from_str(&bob_fp);
        let mut book = ContactBook::new();
        book.upsert(social_contacts::ContactRecord::contact(
            bob_obj.clone(), social_rights::Role::Friend, vec![], false,
        ));
        let linked = vec![linked_for(bob_seed, &bob_enc, "bob@example.org")];
        let sender = social_keys::EncryptionIdentity::generate([32u8; 32]).unwrap().sender_material();
        let mut channels = ChannelBook::new();
        let mut channel = social_paid::PaidChannel::create("cafe", owner_obj, "Cafe");
        channel.subscribe(&bob_obj);
        channels.insert(channel);

        let mut policy = VideoPolicy::private(owner.clone(), NOW);
        policy.visibility = video_policy::VideoVisibility::Subscribers;
        policy.channel_id = Some("cafe".into());
        policy.capabilities = VideoCapabilities::public_read();
        policy.constraints.paid_required = true;
        let id = fixture_record_with_policy(dir.path(), policy.clone());
        let rec = video_store::load_record(dir.path(), &id).unwrap().unwrap();
        let dto = issue_audience_at(
            dir.path(), &rec, SEED, &owner, &sender, &book, &linked, Some(&channels),
            VideoAudienceRequest { v: API_VERSION, video_id: id.clone(), now: NOW },
        )
        .unwrap();
        assert_eq!(dto.issued.len(), 1);
        assert_eq!(dto.issued[0].fingerprint, bob_fp);
        let stored = video_store::load_record(dir.path(), &id).unwrap().unwrap();
        assert!(video_grant::verify_grant(&stored.grants[0]));

        // Парольная политика и public не используют адресную выдачу.
        let mut pw = policy.clone();
        pw.constraints.password_required = true;
        let id2 = fixture_record_with_policy(dir.path(), pw);
        let rec2 = video_store::load_record(dir.path(), &id2).unwrap().unwrap();
        let err = issue_audience_at(
            dir.path(), &rec2, SEED, &owner, &sender, &book, &linked, Some(&channels),
            VideoAudienceRequest { v: API_VERSION, video_id: id2, now: NOW },
        )
        .unwrap_err();
        assert_eq!(err.code, "input");

        let mut public = policy.clone();
        public.visibility = video_policy::VideoVisibility::Public;
        let id3 = fixture_record_with_policy(dir.path(), public);
        let rec3 = video_store::load_record(dir.path(), &id3).unwrap().unwrap();
        let err = issue_audience_at(
            dir.path(), &rec3, SEED, &owner, &sender, &book, &linked, Some(&channels),
            VideoAudienceRequest { v: API_VERSION, video_id: id3, now: NOW },
        )
        .unwrap_err();
        assert_eq!(err.code, "input");
    }

    #[test]
    fn prepare_delivery_seals_package_and_recipient_receives_it() {
        use social_delivery::{open_payload, SealedEnvelope};
        let dir = tempfile::tempdir().unwrap();
        let owner = account_fp(SEED);
        let bob_seed = "0400000000000000000000000000000000000000000000000000000000000000";
        let bob_fp = account_fp(bob_seed);
        let bob_obj = Fingerprint::from_str(&bob_fp);
        let bob_enc = social_keys::EncryptionIdentity::generate([41u8; 32]).unwrap();
        let sender = social_keys::EncryptionIdentity::generate([42u8; 32]).unwrap().sender_material();
        let mut book = ContactBook::new();
        book.upsert(social_contacts::ContactRecord::contact(
            bob_obj, social_rights::Role::Friend, vec![], false,
        ));
        let linked = vec![linked_for(bob_seed, &bob_enc, "bob@example.org")];
        let mut policy = VideoPolicy::private(owner.clone(), NOW);
        policy.visibility = video_policy::VideoVisibility::Selected;
        policy.selected_fps = vec![bob_fp.clone()];
        policy.capabilities = VideoCapabilities::public_read();
        let id = fixture_record_with_policy(dir.path(), policy.clone());
        let record = video_store::load_record(dir.path(), &id).unwrap().unwrap();
        let dto = issue_audience_at(
            dir.path(), &record, SEED, &owner, &sender, &book, &linked, None,
            VideoAudienceRequest { v: API_VERSION, video_id: id.clone(), now: NOW },
        )
        .unwrap();
        assert_eq!(dto.issued.len(), 1);
        let record = video_store::load_record(dir.path(), &id).unwrap().unwrap();
        let grant_id = record.grants[0].grant.grant_id.clone();
        let (delivery_id, address, wire) = prepare_grant_delivery(
            dir.path(), &record, &grant_id, &sender, &linked, None,
        ).unwrap();
        assert_eq!(address, "bob@example.org");
        assert!(delivery_id.starts_with(&format!("video-grant:{id}:")));
        let envelope: SealedEnvelope = serde_json::from_str(&wire).unwrap();
        let plaintext = open_payload(
            &envelope,
            bob_enc.x25519_private_hex(),
            &envelope.from_x25519,
            bob_enc.pq_seed_hex(),
        ).unwrap();
        let package = VideoAccessPackage::parse_json(&plaintext).unwrap();
        assert_eq!(package.grant.grant.grant_id, grant_id);
        package.check_subject_fp(&bob_fp).unwrap();
        let viewer = video_policy::ViewerContext {
            viewer_fp: Some(bob_fp.clone()),
            role: video_policy::VideoRole::Viewer,
            relation: social_rights::RelationState::Contact,
            spheres: Vec::new(),
            subscribed_channels: Vec::new(),
            link_access: false,
            password_unlocked: false,
            paid_entitlement: false,
            now: NOW,
        };
        package.verify_for_recipient(&viewer).unwrap();
        let inbox_dir = dir.path().join("bob");
        assert_eq!(video_inbox::put_at(&inbox_dir, package, NOW).unwrap(), video_inbox::PutOutcome::Inserted);
        let list: Vec<video_inbox::VideoInboxItem> = video_inbox::list_at(&inbox_dir).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].video_id, id);
        assert_eq!(list[0].title, "Issue");

        // Публичный грант не адресуется автоматически: только через linked keys.
        let mut public = VideoPolicy::private(owner.clone(), NOW);
        public.visibility = video_policy::VideoVisibility::Public;
        public.capabilities = VideoCapabilities::public_read();
        let pid = fixture_record_with_policy(dir.path(), public.clone());
        let pdto = issue_public_at(dir.path(), SEED, VideoIssueRequest {
            v: API_VERSION, video_id: pid.clone(), now: NOW,
        }).unwrap();
        let precord = video_store::load_record(dir.path(), &pid).unwrap().unwrap();
        let err = prepare_grant_delivery(
            dir.path(), &precord, &pdto.grant.grant.grant_id, &sender, &linked, None,
        ).unwrap_err();
        assert_eq!(err.code, "input");

        // Получатель: конверт открывается его ключом и попадает в inbox.
        let bob_state_dir = dir.path().join("bob-state");
        std::fs::create_dir_all(&bob_state_dir).unwrap();
        social_keys::save_at(&bob_state_dir, &bob_enc).unwrap();
        let store = std::sync::Arc::new(storage_local::LocalStore::new(dir.path().join("blobs")).unwrap());
        let app = social_app::SferaApp::new(
            social_app::Identity::from_seed(bob_seed).unwrap(),
            store,
            social_sync::RetryPolicy::default(),
            social_sync::Quota::new(60, 10_000, 10, 0),
        );
        let bstate = SferaState::new(app, None).with_keys_dir(&bob_state_dir);
        let envelope: SealedEnvelope = serde_json::from_str(&wire).unwrap();
        let outcome = bstate.receive_envelope_at(&envelope, NOW).unwrap();
        assert_eq!(outcome.kind.as_deref(), Some("video_access"));
        assert_eq!(outcome.outcome, "inserted");
        let inbox = video_inbox::list_at(&bob_state_dir).unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].video_id, id);
    }

    #[tokio::test]
    async fn publish_from_library_video_with_public_visibility() {
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err()
            || std::process::Command::new("ffprobe").arg("-version").output().is_err()
        {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("clip.mp4");
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
                "testsrc=size=320x240:rate=25:duration=1", "-c:v", "libx264",
                "-pix_fmt", "yuv420p", "-an",
            ])
            .arg(&clip)
            .status()
            .unwrap();
        assert!(status.success());
        let bytes = std::fs::read(&clip).unwrap();
        let keys_dir = dir.path().join("keys");
        std::fs::create_dir_all(&keys_dir).unwrap();
        let store = std::sync::Arc::new(storage_local::LocalStore::new(dir.path().join("blobs")).unwrap());
        let uploaded = social_upload::upload_encrypted(store.as_ref(), "video/mp4", &bytes)
            .await
            .unwrap();
        social_library::remember_at(&keys_dir, &uploaded, NOW).unwrap();
        let owner = account_fp(SEED);
        let dto = publish_library_at(
            &keys_dir,
            SEED,
            &owner,
            store.as_ref(),
            VideoPublishLibraryRequest {
                v: API_VERSION,
                blob_id: uploaded.blob_id.clone(),
                title: "Из библиотеки".into(),
                description: "черновик".into(),
                visibility: Some(video_policy::VideoVisibility::Public),
                password_required: false,
                spheres: Vec::new(),
                selected_fps: Vec::new(),
                channel_id: None,
                now: NOW,
            },
        )
        .await
        .unwrap();
        assert_eq!(dto.title, "Из библиотеки");
        let record = video_store::load_record(&keys_dir, &dto.video_id).unwrap().unwrap();
        let locators = upload_video_blobs(&keys_dir, store.as_ref(), &dto.video_id).await.unwrap();
        assert!(!locators.is_empty());
        assert_eq!(video_store::locators_for(&keys_dir, &dto.video_id).unwrap().len(), locators.len());
        let second = upload_at(&keys_dir, store.as_ref(), VideoUploadRequest {
            v: API_VERSION,
            video_id: dto.video_id.clone(),
        }).await.unwrap();
        assert_eq!(second.uploaded, 0);
        assert_eq!(second.total, locators.len());
        // Фоновая репликация подхватывает видео с неполными locators.
        video_store::remove_locators(&keys_dir, &dto.video_id).unwrap();
        let rep = replicate_pending_at(&keys_dir, store.as_ref()).await.unwrap();
        assert_eq!(rep.videos, 1);
        assert_eq!(rep.uploaded, locators.len());
        assert_eq!(rep.failed, 0);
        let rep2 = replicate_pending_at(&keys_dir, store.as_ref()).await.unwrap();
        assert_eq!(rep2.videos, 0);
        assert_eq!(rep2.uploaded, 0);
        assert_eq!(record.policy.visibility, video_policy::VideoVisibility::Public);
        assert!(record.policy.capabilities.view);
        assert!(record.policy.capabilities.share_link);
        // Публичный грант теперь выдаётся без дополнительных настроек.
        let grant = issue_public_at(&keys_dir, SEED, VideoIssueRequest {
            v: API_VERSION,
            video_id: dto.video_id.clone(),
            now: NOW,
        })
        .unwrap();
        assert!(video_grant::verify_grant(&grant.grant));
        let list = list_owner_at(&keys_dir).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].visibility, video_policy::VideoVisibility::Public);
        assert_eq!(list[0].storage_state, "remote");
        assert_eq!(list[0].blobs_total, list[0].locators_count);
        assert!(list[0].size_bytes > 0);
        let play = play_at(&keys_dir, VideoPlayRequest {
            v: API_VERSION,
            video_id: dto.video_id.clone(),
        })
        .unwrap();
        assert_eq!(play.mime, "video/mp4");
        // Без локального файла тот же Range читается из BlobStore по locator.
        let local_blob = keys_dir.join("video/blobs").join(format!("{}.blob", play.blob_id));
        std::fs::remove_file(&local_blob).unwrap();
        let remote = video_store::open_video_range_store(
            &keys_dir,
            store.as_ref(),
            &dto.video_id,
            &play.blob_id,
            storage_api::Range { start: 0, end: Some(16) },
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(remote.bytes.len(), 16);
    }

    #[tokio::test]
    #[ignore]
    async fn real_test_accounts_video_link_e2e() {
        let (Ok(seed_a), Ok(seed_b)) = (
            std::env::var("VAULT_TEST_SEED_A"),
            std::env::var("VAULT_TEST_SEED_B"),
        ) else {
            return;
        };
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("clip.mp4");
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
                "testsrc=size=320x240:rate=25:duration=1", "-c:v", "libx264",
                "-pix_fmt", "yuv420p", "-an",
            ])
            .arg(&clip)
            .status()
            .unwrap();
        assert!(status.success());
        let keys_a = dir.path().join("keys_a");
        let keys_b = dir.path().join("keys_b");
        std::fs::create_dir_all(&keys_a).unwrap();
        std::fs::create_dir_all(&keys_b).unwrap();
        let store = std::sync::Arc::new(storage_local::LocalStore::new(dir.path().join("blobs")).unwrap());
        let owner = account_fp(&seed_a);
        let dto = publish_at(
            &keys_a,
            &seed_a,
            &owner,
            VideoPublishRequest {
                v: API_VERSION,
                input_path: clip.display().to_string(),
                work_dir: None,
                title: "E2E тестовых аккаунтов".into(),
                description: String::new(),
                policy: None,
                visibility: Some(video_policy::VideoVisibility::Unlisted),
                password_required: false,
                spheres: Vec::new(),
                selected_fps: Vec::new(),
                channel_id: None,
                now: NOW,
            },
        )
        .unwrap();
        let locators = upload_video_blobs(&keys_a, store.as_ref(), &dto.video_id).await.unwrap();
        assert!(!locators.is_empty());
        let link = issue_link_at(&keys_a, &seed_a, VideoIssueRequest {
            v: API_VERSION,
            video_id: dto.video_id.clone(),
            now: NOW,
        })
        .unwrap();
        let pkg = export_package_at(&keys_a, VideoExportPackageRequest {
            v: API_VERSION,
            video_id: dto.video_id.clone(),
            grant_id: link.grant.grant.grant_id.clone(),
        })
        .unwrap();
        let bob_fp = account_fp(&seed_b);
        let secret_b = link.link_secret_hex.clone();
        let imported = import_package_at(
            &keys_b,
            &bob_fp,
            &"00".repeat(32),
            &"00".repeat(32),
            VideoImportPackageRequest {
                v: API_VERSION,
                package_json: pkg.package_json,
                now: NOW,
                password: None,
                link_secret: Some(secret_b),
            },
        )
        .unwrap();
        assert_eq!(imported.video_id, dto.video_id);
        // Получатель открывает пакет по секрету ссылки и читает Range из хранилища.
        let play = inbox_play_at(
            &keys_b,
            &bob_fp,
            &"00".repeat(32),
            &"00".repeat(32),
            VideoInboxPlayRequest {
                v: API_VERSION,
                video_id: dto.video_id.clone(),
                now: NOW,
                password: None,
                link_secret: Some(link.link_secret_hex),
            },
        )
        .unwrap();
        assert!(play.url.contains("/video/"));
        let saved = video_store::load_record(&keys_b, &dto.video_id).unwrap().unwrap();
        assert!(saved.received);
        let opened = video_store::open_video_range_store(
            &keys_b,
            store.as_ref(),
            &dto.video_id,
            &play.blob_id,
            storage_api::Range { start: 0, end: Some(32) },
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(opened.bytes.len(), 32);
        assert!(opened.bytes.windows(4).any(|w| w == b"ftyp"));
    }

    #[test]
    fn inbox_play_unlocks_password_grant_and_marks_received() {
        let dir = tempfile::tempdir().unwrap();
        let owner = account_fp(SEED);
        let mut policy = VideoPolicy::private(owner.clone(), NOW);
        policy.visibility = video_policy::VideoVisibility::Unlisted;
        policy.capabilities = VideoCapabilities::public_read();
        policy.constraints.password_required = true;
        let id = fixture_record_with_policy(dir.path(), policy.clone());
        let record = video_store::load_record(dir.path(), &id).unwrap().unwrap();
        let pw = issue_password_at(dir.path(), SEED, VideoIssuePasswordRequest {
            v: API_VERSION,
            video_id: id.clone(),
            now: NOW,
            password: "pw".into(),
        }).unwrap();
        let loc = storage_api::Locator {
            store_id: "local".into(),
            uri: "/tmp/not-used".into(),
            blob_id: blob('a'),
        };
        let package = VideoAccessPackage::new(
            record.manifest.clone(), policy.clone(), pw.grant.clone(),
        ).unwrap().with_locators(vec![loc]);
        let bob_dir = dir.path().join("bob");
        video_inbox::put_at(&bob_dir, package, NOW).unwrap();
        let err = inbox_play_at(
            &bob_dir, &owner, "11".repeat(32).as_str(), "22".repeat(32).as_str(),
            VideoInboxPlayRequest {
                v: API_VERSION, video_id: id.clone(), now: NOW,
                password: Some("wrong".into()), link_secret: None,
            },
        ).unwrap_err();
        assert_eq!(err.code, "input");
        let play = inbox_play_at(
            &bob_dir, &owner, &"11".repeat(32), &"22".repeat(32),
            VideoInboxPlayRequest {
                v: API_VERSION, video_id: id.clone(), now: NOW,
                password: Some("pw".into()), link_secret: None,
            },
        ).unwrap();
        assert!(play.url.ends_with(&format!("/video/{}/{}", id, blob('a').to_hex())));
        let saved = video_store::load_record(&bob_dir, &id).unwrap().unwrap();
        assert!(saved.received);
        assert_eq!(video_store::locators_for(&bob_dir, &id).unwrap().len(), 1);
        // Полученное не попадает в «мои видео».
        assert!(list_owner_at(&bob_dir).unwrap().is_empty());
        // Удаление у получателя убирает и запись, и пакет из inbox.
        let removed = delete_at(&bob_dir, VideoDeleteRequest {
            v: API_VERSION,
            video_id: id.clone(),
        })
        .unwrap();
        assert!(removed.deleted);
        assert!(video_inbox::list_at(&bob_dir).unwrap().is_empty());
        assert!(video_store::load_record(&bob_dir, &id).unwrap().is_none());
    }

    #[test]
    fn export_import_package_link_and_password() {
        let dir = tempfile::tempdir().unwrap();
        let owner = account_fp(SEED);
        let mut policy = VideoPolicy::private(owner.clone(), NOW);
        policy.visibility = video_policy::VideoVisibility::Unlisted;
        policy.capabilities = VideoCapabilities::public_read();
        let id = fixture_record_with_policy(dir.path(), policy.clone());
        let link = issue_link_at(dir.path(), SEED, VideoIssueRequest {
            v: API_VERSION,
            video_id: id.clone(),
            now: NOW,
        }).unwrap();
        let exported = export_package_at(dir.path(), VideoExportPackageRequest {
            v: API_VERSION,
            video_id: id.clone(),
            grant_id: link.grant.grant.grant_id.clone(),
        }).unwrap();
        let bob = dir.path().join("bob-link");
        let err = import_package_at(
            &bob, &owner, &"11".repeat(32), &"22".repeat(32),
            VideoImportPackageRequest {
                v: API_VERSION,
                package_json: exported.package_json.clone(),
                now: NOW,
                password: None,
                link_secret: Some("33".repeat(32)),
            },
        ).unwrap_err();
        assert_eq!(err.code, "input");
        let link_url = link.url.clone();
        assert!(link_url.starts_with(&format!("sfera://video/{id}#")));
        let imported = import_package_at(
            &bob, &owner, &"11".repeat(32), &"22".repeat(32),
            VideoImportPackageRequest {
                v: API_VERSION,
                package_json: exported.package_json,
                now: NOW,
                password: None,
                link_secret: Some(link_url),
            },
        ).unwrap();
        assert_eq!(imported.video_id, id);
        assert_eq!(normalize_link_secret(&link.link_secret_hex), link.link_secret_hex);
        assert_eq!(imported.outcome, "inserted");
        assert_eq!(video_inbox::list_at(&bob).unwrap().len(), 1);

        let mut pw_policy = policy.clone();
        pw_policy.constraints.password_required = true;
        let id2 = fixture_record_with_policy(dir.path(), pw_policy);
        let pw = issue_password_at(dir.path(), SEED, VideoIssuePasswordRequest {
            v: API_VERSION,
            video_id: id2.clone(),
            now: NOW,
            password: "pw".into(),
        }).unwrap();
        let exported = export_package_at(dir.path(), VideoExportPackageRequest {
            v: API_VERSION,
            video_id: id2,
            grant_id: pw.grant.grant.grant_id.clone(),
        }).unwrap();
        let bob2 = dir.path().join("bob-pw");
        let bad = import_package_at(
            &bob2, &owner, &"11".repeat(32), &"22".repeat(32),
            VideoImportPackageRequest {
                v: API_VERSION,
                package_json: exported.package_json.clone(),
                now: NOW,
                password: Some("nope".into()),
                link_secret: None,
            },
        );
        assert!(bad.is_err());
        let ok = import_package_at(
            &bob2, &owner, &"11".repeat(32), &"22".repeat(32),
            VideoImportPackageRequest {
                v: API_VERSION,
                package_json: exported.package_json,
                now: NOW,
                password: Some("pw".into()),
                link_secret: None,
            },
        ).unwrap();
        assert_eq!(ok.outcome, "inserted");
    }

    #[test]
    fn revoke_grant_removes_it_from_future_exports() {
        let dir = tempfile::tempdir().unwrap();
        let owner = account_fp(SEED);
        let mut public = VideoPolicy::private(owner.clone(), NOW);
        public.visibility = video_policy::VideoVisibility::Public;
        public.capabilities = VideoCapabilities::public_read();
        let id = fixture_record_with_policy(dir.path(), public);
        let issued = issue_public_at(dir.path(), SEED, VideoIssueRequest {
            v: API_VERSION,
            video_id: id.clone(),
            now: NOW,
        }).unwrap();
        assert_eq!(grants_at(dir.path(), VideoGrantsRequest {
            v: API_VERSION, video_id: id.clone(),
        }).unwrap().len(), 1);
        let rev = revoke_grant_at(dir.path(), VideoRevokeGrantRequest {
            v: API_VERSION,
            video_id: id.clone(),
            grant_id: issued.grant.grant.grant_id.clone(),
        }).unwrap();
        assert!(rev.revoked);
        assert!(grants_at(dir.path(), VideoGrantsRequest {
            v: API_VERSION, video_id: id.clone(),
        }).unwrap().is_empty());
        let again = revoke_grant_at(dir.path(), VideoRevokeGrantRequest {
            v: API_VERSION,
            video_id: id,
            grant_id: issued.grant.grant.grant_id,
        }).unwrap();
        assert!(!again.revoked);
    }

    #[test]
    fn update_visibility_rotates_id_and_invalidates_grants() {
        let dir = tempfile::tempdir().unwrap();
        let owner = account_fp(SEED);
        let mut public = VideoPolicy::private(owner.clone(), NOW);
        public.visibility = video_policy::VideoVisibility::Public;
        public.capabilities = VideoCapabilities::public_read();
        let old_id = fixture_record_with_policy(dir.path(), public);
        let old = video_store::load_record(dir.path(), &old_id).unwrap().unwrap();
        video_store::save_locators(dir.path(), &old_id, &[storage_api::Locator {
            store_id: "local".into(),
            uri: "/tmp/x".into(),
            blob_id: blob('a'),
        }]).unwrap();
        let dto = update_visibility_at(dir.path(), SEED, &owner, VideoUpdateVisibilityRequest {
            v: API_VERSION,
            video_id: old_id.clone(),
            visibility: video_policy::VideoVisibility::Unlisted,
            password_required: Some(true),
            valid_for_seconds: Some(3600),
            now: NOW + 5,
        }).unwrap();
        assert_eq!(dto.visibility, video_policy::VideoVisibility::Unlisted);
        let after = video_store::load_record(dir.path(), &dto.video_id).unwrap().unwrap();
        assert!(after.policy.constraints.password_required);
        assert_eq!(after.policy.constraints.expires_at, Some(NOW + 5 + 3600));
        assert_ne!(dto.video_id, old_id);
        assert!(video_store::load_record(dir.path(), &old_id).unwrap().is_none());
        let new = video_store::load_record(dir.path(), &dto.video_id).unwrap().unwrap();
        assert_eq!(new.file_key_hex, old.file_key_hex);
        assert!(new.grants.is_empty());
        assert_eq!(new.policy.previous_policy_hash.as_deref(), Some(old.policy.hash().as_str()));
        assert_eq!(new.manifest.manifest.policy_hash, dto.policy_hash);
        assert_eq!(video_store::locators_for(dir.path(), &old_id).unwrap().len(), 0);
        assert_eq!(video_store::locators_for(dir.path(), &dto.video_id).unwrap().len(), 1);
        // Получательская запись не меняет политику.
        let mut received = new.clone();
        received.received = true;
        video_store::save_record(dir.path(), &received).unwrap();
        let err = update_visibility_at(dir.path(), SEED, &owner, VideoUpdateVisibilityRequest {
            v: API_VERSION,
            video_id: dto.video_id.clone(),
            visibility: video_policy::VideoVisibility::Public,
            password_required: None,
            valid_for_seconds: None,
            now: NOW + 6,
        }).unwrap_err();
        assert!(err.message.contains("only the owner"));
    }

    #[test]
    fn video_storage_settings_device_roundtrip_and_unknown_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let owner = account_fp(SEED);
        let policy = VideoPolicy::private(owner, NOW);
        let _id = fixture_record_with_policy(dir.path(), policy);
        let got = storage_get_at(dir.path(), API_VERSION).unwrap();
        assert_eq!(got.preset, "device");
        assert!(!got.presets.is_empty());
        assert_eq!(got.videos_count, 1);
        assert_eq!(got.device_count, 1);
        assert!(got.total_bytes > 0);
        let saved = storage_set_at(
            dir.path(),
            VideoStorageSetRequest {
                v: API_VERSION,
                preset: "device".into(),
                url: None,
                login: None,
                secret: None,
                bucket: None,
                region: None,
            },
        )
        .unwrap();
        assert_eq!(saved.preset, "device");
        let err = storage_set_at(
            dir.path(),
            VideoStorageSetRequest {
                v: API_VERSION,
                preset: "nope".into(),
                url: None,
                login: None,
                secret: None,
                bucket: None,
                region: None,
            },
        )
        .unwrap_err();
        assert_eq!(err.code, "input");
        let err = storage_set_at(
            dir.path(),
            VideoStorageSetRequest {
                v: API_VERSION,
                preset: "webdav".into(),
                url: None,
                login: None,
                secret: None,
                bucket: None,
                region: None,
            },
        )
        .unwrap_err();
        assert_eq!(err.code, "input");
    }

    #[test]
    fn position_clamps_to_duration_and_delete_removes_it() {
        let dir = tempfile::tempdir().unwrap();
        let owner = account_fp(SEED);
        let policy = VideoPolicy::private(owner, NOW);
        let id = fixture_record_with_policy(dir.path(), policy);
        let dto = position_set_at(dir.path(), VideoPositionSetRequest {
            v: API_VERSION,
            video_id: id.clone(),
            position_ms: 99_999,
        })
        .unwrap();
        assert_eq!(dto.position_ms, 1000);
        let got = position_get_at(dir.path(), VideoPositionRequest {
            v: API_VERSION,
            video_id: id.clone(),
        })
        .unwrap();
        assert_eq!(got.position_ms, 1000);
        delete_at(dir.path(), VideoDeleteRequest { v: API_VERSION, video_id: id.clone() }).unwrap();
        let err = position_get_at(dir.path(), VideoPositionRequest {
            v: API_VERSION,
            video_id: id,
        })
        .unwrap_err();
        assert_eq!(err.code, "input");
    }

    #[test]
    fn sku_is_signed_stored_and_only_owner_can_change() {
        let dir = tempfile::tempdir().unwrap();
        let owner = account_fp(SEED);
        let mut policy = VideoPolicy::private(owner.clone(), NOW);
        policy.capabilities = VideoCapabilities::public_read();
        let id = fixture_record_with_policy(dir.path(), policy);
        let dto = set_sku_at(
            dir.path(),
            SEED,
            &owner,
            VideoSkuSetRequest {
                v: API_VERSION,
                video_id: id.clone(),
                price_kopecks: 14900,
                period_days: 30,
                now: NOW,
            },
        )
        .unwrap();
        assert_eq!(dto.price_kopecks, 14900);
        assert_eq!(dto.period_days, 30);
        let got = get_sku_at(dir.path(), VideoSkuGetRequest { v: API_VERSION, video_id: id.clone() })
            .unwrap()
            .unwrap();
        assert_eq!(got.price_kopecks, 14900);
        let stored = video_store::load_sku(dir.path(), &id).unwrap().unwrap();
        assert!(video_sku::verify_sku(&stored));
        let purchase = social_app::VideoPurchase {
            buyer: Fingerprint::from_str(&owner),
            video_id: id.clone(),
            days: 30,
            paid_kopecks: 14900,
        };
        assert_eq!(sku_for_purchase(dir.path(), &purchase).unwrap().price_kopecks, 14900);
        let underpaid = social_app::VideoPurchase { paid_kopecks: 1, ..purchase.clone() };
        assert_eq!(sku_for_purchase(dir.path(), &underpaid).unwrap_err().code, "input");
        let wrong_days = social_app::VideoPurchase { days: 31, ..purchase };
        assert_eq!(sku_for_purchase(dir.path(), &wrong_days).unwrap_err().code, "input");
        let offers = offers_at(dir.path()).unwrap();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].price_kopecks, 14900);
        assert_eq!(offers[0].period_days, 30);
        assert_eq!(offers[0].link, format!("sfera://video/{id}"));
        let rotated = update_visibility_at(
            dir.path(),
            SEED,
            &owner,
            VideoUpdateVisibilityRequest {
                v: API_VERSION,
                video_id: id.clone(),
                visibility: video_policy::VideoVisibility::Public,
                password_required: None,
                valid_for_seconds: None,
                now: NOW + 1,
            },
        )
        .unwrap();
        let moved_sku = video_store::load_sku(dir.path(), &rotated.video_id).unwrap().unwrap();
        assert_eq!(moved_sku.price_kopecks, 14900);
        assert_eq!(moved_sku.period_days, 30);
        assert!(video_store::load_sku(dir.path(), &id).unwrap().is_none());
        assert_eq!(offers[0].offer_link, format!("sfera://video/{id}?offer={owner}:14900:30"));
        let parsed = parse_offer_link(&offers[0].offer_link).unwrap();
        assert_eq!(parsed.video_id, id);
        assert_eq!(parsed.days, 30);
        assert_eq!(parsed.price_kopecks, 14900);
        assert_eq!(parsed.sku, format!("video:{id}:30"));
        assert!(parse_offer_link("sfera://video/short?offer=x:1:1").is_err());
        let other = account_fp("0200000000000000000000000000000000000000000000000000000000000000");
        let err = set_sku_at(
            dir.path(),
            "0200000000000000000000000000000000000000000000000000000000000000",
            &other,
            VideoSkuSetRequest {
                v: API_VERSION,
                video_id: id,
                price_kopecks: 1,
                period_days: 0,
                now: NOW,
            },
        )
        .unwrap_err();
        assert_eq!(err.code, "input");
    }

    #[test]
    fn entitlement_grant_unlocks_subscriber_video_for_recipient() {
        use sfera_billing::creator::{sign_entitlement, EntitlementKind, ENTITLEMENT_VERSION};
        let dir = tempfile::tempdir().unwrap();
        let owner = account_fp(SEED);
        let bob_seed = "0200000000000000000000000000000000000000000000000000000000000000";
        let bob_fp = account_fp(bob_seed);
        let bob_enc = social_keys::EncryptionIdentity::generate([21u8; 32]).unwrap();
        let linked = vec![linked_for(bob_seed, &bob_enc, "bob@example.org")];
        let mut policy = VideoPolicy::private(owner.clone(), NOW);
        policy.visibility = video_policy::VideoVisibility::Subscribers;
        policy.channel_id = Some("cafe".into());
        policy.capabilities = VideoCapabilities::public_read();
        policy.constraints.paid_required = true;
        let id = fixture_record_with_policy(dir.path(), policy.clone());
        let record = video_store::load_record(dir.path(), &id).unwrap().unwrap();
        let token = CreatorEntitlement {
            v: ENTITLEMENT_VERSION,
            kind: EntitlementKind::Channel,
            creator: Fingerprint::from_str(&owner),
            subject: Fingerprint::from_str(&bob_fp),
            plan: "pro".into(),
            key_id: "aa".repeat(32),
            period_start: NOW - 1,
            period_end: NOW + 100,
            issued_at: NOW,
            payment_id: "pay-1".into(),
            sig: String::new(),
        };
        let signed = sign_entitlement(token.clone(), SEED).unwrap();
        let sender = social_keys::EncryptionIdentity::generate([55u8; 32]).unwrap().sender_material();
        let grant = issue_entitlement_grant_at(
            dir.path(), SEED, &owner, &linked, &sender,
            VideoIssueEntitlementRequest {
                v: API_VERSION,
                video_id: id.clone(),
                recipient_fp: bob_fp.clone(),
                entitlement_id: "ent-1".into(),
                entitlement: signed.clone(),
                now: NOW,
            },
        )
        .unwrap();
        assert!(video_grant::verify_grant(&grant.grant));
        assert_eq!(grant.grant.grant.subject_kind, video_grant::GrantSubjectKind::Entitlement);
        assert_eq!(grant.grant.grant.subject, "ent-1");
        assert_eq!(grant.grant.grant.expires_at, Some(NOW + 100), "грант живёт до конца права подписки");
        let key = video_grant::unlock_grant_key(
            &grant.grant,
            &id,
            &policy.hash(),
            NOW,
            None,
            None,
            Some(bob_enc.x25519_private_hex()),
            Some(bob_enc.pq_seed_hex()),
        )
        .unwrap();
        assert_eq!(hex::encode(key), record.file_key_hex);
        assert!(
            video_grant::unlock_grant_key(
                &grant.grant,
                &id,
                &policy.hash(),
                NOW + 101,
                None,
                None,
                Some(bob_enc.x25519_private_hex()),
                Some(bob_enc.pq_seed_hex()),
            )
            .is_err(),
            "истёкшее право подписки не открывает ключ"
        );
        let loaded = video_store::load_record(dir.path(), &id).unwrap().unwrap();
        let (address, wire) = {
            let sender2 = social_keys::EncryptionIdentity::generate([55u8; 32]).unwrap().sender_material();
            let (_, address, wire) = prepare_grant_delivery_to(
                dir.path(),
                &loaded,
                &grant.grant.grant.grant_id,
                Some(&bob_fp),
                &sender2,
                &linked,
                None,
            )
            .unwrap();
            (address, wire)
        };
        assert_eq!(address, "bob@example.org", "доставка entitlement-гранта находит получателя по fp");
        let envelope: social_delivery::SealedEnvelope = serde_json::from_str(&wire).unwrap();
        let plaintext = social_delivery::open_payload(
            &envelope,
            bob_enc.x25519_private_hex(),
            &envelope.from_x25519,
            bob_enc.pq_seed_hex(),
        )
        .unwrap();
        assert!(plaintext.contains(&grant.grant.grant.grant_id));
        let again = issue_entitlement_grant_at(
            dir.path(), SEED, &owner, &linked, &sender,
            VideoIssueEntitlementRequest {
                v: API_VERSION,
                video_id: id.clone(),
                recipient_fp: bob_fp.clone(),
                entitlement_id: "ent-1".into(),
                entitlement: signed.clone(),
                now: NOW + 1,
            },
        )
        .unwrap();
        assert_eq!(again.grant.grant.grant_id, grant.grant.grant.grant_id, "повторный claim возвращает тот же грант");
        assert_eq!(
            video_store::load_record(dir.path(), &id).unwrap().unwrap().grants.len(),
            1,
            "один платёж — одна выдача"
        );
        // Просроченное право отвергается до выдачи гранта.
        let mut expired = token;
        expired.period_end = NOW - 1;
        let expired = sign_entitlement(expired, SEED).unwrap();
        let err = issue_entitlement_grant_at(
            dir.path(), SEED, &owner, &linked, &sender,
            VideoIssueEntitlementRequest {
                v: API_VERSION,
                video_id: id,
                recipient_fp: bob_fp,
                entitlement_id: "ent-2".into(),
                entitlement: expired,
                now: NOW,
            },
        )
        .unwrap_err();
        assert_eq!(err.code, "input");
    }

    #[test]
    fn catalog_filters_own_videos_by_title() {
        let dir = tempfile::tempdir().unwrap();
        let owner = account_fp(SEED);
        let policy = VideoPolicy::private(owner, NOW);
        let id = fixture_record_with_policy(dir.path(), policy);
        let all = catalog_at(dir.path(), VideoCatalogRequest {
            v: API_VERSION,
            query: None,
            source: None,
            visibility: None,
            sort: None,
        })
        .unwrap();
        assert_eq!(all.items.len(), 1);
        assert_eq!(all.items[0].video_id, id);
        assert_eq!(all.items[0].source, "own");
        assert_eq!(all.items[0].storage_state.as_deref(), Some("device"));
        let hit = catalog_at(dir.path(), VideoCatalogRequest {
            v: API_VERSION,
            query: Some("iss".into()),
            source: None,
            visibility: None,
            sort: None,
        })
        .unwrap();
        assert_eq!(hit.items.len(), 1);
        let miss = catalog_at(dir.path(), VideoCatalogRequest {
            v: API_VERSION,
            query: Some("zzz-not-found".into()),
            source: None,
            visibility: None,
            sort: None,
        })
        .unwrap();
        assert!(miss.items.is_empty());
        let inbox_only = catalog_at(dir.path(), VideoCatalogRequest {
            v: API_VERSION,
            query: None,
            source: Some("inbox".into()),
            visibility: None,
            sort: None,
        })
        .unwrap();
        assert!(inbox_only.items.is_empty());
        let private = catalog_at(dir.path(), VideoCatalogRequest {
            v: API_VERSION,
            query: None,
            source: Some("own".into()),
            visibility: Some(video_policy::VideoVisibility::Private),
            sort: None,
        })
        .unwrap();
        assert_eq!(private.items.len(), 1);
        let public = catalog_at(dir.path(), VideoCatalogRequest {
            v: API_VERSION,
            query: None,
            source: Some("own".into()),
            visibility: Some(video_policy::VideoVisibility::Public),
            sort: Some("newest".into()),
        })
        .unwrap();
        assert!(public.items.is_empty());
    }

    #[test]
    fn delete_removes_record_blobs_and_locators() {
        let dir = tempfile::tempdir().unwrap();
        let owner = account_fp(SEED);
        let mut public = VideoPolicy::private(owner.clone(), NOW);
        public.visibility = video_policy::VideoVisibility::Public;
        public.capabilities = VideoCapabilities::public_read();
        let id = fixture_record_with_policy(dir.path(), public);
        let blob_path = dir.path().join("video/blobs").join(format!("{}.blob", blob('a').to_hex()));
        std::fs::create_dir_all(blob_path.parent().unwrap()).unwrap();
        std::fs::write(&blob_path, b"blob").unwrap();
        video_store::save_locators(dir.path(), &id, &[storage_api::Locator {
            store_id: "local".into(),
            uri: "/tmp/x".into(),
            blob_id: blob('a'),
        }]).unwrap();
        let dto = delete_at(dir.path(), VideoDeleteRequest {
            v: API_VERSION,
            video_id: id.clone(),
        }).unwrap();
        assert!(dto.deleted);
        assert!(video_store::load_record(dir.path(), &id).unwrap().is_none());
        assert!(!blob_path.exists());
        assert!(video_store::locators_for(dir.path(), &id).unwrap().is_empty());
        let again = delete_at(dir.path(), VideoDeleteRequest {
            v: API_VERSION,
            video_id: id,
        }).unwrap();
        assert!(!again.deleted);
    }
}
