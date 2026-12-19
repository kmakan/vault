use std::process::Command;

use video_manifest::{manifest_id, verify_manifest};
use video_pipeline::{produce_video, produce_video_with_progressive, PipelineError, ProduceRequest};
use video_transcode::TranscodeOptions;

fn have_media_tools() -> bool {
    Command::new("ffmpeg").arg("-version").output().is_ok()
        && Command::new("ffprobe").arg("-version").output().is_ok()
}

fn make_clip(path: &std::path::Path, audio: bool) {
    let mut cmd = Command::new("ffmpeg");
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=640x360:rate=25:duration=1",
    ]);
    if audio {
        cmd.args(["-f", "lavfi", "-i", "sine=frequency=440:duration=1"]);
        cmd.args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"]);
    } else {
        cmd.args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-an"]);
    }
    let status = cmd.arg(path).status().unwrap();
    assert!(status.success(), "ffmpeg fixture clip");
}

#[test]
fn full_pipeline_produces_signed_manifest_and_encrypted_hls() {
    if !have_media_tools() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("clip.mp4");
    make_clip(&input, true);
    let work = dir.path().join("work");
    let key = [11u8; 32];
    let seed = "0100000000000000000000000000000000000000000000000000000000000000";
    let opts = TranscodeOptions::default();
    let req = ProduceRequest {
        input: &input,
        work_dir: &work,
        file_key: &key,
        seed_hex: seed,
        title: "Тестовый ролик",
        description: "Сборка конвейера",
        policy_hash: "policy:abc",
        ts: 1_800_000_123,
        options: &opts,
    };
    let produced = produce_video("ffmpeg", "ffprobe", &req).unwrap();
    assert!(verify_manifest(&produced.manifest));
    assert_eq!(
        produced.video_id,
        manifest_id(&produced.manifest.manifest).unwrap()
    );
    assert_eq!(produced.video_id.len(), 64);
    assert_eq!(produced.manifest.manifest.ts, 1_800_000_123);
    assert_eq!(produced.manifest.manifest.title, "Тестовый ролик");
    assert_eq!(produced.manifest.manifest.description, "Сборка конвейера");
    assert_eq!(produced.manifest.manifest.policy_hash, "policy:abc");
    assert_eq!(
        (produced.manifest.manifest.width, produced.manifest.manifest.height),
        (640, 360)
    );
    assert_eq!(produced.source.width, 640);
    assert_eq!(produced.source.height, 360);
    assert!(produced.source.has_audio);
    assert_eq!(
        produced
            .plan
            .video
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        vec!["240p", "360p"]
    );
    assert_eq!(
        produced
            .manifest
            .manifest
            .renditions
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        vec!["240p", "360p"]
    );
    for r in &produced.manifest.manifest.renditions {
        assert!(r.blob_id.is_none());
        assert!(r.playlist_blob_id.is_some());
        assert!(r.init_blob_id.is_some());
        assert!(!r.segments.is_empty());
        assert!(r.size > 0);
    }
    let enc_dir = produced.encrypted_dir.join("240p");
    let playlist_blob = std::fs::read(enc_dir.join("playlist.blob")).unwrap();
    let playlist_plain = social_media::decrypt_blob(&playlist_blob, &key).unwrap();
    let playlist_text = String::from_utf8(playlist_plain).unwrap();
    assert!(playlist_text.starts_with("#EXTM3U"));
    assert!(playlist_text.contains("seg_00000.m4s"));
    let init_blob = std::fs::read(enc_dir.join("init.blob")).unwrap();
    assert!(social_media::decrypt_blob(&init_blob, &key).is_ok());
    let seg_blob = std::fs::read(enc_dir.join("seg_00000.blob")).unwrap();
    assert!(social_media::decrypt_blob(&seg_blob, &key).is_ok());
    assert!(social_media::decrypt_blob(&seg_blob, &[12u8; 32]).is_err());
}

#[test]
fn pipeline_rejects_audio_only_input() {
    if !have_media_tools() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("voice.m4a");
    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-c:a",
            "aac",
        ])
        .arg(&input)
        .status()
        .unwrap();
    assert!(status.success());
    let work = dir.path().join("work");
    let key = [1u8; 32];
    let seed = "0200000000000000000000000000000000000000000000000000000000000000";
    let opts = TranscodeOptions::default();
    let req = ProduceRequest {
        input: &input,
        work_dir: &work,
        file_key: &key,
        seed_hex: seed,
        title: "Голос",
        description: "",
        policy_hash: "policy:audio",
        ts: 1_800_000_000,
        options: &opts,
    };
    assert_eq!(
        produce_video("ffmpeg", "ffprobe", &req).err(),
        Some(PipelineError::AudioOnlyUnsupported)
    );
}

#[test]
fn pipeline_errors_on_broken_input() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.mp4");
    let work = dir.path().join("work");
    let key = [1u8; 32];
    let seed = "0300000000000000000000000000000000000000000000000000000000000000";
    let opts = TranscodeOptions::default();
    let req = ProduceRequest {
        input: &missing,
        work_dir: &work,
        file_key: &key,
        seed_hex: seed,
        title: "x",
        description: "",
        policy_hash: "p",
        ts: 1_800_000_000,
        options: &opts,
    };
    let err = produce_video("ffprobe", "ffprobe", &req).unwrap_err();
    assert!(matches!(err, PipelineError::Runner(_)));
}


#[test]
fn progressive_pipeline_adds_single_mp4_rendition() {
    if !have_media_tools() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("clip.mp4");
    make_clip(&input, true);
    let work = dir.path().join("work");
    let key = [13u8; 32];
    let seed = "0100000000000000000000000000000000000000000000000000000000000000";
    let opts = TranscodeOptions::default();
    let req = ProduceRequest {
        input: &input,
        work_dir: &work,
        file_key: &key,
        seed_hex: seed,
        title: "Прогрессивный ролик",
        description: "",
        policy_hash: "policy:prog",
        ts: 1_800_000_000,
        options: &opts,
    };
    let produced = produce_video_with_progressive("ffmpeg", "ffprobe", &req).unwrap();
    assert!(verify_manifest(&produced.manifest));
    let names: Vec<&str> = produced
        .manifest
        .manifest
        .renditions
        .iter()
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(names, vec!["240p", "360p", "360p-mp4"]);
    let prog = produced.manifest.manifest.renditions.last().unwrap();
    assert!(prog.blob_id.is_some());
    assert!(prog.playlist_blob_id.is_none());
    assert!(prog.segments.is_empty());
    assert_eq!(prog.mime, "video/mp4");
    let blob = std::fs::read(produced.encrypted_dir.join("360p-mp4/single.blob")).unwrap();
    let plain = social_media::decrypt_blob(&blob, &key).unwrap();
    assert!(plain.windows(4).any(|w| w == b"ftyp"));
}
