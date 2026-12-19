//! Тонкий FFI видео (ADR-013): только DTO и вызовы чистых правил
//! `video-policy`/`video-manifest`/`video-grant`/`video-delivery`. Никаких
//! решений о правах, ключах или форматах здесь нет.

use serde::{Deserialize, Serialize};
use video_delivery::{resolve_video_blob, VideoPart};
use video_grant::SignedGrant;
use video_manifest::{manifest_id, verify_manifest, SignedManifest};
use video_policy::{
    evaluate, VideoAccess, VideoCapabilities, VideoDenyReason, VideoPolicy, VideoRole,
    ViewerContext,
};

use crate::stream::video_media_url;
use crate::{check, CommandError, SferaState, API_VERSION};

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
}
