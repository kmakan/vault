use std::str::FromStr;

use storage_api::BlobId;
use video_delivery::{resolve_video_blob, DeliveryError, VideoPart};
use video_grant::{
    compose_grant, generate_file_key_hex, link_id, verify_grant, wrap_key_public, GrantSubjectKind,
    SignedGrant,
};
use video_manifest::{
    sign_manifest, verify_manifest, SignedManifest, VideoManifestV1, VideoRendition, VideoSegment,
    MANIFEST_KIND, MANIFEST_VERSION,
};
use video_policy::VideoCapabilities;

const SEED_A: &str = "0100000000000000000000000000000000000000000000000000000000000000";
const SEED_B: &str = "0200000000000000000000000000000000000000000000000000000000000000";
const POLICY: &str = "policy:abc";
const NOW: u64 = 1_800_000_000;

fn blob(c: char) -> BlobId {
    BlobId::from_str(&c.to_string().repeat(64)).unwrap()
}

fn hls(name: &str, bitrate: u32, playlist: char, init: char, segs: &[(char, u64)]) -> VideoRendition {
    VideoRendition {
        name: name.into(),
        mime: "video/mp4".into(),
        blob_id: None,
        playlist_blob_id: Some(blob(playlist)),
        init_blob_id: Some(blob(init)),
        segments: segs
            .iter()
            .map(|(c, size)| VideoSegment {
                blob_id: blob(*c),
                size: *size,
            })
            .collect(),
        width: 1280,
        height: 720,
        bitrate_bps: bitrate,
        size: 1000,
    }
}

fn single(name: &str, bitrate: u32, b: char, size: u64) -> VideoRendition {
    VideoRendition {
        name: name.into(),
        mime: "video/mp4".into(),
        blob_id: Some(blob(b)),
        playlist_blob_id: None,
        init_blob_id: None,
        segments: Vec::new(),
        width: 640,
        height: 360,
        bitrate_bps: bitrate,
        size,
    }
}

fn manifest(renditions: Vec<VideoRendition>) -> SignedManifest {
    let pub_key = social_model::post::public_key_hex(SEED_A).unwrap();
    let author = social_model::Author::from_public_key_hex(&pub_key).unwrap();
    let m = VideoManifestV1 {
        v: MANIFEST_VERSION,
        kind: MANIFEST_KIND.into(),
        author,
        ts: NOW,
        title: "Клип".into(),
        description: String::new(),
        duration_ms: 10_000,
        width: 1280,
        height: 720,
        renditions,
        poster_blob_id: None,
        storyboard_blob_id: None,
        captions: Vec::new(),
        chapters: Vec::new(),
        policy_hash: POLICY.into(),
    };
    sign_manifest(SEED_A, &m).unwrap()
}

fn grant_for(manifest: &SignedManifest, caps: VideoCapabilities, expires: Option<u64>) -> SignedGrant {
    let video_id = video_manifest::manifest_id(&manifest.manifest).unwrap();
    compose_grant(
        SEED_A,
        "grant:1",
        video_id,
        POLICY,
        GrantSubjectKind::Public,
        "",
        caps,
        NOW - 10,
        expires,
        wrap_key_public(&generate_file_key_hex()).unwrap(),
    )
    .unwrap()
}

fn hls_manifest() -> SignedManifest {
    manifest(vec![
        hls("240p", 300_000, 'a', 'b', &[('1', 111), ('2', 222)]),
        hls("720p", 2_500_000, 'e', 'f', &[('3', 333), ('4', 444)]),
    ])
}

#[test]
fn hls_default_selects_highest_bitrate_and_resolves_parts() {
    let m = hls_manifest();
    let g = grant_for(&m, VideoCapabilities::public_read(), None);
    let auto = resolve_video_blob(&m, &g, POLICY, NOW, None, VideoPart::Auto).unwrap();
    assert_eq!(auto.rendition, "720p");
    assert_eq!(auto.blob_id, blob('e'));
    assert_eq!(auto.content_type, "application/vnd.apple.mpegurl");
    assert_eq!(auto.part, VideoPart::Playlist);
    assert_eq!(auto.size, None);

    let init = resolve_video_blob(&m, &g, POLICY, NOW, Some("240p"), VideoPart::Init).unwrap();
    assert_eq!(init.blob_id, blob('b'));
    assert_eq!(init.content_type, "video/mp4");
    assert_eq!(init.part, VideoPart::Init);

    let seg1 = resolve_video_blob(&m, &g, POLICY, NOW, Some("720p"), VideoPart::Segment(1)).unwrap();
    assert_eq!(seg1.blob_id, blob('4'));
    assert_eq!(seg1.size, Some(444));
    assert_eq!(seg1.part, VideoPart::Segment(1));
    assert_eq!(seg1.content_type, "video/mp4");

    let seg0 = resolve_video_blob(&m, &g, POLICY, NOW, Some("240p"), VideoPart::Segment(0)).unwrap();
    assert_eq!(seg0.blob_id, blob('1'));
    assert_eq!(seg0.size, Some(111));
}

#[test]
fn single_blob_rendition_auto_returns_single_and_hls_parts_are_rejected() {
    let m = manifest(vec![single("360p", 600_000, 'c', 777)]);
    let g = grant_for(&m, VideoCapabilities::public_read(), None);
    let r = resolve_video_blob(&m, &g, POLICY, NOW, None, VideoPart::Auto).unwrap();
    assert_eq!(r.blob_id, blob('c'));
    assert_eq!(r.content_type, "video/mp4");
    assert_eq!(r.part, VideoPart::Single);
    assert_eq!(r.size, Some(777));
    assert_eq!(
        resolve_video_blob(&m, &g, POLICY, NOW, None, VideoPart::Playlist),
        Err(DeliveryError::PlaylistNotAvailable)
    );
    assert_eq!(
        resolve_video_blob(&m, &g, POLICY, NOW, None, VideoPart::Init),
        Err(DeliveryError::InitNotAvailable)
    );
    assert!(matches!(
        resolve_video_blob(&m, &g, POLICY, NOW, None, VideoPart::Segment(0)),
        Err(DeliveryError::PartNotSupported { .. })
    ));
}

#[test]
fn segment_bounds_and_unknown_rendition_are_errors() {
    let m = hls_manifest();
    let g = grant_for(&m, VideoCapabilities::public_read(), None);
    assert_eq!(
        resolve_video_blob(&m, &g, POLICY, NOW, None, VideoPart::Segment(2)),
        Err(DeliveryError::SegmentOutOfRange { index: 2, total: 2 })
    );
    assert_eq!(
        resolve_video_blob(&m, &g, POLICY, NOW, Some("1080p"), VideoPart::Auto),
        Err(DeliveryError::RenditionNotFound("1080p".into()))
    );
    assert_eq!(
        resolve_video_blob(&m, &g, POLICY, NOW, None, VideoPart::Single),
        Err(DeliveryError::SingleBlobNotAvailable)
    );
}

#[test]
fn view_capability_and_grant_bindings_are_enforced() {
    let m = hls_manifest();
    let mut no_view = VideoCapabilities::public_read();
    no_view.view = false;
    let g_no_view = grant_for(&m, no_view, None);
    assert_eq!(
        resolve_video_blob(&m, &g_no_view, POLICY, NOW, None, VideoPart::Auto),
        Err(DeliveryError::ViewDenied)
    );

    let g = grant_for(&m, VideoCapabilities::public_read(), None);
    assert_eq!(
        resolve_video_blob(&m, &g, "policy:other", NOW, None, VideoPart::Auto),
        Err(DeliveryError::Grant(video_grant::GrantError::WrongPolicyHash))
    );
    let expired = grant_for(&m, VideoCapabilities::public_read(), Some(NOW));
    assert_eq!(
        resolve_video_blob(&m, &expired, POLICY, NOW, None, VideoPart::Auto),
        Err(DeliveryError::Grant(video_grant::GrantError::Expired))
    );
    // Грант на другое видео.
    let other = manifest(vec![single("360p", 600_000, 'd', 1)]);
    let other_grant = grant_for(&other, VideoCapabilities::public_read(), None);
    assert_eq!(
        resolve_video_blob(&m, &other_grant, POLICY, NOW, None, VideoPart::Auto),
        Err(DeliveryError::Grant(video_grant::GrantError::WrongVideo))
    );
}

#[test]
fn forged_manifest_or_grant_is_rejected() {
    let m = hls_manifest();
    let g = grant_for(&m, VideoCapabilities::public_read(), None);
    let mut forged = m.clone();
    forged.manifest.title = "Подмена".into();
    assert!(!verify_manifest(&forged));
    assert_eq!(
        resolve_video_blob(&forged, &g, POLICY, NOW, None, VideoPart::Auto),
        Err(DeliveryError::InvalidManifest)
    );

    let mut bad_grant = g.clone();
    bad_grant.grant.capabilities.download = true;
    assert!(!verify_grant(&bad_grant));
    assert_eq!(
        resolve_video_blob(&m, &bad_grant, POLICY, NOW, None, VideoPart::Auto),
        Err(DeliveryError::InvalidGrant)
    );
    let _ = SEED_B;
    let _ = link_id(&"11".repeat(32)).unwrap();
}
