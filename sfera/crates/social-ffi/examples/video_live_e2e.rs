//! Сквозная приёмка эфира без UI: локальный релей + ffmpeg-публикатор FFI +
//! вход зрителя + расшифровка init/сегментов через `sfera-live`-путь.
//!
//! Запуск: RELAY_URL=http://127.0.0.1:18091 RELAY_TOKEN=<read-token> \
//!         OUT_DIR=/tmp/live-e2e cargo run -p social-ffi --example video_live_e2e

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use social_ffi::video_live::{
    grant_at, join_at, serve_live_init, serve_live_segment, start_at, start_publish_at, state_at,
    stop_at, watch_at, VideoLiveGrantRequest, VideoLiveJoinRequest, VideoLivePublishRequest,
    VideoLiveStartRequest, VideoLiveStateDto, VideoLiveStopRequest, VideoLiveWatchRequest,
    ViewerFlags,
};
use social_live_types::*;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn owner_fp(seed: &str) -> String {
    let pk = social_model::post::public_key_hex(seed).unwrap();
    social_model::Fingerprint::from_public_key_hex(&pk)
        .unwrap()
        .as_str()
        .to_string()
}

fn write_out(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(dir.join(name), bytes)
}

#[tokio::main]
async fn main() -> Result<(), String> {
    let relay_url = std::env::var("RELAY_URL").map_err(|_| "RELAY_URL is required")?;
    let token = std::env::var("RELAY_TOKEN").map_err(|_| "RELAY_TOKEN is required")?;
    let out = PathBuf::from(
        std::env::var("OUT_DIR").unwrap_or_else(|_| "/tmp/live-e2e".to_string()),
    );
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).map_err(|e| format!("out dir: {e}"))?;
    let owner_dir = out.join("owner-keys");
    let viewer_dir = out.join("viewer-keys");
    std::fs::create_dir_all(&owner_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&viewer_dir).map_err(|e| e.to_string())?;

    let owner_seed = "0100000000000000000000000000000000000000000000000000000000000000";
    let owner = owner_fp(owner_seed);
    let viewer_seed = "0200000000000000000000000000000000000000000000000000000000000000";
    let viewer = owner_fp(viewer_seed);

    // 1. Старт эфира (публичный, тестовый сигнал 8 с, сегменты 2 с).
    let started = start_at(
        &owner_dir,
        owner_seed,
        &owner,
        VideoLiveStartRequest {
            v: 1,
            title: "Приёмка эфира".into(),
            now: now_ms(),
            visibility: LiveVisibility::Public,
            segment_ms: None,
            epoch_segments: None,
            password_required: None,
            dvr_seconds: Some(120),
            selected: vec![],
            subscribers_channel: None,
            recording: Some(true),
            relay_store_id: None,
            rendition: None,
            init_base64: None,
        },
    )
    .map_err(|e| format!("start: {} {}", e.code, e.message))?;
    println!(
        "started live_id={} segment_ms={} recording={}",
        started.live_id, started.segment_ms, started.recording
    );

    // 2. Вещание в фоне (ffmpeg → VAULTLIVE1 → релей).
    let publish = start_publish_at(
        &owner_dir,
        &started.live_id,
        &relay_url,
        &token,
        VideoLivePublishRequest {
            v: 1,
            live_id: started.live_id.clone(),
            source: "test".into(),
            path: None,
            device: None,
            duration_ms: Some(8_000),
            width: None,
            height: None,
            fps: None,
            relay_url: None,
            now: now_ms(),
        },
    )
    .map_err(|e| format!("publish: {} {}", e.code, e.message))?;
    println!(
        "publish started source={} duration_ms={:?}",
        publish.source, publish.duration_ms
    );

    // 3. Зритель принимает по ссылке (грант link) и получает листинг.
    let grant = grant_at(
        &owner_dir,
        owner_seed,
        &owner,
        VideoLiveGrantRequest {
            v: 1,
            live_id: started.live_id.clone(),
            subject_kind: GrantSubjectKind::Link,
            subject: String::new(),
            password: None,
            expires_at: None,
            now: now_ms(),
        },
    )
    .map_err(|e| format!("grant link: {} {}", e.code, e.message))?;
    let secret = grant
        .link_secret_hex
        .clone()
        .ok_or_else(|| "link grant without secret".to_string())?;
    if grant.url.is_none() {
        return Err("link grant url is missing".into());
    }
    // Вход без секрета запрещён, с секретом — принят.
    let denied = join_at(
        &viewer_dir,
        &viewer,
        &ViewerFlags::default(),
        VideoLiveJoinRequest {
            v: 1,
            manifest: started.manifest.clone(),
            grant: grant.grant.clone(),
            password: None,
            link_secret_hex: None,
            init_base64: None,
            now: now_ms(),
        },
    );
    if denied.is_ok() {
        return Err("join by link succeeded without secret".into());
    }
    let joined = join_at(
        &viewer_dir,
        &viewer,
        &ViewerFlags::default(),
        VideoLiveJoinRequest {
            v: 1,
            manifest: started.manifest.clone(),
            grant: grant.grant.clone(),
            password: None,
            link_secret_hex: Some(secret.clone()),
            init_base64: None,
            now: now_ms(),
        },
    )
    .map_err(|e| format!("join link: {} {}", e.code, e.message))?;
    println!("joined title={} live_id={}", joined.title, joined.live_id);

    // 4. Ждём появления init и минимум 3 сегментов в сессии релея.
    let watch_req = || VideoLiveWatchRequest {
        v: 1,
        live_id: started.live_id.clone(),
        relay_url: relay_url.clone(),
        now: 0,
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut latest = None;
    let mut segs = Vec::new();
    while Instant::now() < deadline {
        match watch_at(&viewer_dir, &relay_url, &token, watch_req()).await {
            Ok(info) if info.latest_seq.is_some() && info.segments.len() >= 3 => {
                latest = info.latest_seq;
                segs = info.segments;
                break;
            }
            _ => std::thread::sleep(Duration::from_millis(500)),
        }
    }
    let latest = latest.ok_or("publish did not reach 3 segments in relay within 30s")?;
    println!("relay session segments={} latest_seq={latest}", segs.len());

    // 5. init и сегменты — через ту же функцию, что отдаёт sfera-live://.
    let init = serve_live_init(&viewer_dir, &relay_url, &token, &started.live_id)
        .await
        .map_err(|e| format!("serve init: {} {}", e.code, e.message))?;
    if init.is_empty() {
        return Err("init is empty".into());
    }
    write_out(&out, "init.mp4", &init).map_err(|e| e.to_string())?;
    let mut stream = init.clone();
    let mut served = Vec::new();
    for seq in 0..=latest.min(2) {
        let bytes = serve_live_segment(&viewer_dir, &relay_url, &token, &started.live_id, seq)
            .await
            .map_err(|e| format!("serve seq {seq}: {} {}", e.code, e.message))?;
        if bytes.len() < 8 {
            return Err(format!("segment {seq} is too small"));
        }
        write_out(&out, &format!("seg_{seq}.m4s"), &bytes).map_err(|e| e.to_string())?;
        stream.extend_from_slice(&bytes);
        served.push((seq, bytes.len()));
    }
    write_out(&out, "stream.mp4", &stream).map_err(|e| e.to_string())?;
    println!(
        "served init_bytes={} segments={:?} stream_bytes={}",
        init.len(),
        served,
        stream.len()
    );

    // 6. Ждём завершения вещания: state=ended, recording.mp4, без publish_error.
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut final_state: Option<VideoLiveStateDto> = None;
    while Instant::now() < deadline {
        let list = state_at(&owner_dir, &owner).map_err(|e| e.message)?;
        if let Some(st) = list.into_iter().find(|l| l.live_id == started.live_id) {
            if st.state == "ended" && !st.publishing {
                final_state = Some(st);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let st = final_state.ok_or("publish did not finish within 30s")?;
    if let Some(err) = &st.publish_error {
        return Err(format!("publish error: {err}"));
    }
    let rec_path = owner_dir
        .join("video-live")
        .join(&started.live_id)
        .join("publish")
        .join("recording.mp4");
    let rec_len = std::fs::metadata(&rec_path).map(|m| m.len()).unwrap_or(0);
    if rec_len == 0 {
        return Err("recording.mp4 is missing or empty".into());
    }
    println!(
        "finished state={} last_seq={:?} recording_bytes={}",
        st.state, st.latest_seq, rec_len
    );

    // 6b. L5: запись эфира → VOD существующим путём `video::publish_at`.
    let rec_info = social_ffi::video_live::vod_recording_at(&owner_dir, &owner, &started.live_id)
        .map_err(|e| format!("vod recording: {} {}", e.code, e.message))?;
    let vdto = social_ffi::video::publish_at(
        &owner_dir,
        owner_seed,
        &owner,
        social_ffi::video::VideoPublishRequest {
            v: 1,
            input_path: rec_info.path.to_string_lossy().into_owned(),
            work_dir: Some(out.join("vod-work").to_string_lossy().into_owned()),
            title: rec_info.title.clone(),
            description: rec_info.description.clone(),
            policy: None,
            visibility: Some(video_policy::VideoVisibility::Unlisted),
            password_required: false,
            spheres: vec![],
            selected_fps: vec![],
            channel_id: None,
            now: now_ms(),
        },
    )
    .map_err(|e| format!("vod publish: {} {}", e.code, e.message))?;
    let owner_items = social_ffi::video::list_owner_at(&owner_dir)
        .map_err(|e| format!("vod list: {}", e.message))?;
    if !owner_items.iter().any(|i| i.video_id == vdto.video_id) {
        return Err("published VOD is not listed in owner items".into());
    }
    let play = social_ffi::video::play_at(
        &owner_dir,
        social_ffi::video::VideoPlayRequest {
            v: 1,
            video_id: vdto.video_id.clone(),
        },
    )
    .map_err(|e| format!("vod play: {} {}", e.code, e.message))?;
    println!(
        "vod published video_id={} duration_ms={} items={} play_mime={} play_url_len={}",
        vdto.video_id,
        vdto.duration_ms,
        owner_items.len(),
        play.mime,
        play.url.len()
    );

    // 7. Парольный эфир: неверный пароль — отказ, верный — вход (без вещания).
    let pw_live = start_at(
        &owner_dir,
        owner_seed,
        &owner,
        VideoLiveStartRequest {
            v: 1,
            title: "По паролю".into(),
            now: now_ms() + 10,
            visibility: LiveVisibility::Password,
            segment_ms: None,
            epoch_segments: None,
            password_required: Some(true),
            dvr_seconds: Some(120),
            selected: vec![],
            subscribers_channel: None,
            recording: Some(false),
            relay_store_id: None,
            rendition: None,
            init_base64: None,
        },
    )
    .map_err(|e| format!("start pw: {} {}", e.code, e.message))?;
    let pw_grant = grant_at(
        &owner_dir,
        owner_seed,
        &owner,
        VideoLiveGrantRequest {
            v: 1,
            live_id: pw_live.live_id.clone(),
            subject_kind: GrantSubjectKind::Password,
            subject: String::new(),
            password: Some("sezam".into()),
            expires_at: None,
            now: now_ms(),
        },
    )
    .map_err(|e| format!("grant pw: {} {}", e.code, e.message))?;
    let bad = join_at(
        &out.join("viewer-pw-bad"),
        &viewer,
        &ViewerFlags::default(),
        VideoLiveJoinRequest {
            v: 1,
            manifest: pw_live.manifest.clone(),
            grant: pw_grant.grant.clone(),
            password: Some("wrong".into()),
            link_secret_hex: None,
            init_base64: None,
            now: now_ms(),
        },
    );
    if bad.is_ok() {
        return Err("password live accepted a wrong password".into());
    }
    let ok = join_at(
        &out.join("viewer-pw-ok"),
        &viewer,
        &ViewerFlags::default(),
        VideoLiveJoinRequest {
            v: 1,
            manifest: pw_live.manifest.clone(),
            grant: pw_grant.grant.clone(),
            password: Some("sezam".into()),
            link_secret_hex: None,
            init_base64: None,
            now: now_ms(),
        },
    )
    .map_err(|e| format!("join pw: {} {}", e.code, e.message))?;
    println!("password live joined title={}", ok.title);
    stop_at(
        &owner_dir,
        &owner,
        VideoLiveStopRequest {
            v: 1,
            live_id: pw_live.live_id.clone(),
            now: now_ms(),
        },
    )
    .map_err(|e| format!("stop pw: {} {}", e.code, e.message))?;

    println!(
        "E2E_OK init_bytes={} served={} stream_bytes={} recording_bytes={} live_id={}",
        init.len(),
        served.len(),
        stream.len(),
        rec_len,
        started.live_id
    );
    Ok(())
}

// Псевдоним пространства типов `video-live` из зависимостей крейта.
mod social_live_types {
    pub use video_live::{
        GrantSubjectKind, LiveVisibility,
    };
}
