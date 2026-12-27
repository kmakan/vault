//! Тесты конвейера локального эфира (L2): без ffmpeg — на фикстуре fMP4,
//! с ffmpeg/ffprobe — когда они есть в системе.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use base64::Engine;
use video_live::{
    epoch_for_seq, open_segment_at, segment_blob_id, LiveConstraints, LivePolicy, LiveRendition,
    LiveVisibility, ROOT_KEY_LEN,
};
use video_live_pipeline::{
    assemble_recording, collect_raw_segments, gop_frames, media_blob_name, open_init,
    parse_playlist, run_segmenter, segment_index_from_name, segmenter_ffmpeg_args, LiveIndex,
    LiveSource, LocalRecorder, LoopbackConfig, LoopbackLive, PipelineError, RawSegments,
    SegmenterConfig, INDEX_NAME, INIT_BLOB_NAME, LIVE_INDEX_VERSION, SEGMENT_FLAG_INIT,
};

const SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";
const NOW_MS: u64 = 1_800_000_000_000;

fn fixture_json() -> serde_json::Value {
    serde_json::from_str(include_str!("fixtures/loopback-fixture.json")).unwrap()
}

fn b64_field(value: &serde_json::Value) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(value.as_str().expect("base64 string"))
        .unwrap()
}

fn fixture_init() -> Vec<u8> {
    b64_field(&fixture_json()["init_b64"])
}

fn fixture_segments() -> Vec<Vec<u8>> {
    fixture_json()["segments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| b64_field(&s["data_b64"]))
        .collect()
}

fn fixture_playlist() -> String {
    fixture_json()["playlist"].as_str().unwrap().to_string()
}

fn write_fixture_dir(dir: &Path) -> RawSegments {
    fs::create_dir_all(dir).unwrap();
    let json = fixture_json();
    fs::write(dir.join("init.mp4"), b64_field(&json["init_b64"])).unwrap();
    for seg in json["segments"].as_array().unwrap() {
        fs::write(
            dir.join(seg["name"].as_str().unwrap()),
            b64_field(&seg["data_b64"]),
        )
        .unwrap();
    }
    fs::write(dir.join("live.m3u8"), json["playlist"].as_str().unwrap()).unwrap();
    collect_raw_segments(dir).unwrap()
}

fn root_key(byte: u8) -> [u8; ROOT_KEY_LEN] {
    [byte; ROOT_KEY_LEN]
}

fn policy() -> LivePolicy {
    LivePolicy {
        visibility: LiveVisibility::Public,
        constraints: LiveConstraints::default(),
        dvr_seconds: 120,
        selected: Vec::new(),
        subscribers_channel: None,
    }
}

fn rendition() -> LiveRendition {
    LiveRendition {
        name: "src".into(),
        codec: "avc1.42E01F+mp4a.40.2".into(),
        width: 640,
        height: 360,
        bitrate_bps: 800_000,
    }
}

fn config<'a>(out: &'a Path, key: [u8; ROOT_KEY_LEN]) -> LoopbackConfig<'a> {
    LoopbackConfig {
        seed_hex: SEED,
        root_key: key,
        title: "Тестовый эфир",
        ts: NOW_MS / 1000,
        segment_ms: 2000,
        epoch_segments: 2,
        policy: policy(),
        rendition: rendition(),
        recording: true,
        relay_store_id: "relay",
        out_dir: out,
    }
}

fn start_live(out: &Path, key: [u8; ROOT_KEY_LEN], epoch_segments: u32) -> LoopbackLive {
    let mut cfg = config(out, key);
    cfg.epoch_segments = epoch_segments;
    LoopbackLive::start(cfg).unwrap()
}

fn have_ffmpeg() -> bool {
    let ok = |prog: &str| {
        Command::new(prog)
            .arg("-version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    };
    ok("ffmpeg") && ok("ffprobe")
}

// ─────────────────────────── ffmpeg: аргументы и валидация ───────────────────────────

#[test]
fn ffmpeg_args_build_fmp4_segmenter_deterministically() {
    let cfg = SegmenterConfig::default();
    let src = LiveSource::TestPattern {
        width: 640,
        height: 360,
        fps: 30,
        duration_ms: 10_000,
    };
    let out = Path::new("/tmp/live-out");
    let args = segmenter_ffmpeg_args(&src, &cfg, out).unwrap();
    let again = segmenter_ffmpeg_args(&src, &cfg, out).unwrap();
    assert_eq!(args, again, "аргументы детерминированы");
    let has = |pair: (&str, &str)| args.windows(2).any(|w| w[0] == pair.0 && w[1] == pair.1);
    assert!(args.contains(&"testsrc=size=640x360:rate=30:duration=10.000".to_string()));
    assert!(args.contains(&"sine=frequency=440:duration=10.000".to_string()));
    assert!(has(("-c:v", "libx264")));
    assert!(has(("-g", "60")));
    assert!(has(("-keyint_min", "60")));
    assert!(has(("-sc_threshold", "0")));
    assert!(has(("-force_key_frames", "expr:gte(t,n_forced*2.000)")));
    assert!(has(("-c:a", "aac")));
    assert!(args.windows(2).any(|w| w[0] == "-b:v" && w[1] == "600000"));
    assert!(has(("-hls_time", "2.000")));
    assert!(has(("-hls_segment_type", "fmp4")));
    assert!(has(("-hls_fmp4_init_filename", "init.mp4")));
    assert!(has(("-hls_segment_filename", "/tmp/live-out/seg_%05d.m4s")));
    assert!(args.contains(&"/tmp/live-out/live.m3u8".to_string()));
    assert!(!args.contains(&"-an".to_string()));

    let err = |source: LiveSource, cfg: SegmenterConfig| {
        segmenter_ffmpeg_args(&source, &cfg, out).unwrap_err()
    };
    assert_eq!(
        err(
            src.clone(),
            SegmenterConfig {
                segment_ms: 100,
                ..cfg.clone()
            }
        ),
        PipelineError::BadSegmentMs(100)
    );
    // у файла нет fps: границу segment_ms проверяет сам validate, не gop_frames
    assert_eq!(
        segmenter_ffmpeg_args(
            &LiveSource::File(PathBuf::from("/videos/input.mp4")),
            &SegmenterConfig {
                segment_ms: 100,
                ..cfg.clone()
            },
            out
        ),
        Err(PipelineError::BadSegmentMs(100))
    );
    assert_eq!(
        err(
            src.clone(),
            SegmenterConfig {
                video_bitrate_bps: 0,
                ..cfg.clone()
            }
        ),
        PipelineError::BadBitrate(0)
    );
    assert_eq!(
        err(
            src.clone(),
            SegmenterConfig {
                audio_bitrate_bps: 50_000_000,
                ..cfg.clone()
            }
        ),
        PipelineError::BadBitrate(50_000_000)
    );
    assert_eq!(
        err(
            LiveSource::TestPattern {
                width: 641,
                height: 360,
                fps: 30,
                duration_ms: 10_000
            },
            cfg.clone()
        ),
        PipelineError::BadDimensions(641, 360)
    );
    assert_eq!(
        err(
            LiveSource::TestPattern {
                width: 640,
                height: 360,
                fps: 0,
                duration_ms: 10_000
            },
            cfg.clone()
        ),
        PipelineError::BadFps(0)
    );
    assert_eq!(
        err(
            LiveSource::TestPattern {
                width: 640,
                height: 360,
                fps: 30,
                duration_ms: 0
            },
            cfg.clone()
        ),
        PipelineError::BadDuration(0)
    );
    assert_eq!(
        err(
            LiveSource::TestPattern {
                width: 640,
                height: 360,
                fps: 3,
                duration_ms: 2_000
            },
            SegmenterConfig {
                segment_ms: 500,
                ..cfg.clone()
            }
        ),
        PipelineError::BadGopAlignment {
            fps: 3,
            segment_ms: 500
        }
    );
    assert_eq!(
        segmenter_ffmpeg_args(&src, &cfg, Path::new("")),
        Err(PipelineError::BadOutputDir)
    );
    assert_eq!(gop_frames(25, 2000).unwrap(), 50);
    assert_eq!(gop_frames(30, 1000).unwrap(), 30);
    assert_eq!(
        gop_frames(3, 500),
        Err(PipelineError::BadGopAlignment {
            fps: 3,
            segment_ms: 500
        })
    );
}

#[test]
fn ffmpeg_args_cover_file_and_camera_sources() {
    let cfg = SegmenterConfig::default();
    let out = Path::new("/tmp/live-out");
    let file_args = segmenter_ffmpeg_args(
        &LiveSource::File(PathBuf::from("/videos/input.mp4")),
        &cfg,
        out,
    )
    .unwrap();
    assert!(file_args
        .windows(2)
        .any(|w| w[0] == "-i" && w[1] == "/videos/input.mp4"));
    assert!(
        !file_args.contains(&"-g".to_string()),
        "fps файла неизвестна"
    );
    assert!(file_args
        .windows(2)
        .any(|w| w[0] == "-force_key_frames" && w[1] == "expr:gte(t,n_forced*2.000)"));
    assert_eq!(
        segmenter_ffmpeg_args(&LiveSource::File(PathBuf::new()), &cfg, out),
        Err(PipelineError::BadSourceSpec(
            "file source needs a non-empty path".into()
        ))
    );

    let cam = LiveSource::Camera {
        device: "/dev/video0".into(),
        width: 640,
        height: 360,
        fps: 30,
        duration_ms: 5_000,
    };
    let cam_args = segmenter_ffmpeg_args(&cam, &cfg, out).unwrap();
    assert!(cam_args.windows(2).any(|w| w[0] == "-f" && w[1] == "v4l2"));
    assert!(cam_args
        .windows(2)
        .any(|w| w[0] == "-framerate" && w[1] == "30"));
    assert!(cam_args
        .windows(2)
        .any(|w| w[0] == "-video_size" && w[1] == "640x360"));
    assert!(cam_args
        .windows(2)
        .any(|w| w[0] == "-i" && w[1] == "/dev/video0"));
    assert!(cam_args.windows(2).any(|w| w[0] == "-t" && w[1] == "5.000"));
    assert!(cam_args.contains(&"-an".to_string()));
    assert!(cam_args.windows(2).any(|w| w[0] == "-g" && w[1] == "60"));

    let empty_cam = LiveSource::Camera {
        device: "  ".into(),
        width: 640,
        height: 360,
        fps: 30,
        duration_ms: 5_000,
    };
    assert!(matches!(
        segmenter_ffmpeg_args(&empty_cam, &cfg, out),
        Err(PipelineError::BadSourceSpec(_))
    ));
}

// ─────────────────────────── плейлист и raw-файлы ───────────────────────────

#[test]
fn playlist_parse_orders_segments_and_requires_endlist() {
    let text = fixture_playlist();
    let p = parse_playlist(&text).unwrap();
    assert_eq!(p.init, "init.mp4");
    assert!(p.ended);
    assert_eq!(p.segments.len(), 2);
    assert_eq!(p.segments[0].name, "seg_00000.m4s");
    assert_eq!(p.segments[0].duration_ms, 2000);
    assert_eq!(p.segments[1].name, "seg_00001.m4s");

    // порядок строк в плейлисте важнее сортировки имён
    let swapped = text.replace(
        "seg_00000.m4s\n#EXTINF:2.000000,\nseg_00001.m4s",
        "seg_00001.m4s\n#EXTINF:2.000000,\nseg_00000.m4s",
    );
    let p2 = parse_playlist(&swapped).unwrap();
    assert_eq!(p2.segments[0].name, "seg_00001.m4s");
    assert_eq!(p2.segments[1].name, "seg_00000.m4s");

    let not_ended = text.replace("#EXT-X-ENDLIST", "");
    assert_eq!(
        parse_playlist(&not_ended),
        Err(PipelineError::PlaylistNotEnded)
    );
    assert!(matches!(
        parse_playlist(""),
        Err(PipelineError::BadPlaylist(_))
    ));
    assert!(matches!(
        parse_playlist("#EXTINF:2.0,\nseg_00000.m4s"),
        Err(PipelineError::BadPlaylist(_))
    ));
    let no_map = "#EXTM3U\n#EXTINF:2.0,\nseg_00000.m4s\n#EXT-X-ENDLIST\n";
    assert!(matches!(
        parse_playlist(no_map),
        Err(PipelineError::BadPlaylist(m)) if m.contains("EXT-X-MAP")
    ));
    let bad_name =
        "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:2.0,\n../evil.m4s\n#EXT-X-ENDLIST\n";
    assert!(matches!(
        parse_playlist(bad_name),
        Err(PipelineError::BadPlaylist(m)) if m.contains("недопустимое имя")
    ));
    let bad_init =
        "#EXTM3U\n#EXT-X-MAP:URI=\"../init.mp4\"\n#EXTINF:2.0,\nseg_00000.m4s\n#EXT-X-ENDLIST\n";
    assert!(matches!(
        parse_playlist(bad_init),
        Err(PipelineError::BadPlaylist(_))
    ));
    let dup = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:2.0,\nseg_00000.m4s\n#EXTINF:2.0,\nseg_00000.m4s\n#EXT-X-ENDLIST\n";
    assert_eq!(
        parse_playlist(dup),
        Err(PipelineError::DuplicateSegment("seg_00000.m4s".into()))
    );
    let no_extinf = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\nseg_00000.m4s\n#EXT-X-ENDLIST\n";
    assert!(matches!(
        parse_playlist(no_extinf),
        Err(PipelineError::BadPlaylist(_))
    ));
    let bad_dur =
        "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:0,\nseg_00000.m4s\n#EXT-X-ENDLIST\n";
    assert!(matches!(
        parse_playlist(bad_dur),
        Err(PipelineError::BadPlaylist(_))
    ));
    let after_end = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:2.0,\nseg_00000.m4s\n#EXT-X-ENDLIST\n#EXTINF:2.0,\nseg_00001.m4s\n";
    assert!(matches!(
        parse_playlist(after_end),
        Err(PipelineError::BadPlaylist(_))
    ));
    let empty = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXT-X-ENDLIST\n";
    assert!(matches!(
        parse_playlist(empty),
        Err(PipelineError::BadPlaylist(m)) if m.contains("нет сегментов")
    ));
    let map_without_uri =
        "#EXTM3U\n#EXT-X-MAP:BYTERANGE=\"1@0\"\n#EXTINF:2.0,\nseg_00000.m4s\n#EXT-X-ENDLIST\n";
    assert!(matches!(
        parse_playlist(map_without_uri),
        Err(PipelineError::BadPlaylist(_))
    ));

    assert_eq!(segment_index_from_name("seg_00007.m4s"), Some(7));
    assert_eq!(segment_index_from_name("seg_x.m4s"), None);
    assert_eq!(segment_index_from_name("init.mp4"), None);
}

#[test]
fn collect_validates_files_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let raw = write_fixture_dir(dir.path());
    assert_eq!(raw.segment_count(), 2);
    assert_eq!(raw.dir, dir.path());
    assert_eq!(raw.init_bytes().unwrap(), fixture_init());
    assert_eq!(raw.read_segment(1).unwrap(), fixture_segments()[1]);
    assert!(matches!(
        raw.read_segment(2),
        Err(PipelineError::MissingSegment(_))
    ));

    let d2 = tempfile::tempdir().unwrap();
    write_fixture_dir(d2.path());
    fs::write(d2.path().join("init.mp4"), b"").unwrap();
    assert_eq!(
        collect_raw_segments(d2.path()),
        Err(PipelineError::EmptyInit)
    );

    let d3 = tempfile::tempdir().unwrap();
    write_fixture_dir(d3.path());
    fs::remove_file(d3.path().join("init.mp4")).unwrap();
    assert_eq!(
        collect_raw_segments(d3.path()),
        Err(PipelineError::MissingInit("init.mp4".into()))
    );

    let d4 = tempfile::tempdir().unwrap();
    write_fixture_dir(d4.path());
    fs::write(d4.path().join("seg_00001.m4s"), b"").unwrap();
    assert_eq!(
        collect_raw_segments(d4.path()),
        Err(PipelineError::EmptySegment("seg_00001.m4s".into()))
    );

    let d5 = tempfile::tempdir().unwrap();
    write_fixture_dir(d5.path());
    fs::remove_file(d5.path().join("seg_00001.m4s")).unwrap();
    assert_eq!(
        collect_raw_segments(d5.path()),
        Err(PipelineError::MissingSegment("seg_00001.m4s".into()))
    );

    let d6 = tempfile::tempdir().unwrap();
    write_fixture_dir(d6.path());
    let pl = fixture_playlist().replace("seg_00001.m4s", "seg_00005.m4s");
    fs::write(d6.path().join("live.m3u8"), pl).unwrap();
    fs::rename(
        d6.path().join("seg_00001.m4s"),
        d6.path().join("seg_00005.m4s"),
    )
    .unwrap();
    assert!(matches!(
        collect_raw_segments(d6.path()),
        Err(PipelineError::BadPlaylist(m)) if m.contains("не соответствует")
    ));

    let d7 = tempfile::tempdir().unwrap();
    write_fixture_dir(d7.path());
    let pl = fixture_playlist().replace("#EXT-X-ENDLIST", "");
    fs::write(d7.path().join("live.m3u8"), pl).unwrap();
    assert_eq!(
        collect_raw_segments(d7.path()),
        Err(PipelineError::PlaylistNotEnded)
    );
}

// ─────────────────────────── loopback: шифрование/эпохи/индекс ───────────────────────────

#[test]
fn loopback_seals_with_epoch_keys_and_roundtrips() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("live");
    let key = root_key(7);
    let mut live = start_live(&out, key, 2);
    assert!(video_live::verify_manifest(live.signed_manifest()));
    assert_eq!(
        live.live_id(),
        video_live::live_id(&live.signed_manifest().manifest).unwrap()
    );
    assert_eq!(live.signed_manifest().manifest.title, "Тестовый эфир");
    assert_eq!(live.signed_manifest().manifest.segment_ms, 2000);
    assert_eq!(live.signed_manifest().manifest.epoch_segments, 2);
    assert_eq!(live.next_seq(), 0);

    let init_bytes = fixture_init();
    let init_blob = live.seal_init(&init_bytes).unwrap();
    assert_eq!(init_blob.file, INIT_BLOB_NAME);
    assert_eq!(init_blob.plain_size, init_bytes.len() as u64);
    assert_eq!(
        live.seal_init(&init_bytes).err(),
        Some(PipelineError::DuplicateInit)
    );

    let segments = fixture_segments();
    let mut epochs = Vec::new();
    for seq in 0..5u64 {
        let plain = &segments[(seq % 2) as usize];
        let entry = live.publish(plain, NOW_MS + seq * 2000).unwrap();
        assert_eq!(entry.seq, seq);
        assert_eq!(entry.epoch, epoch_for_seq(seq, 2).unwrap());
        epochs.push(entry.epoch);
        assert_eq!(entry.blob.file, media_blob_name(seq));
        assert_eq!(entry.blob.plain_size, plain.len() as u64);
        let container = fs::read(out.join(&entry.blob.file)).unwrap();
        assert_eq!(container.len() as u64, entry.blob.size);
        assert_eq!(segment_blob_id(&container), entry.blob.blob_id);
        let (header, opened) = open_segment_at(&key, live.live_id(), 2, seq, &container).unwrap();
        assert_eq!(header.seq, seq);
        assert_eq!(header.epoch, entry.epoch);
        assert_ne!(header.flags & SEGMENT_FLAG_INIT, SEGMENT_FLAG_INIT);
        assert_eq!(&opened, plain);
        assert!(
            open_segment_at(&root_key(8), live.live_id(), 2, seq, &container).is_err(),
            "чужой ключ не расшифровывает"
        );
        assert!(
            open_segment_at(&key, "другой-эфир", 2, seq, &container).is_err(),
            "чужой live_id не расшифровывает"
        );
    }
    assert_eq!(epochs, vec![0, 0, 1, 1, 2]);
    assert_eq!(live.next_seq(), 5);
    assert_eq!(live.segments().len(), 5);

    let init_container = fs::read(out.join(INIT_BLOB_NAME)).unwrap();
    assert_eq!(segment_blob_id(&init_container), init_blob.blob_id);
    assert_eq!(
        open_init(&key, live.live_id(), &init_container).unwrap(),
        init_bytes
    );

    let index = live.end(NOW_MS + 5 * 2000).unwrap();
    assert_eq!(index.v, LIVE_INDEX_VERSION);
    assert_eq!(index.live_id, live.live_id());
    assert_eq!(index.segment_ms, 2000);
    assert_eq!(index.epoch_segments, 2);
    assert_eq!(index.init, init_blob);
    assert_eq!(index.segments.len(), 5);
    let saved: LiveIndex =
        serde_json::from_slice(&fs::read(out.join(INDEX_NAME)).unwrap()).unwrap();
    assert_eq!(saved, index);

    // после конца эфира публикация запрещена
    assert_eq!(
        live.publish(&segments[0], NOW_MS + 99_000).err(),
        Some(PipelineError::Live(video_live::LiveError::BadSessionState))
    );
    // повторное завершение — тоже
    assert_eq!(
        live.end(NOW_MS + 100_000).err(),
        Some(PipelineError::Live(video_live::LiveError::BadSessionState))
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = fs::metadata(&out).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        for name in [
            INIT_BLOB_NAME.to_string(),
            media_blob_name(0),
            media_blob_name(4),
            INDEX_NAME.to_string(),
        ] {
            let mode = fs::metadata(out.join(&name)).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "mode of {name}");
        }
        let tmp_left: Vec<_> = fs::read_dir(&out)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
            .collect();
        assert!(tmp_left.is_empty(), "временные файлы должны исчезать");
    }
}

#[test]
fn init_blob_rejects_tampered_header() {
    let dir = tempfile::tempdir().unwrap();
    let key = root_key(9);
    let out = dir.path().join("live");
    let mut live = start_live(&out, key, 2);
    let init_bytes = fixture_init();
    let blob = live.seal_init(&init_bytes).unwrap();
    assert_eq!(blob.file, INIT_BLOB_NAME);
    let container = fs::read(out.join(INIT_BLOB_NAME)).unwrap();
    assert_eq!(
        open_init(&key, live.live_id(), &container).unwrap(),
        init_bytes
    );

    // flags не входит в AAD: без явной проверки заголовка подмена прошла бы
    let mut flags_tampered = container.clone();
    flags_tampered[11] = 0;
    flags_tampered[12] = 0;
    assert_eq!(
        open_init(&key, live.live_id(), &flags_tampered).err(),
        Some(PipelineError::BadInitHeader)
    );
    // epoch входит в AAD → ошибка аутентификации
    let mut epoch_tampered = container.clone();
    epoch_tampered[13] = 1;
    assert!(open_init(&key, live.live_id(), &epoch_tampered).is_err());
    assert!(open_init(&root_key(10), live.live_id(), &container).is_err());

    // end без init — ошибка
    let dir2 = tempfile::tempdir().unwrap();
    let mut live2 = start_live(&dir2.path().join("live"), key, 2);
    assert_eq!(
        live2.end(NOW_MS).err(),
        Some(PipelineError::MissingInit(INIT_BLOB_NAME.into()))
    );
}

#[test]
fn loopback_start_validates_configuration_and_publish_rejects_empty() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("live");
    let key = root_key(3);

    let bad_policy = LoopbackLive::start(LoopbackConfig {
        policy: LivePolicy {
            visibility: LiveVisibility::Password,
            constraints: LiveConstraints::default(),
            dvr_seconds: 0,
            selected: Vec::new(),
            subscribers_channel: None,
        },
        ..config(&out, key)
    })
    .err();
    assert_eq!(
        bad_policy,
        Some(PipelineError::Live(video_live::LiveError::BadPolicy(
            "password visibility requires constraints.password".into()
        )))
    );

    let bad_seg = LoopbackLive::start(LoopbackConfig {
        segment_ms: 100,
        ..config(&out, key)
    })
    .err();
    assert_eq!(bad_seg, Some(PipelineError::BadSegmentMs(100)));

    let bad_epoch = LoopbackLive::start(LoopbackConfig {
        epoch_segments: 0,
        ..config(&out, key)
    })
    .err();
    assert_eq!(
        bad_epoch,
        Some(PipelineError::Live(
            video_live::LiveError::BadEpochSegments(0)
        ))
    );

    let bad_epoch_big = LoopbackLive::start(LoopbackConfig {
        epoch_segments: 1001,
        ..config(&out, key)
    })
    .err();
    assert_eq!(
        bad_epoch_big,
        Some(PipelineError::Live(
            video_live::LiveError::BadEpochSegments(1001)
        ))
    );

    let bad_rendition = LoopbackLive::start(LoopbackConfig {
        rendition: LiveRendition {
            name: "1080p".into(),
            ..rendition()
        },
        ..config(&out, key)
    })
    .err();
    assert!(matches!(
        bad_rendition,
        Some(PipelineError::Live(video_live::LiveError::BadRenditions(_)))
    ));

    let empty_title = LoopbackLive::start(LoopbackConfig {
        title: "   ",
        ..config(&out, key)
    })
    .err();
    assert_eq!(
        empty_title,
        Some(PipelineError::Live(video_live::LiveError::EmptyTitle))
    );

    // пустой сегмент не двигает seq/автомат
    let ok_out = dir.path().join("live-ok");
    let mut live = start_live(&ok_out, key, 2);
    let seg = fixture_segments();
    assert_eq!(
        live.publish(b"", NOW_MS).err(),
        Some(PipelineError::EmptyPlaintext(0))
    );
    assert_eq!(live.next_seq(), 0);
    assert!(live.session().last_seq.is_none());
    // время раньше старта — ошибка автомата, состояние не сдвинуто
    assert_eq!(
        live.publish(&seg[0], NOW_MS / 1000 - 1).err(),
        Some(PipelineError::Live(video_live::LiveError::BadTime))
    );
    assert_eq!(live.next_seq(), 0);
    // после отвергнутых попыток нормальная публикация проходит
    let entry = live.publish(&seg[0], NOW_MS).unwrap();
    assert_eq!(entry.seq, 0);
    assert_eq!(live.next_seq(), 1);
}

// ─────────────────────────── локальная запись ───────────────────────────

#[test]
fn recorder_assembles_init_and_segments_in_strict_order() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("recording.mp4");
    let init = fixture_init();
    let segs = fixture_segments();
    let mut rec = LocalRecorder::begin(&out, &init).unwrap();
    assert_eq!(rec.bytes_written(), init.len() as u64);
    assert_eq!(rec.next_seq(), 0);
    assert_eq!(rec.segments(), 0);
    assert_eq!(
        rec.append(1, &segs[0]).err(),
        Some(PipelineError::BadSeq {
            expected: 0,
            got: 1
        })
    );
    assert_eq!(
        rec.append(0, b"").err(),
        Some(PipelineError::EmptyPlaintext(0))
    );
    rec.append(0, &segs[0]).unwrap();
    assert_eq!(rec.next_seq(), 1);
    assert_eq!(
        rec.append(0, &segs[0]).err(),
        Some(PipelineError::BadSeq {
            expected: 1,
            got: 0
        })
    );
    assert_eq!(
        rec.append(2, &segs[1]).err(),
        Some(PipelineError::BadSeq {
            expected: 1,
            got: 2
        })
    );
    rec.append(1, &segs[1]).unwrap();
    assert_eq!(rec.segments(), 2);
    assert_eq!(rec.next_seq(), 2);
    let stats = rec.finish().unwrap();
    assert_eq!(stats.path, out);
    assert_eq!(stats.segments, 2);
    let mut expected = init.clone();
    expected.extend(&segs[0]);
    expected.extend(&segs[1]);
    assert_eq!(stats.bytes, expected.len() as u64);
    assert_eq!(fs::read(&out).unwrap(), expected);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&out).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    let hidden: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
        .collect();
    assert!(hidden.is_empty(), "временный файл записи должен исчезать");

    // assemble_recording даёт те же байты из файлов фикстуры
    let raw = write_fixture_dir(&dir.path().join("raw"));
    let assembled =
        assemble_recording(&raw.init, &raw.media, &dir.path().join("other.mp4")).unwrap();
    assert_eq!(assembled.bytes, expected.len() as u64);
    assert_eq!(assembled.segments, 2);
    assert_eq!(fs::read(dir.path().join("other.mp4")).unwrap(), expected);

    // пустой init / пустой путь
    assert_eq!(
        LocalRecorder::begin(&out, b"").err(),
        Some(PipelineError::EmptyInit)
    );
    assert_eq!(
        LocalRecorder::begin(Path::new(""), &init).err(),
        Some(PipelineError::BadOutputDir)
    );

    // finish без сегментов — ошибка, целевого файла нет
    let orphan = dir.path().join("empty.mp4");
    let rec = LocalRecorder::begin(&orphan, &init).unwrap();
    assert_eq!(rec.finish().err(), Some(PipelineError::EmptyRecording));
    assert!(!orphan.exists());

    // брошенный рекордер убирает временный файл
    {
        let mut rec = LocalRecorder::begin(&dir.path().join("dropped.mp4"), &init).unwrap();
        rec.append(0, &segs[0]).unwrap();
    }
    assert!(!dir.path().join("dropped.mp4").exists());
    let hidden: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
        .collect();
    assert!(hidden.is_empty(), "Drop должен убрать временный файл");
}

#[test]
fn fixture_recording_decodes_with_ffmpeg_when_available() {
    if !have_ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let raw = write_fixture_dir(&dir.path().join("raw"));
    let rec = dir.path().join("fixture-recording.mp4");
    let stats = assemble_recording(&raw.init, &raw.media, &rec).unwrap();
    assert_eq!(stats.segments, 2);
    let dec = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
        .arg(&rec)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    assert!(
        dec.status.success(),
        "fixture decode: {}",
        String::from_utf8_lossy(&dec.stderr)
    );
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(&rec)
        .output()
        .unwrap();
    assert!(probe.status.success());
    let dur: f64 = String::from_utf8_lossy(&probe.stdout)
        .trim()
        .parse()
        .unwrap();
    assert!((dur - 4.0).abs() < 0.8, "duration {dur}");
}

// ─────────────────────────── с ffmpeg: сегментатор + loopback ───────────────────────────

#[test]
fn segmenter_and_loopback_with_ffmpeg_when_available() {
    if !have_ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let raw_dir = dir.path().join("raw");
    let cfg = SegmenterConfig {
        segment_ms: 2000,
        video_bitrate_bps: 300_000,
        audio_bitrate_bps: 64_000,
    };
    let source = LiveSource::TestPattern {
        width: 160,
        height: 120,
        fps: 10,
        duration_ms: 4_000,
    };
    // старые файлы в каталоге не должны попасть в новый эфир
    fs::create_dir_all(&raw_dir).unwrap();
    fs::write(raw_dir.join("seg_00009.m4s"), b"stale").unwrap();
    fs::write(raw_dir.join("live.m3u8"), b"stale").unwrap();

    let raw = run_segmenter("ffmpeg", &source, &cfg, &raw_dir).unwrap();
    assert_eq!(raw.segment_count(), 2);
    assert!(!raw_dir.join("seg_00009.m4s").exists());
    let init = raw.init_bytes().unwrap();
    assert!(init.windows(4).any(|w| w == b"ftyp"));
    assert!(init.windows(4).any(|w| w == b"moov"));
    let plaintexts: Vec<Vec<u8>> = (0..raw.segment_count())
        .map(|i| raw.read_segment(i as u64).unwrap())
        .collect();
    assert!(plaintexts.iter().all(|s| s.len() > 100));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&raw_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "raw-каталог с открытыми сегментами — 0700");
    }

    // шифрование сегментов ffmpeg + круговая расшифровка
    let live_dir = dir.path().join("live");
    let key = root_key(5);
    let mut live = start_live(&live_dir, key, 10);
    let init_blob = live.seal_init(&init).unwrap();
    for (i, plain) in plaintexts.iter().enumerate() {
        let entry = live.publish(plain, NOW_MS + i as u64 * 2000).unwrap();
        assert_eq!(entry.seq, i as u64);
        assert_eq!(entry.epoch, 0);
    }
    let index = live.end(NOW_MS + 10_000).unwrap();
    assert_eq!(index.init, init_blob);
    assert_eq!(index.segments.len(), 2);
    for (i, entry) in index.segments.iter().enumerate() {
        let container = fs::read(live_dir.join(&entry.blob.file)).unwrap();
        let (_, opened) = open_segment_at(&key, live.live_id(), 10, entry.seq, &container).unwrap();
        assert_eq!(opened, plaintexts[i]);
    }

    // локальная запись декодируется целиком
    let rec_path = dir.path().join("recording.mp4");
    let stats = assemble_recording(&raw.init, &raw.media, &rec_path).unwrap();
    assert_eq!(stats.segments, 2);
    let dec = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
        .arg(&rec_path)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    assert!(
        dec.status.success(),
        "decode: {}",
        String::from_utf8_lossy(&dec.stderr)
    );
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(&rec_path)
        .output()
        .unwrap();
    assert!(probe.status.success());
    let dur: f64 = String::from_utf8_lossy(&probe.stdout)
        .trim()
        .parse()
        .unwrap();
    assert!((dur - 4.0).abs() < 1.0, "duration {dur}");
}

#[test]
fn demo_binary_runs_loopback_end_to_end_when_ffmpeg_available() {
    if !have_ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("demo");
    let bin = env!("CARGO_BIN_EXE_video-live-demo");
    let result = Command::new(bin)
        .args(["--out"])
        .arg(&out)
        .args([
            "--seconds",
            "4",
            "--segment-ms",
            "2000",
            "--size",
            "160x120",
            "--fps",
            "10",
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let summary: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(summary["ok"], true);
    assert_eq!(summary["segments"], 2);
    assert_eq!(summary["segments_expected"], 2);
    assert_eq!(summary["segment_ms"], 2000);
    assert_eq!(summary["decoded"], true);
    assert!(summary["recording_bytes"].as_u64().unwrap() > 0);
    assert!(summary["live_id"].as_str().unwrap().len() == 64);
    assert!(out.join("live").join(INDEX_NAME).exists());
    assert!(out.join("live").join(INIT_BLOB_NAME).exists());

    // без записи и декодирования: файлов записи нет, summary честная
    let out2 = dir.path().join("demo2");
    let result = Command::new(bin)
        .args(["--out"])
        .arg(&out2)
        .args([
            "--seconds",
            "2",
            "--segment-ms",
            "1000",
            "--size",
            "160x120",
            "--fps",
            "10",
            "--no-recording",
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let summary: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(summary["segments"], 2);
    assert_eq!(summary["decoded"], false);
    assert!(summary["recording"].is_null());
    assert!(!out2.join("recording.mp4").exists());

    // без --out — код 2
    let bad = Command::new(bin).args(["--seconds", "2"]).output().unwrap();
    assert_eq!(bad.status.code(), Some(2));
}
