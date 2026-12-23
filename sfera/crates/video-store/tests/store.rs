use std::str::FromStr;

use storage_api::{BlobId, Range};
use tempfile::tempdir;
use storage_api::BlobStore;
use storage_local::LocalStore;
use sha2::{Digest, Sha256};
use video_grant::{compose_grant, generate_file_key_hex, wrap_key_public, GrantSubjectKind};
use video_manifest::{
    manifest_id, sign_manifest, SignedManifest, VideoManifestV1, VideoRendition, VideoSegment,
    MANIFEST_KIND, MANIFEST_VERSION,
};
use video_policy::{VideoCapabilities, VideoPolicy};
use video_store::{
    locators_for, open_video_range_store, save_locators,
    add_grant, blob_in_manifest, import_encrypted_dir, load_record, open_video_range, read_blob,
    save_blob, save_record, StoreError, VideoRecord, STORE_VERSION,
};

const SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";
const NOW: u64 = 1_800_000_000;
const POLICY_HASH: &str = "policy:store";

fn blob(c: char) -> BlobId {
    BlobId::from_str(&c.to_string().repeat(64)).unwrap()
}

fn sign(renditions: Vec<VideoRendition>) -> SignedManifest {
    let pub_key = social_model::post::public_key_hex(SEED).unwrap();
    let author = social_model::Author::from_public_key_hex(&pub_key).unwrap();
    let manifest = VideoManifestV1 {
        v: MANIFEST_VERSION,
        kind: MANIFEST_KIND.into(),
        author,
        ts: NOW,
        title: "Store test".into(),
        description: String::new(),
        duration_ms: 1_000,
        width: 640,
        height: 360,
        renditions,
        poster_blob_id: None,
        storyboard_blob_id: None,
        captions: Vec::new(),
        chapters: Vec::new(),
        policy_hash: POLICY_HASH.into(),
    };
    sign_manifest(SEED, &manifest).unwrap()
}

fn single_rendition(id: BlobId, size: u64) -> VideoRendition {
    VideoRendition {
        name: "360p".into(),
        mime: "video/mp4".into(),
        blob_id: Some(id),
        playlist_blob_id: None,
        init_blob_id: None,
        segments: Vec::new(),
        width: 640,
        height: 360,
        bitrate_bps: 600_000,
        size,
    }
}

fn hls_rendition(playlist: BlobId, init: BlobId, seg: BlobId, size: u64) -> VideoRendition {
    VideoRendition {
        name: "720p".into(),
        mime: "video/mp4".into(),
        blob_id: None,
        playlist_blob_id: Some(playlist),
        init_blob_id: Some(init),
        segments: vec![VideoSegment {
            blob_id: seg,
            size: 100,
        }],
        width: 1280,
        height: 720,
        bitrate_bps: 2_500_000,
        size,
    }
}

fn encrypted(plain: &[u8], key: &[u8; 32]) -> (BlobId, Vec<u8>) {
    let nonce_prefix = [7u8; 16];
    let out = social_media::encrypt_blob(plain, key, &nonce_prefix, 1024).unwrap();
    (out.blob_id, out.bytes)
}

#[test]
fn save_record_roundtrip_and_redacts_key() {
    let dir = tempdir().unwrap();
    let manifest = sign(vec![single_rendition(blob('a'), 10)]);
    let video_id = manifest_id(&manifest.manifest).unwrap();
    let policy = VideoPolicy::private("owner:00", NOW);
    let record = VideoRecord {
        v: STORE_VERSION,
        video_id: video_id.clone(),
        manifest,
        policy,
        file_key_hex: "11".repeat(32),
        grants: Vec::new(),
        received: false,
        imported_at: NOW,
    };
    let dbg = format!("{record:?}");
    assert!(!dbg.contains(&"11".repeat(32)));
    assert!(dbg.contains("<redacted>"));

    save_record(dir.path(), &record).unwrap();
    let loaded = load_record(dir.path(), &video_id).unwrap().unwrap();
    assert_eq!(loaded.video_id, video_id);
    assert_eq!(loaded.file_key_hex, "11".repeat(32));
    assert_eq!(loaded.grants.len(), 0);

    // Повторное сохранение заменяет запись, а не плодит дубликаты.
    let mut second = record.clone();
    second.imported_at = NOW + 5;
    save_record(dir.path(), &second).unwrap();
    assert_eq!(video_store::load_records_checked(dir.path()).unwrap().len(), 1);
    assert_eq!(
        load_record(dir.path(), &video_id).unwrap().unwrap().imported_at,
        NOW + 5
    );
}

#[test]
fn save_record_rejects_tampered_manifest_and_bad_ids() {
    let dir = tempdir().unwrap();
    let manifest = sign(vec![single_rendition(blob('a'), 10)]);
    let mut record = VideoRecord {
        v: STORE_VERSION,
        video_id: manifest_id(&manifest.manifest).unwrap(),
        manifest,
        policy: VideoPolicy::private("owner:00", NOW),
        file_key_hex: "11".repeat(32),
        grants: Vec::new(),
        received: false,
        imported_at: NOW,
    };
    record.video_id = "00".repeat(32);
    assert!(matches!(
        save_record(dir.path(), &record),
        Err(StoreError::InvalidManifest(_))
    ));

    record.video_id = manifest_id(&record.manifest.manifest).unwrap();
    record.file_key_hex = "zz".repeat(32);
    assert!(matches!(
        save_record(dir.path(), &record),
        Err(StoreError::BadKey)
    ));
    record.file_key_hex = "11".repeat(32);
    record.manifest.manifest.title = "evil".into();
    // Хеш пересчитан под изменённое тело: остаётся только проверка подписи.
    record.video_id = manifest_id(&record.manifest.manifest).unwrap();
    assert!(matches!(
        save_record(dir.path(), &record),
        Err(StoreError::InvalidManifest(_))
    ));
}

#[test]
fn add_grant_is_persisted() {
    let dir = tempdir().unwrap();
    let manifest = sign(vec![single_rendition(blob('a'), 10)]);
    let video_id = manifest_id(&manifest.manifest).unwrap();
    let record = VideoRecord {
        v: STORE_VERSION,
        video_id: video_id.clone(),
        manifest,
        policy: VideoPolicy::private("owner:00", NOW),
        file_key_hex: "11".repeat(32),
        grants: Vec::new(),
        received: false,
        imported_at: NOW,
    };
    save_record(dir.path(), &record).unwrap();
    let grant = compose_grant(
        SEED,
        "grant:1",
        video_id.clone(),
        POLICY_HASH,
        GrantSubjectKind::Public,
        "",
        VideoCapabilities::public_read(),
        NOW - 1,
        None,
        wrap_key_public(&generate_file_key_hex()).unwrap(),
    )
    .unwrap();
    assert!(add_grant(dir.path(), &video_id, grant).unwrap());
    assert!(!add_grant(dir.path(), "nope", compose_grant(
        SEED, "grant:2", &video_id, POLICY_HASH, GrantSubjectKind::Public, "",
        VideoCapabilities::public_read(), NOW - 1, None,
        wrap_key_public(&generate_file_key_hex()).unwrap(),
    ).unwrap()).unwrap());
    let loaded = load_record(dir.path(), &video_id).unwrap().unwrap();
    assert_eq!(loaded.grants.len(), 1);
    assert_eq!(loaded.grants[0].grant.grant_id, "grant:1");
}

#[test]
fn range_read_returns_only_requested_part_and_rejects_foreign_blob() {
    let dir = tempdir().unwrap();
    let key = [9u8; 32];
    let (blob_id, bytes) = encrypted(b"0123456789ABCDEF", &key);
    save_blob(dir.path(), &blob_id.to_hex(), &bytes).unwrap();
    let manifest = sign(vec![single_rendition(blob_id, bytes.len() as u64)]);
    let video_id = manifest_id(&manifest.manifest).unwrap();
    let record = VideoRecord {
        v: STORE_VERSION,
        video_id: video_id.clone(),
        manifest,
        policy: VideoPolicy::private("owner:00", NOW),
        file_key_hex: hex::encode(key),
        grants: Vec::new(),
        received: false,
        imported_at: NOW,
    };
    save_record(dir.path(), &record).unwrap();

    let opened = open_video_range(
        dir.path(),
        &video_id,
        &blob_id.to_hex(),
        Range { start: 2, end: Some(6) },
    )
    .unwrap()
    .unwrap();
    assert_eq!(opened.bytes, b"2345");
    assert_eq!((opened.size, opened.start, opened.end), (16, 2, 6));
    let dbg = format!("{opened:?}");
    assert!(!dbg.contains("2345"));

    let foreign = blob('f');
    assert!(matches!(
        open_video_range(dir.path(), &video_id, &foreign.to_hex(), Range { start: 0, end: None }),
        Err(StoreError::NotInManifest(_))
    ));
    assert!(read_blob(dir.path(), &foreign.to_hex()).unwrap().is_none());
    assert!(open_video_range(dir.path(), "missing", &blob_id.to_hex(), Range { start: 0, end: None })
        .unwrap()
        .is_none());
}

#[test]
fn missing_blob_returns_none_for_range() {
    let dir = tempdir().unwrap();
    let id = blob('d');
    let manifest = sign(vec![single_rendition(id, 10)]);
    let video_id = manifest_id(&manifest.manifest).unwrap();
    save_record(
        dir.path(),
        &VideoRecord {
            v: STORE_VERSION,
            video_id: video_id.clone(),
            manifest,
            policy: VideoPolicy::private("owner:00", NOW),
            file_key_hex: "22".repeat(32),
            grants: Vec::new(),
            received: false,
            imported_at: NOW,
        },
    )
    .unwrap();
    assert!(open_video_range(dir.path(), &video_id, &id.to_hex(), Range { start: 0, end: None })
        .unwrap()
        .is_none());
}

#[test]
fn import_encrypted_dir_copies_hls_and_serves_ranges() {
    let dir = tempdir().unwrap();
    let enc_dir = dir.path().join("enc");
    let key = [5u8; 32];
    let (playlist_id, playlist_bytes) = encrypted(b"#EXTM3U\n", &key);
    let (init_id, init_bytes) = encrypted(b"init-data", &key);
    let (seg_id, seg_bytes) = encrypted(b"segment-payload", &key);
    let manifest = sign(vec![hls_rendition(playlist_id, init_id, seg_id, 100)]);
    let video_id = manifest_id(&manifest.manifest).unwrap();
    let rdir = enc_dir.join("720p");
    std::fs::create_dir_all(&rdir).unwrap();
    std::fs::write(rdir.join("playlist.blob"), &playlist_bytes).unwrap();
    std::fs::write(rdir.join("init.blob"), &init_bytes).unwrap();
    std::fs::write(rdir.join("seg_00000.blob"), &seg_bytes).unwrap();

    let record = import_encrypted_dir(
        dir.path(),
        &manifest,
        &VideoPolicy::private("owner:00", NOW),
        &hex::encode(key),
        &enc_dir,
        NOW,
        Vec::new(),
    )
    .unwrap();
    assert_eq!(record.video_id, video_id);
    assert_eq!(load_record(dir.path(), &video_id).unwrap().unwrap().video_id, video_id);
    assert!(blob_in_manifest(&record.manifest, &playlist_id.to_hex()));
    assert!(!blob_in_manifest(&record.manifest, &blob('9').to_hex()));
    let opened = open_video_range(
        dir.path(),
        &video_id,
        &seg_id.to_hex(),
        Range { start: 0, end: Some(7) },
    )
    .unwrap()
    .unwrap();
    assert_eq!(opened.bytes, b"segment");
}

#[test]
fn import_encrypted_dir_rejects_missing_file() {
    let dir = tempdir().unwrap();
    let key = [5u8; 32];
    let (playlist_id, _) = encrypted(b"#EXTM3U\n", &key);
    let (init_id, _) = encrypted(b"init", &key);
    let (seg_id, _) = encrypted(b"seg", &key);
    let manifest = sign(vec![hls_rendition(playlist_id, init_id, seg_id, 100)]);
    let enc_dir = dir.path().join("enc");
    std::fs::create_dir_all(enc_dir.join("720p")).unwrap();
    let err = import_encrypted_dir(
        dir.path(),
        &manifest,
        &VideoPolicy::private("owner:00", NOW),
        &hex::encode(key),
        &enc_dir,
        NOW,
        Vec::new(),
    )
    .unwrap_err();
    assert!(matches!(err, StoreError::MissingBlob(_)));
}

#[tokio::test]
async fn remote_locators_allow_reading_blob_from_store() {
    let dir = tempdir().unwrap();
    let keys = dir.path().join("keys");
    let store = LocalStore::new(dir.path().join("blobs")).unwrap();
    let key = [7u8; 32];
    let (_content_id, bytes) = encrypted(b"remote-payload-0123456789", &key);
    let id = storage_api::BlobId::from_bytes(Sha256::digest(&bytes).into());
    let loc = store
        .put(&id, Box::new(std::io::Cursor::new(bytes.clone())), bytes.len() as u64)
        .await
        .unwrap();
    let manifest = sign(vec![single_rendition(id, bytes.len() as u64)]);
    let video_id = manifest_id(&manifest.manifest).unwrap();
    save_record(
        &keys,
        &VideoRecord {
            v: STORE_VERSION,
            video_id: video_id.clone(),
            manifest,
            policy: VideoPolicy::private("owner:00", NOW),
            file_key_hex: hex::encode(key),
            grants: Vec::new(),
            received: false,
            imported_at: NOW,
        },
    )
    .unwrap();
    save_locators(&keys, &video_id, &[loc.clone()]).unwrap();
    assert_eq!(locators_for(&keys, &video_id).unwrap().len(), 1);
    assert!(read_blob(&keys, &id.to_hex()).unwrap().is_none());
    let opened = open_video_range_store(
        &keys,
        &store,
        &video_id,
        &id.to_hex(),
        Range { start: 7, end: Some(14) },
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(opened.bytes, b"payload");
    assert_eq!(opened.mime, "video/mp4");
    let foreign = blob('f');
    assert!(matches!(
        open_video_range_store(&keys, &store, &video_id, &foreign.to_hex(), Range { start: 0, end: None }).await,
        Err(StoreError::NotInManifest(_))
    ));
}

#[test]
fn rotate_policy_moves_id_keeps_blobs_and_rejects_received() {
    let dir = tempdir().unwrap();
    let keys = dir.path().join("keys");
    let old_manifest = sign(vec![single_rendition(blob('a'), 10)]);
    let old_id = manifest_id(&old_manifest.manifest).unwrap();
    let old_policy = VideoPolicy::private("owner:00", NOW);
    save_record(
        &keys,
        &VideoRecord {
            v: STORE_VERSION,
            video_id: old_id.clone(),
            manifest: old_manifest.clone(),
            policy: old_policy.clone(),
            file_key_hex: "11".repeat(32),
            grants: Vec::new(),
            received: false,
            imported_at: NOW,
        },
    )
    .unwrap();
    let loc = storage_api::Locator {
        store_id: "local".into(),
        uri: "/tmp/x".into(),
        blob_id: blob('a'),
    };
    save_locators(&keys, &old_id, &[loc.clone()]).unwrap();
    assert_eq!(video_store::record_view(&keys, &old_id).unwrap(), 1);
    assert_eq!(video_store::record_view(&keys, &old_id).unwrap(), 2);
    assert_eq!(video_store::record_completion(&keys, &old_id).unwrap(), 1);
    let new_policy = VideoPolicy::private("owner:00", NOW + 1);
    let mut body = old_manifest.manifest.clone();
    body.ts = NOW + 1;
    body.policy_hash = new_policy.hash();
    let new_manifest = sign_manifest(SEED, &body).unwrap();
    let new_id = manifest_id(&new_manifest.manifest).unwrap();
    let rotated = video_store::rotate_policy_record(&keys, &old_id, new_manifest, new_policy)
        .unwrap();
    assert_eq!(rotated.video_id, new_id);
    assert_ne!(new_id, old_id);
    assert!(load_record(&keys, &old_id).unwrap().is_none());
    assert_eq!(load_record(&keys, &new_id).unwrap().unwrap().file_key_hex, "11".repeat(32));
    assert_eq!(locators_for(&keys, &new_id).unwrap(), vec![loc.clone()]);
    assert!(locators_for(&keys, &old_id).unwrap().is_empty());
    // Просмотры и досмотры переезжают на новый video_id вместе с контентом.
    assert_eq!(video_store::views_for(&keys, &new_id).unwrap(), 2);
    assert_eq!(video_store::completions_for(&keys, &new_id).unwrap(), 1);
    assert_eq!(video_store::views_for(&keys, &old_id).unwrap(), 0);
    assert_eq!(video_store::completions_for(&keys, &old_id).unwrap(), 0);

    // Получательская запись не может менять политику.
    let mut recv_manifest = old_manifest.clone();
    recv_manifest.manifest.title = "received".into();
    let recv_manifest = sign_manifest(SEED, &recv_manifest.manifest).unwrap();
    let recv_id = manifest_id(&recv_manifest.manifest).unwrap();
    save_record(
        &keys,
        &VideoRecord {
            v: STORE_VERSION,
            video_id: recv_id.clone(),
            manifest: recv_manifest,
            policy: old_policy.clone(),
            file_key_hex: "11".repeat(32),
            grants: Vec::new(),
            received: true,
            imported_at: NOW,
        },
    )
    .unwrap();
    let p2 = VideoPolicy::private("owner:00", NOW + 2);
    let mut body2 = load_record(&keys, &recv_id).unwrap().unwrap().manifest.manifest.clone();
    body2.ts = NOW + 2;
    body2.policy_hash = p2.hash();
    let m2 = sign_manifest(SEED, &body2).unwrap();
    assert!(matches!(
        video_store::rotate_policy_record(&keys, &recv_id, m2, p2),
        Err(StoreError::InvalidManifest(_))
    ));
}

#[test]
fn views_counter_roundtrip_delete_and_rotate() {
    let dir = tempdir().unwrap();
    let keys = dir.path().join("keys");
    let manifest = sign(vec![single_rendition(blob('a'), 10)]);
    let video_id = manifest_id(&manifest.manifest).unwrap();
    save_record(
        &keys,
        &VideoRecord {
            v: STORE_VERSION,
            video_id: video_id.clone(),
            manifest,
            policy: VideoPolicy::private("owner:00", NOW),
            file_key_hex: "11".repeat(32),
            grants: Vec::new(),
            received: false,
            imported_at: NOW,
        },
    )
    .unwrap();
    assert_eq!(video_store::views_for(&keys, &video_id).unwrap(), 0);
    assert_eq!(video_store::completions_for(&keys, &video_id).unwrap(), 0);
    assert_eq!(video_store::record_view(&keys, &video_id).unwrap(), 1);
    assert_eq!(video_store::record_view(&keys, &video_id).unwrap(), 2);
    assert_eq!(video_store::record_view(&keys, "other").unwrap(), 1);
    assert_eq!(video_store::record_completion(&keys, &video_id).unwrap(), 1);
    assert_eq!(video_store::views_for(&keys, &video_id).unwrap(), 2);
    assert_eq!(video_store::completions_for(&keys, &video_id).unwrap(), 1);
    // set_views не сбрасывает досмотры, set_completions — просмотры.
    video_store::set_views(&keys, &video_id, 10).unwrap();
    assert_eq!(video_store::completions_for(&keys, &video_id).unwrap(), 1);
    video_store::set_completions(&keys, &video_id, 4).unwrap();
    assert_eq!(video_store::views_for(&keys, &video_id).unwrap(), 10);
    assert_eq!(video_store::completions_for(&keys, &video_id).unwrap(), 4);
    // Сводка по списку видео: складывает только известные записи.
    let totals = video_store::totals_for(
        &keys,
        &[video_id.clone(), "other".to_string(), "missing".to_string()],
    )
    .unwrap();
    assert_eq!(totals.views, 11);
    assert_eq!(totals.completions, 4);
    // Удаление видео убирает его счётчики, чужие не трогает.
    assert!(video_store::delete_record(&keys, &video_id).unwrap());
    assert_eq!(video_store::views_for(&keys, &video_id).unwrap(), 0);
    assert_eq!(video_store::completions_for(&keys, &video_id).unwrap(), 0);
    assert_eq!(video_store::views_for(&keys, "other").unwrap(), 1);
    assert!(!video_store::remove_views(&keys, &video_id).unwrap());
}

#[test]
fn legacy_views_number_is_read_and_upgraded() {
    let dir = tempdir().unwrap();
    let keys = dir.path().join("keys");
    let video_dir = keys.join("video");
    std::fs::create_dir_all(&video_dir).unwrap();
    // Старый формат (до 23.12.2026): значение — просто число просмотров.
    std::fs::write(
        video_dir.join("views.json"),
        r#"{"v":1,"videos":{"v1":5}}"#,
    )
    .unwrap();
    assert_eq!(video_store::views_for(&keys, "v1").unwrap(), 5);
    assert_eq!(video_store::completions_for(&keys, "v1").unwrap(), 0);
    assert_eq!(video_store::record_completion(&keys, "v1").unwrap(), 1);
    assert_eq!(video_store::views_for(&keys, "v1").unwrap(), 5);
    assert_eq!(video_store::completions_for(&keys, "v1").unwrap(), 1);
}

#[test]
fn positions_roundtrip_and_remove() {
    let dir = tempdir().unwrap();
    let keys = dir.path().join("keys");
    assert_eq!(video_store::position_for(&keys, "v").unwrap(), 0);
    video_store::save_position(&keys, "v", 4200).unwrap();
    assert_eq!(video_store::position_for(&keys, "v").unwrap(), 4200);
    assert!(video_store::remove_position(&keys, "v").unwrap());
    assert_eq!(video_store::position_for(&keys, "v").unwrap(), 0);
}

#[test]
fn clear_locators_removes_all_video_locators() {
    let dir = tempdir().unwrap();
    let keys = dir.path().join("keys");
    let loc = storage_api::Locator {
        store_id: "local".into(),
        uri: "/tmp/x".into(),
        blob_id: blob('a'),
    };
    save_locators(&keys, "v1", &[loc.clone()]).unwrap();
    save_locators(&keys, "v2", &[loc]).unwrap();
    assert_eq!(video_store::clear_locators(&keys).unwrap(), 2);
    assert!(locators_for(&keys, "v1").unwrap().is_empty());
    assert_eq!(video_store::clear_locators(&keys).unwrap(), 0);
}

#[test]
fn metadata_backup_roundtrip_keeps_skus_replicas_and_blocklist() {
    let dir = tempdir().unwrap();
    let sku = video_sku::sign_sku(
        SEED,
        video_sku::VideoSkuV1 {
            v: video_sku::SKU_VERSION,
            kind: video_sku::SKU_KIND.into(),
            owner: social_model::Author::from_public_key_hex(
                &social_model::post::public_key_hex(SEED).unwrap(),
            )
            .unwrap(),
            video_id: "ab".repeat(32),
            price_kopecks: 14900,
            currency: "RUB".into(),
            period_days: 30,
            created_at: NOW,
            active: true,
            sig: String::new(),
        },
    )
    .unwrap();
    video_store::save_sku(dir.path(), &sku).unwrap();
    let replica = video_replica::sign_replica(
        SEED,
        &"ab".repeat(32),
        &["peer:fp".into()],
        NOW,
        true,
    )
    .unwrap();
    video_store::save_replica(dir.path(), &replica).unwrap();
    video_store::block_author(dir.path(), "aa:bb").unwrap();
    video_store::block_video(dir.path(), "cd".repeat(32).as_str()).unwrap();
    let json = video_store::export_metadata(dir.path(), NOW).unwrap();
    assert!(!json.contains("file_key"));
    let dst = tempdir().unwrap();
    let report = video_store::import_metadata(dst.path(), &json).unwrap();
    assert_eq!(report.skus, 1);
    assert_eq!(report.replicas, 1);
    assert_eq!(report.blocked_authors, 1);
    assert_eq!(report.blocked_videos, 1);
    assert_eq!(
        video_store::load_sku(dst.path(), &"ab".repeat(32)).unwrap().unwrap().price_kopecks,
        14900
    );
    assert!(video_store::load_replica(dst.path(), &"ab".repeat(32)).unwrap().is_some());
}
