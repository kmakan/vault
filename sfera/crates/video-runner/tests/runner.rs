use std::path::Path;

use video_runner::{
    audio_ffmpeg_args, ffprobe_args, parse_probe_json, plan_ffmpeg_args, video_ffmpeg_args,
    RunnerError,
};
use video_transcode::{
    plan_transcode, AudioCodec, AudioProfile, AudioSettings, SourceMedia, TranscodeOptions,
    VideoCodec, VideoProfile,
};

#[test]
fn probe_parses_horizontal_video_with_audio() {
    let json = r#"{
      "streams": [
        {"codec_type":"audio","codec_name":"aac","duration":"42.500"},
        {"codec_type":"video","codec_name":"h264","width":1920,"height":1080,"duration":"42.500"}
      ],
      "format": {"duration":"42.500"}
    }"#;
    let src = parse_probe_json(json).unwrap();
    assert_eq!(src, SourceMedia::new(1920, 1080, 42_500, true));
    assert_eq!(src.rotation_deg, 0);
}

#[test]
fn probe_parses_rotation_from_side_data_and_tags() {
    let side = r#"{
      "streams":[{"codec_type":"video","width":1920,"height":1080,"duration":"10.0",
        "side_data_list":[{"rotation":-90}]}],
      "format":{"duration":"10.0"}
    }"#;
    let src = parse_probe_json(side).unwrap();
    assert_eq!(src.rotation_deg, 270);
    assert_eq!(src.display_dimensions(), (1080, 1920));

    let tags = r#"{
      "streams":[{"codec_type":"video","width":1920,"height":1080,"tags":{"rotate":"90"}}],
      "format":{"duration":"10.0"}
    }"#;
    let src = parse_probe_json(tags).unwrap();
    assert_eq!(src.rotation_deg, 90);
    assert_eq!(src.display_dimensions(), (1080, 1920));
    assert!(!src.has_audio, "в этом потоке нет аудио");
}

#[test]
fn probe_falls_back_to_format_duration_and_audio_only() {
    let audio = r#"{
      "streams":[{"codec_type":"audio","codec_name":"aac"}],
      "format":{"duration":"12.250"}
    }"#;
    let src = parse_probe_json(audio).unwrap();
    assert_eq!(src, SourceMedia::audio_only(12_250));
    assert!(src.has_audio);
}

#[test]
fn probe_rejects_broken_or_empty_inputs() {
    assert!(matches!(parse_probe_json("{"), Err(RunnerError::InvalidJson(_))));
    assert_eq!(parse_probe_json(r#"{"streams":[]}"#), Err(RunnerError::NoStreams));
    let no_dims = r#"{"streams":[{"codec_type":"video","width":0,"height":1080,"duration":"5"}]}"#;
    assert_eq!(parse_probe_json(no_dims), Err(RunnerError::NoVideoDimensions));
    let zero = r#"{"streams":[{"codec_type":"video","width":640,"height":360,"duration":"0"}]}"#;
    assert_eq!(parse_probe_json(zero), Err(RunnerError::ZeroDuration));
    let bad_duration = r#"{"streams":[{"codec_type":"video","width":640,"height":360,"duration":"abc"}]}"#;
    assert!(matches!(
        parse_probe_json(bad_duration),
        Err(RunnerError::BadDuration(_))
    ));
    let bad_rotation = r#"{"streams":[{"codec_type":"video","width":640,"height":360,"duration":"5",
        "side_data_list":[{"rotation":45}]}]}"#;
    assert!(matches!(
        parse_probe_json(bad_rotation),
        Err(RunnerError::BadRotation(_))
    ));
}

#[test]
fn video_ffmpeg_args_follow_profile_and_plan() {
    let profile = VideoProfile {
        name: "720p".into(),
        width: 1280,
        height: 720,
        codec: VideoCodec::H264,
        bitrate_bps: 2_500_000,
        audio: Some(AudioSettings {
            codec: AudioCodec::Aac,
            bitrate_bps: 128_000,
        }),
    };
    let args = video_ffmpeg_args(
        Path::new("/in/clip.mov"),
        Path::new("/out/720p/index.m3u8"),
        &profile,
        4_000,
    )
    .unwrap();
    let joined = args.join(" ");
    assert!(joined.contains("-i /in/clip.mov"));
    assert!(joined.contains("scale=1280:720:flags=lanczos"));
    assert!(joined.contains("-c:v libx264"));
    assert!(joined.contains("-b:v 2500000"));
    assert!(joined.contains("-pix_fmt yuv420p"));
    assert!(joined.contains("-c:a aac"));
    assert!(joined.contains("-b:a 128000"));
    assert!(joined.contains("-ar 48000"));
    assert!(joined.contains("-hls_time 4.000"));
    assert!(joined.contains("-hls_segment_type fmp4"));
    assert!(joined.contains("-force_key_frames expr:gte(t,n_forced*4.000)"));
    assert!(joined.contains("seg_%05d.m4s"));
    assert!(joined.ends_with("/out/720p/index.m3u8"));
    assert!(!joined.contains("-an"));
}

#[test]
fn video_without_audio_uses_an_and_codecs_map() {
    let profile = VideoProfile {
        name: "1080p".into(),
        width: 1920,
        height: 1080,
        codec: VideoCodec::H265,
        bitrate_bps: 4_500_000,
        audio: None,
    };
    let args = video_ffmpeg_args(
        Path::new("/in/a.mp4"),
        Path::new("/out/a.m3u8"),
        &profile,
        2_000,
    )
    .unwrap();
    let joined = args.join(" ");
    assert!(joined.contains("-c:v libx265"));
    assert!(args.iter().any(|a| a == "-an"), "no audio must pass -an");
    assert!(!joined.contains("-c:a"));
    assert!(joined.contains("-hls_time 2.000"));
}

#[test]
fn av1_and_opus_map_supported_encoders() {
    let profile = VideoProfile {
        name: "480p".into(),
        width: 854,
        height: 480,
        codec: VideoCodec::Av1,
        bitrate_bps: 1_000_000,
        audio: Some(AudioSettings {
            codec: AudioCodec::Opus,
            bitrate_bps: 96_000,
        }),
    };
    let args = video_ffmpeg_args(
        Path::new("/in/a.mp4"),
        Path::new("/out/a.m3u8"),
        &profile,
        4_000,
    )
    .unwrap()
    .join(" ");
    assert!(args.contains("-c:v libsvtav1"));
    assert!(args.contains("-c:a libopus"));
}

#[test]
fn audio_only_args_and_plan_commands() {
    let audio = AudioProfile {
        name: "audio".into(),
        codec: AudioCodec::Opus,
        bitrate_bps: 64_000,
    };
    let args = audio_ffmpeg_args(
        Path::new("/in/voice.ogg"),
        Path::new("/out/audio/index.m3u8"),
        &audio,
        6_000,
    )
    .unwrap();
    let joined = args.join(" ");
    assert!(args.iter().any(|a| a == "-vn"), "audio-only must pass -vn");
    assert!(joined.contains("-c:a libopus"));
    assert!(joined.contains("-b:a 64000"));
    assert!(joined.contains("-hls_time 6.000"));

    let src = SourceMedia::audio_only(12_000);
    let mut opts = TranscodeOptions::default();
    opts.audio_codec = AudioCodec::Opus;
    opts.audio_bitrate_bps = 64_000;
    opts.segment_duration_ms = 6_000;
    let plan = plan_transcode(&src, &opts).unwrap();
    let cmds = plan_ffmpeg_args(Path::new("/in/voice.ogg"), Path::new("/out"), &plan).unwrap();
    assert_eq!(cmds.len(), 1);
    assert_eq!(cmds[0].0, "audio");
    assert!(cmds[0].1.last().unwrap().ends_with("/out/audio/index.m3u8"));
}

#[test]
fn video_plan_builds_one_command_per_rendition_in_order() {
    let src = SourceMedia::new(1280, 720, 20_000, false);
    let plan = plan_transcode(&src, &TranscodeOptions::default()).unwrap();
    let cmds = plan_ffmpeg_args(Path::new("/in/a.mp4"), Path::new("/out"), &plan).unwrap();
    assert_eq!(
        cmds.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(),
        vec!["240p", "360p", "480p", "720p"]
    );
    assert!(cmds[3].1.last().unwrap().ends_with("/out/720p/index.m3u8"));
    assert!(cmds[0].1.join(" ").contains("scale=428:240"));
}

#[test]
fn empty_output_and_probe_args_contract() {
    let profile = VideoProfile {
        name: "240p".into(),
        width: 320,
        height: 240,
        codec: VideoCodec::H264,
        bitrate_bps: 300_000,
        audio: None,
    };
    assert_eq!(
        video_ffmpeg_args(Path::new("/in/a.mp4"), Path::new(""), &profile, 4_000),
        Err(RunnerError::EmptyOutputPath)
    );
    let audio = AudioProfile {
        name: "audio".into(),
        codec: AudioCodec::Aac,
        bitrate_bps: 64_000,
    };
    assert_eq!(
        audio_ffmpeg_args(Path::new("/in/a.mp4"), Path::new(""), &audio, 4_000),
        Err(RunnerError::EmptyOutputPath)
    );
    let args = ffprobe_args(Path::new("/in/clip.mov"));
    assert_eq!(
        args,
        vec![
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            "/in/clip.mov"
        ]
    );
}
