//! Vault Sfera — выбор блоба для воспроизведения видео (ADR-013, Phase 4).
//!
//! Чистое правило: по подписанному манифесту и подписанному гранту решить,
//! какой именно `blob_id` нужно читать для плейлиста/init/сегмента и с каким
//! Content-Type. Никакого чтения хранилища и расшифровки здесь нет — это
//! задача `sfera-media://video/...` и `social-library`.

use serde::{Deserialize, Serialize};
use storage_api::BlobId;
use video_grant::{check_grant, verify_grant, GrantError, SignedGrant};
use video_manifest::{manifest_id, verify_manifest, ManifestError, SignedManifest, VideoRendition};

/// Что именно просит плеер. `Auto` — плейлист для HLS или единственный blob
/// для одиночного рендишена; `Segment(i)` — i-й сегмент HLS (0-based).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoPart {
    Auto,
    Playlist,
    Init,
    Segment(u64),
    Single,
}

impl Default for VideoPart {
    fn default() -> Self {
        Self::Auto
    }
}

/// Найденный ресурс для чтения из хранилища.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedBlob {
    pub blob_id: BlobId,
    pub content_type: String,
    pub rendition: String,
    /// Размер шифроблоба, если он объявлен в манифесте (сегменты/одиночный
    /// blob); для playlist/init размер знает только хранилище.
    pub size: Option<u64>,
    pub part: VideoPart,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeliveryError {
    InvalidManifest,
    InvalidGrant,
    ViewDenied,
    Manifest(ManifestError),
    Grant(GrantError),
    NoRenditions,
    RenditionNotFound(String),
    PlaylistNotAvailable,
    InitNotAvailable,
    SingleBlobNotAvailable,
    PartNotSupported {
        rendition: String,
        part: VideoPart,
    },
    SegmentOutOfRange {
        index: u64,
        total: usize,
    },
}

impl std::fmt::Display for DeliveryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidManifest => f.write_str("video manifest signature/proof is invalid"),
            Self::InvalidGrant => f.write_str("video grant signature/proof is invalid"),
            Self::ViewDenied => f.write_str("video grant has no view capability"),
            Self::Manifest(e) => write!(f, "manifest: {e}"),
            Self::Grant(e) => write!(f, "grant: {e}"),
            Self::NoRenditions => f.write_str("manifest has no renditions"),
            Self::RenditionNotFound(n) => write!(f, "rendition not found: {n}"),
            Self::PlaylistNotAvailable => f.write_str("this rendition has no HLS playlist"),
            Self::InitNotAvailable => f.write_str("this rendition has no HLS init"),
            Self::SingleBlobNotAvailable => f.write_str("this rendition has no single blob"),
            Self::PartNotSupported { rendition, part } => {
                write!(f, "part {part:?} is not supported for rendition {rendition}")
            }
            Self::SegmentOutOfRange { index, total } => {
                write!(f, "segment {index} out of range (total {total})")
            }
        }
    }
}

impl std::error::Error for DeliveryError {}

impl From<ManifestError> for DeliveryError {
    fn from(e: ManifestError) -> Self {
        Self::Manifest(e)
    }
}

impl From<GrantError> for DeliveryError {
    fn from(e: GrantError) -> Self {
        Self::Grant(e)
    }
}

/// Выбрать рендишен: запрошенный по имени или самый высокий по битрейту
/// (детерминированно; при равенстве — первый в манифесте).
fn choose_rendition<'a>(
    renditions: &'a [VideoRendition],
    requested: Option<&str>,
) -> Result<&'a VideoRendition, DeliveryError> {
    if renditions.is_empty() {
        return Err(DeliveryError::NoRenditions);
    }
    if let Some(name) = requested {
        return renditions
            .iter()
            .find(|r| r.name == name)
            .ok_or_else(|| DeliveryError::RenditionNotFound(name.to_string()));
    }
    let mut best = &renditions[0];
    for r in renditions.iter().skip(1) {
        if r.bitrate_bps > best.bitrate_bps {
            best = r;
        }
    }
    Ok(best)
}

/// Выбрать конкретный blob рендишена под запрошенную часть.
fn resolve_part(rendition: &VideoRendition, part: VideoPart) -> Result<(BlobId, String, Option<u64>, VideoPart), DeliveryError> {
    let is_hls = !rendition.segments.is_empty();
    match part {
        VideoPart::Auto => {
            if is_hls {
                resolve_part(rendition, VideoPart::Playlist)
            } else if rendition.blob_id.is_some() {
                resolve_part(rendition, VideoPart::Single)
            } else {
                Err(DeliveryError::PartNotSupported {
                    rendition: rendition.name.clone(),
                    part,
                })
            }
        }
        VideoPart::Playlist => {
            if !is_hls {
                return Err(DeliveryError::PlaylistNotAvailable);
            }
            let blob_id = rendition
                .playlist_blob_id
                .clone()
                .ok_or(DeliveryError::PlaylistNotAvailable)?;
            Ok((blob_id, "application/vnd.apple.mpegurl".to_string(), None, VideoPart::Playlist))
        }
        VideoPart::Init => {
            if !is_hls {
                return Err(DeliveryError::InitNotAvailable);
            }
            let blob_id = rendition
                .init_blob_id
                .clone()
                .ok_or(DeliveryError::InitNotAvailable)?;
            Ok((blob_id, "video/mp4".to_string(), None, VideoPart::Init))
        }
        VideoPart::Segment(index) => {
            if !is_hls {
                return Err(DeliveryError::PartNotSupported {
                    rendition: rendition.name.clone(),
                    part,
                });
            }
            let total = rendition.segments.len();
            let idx = usize::try_from(index).map_err(|_| DeliveryError::SegmentOutOfRange {
                index,
                total,
            })?;
            let seg = rendition
                .segments
                .get(idx)
                .ok_or(DeliveryError::SegmentOutOfRange { index, total })?;
            Ok((
                seg.blob_id.clone(),
                rendition.mime.clone(),
                Some(seg.size),
                VideoPart::Segment(index),
            ))
        }
        VideoPart::Single => {
            if is_hls {
                return Err(DeliveryError::SingleBlobNotAvailable);
            }
            let blob_id = rendition
                .blob_id
                .clone()
                .ok_or(DeliveryError::SingleBlobNotAvailable)?;
            Ok((
                blob_id,
                rendition.mime.clone(),
                Some(rendition.size),
                VideoPart::Single,
            ))
        }
    }
}

/// Решить, какой blob читать. Проверяет подпись манифеста, подпись/срок/
/// привязку гранта к `policy_hash` и наличие права `view` в гранте.
pub fn resolve_video_blob(
    manifest: &SignedManifest,
    grant: &SignedGrant,
    policy_hash: &str,
    now: u64,
    rendition: Option<&str>,
    part: VideoPart,
) -> Result<ResolvedBlob, DeliveryError> {
    let video_id = manifest_id(&manifest.manifest)?;
    if !verify_manifest(manifest) {
        return Err(DeliveryError::InvalidManifest);
    }
    if !verify_grant(grant) {
        return Err(DeliveryError::InvalidGrant);
    }
    if !grant.grant.capabilities.view {
        return Err(DeliveryError::ViewDenied);
    }
    check_grant(grant, &video_id, policy_hash, now)?;
    let chosen = choose_rendition(&manifest.manifest.renditions, rendition)?;
    let (blob_id, content_type, size, resolved_part) = resolve_part(chosen, part)?;
    Ok(ResolvedBlob {
        blob_id,
        content_type,
        rendition: chosen.name.clone(),
        size,
        part: resolved_part,
    })
}
