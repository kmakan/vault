//! Приёмка публичного медиа через production FFI и настоящий HTTP.
use std::{path::PathBuf, sync::Arc, time::{SystemTime, UNIX_EPOCH}};
use base64::Engine as _;
use social_app::{Identity, SferaApp};
use social_ffi::{PublishPublicPostRequest, SferaState, API_VERSION};
use social_paid::{PublicChannel, PublicFeed};
use social_sync::{Quota, RetryPolicy};
use storage_local::LocalStore;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

#[tokio::main]
async fn main() {
    let root = PathBuf::from(std::env::var("SFERA_SYNC_ROOT").unwrap());
    let channel_id = std::env::var("SFERA_SYNC_CHANNEL").unwrap();
    let state = SferaState::new(
        SferaApp::new(
            Identity::from_seed("01".repeat(32)).unwrap(),
            Arc::new(LocalStore::new(root.join("blobs")).unwrap()),
            RetryPolicy::default(),
            Quota::new(3600, 1_000_000, 100, now()),
        ), None,
    ).with_keys_dir(root.join("keys"));
    let feed_path = root.join("public/channels").join(format!("{channel_id}.json"));
    if social_paid::PublicFeed::load_from(&feed_path).unwrap().is_none() {
        let seed = state.call(|app| Ok(app.identity().signing_seed().to_string())).unwrap();
        let channel = PublicChannel::create(&channel_id, &seed, "Приёмка медиа", "Только изолированный тест", now()).unwrap();
        PublicFeed::new(channel).unwrap().create_to(&feed_path).unwrap();
    }
    let png = if let Ok(path) = std::env::var("SFERA_MEDIA_FILE") {
        let mime = std::env::var("SFERA_MEDIA_MIME").unwrap();
        let bytes = std::fs::read(path).unwrap();
        (mime, bytes)
    } else {
        ("image/png".into(), base64::engine::general_purpose::STANDARD.decode(
            "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aF4EAAAAASUVORK5CYII="
        ).unwrap())
    };
    let (mime, png) = png;
    let upload = social_ffi::upload_media_for_test(&state, mime, base64::engine::general_purpose::STANDARD.encode(&png)).await.unwrap();
    let attachment = social_ffi::upload_public_media_for_test(&state, social_ffi::UploadPublicMediaRequest {
        v: API_VERSION,
        blob_id: upload.blob_id.clone(),
        base_url: std::env::var("SFERA_SYNC_URL").unwrap(),
        upload_token: std::env::var("SFERA_SYNC_TOKEN").unwrap(),
    }).await.unwrap();
    println!("MEDIA_UPLOADED id={} bytes={}", attachment.blob_id, attachment.size);
    let post = social_ffi::publish_public_post_for_test(&state, PublishPublicPostRequest {
        v: API_VERSION,
        channel_id: channel_id.clone(),
        ts: now(),
        body: "Публичное изображение".into(),
        media: vec![attachment],
        now: now(),
    }).unwrap();
    let published_id = post.id.clone();
    println!("MEDIA_POST id={} attachments={}", post.id, post.media.len());
    let report = social_ffi::sync_public_channel_for_test(&state, social_ffi::SyncPublicChannelRequest {
        v: API_VERSION,
        channel_id: channel_id.clone(),
        base_url: std::env::var("SFERA_SYNC_URL").unwrap(),
        upload_token: std::env::var("SFERA_SYNC_TOKEN").unwrap(),
    }).unwrap();
    println!("MEDIA_SYNC inserted={} duplicates={} posts={}", report.inserted, report.duplicates, report.posts);
    let stored_feed = PublicFeed::load_from(&feed_path).unwrap().unwrap();
    let post = stored_feed.posts.last().expect("published post must be stored").clone();
    assert_eq!(social_public::comment::post_ref(&post).unwrap().to_hex(), published_id);
    let target = social_public::comment::post_ref(&post).unwrap().to_hex();
    println!("COMMENT_LOCAL_CHECK target={target}");
    let comment = social_ffi::submit_public_comment_for_test(&state, social_ffi::PublicCommentRequest {
        v: API_VERSION,
        channel_id: channel_id.clone(),
        post,
        parent_id: None,
        ts: now(),
        body: "Комментарий читателя".into(),
        base_url: std::env::var("SFERA_SYNC_URL").unwrap(),
    }).unwrap();
    println!("PUBLIC_COMMENT id={} target={}", comment.comment.id, comment.comment.target.post_id.to_hex());
}
