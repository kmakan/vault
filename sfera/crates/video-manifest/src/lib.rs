//! Vault Sfera — подписанный манифест видео (ADR-013).
//!
//! Манифест описывает рендишены, постер/сториборд, субтитры и главы, но НЕ
//! содержит ключей: ключи едут отдельно в `video-grant`. Подпись — тем же
//! ключом идентичности Sfera/Fediverse (`social_model::Author`), но в
//! собственном домене `vault-video-manifest:v1\0`, чтобы подпись манифеста
//! нельзя было переиспользовать как подпись поста/профиля.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use social_model::post as signing;
use social_model::Author;
use storage_api::BlobId;

pub const MANIFEST_VERSION: u8 = 1;
pub const MANIFEST_KIND: &str = "vault_video_manifest";
pub const SIGN_DOMAIN: &[u8] = b"vault-video-manifest:v1\0";
pub const MANIFEST_ID_DOMAIN: &[u8] = b"vault-video-manifest-id:v1\0";

/// Один рендишен (качество) видео. `blob_id` — адрес шифроблоба
/// (`VAULTBLOB1`), а не открытого файла; провайдер видит только его.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoSegment {
    pub blob_id: BlobId,
    /// Размер шифрованного сегмента в байтах (не plaintext).
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoRendition {
    pub name: String,
    pub mime: String,
    /// Одиночный шифроблоб (MP4/оригинал). Для HLS-рендишена `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob_id: Option<BlobId>,
    /// Зашифрованный HLS `index.m3u8` (для HLS-рендишена).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_blob_id: Option<BlobId>,
    /// Зашифрованный fMP4 init-сегмент.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init_blob_id: Option<BlobId>,
    /// Зашифрованные сегменты в порядке воспроизведения.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<VideoSegment>,
    pub width: u32,
    pub height: u32,
    pub bitrate_bps: u32,
    /// Размер шифрованных данных рендишена в байтах (не plaintext).
    pub size: u64,
}

/// Ссылка на зашифрованные субтитры. Текст субтитров не в манифесте, чтобы
/// провайдер/каталог не видели содержание даже в метаданных.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoCaption {
    pub lang: String,
    #[serde(default)]
    pub label: Option<String>,
    pub blob_id: BlobId,
}

/// Глава видео в миллисекундах от начала.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoChapter {
    pub starts_at_ms: u64,
    pub title: String,
}

/// Тело манифеста версии 1 — именно эта форма подписывается и хешируется в
/// `video_id`. Поля `sig` здесь нет: подпись лежит рядом в `SignedManifest`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoManifestV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub author: Author,
    pub ts: u64,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub renditions: Vec<VideoRendition>,
    #[serde(default)]
    pub poster_blob_id: Option<BlobId>,
    #[serde(default)]
    pub storyboard_blob_id: Option<BlobId>,
    #[serde(default)]
    pub captions: Vec<VideoCaption>,
    #[serde(default)]
    pub chapters: Vec<VideoChapter>,
    /// Хеш `VideoPolicy`, к которой относится манифест; смена политики/эпохи
    /// меняет хеш и инвалидирует старые гранты.
    pub policy_hash: String,
}

/// Подписанный манифест: форма + подпись рядом.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedManifest {
    pub manifest: VideoManifestV1,
    pub sig: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManifestError {
    InvalidVersion(u8),
    InvalidKind(String),
    EmptyTitle,
    TitleTooLong { max: usize },
    DescriptionTooLong { max: usize },
    ZeroDuration,
    ZeroDimensions,
    NoRenditions,
    EmptyRenditionName,
    DuplicateRendition(String),
    EmptyRenditionMime,
    ZeroRenditionSize(String),
    ZeroRenditionResolution(String),
    ZeroRenditionBitrate(String),
    NoRenditionBlobs(String),
    MixedRenditionStorage(String),
    IncompleteHlsRendition(String),
    ZeroSegmentSize(String),
    EmptyPolicyHash,
    EmptyCaptionLang,
    EmptyChapterTitle,
    ChapterOutsideDuration { index: usize },
    ChaptersNotSorted,
    BadAuthor(String),
    Sign(String),
    Canonical(String),
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidVersion(v) => write!(f, "unsupported video manifest version: {v}"),
            Self::InvalidKind(k) => write!(f, "unsupported video manifest type: {k}"),
            Self::EmptyTitle => f.write_str("video title must not be empty"),
            Self::TitleTooLong { max } => write!(f, "video title is longer than {max} chars"),
            Self::DescriptionTooLong { max } => {
                write!(f, "video description is longer than {max} chars")
            }
            Self::ZeroDuration => f.write_str("video duration must be > 0"),
            Self::ZeroDimensions => f.write_str("video width/height must be > 0"),
            Self::NoRenditions => f.write_str("video manifest must have at least one rendition"),
            Self::EmptyRenditionName => f.write_str("rendition name must not be empty"),
            Self::DuplicateRendition(n) => write!(f, "duplicate rendition name: {n}"),
            Self::EmptyRenditionMime => f.write_str("rendition mime must not be empty"),
            Self::ZeroRenditionSize(n) => write!(f, "rendition {n} size must be > 0"),
            Self::ZeroRenditionResolution(n) => {
                write!(f, "rendition {n} width/height must be > 0")
            }
            Self::ZeroRenditionBitrate(n) => write!(f, "rendition {n} bitrate must be > 0"),
            Self::NoRenditionBlobs(n) => write!(f, "rendition {n} has neither blob nor HLS segments"),
            Self::MixedRenditionStorage(n) => {
                write!(f, "rendition {n} mixes single blob and HLS storage")
            }
            Self::IncompleteHlsRendition(n) => {
                write!(f, "rendition {n} HLS must have playlist, init and segments")
            }
            Self::ZeroSegmentSize(n) => write!(f, "rendition {n} has zero-size segment"),
            Self::EmptyPolicyHash => f.write_str("policy_hash must not be empty"),
            Self::EmptyCaptionLang => f.write_str("caption language must not be empty"),
            Self::EmptyChapterTitle => f.write_str("chapter title must not be empty"),
            Self::ChapterOutsideDuration { index } => {
                write!(f, "chapter {index} starts at/after video duration")
            }
            Self::ChaptersNotSorted => f.write_str("chapters must be sorted by starts_at_ms"),
            Self::BadAuthor(m) => write!(f, "bad author key: {m}"),
            Self::Sign(m) => write!(f, "sign failed: {m}"),
            Self::Canonical(m) => write!(f, "canonical json failed: {m}"),
        }
    }
}

impl std::error::Error for ManifestError {}

impl VideoManifestV1 {
    /// Семантическая проверка формы (не подписи).
    pub fn validate(&self) -> Result<(), ManifestError> {
        if self.v != MANIFEST_VERSION {
            return Err(ManifestError::InvalidVersion(self.v));
        }
        if self.kind != MANIFEST_KIND {
            return Err(ManifestError::InvalidKind(self.kind.clone()));
        }
        if self.title.trim().is_empty() {
            return Err(ManifestError::EmptyTitle);
        }
        if self.title.chars().count() > 300 {
            return Err(ManifestError::TitleTooLong { max: 300 });
        }
        if self.description.chars().count() > 5000 {
            return Err(ManifestError::DescriptionTooLong { max: 5000 });
        }
        if self.duration_ms == 0 {
            return Err(ManifestError::ZeroDuration);
        }
        if self.width == 0 || self.height == 0 {
            return Err(ManifestError::ZeroDimensions);
        }
        if self.renditions.is_empty() {
            return Err(ManifestError::NoRenditions);
        }
        let mut seen = std::collections::BTreeSet::new();
        for r in &self.renditions {
            if r.name.trim().is_empty() {
                return Err(ManifestError::EmptyRenditionName);
            }
            if !seen.insert(r.name.as_str()) {
                return Err(ManifestError::DuplicateRendition(r.name.clone()));
            }
            if r.mime.trim().is_empty() {
                return Err(ManifestError::EmptyRenditionMime);
            }
            if r.size == 0 {
                return Err(ManifestError::ZeroRenditionSize(r.name.clone()));
            }
            if r.width == 0 || r.height == 0 {
                return Err(ManifestError::ZeroRenditionResolution(r.name.clone()));
            }
            if r.bitrate_bps == 0 {
                return Err(ManifestError::ZeroRenditionBitrate(r.name.clone()));
            }
            let single = r.blob_id.is_some();
            let hls = !r.segments.is_empty()
                || r.playlist_blob_id.is_some()
                || r.init_blob_id.is_some();
            if !single && !hls {
                return Err(ManifestError::NoRenditionBlobs(r.name.clone()));
            }
            if single && hls {
                return Err(ManifestError::MixedRenditionStorage(r.name.clone()));
            }
            if hls {
                if r.playlist_blob_id.is_none()
                    || r.init_blob_id.is_none()
                    || r.segments.is_empty()
                {
                    return Err(ManifestError::IncompleteHlsRendition(r.name.clone()));
                }
                for seg in &r.segments {
                    if seg.size == 0 {
                        return Err(ManifestError::ZeroSegmentSize(r.name.clone()));
                    }
                }
            }
        }
        if self.policy_hash.trim().is_empty() {
            return Err(ManifestError::EmptyPolicyHash);
        }
        for c in &self.captions {
            if c.lang.trim().is_empty() {
                return Err(ManifestError::EmptyCaptionLang);
            }
        }
        let mut prev_start: Option<u64> = None;
        for (index, chapter) in self.chapters.iter().enumerate() {
            if chapter.title.trim().is_empty() {
                return Err(ManifestError::EmptyChapterTitle);
            }
            if chapter.starts_at_ms >= self.duration_ms {
                return Err(ManifestError::ChapterOutsideDuration { index });
            }
            if let Some(prev) = prev_start {
                if chapter.starts_at_ms < prev {
                    return Err(ManifestError::ChaptersNotSorted);
                }
            }
            prev_start = Some(chapter.starts_at_ms);
        }
        Ok(())
    }
}

/// Канонический JSON манифеста (JCS) — то, что подписывается и хешируется.
pub fn canonical_manifest(manifest: &VideoManifestV1) -> Result<Vec<u8>, ManifestError> {
    social_model::canonical::canonical_bytes(manifest).map_err(ManifestError::Canonical)
}

/// Идентификатор видео: SHA-256 от домена + канонического манифеста.
/// Меняет любое поле — меняет id; перестановка ключей JSON и пробелы — нет.
pub fn manifest_id(manifest: &VideoManifestV1) -> Result<String, ManifestError> {
    let canonical = canonical_manifest(manifest)?;
    let mut hasher = Sha256::new();
    hasher.update(MANIFEST_ID_DOMAIN);
    hasher.update(canonical);
    Ok(hex::encode(hasher.finalize()))
}

/// Подписать манифест ключом автора (seed hex, 32 байта).
pub fn sign_manifest(seed_hex: &str, manifest: &VideoManifestV1) -> Result<SignedManifest, ManifestError> {
    manifest.validate()?;
    let sig = signing::sign_with_domain(SIGN_DOMAIN, seed_hex, manifest)
        .map_err(ManifestError::Sign)?;
    Ok(SignedManifest {
        manifest: manifest.clone(),
        sig,
    })
}

/// Собрать и подписать манифест из seed автора.
#[allow(clippy::too_many_arguments)]
pub fn compose(
    seed_hex: &str,
    ts: u64,
    title: impl Into<String>,
    description: impl Into<String>,
    duration_ms: u64,
    width: u32,
    height: u32,
    renditions: Vec<VideoRendition>,
    poster_blob_id: Option<BlobId>,
    storyboard_blob_id: Option<BlobId>,
    captions: Vec<VideoCaption>,
    chapters: Vec<VideoChapter>,
    policy_hash: impl Into<String>,
) -> Result<SignedManifest, ManifestError> {
    let pub_key = signing::public_key_hex(seed_hex).map_err(ManifestError::BadAuthor)?;
    let author = Author::from_public_key_hex(&pub_key).map_err(ManifestError::BadAuthor)?;
    let manifest = VideoManifestV1 {
        v: MANIFEST_VERSION,
        kind: MANIFEST_KIND.to_string(),
        author,
        ts,
        title: title.into(),
        description: description.into(),
        duration_ms,
        width,
        height,
        renditions,
        poster_blob_id,
        storyboard_blob_id,
        captions,
        chapters,
        policy_hash: policy_hash.into(),
    };
    sign_manifest(seed_hex, &manifest)
}

/// Проверка формы и подписи. Любая правка заголовка/рендишена/политики/глав
/// ломает подпись; чужой ключ и чужой домен отвергаются.
pub fn verify_manifest(signed: &SignedManifest) -> bool {
    signed.manifest.validate().is_ok()
        && signing::verify_with_domain(
            SIGN_DOMAIN,
            &signed.manifest,
            &signed.manifest.author,
            &signed.sig,
        )
}
