use std::str::FromStr;

use social_model::Author;
use storage_api::BlobId;
use video_manifest::{
    canonical_manifest, compose, manifest_id, sign_manifest, verify_manifest, ManifestError,
    SignedManifest, VideoCaption, VideoChapter, VideoManifestV1, VideoRendition, VideoSegment,
    MANIFEST_KIND, MANIFEST_VERSION,
};

const SEED_A: &str = "0100000000000000000000000000000000000000000000000000000000000000";
const SEED_B: &str = "0200000000000000000000000000000000000000000000000000000000000000";

fn blob(c: char) -> BlobId {
    BlobId::from_str(&c.to_string().repeat(64)).unwrap()
}

fn author(seed: &str) -> Author {
    let pub_key = social_model::post::public_key_hex(seed).unwrap();
    Author::from_public_key_hex(&pub_key).unwrap()
}

fn rendition(name: &str) -> VideoRendition {
    VideoRendition {
        name: name.into(),
        mime: "video/mp4".into(),
        blob_id: Some(blob('a')),
        playlist_blob_id: None,
        init_blob_id: None,
        segments: Vec::new(),
        width: 1280,
        height: 720,
        bitrate_bps: 2_500_000,
        size: 1_000_000,
    }
}

fn hls_rendition(name: &str) -> VideoRendition {
    VideoRendition {
        name: name.into(),
        mime: "video/mp4".into(),
        blob_id: None,
        playlist_blob_id: Some(blob('e')),
        init_blob_id: Some(blob('f')),
        segments: vec![
            VideoSegment {
                blob_id: blob('1'),
                size: 512_000,
            },
            VideoSegment {
                blob_id: blob('2'),
                size: 128_000,
            },
        ],
        width: 1280,
        height: 720,
        bitrate_bps: 2_500_000,
        size: 640_000,
    }
}

fn manifest(seed: &str) -> VideoManifestV1 {
    VideoManifestV1 {
        v: MANIFEST_VERSION,
        kind: MANIFEST_KIND.into(),
        author: author(seed),
        ts: 1_800_000_000,
        title: "Семейный архив".into(),
        description: "Лето".into(),
        duration_ms: 42_000,
        width: 1920,
        height: 1080,
        renditions: vec![rendition("720p"), rendition("480p")],
        poster_blob_id: Some(blob('b')),
        storyboard_blob_id: Some(blob('c')),
        captions: vec![VideoCaption {
            lang: "ru".into(),
            label: Some("Русские".into()),
            blob_id: blob('d'),
        }],
        chapters: vec![
            VideoChapter {
                starts_at_ms: 0,
                title: "Начало".into(),
            },
            VideoChapter {
                starts_at_ms: 10_000,
                title: "Середина".into(),
            },
        ],
        policy_hash: "policy:abc".into(),
    }
}

#[test]
fn sign_then_verify() {
    let signed = sign_manifest(SEED_A, &manifest(SEED_A)).unwrap();
    assert!(verify_manifest(&signed));
    let json = serde_json::to_string(&signed).unwrap();
    let back: SignedManifest = serde_json::from_str(&json).unwrap();
    assert_eq!(signed, back);
    assert!(verify_manifest(&back));
}

#[test]
fn tampering_title_description_policy_or_rendition_breaks_signature() {
    let signed = sign_manifest(SEED_A, &manifest(SEED_A)).unwrap();
    let mut cases = Vec::new();
    let mut m = signed.manifest.clone();
    m.title = "Другой заголовок".into();
    cases.push(m);
    let mut m = signed.manifest.clone();
    m.description = "Подмена".into();
    cases.push(m);
    let mut m = signed.manifest.clone();
    m.policy_hash = "policy:other".into();
    cases.push(m);
    let mut m = signed.manifest.clone();
    m.renditions[0].bitrate_bps += 1;
    cases.push(m);
    let mut m = signed.manifest.clone();
    m.renditions[0] = hls_rendition("720p");
    cases.push(m);
    let mut m = signed.manifest.clone();
    m.chapters[1].title = "Конец".into();
    cases.push(m);
    let mut m = signed.manifest.clone();
    m.poster_blob_id = Some(blob('e'));
    cases.push(m);
    for tampered in cases {
        let forged = SignedManifest {
            manifest: tampered,
            sig: signed.sig.clone(),
        };
        assert!(!verify_manifest(&forged));
    }
}

#[test]
fn another_key_and_another_domain_are_rejected() {
    let signed = sign_manifest(SEED_A, &manifest(SEED_A)).unwrap();
    let mut relabeled = signed.clone();
    relabeled.manifest.author = author(SEED_B);
    assert!(!verify_manifest(&relabeled));

    let foreign_sig = social_model::post::sign_with_domain(
        social_model::post::SIGN_DOMAIN,
        SEED_A,
        &signed.manifest,
    )
    .unwrap();
    let foreign = SignedManifest {
        manifest: signed.manifest.clone(),
        sig: foreign_sig,
    };
    assert!(!verify_manifest(&foreign));
    assert!(!verify_manifest(&SignedManifest {
        manifest: signed.manifest,
        sig: "00".repeat(64),
    }));
}

#[test]
fn validation_rejects_broken_forms() {
    let base = manifest(SEED_A);
    base.validate().unwrap();

    let mut m = base.clone();
    m.v = 2;
    assert_eq!(m.validate(), Err(ManifestError::InvalidVersion(2)));

    let mut m = base.clone();
    m.kind = "social_post".into();
    assert!(matches!(m.validate(), Err(ManifestError::InvalidKind(_))));

    let mut m = base.clone();
    m.title = "   ".into();
    assert_eq!(m.validate(), Err(ManifestError::EmptyTitle));

    let mut m = base.clone();
    m.title = "я".repeat(301);
    assert_eq!(m.validate(), Err(ManifestError::TitleTooLong { max: 300 }));

    let mut m = base.clone();
    m.description = "я".repeat(5001);
    assert_eq!(
        m.validate(),
        Err(ManifestError::DescriptionTooLong { max: 5000 })
    );

    let mut m = base.clone();
    m.duration_ms = 0;
    assert_eq!(m.validate(), Err(ManifestError::ZeroDuration));

    let mut m = base.clone();
    m.width = 0;
    assert_eq!(m.validate(), Err(ManifestError::ZeroDimensions));

    let mut m = base.clone();
    m.renditions.clear();
    assert_eq!(m.validate(), Err(ManifestError::NoRenditions));

    let mut m = base.clone();
    m.renditions[0].name = " ".into();
    assert_eq!(m.validate(), Err(ManifestError::EmptyRenditionName));

    let mut m = base.clone();
    m.renditions[1].name = "720p".into();
    assert_eq!(
        m.validate(),
        Err(ManifestError::DuplicateRendition("720p".into()))
    );

    let mut m = base.clone();
    m.renditions[0].mime = "".into();
    assert_eq!(m.validate(), Err(ManifestError::EmptyRenditionMime));

    let mut m = base.clone();
    m.renditions[0].size = 0;
    assert!(matches!(
        m.validate(),
        Err(ManifestError::ZeroRenditionSize(_))
    ));

    let mut m = base.clone();
    m.renditions[0].height = 0;
    assert!(matches!(
        m.validate(),
        Err(ManifestError::ZeroRenditionResolution(_))
    ));

    let mut m = base.clone();
    m.renditions[0].bitrate_bps = 0;
    assert!(matches!(
        m.validate(),
        Err(ManifestError::ZeroRenditionBitrate(_))
    ));

    let mut m = base.clone();
    m.policy_hash = " ".into();
    assert_eq!(m.validate(), Err(ManifestError::EmptyPolicyHash));

    let mut m = base.clone();
    m.captions[0].lang = "".into();
    assert_eq!(m.validate(), Err(ManifestError::EmptyCaptionLang));

    let mut m = base.clone();
    m.chapters[0].title = " ".into();
    assert_eq!(m.validate(), Err(ManifestError::EmptyChapterTitle));

    let mut m = base.clone();
    m.chapters[1].starts_at_ms = 42_000;
    assert_eq!(
        m.validate(),
        Err(ManifestError::ChapterOutsideDuration { index: 1 })
    );

    let mut m = base.clone();
    m.chapters.reverse();
    assert_eq!(m.validate(), Err(ManifestError::ChaptersNotSorted));
}

#[test]
fn valid_signature_does_not_bypass_validation() {
    let mut bad = manifest(SEED_A);
    bad.title = " ".into();
    let sig = social_model::post::sign_with_domain(video_manifest::SIGN_DOMAIN, SEED_A, &bad)
        .unwrap();
    let signed = SignedManifest { manifest: bad, sig };
    assert!(!verify_manifest(&signed));
}

#[test]
fn hls_rendition_is_valid_and_roundtrips() {
    let mut m = manifest(SEED_A);
    m.renditions = vec![hls_rendition("720p")];
    m.validate().unwrap();
    assert_eq!(m.renditions[0].segments.len(), 2);
    let signed = sign_manifest(SEED_A, &m).unwrap();
    assert!(verify_manifest(&signed));
    let json = serde_json::to_string(&signed).unwrap();
    let back: SignedManifest = serde_json::from_str(&json).unwrap();
    assert_eq!(back.manifest, m);
    assert_ne!(
        manifest_id(&m).unwrap(),
        manifest_id(&manifest(SEED_A)).unwrap()
    );
}

#[test]
fn rendition_storage_shape_is_validated() {
    let mut m = manifest(SEED_A);

    let mut no_blob = rendition("720p");
    no_blob.blob_id = None;
    m.renditions = vec![no_blob];
    assert_eq!(
        m.validate(),
        Err(ManifestError::NoRenditionBlobs("720p".into()))
    );

    let mut mixed = hls_rendition("720p");
    mixed.blob_id = Some(blob('a'));
    m.renditions = vec![mixed];
    assert_eq!(
        m.validate(),
        Err(ManifestError::MixedRenditionStorage("720p".into()))
    );

    let mut no_playlist = hls_rendition("720p");
    no_playlist.playlist_blob_id = None;
    m.renditions = vec![no_playlist];
    assert_eq!(
        m.validate(),
        Err(ManifestError::IncompleteHlsRendition("720p".into()))
    );

    let mut no_init = hls_rendition("720p");
    no_init.init_blob_id = None;
    m.renditions = vec![no_init];
    assert_eq!(
        m.validate(),
        Err(ManifestError::IncompleteHlsRendition("720p".into()))
    );

    let mut no_segments = hls_rendition("720p");
    no_segments.segments.clear();
    m.renditions = vec![no_segments];
    assert_eq!(
        m.validate(),
        Err(ManifestError::IncompleteHlsRendition("720p".into()))
    );

    let mut zero_seg = hls_rendition("720p");
    zero_seg.segments[1].size = 0;
    m.renditions = vec![zero_seg];
    assert_eq!(
        m.validate(),
        Err(ManifestError::ZeroSegmentSize("720p".into()))
    );
}

#[test]
fn sign_rejects_invalid_manifest() {
    let mut m = manifest(SEED_A);
    m.title = "".into();
    assert_eq!(sign_manifest(SEED_A, &m), Err(ManifestError::EmptyTitle));
}

#[test]
fn manifest_id_is_canonical_and_changes_with_any_field() {
    let m1 = manifest(SEED_A);
    let m2 = m1.clone();
    assert_eq!(manifest_id(&m1).unwrap(), manifest_id(&m2).unwrap());
    assert_eq!(manifest_id(&m1).unwrap().len(), 64);
    assert_eq!(canonical_manifest(&m1).unwrap(), canonical_manifest(&m2).unwrap());

    let mut changed = m1.clone();
    changed.title = "Другое".into();
    assert_ne!(manifest_id(&m1).unwrap(), manifest_id(&changed).unwrap());

    // Перестановка ключей JSON и пробелы не меняют канонические байты/id.
    let v1: serde_json::Value = serde_json::to_value(&m1).unwrap();
    let mut object = v1.as_object().unwrap().clone();
    let reordered: serde_json::Value = serde_json::from_str(&format!(
        "{{ \"policy_hash\": {:?}, \"title\": {:?}, \"v\": {}, \"type\": {:?}, \"author\": {}, \"ts\": {}, \"description\": {:?}, \"duration_ms\": {}, \"width\": {}, \"height\": {}, \"renditions\": {}, \"poster_blob_id\": {}, \"storyboard_blob_id\": {}, \"captions\": {}, \"chapters\": {} }}",
        m1.policy_hash, m1.title, m1.v, m1.kind, object.get("author").unwrap(), m1.ts,
        m1.description, m1.duration_ms, m1.width, m1.height, object.get("renditions").unwrap(),
        object.get("poster_blob_id").unwrap(), object.get("storyboard_blob_id").unwrap(),
        object.get("captions").unwrap(), object.get("chapters").unwrap()
    ))
    .unwrap();
    let reparsed: VideoManifestV1 = serde_json::from_value(reordered).unwrap();
    assert_eq!(manifest_id(&m1).unwrap(), manifest_id(&reparsed).unwrap());
    // silence unused mut warning if logic changes
    let _ = &mut object;
}

#[test]
fn compose_builds_signed_manifest() {
    let signed = compose(
        SEED_A,
        1_800_000_000,
        "Курс",
        "Урок 1",
        60_000,
        1920,
        1080,
        vec![rendition("1080p")],
        Some(blob('b')),
        None,
        vec![],
        vec![],
        "policy:123",
    )
    .unwrap();
    assert!(verify_manifest(&signed));
    assert_eq!(signed.manifest.author, author(SEED_A));
    assert_eq!(signed.manifest.renditions.len(), 1);
}
