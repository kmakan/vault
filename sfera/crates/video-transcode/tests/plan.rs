use video_transcode::{
    plan_transcode, AudioCodec, AudioSettings, PlanError, SourceMedia, TranscodeOptions,
    TranscodePlan, VideoCodec, DEFAULT_AUDIO_BITRATE_BPS, DEFAULT_SEGMENT_MS,
};

#[test]
fn horizontal_1080p_gets_standard_ladder_and_no_upscale() {
    let src = SourceMedia::new(1920, 1080, 42_000, true);
    let plan = plan_transcode(&src, &TranscodeOptions::default()).unwrap();
    assert_eq!(plan.v, 1);
    assert_eq!(plan.segment_duration_ms, DEFAULT_SEGMENT_MS);
    assert!(!plan.uses_source_size);
    assert!(plan.audio_only.is_none());
    let names: Vec<&str> = plan.video.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["240p", "360p", "480p", "720p", "1080p"]);
    let by_name = |n: &str| plan.video.iter().find(|p| p.name == n).unwrap();
    assert_eq!((by_name("360p").width, by_name("360p").height), (640, 360));
    assert_eq!((by_name("720p").width, by_name("720p").height), (1280, 720));
    assert_eq!((by_name("1080p").width, by_name("1080p").height), (1920, 1080));
    assert_eq!(by_name("1080p").bitrate_bps, 4_500_000);
    assert_eq!(by_name("240p").bitrate_bps, 300_000);
    assert_eq!(
        by_name("720p").audio,
        Some(AudioSettings {
            codec: AudioCodec::Aac,
            bitrate_bps: DEFAULT_AUDIO_BITRATE_BPS
        })
    );
    for p in &plan.video {
        assert_eq!(p.codec, VideoCodec::H264);
        assert!(p.width <= 1920 && p.height <= 1080, "no upscale");
        assert!(p.width % 2 == 0 && p.height % 2 == 0, "even dims");
        assert!(p.width >= 2 && p.height >= 2);
    }
}

#[test]
fn small_source_is_not_upscaled() {
    let src = SourceMedia::new(640, 360, 10_000, false);
    let plan = plan_transcode(&src, &TranscodeOptions::default()).unwrap();
    assert_eq!(
        plan.video.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        vec!["240p", "360p"]
    );
    for p in &plan.video {
        assert!(p.height <= 360 && p.width <= 640);
        assert!(p.audio.is_none());
    }
    assert!(!plan.uses_source_size);
}

#[test]
fn source_below_ladders_gets_single_source_rendition() {
    let src = SourceMedia::new(320, 180, 5_000, false);
    let plan = plan_transcode(&src, &TranscodeOptions::default()).unwrap();
    assert_eq!(plan.video.len(), 1);
    assert_eq!(plan.video[0].name, "source");
    assert_eq!((plan.video[0].width, plan.video[0].height), (320, 180));
    assert_eq!(plan.video[0].bitrate_bps, 300_000);
    assert!(plan.uses_source_size);
}

#[test]
fn vertical_video_keeps_orientation() {
    let src = SourceMedia::new(1080, 1920, 30_000, true);
    let plan = plan_transcode(&src, &TranscodeOptions::default()).unwrap();
    let by_name = |n: &str| plan.video.iter().find(|p| p.name == n).unwrap();
    let p240 = by_name("240p");
    assert_eq!((p240.width, p240.height), (240, 428));
    let p1080 = by_name("1080p");
    assert_eq!((p1080.width, p1080.height), (1080, 1920));
    assert!(plan.video.iter().all(|p| p.width < p.height));
    assert_eq!(
        plan.video.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        vec!["240p", "360p", "480p", "720p", "1080p"]
    );
}

#[test]
fn rotation_90_switches_effective_dimensions() {
    let mut src = SourceMedia::new(1920, 1080, 30_000, false);
    src.rotation_deg = 90;
    assert_eq!(src.display_dimensions(), (1080, 1920));
    let plan = plan_transcode(&src, &TranscodeOptions::default()).unwrap();
    let p1080 = plan.video.iter().find(|p| p.name == "1080p").unwrap();
    assert_eq!((p1080.width, p1080.height), (1080, 1920));
    assert!(plan.video.iter().all(|p| p.width < p.height));
}

#[test]
fn max_short_side_caps_ladder() {
    let src = SourceMedia::new(3840, 2160, 60_000, false);
    let opts = TranscodeOptions {
        max_short_side: 720,
        ..Default::default()
    };
    let plan = plan_transcode(&src, &opts).unwrap();
    assert_eq!(
        plan.video.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        vec!["240p", "360p", "480p", "720p"]
    );
    assert!(plan.video.iter().all(|p| p.height <= 720 || p.width <= 720));
}

#[test]
fn max_bitrate_and_audio_options_are_applied() {
    let src = SourceMedia::new(1920, 1080, 30_000, true);
    let opts = TranscodeOptions {
        max_bitrate_bps: 3_000_000,
        audio_codec: AudioCodec::Opus,
        audio_bitrate_bps: 96_000,
        video_codec: VideoCodec::H265,
        segment_duration_ms: 2_000,
        ..Default::default()
    };
    let plan = plan_transcode(&src, &opts).unwrap();
    assert_eq!(plan.segment_duration_ms, 2_000);
    assert!(plan.video.iter().all(|p| p.bitrate_bps <= 3_000_000));
    assert_eq!(
        plan.video.iter().find(|p| p.name == "1080p").unwrap().bitrate_bps,
        3_000_000
    );
    assert!(plan.video.iter().all(|p| p.codec == VideoCodec::H265));
    assert!(plan.video.iter().all(|p| {
        p.audio
            == Some(AudioSettings {
                codec: AudioCodec::Opus,
                bitrate_bps: 96_000,
            })
    }));
}

#[test]
fn audio_only_source_gets_audio_plan() {
    let src = SourceMedia::audio_only(12_000);
    let mut opts = TranscodeOptions::default();
    opts.audio_codec = AudioCodec::Opus;
    opts.audio_bitrate_bps = 64_000;
    opts.segment_duration_ms = 6_000;
    let plan = plan_transcode(&src, &opts).unwrap();
    assert!(plan.video.is_empty());
    let audio = plan.audio_only.expect("audio-only plan");
    assert_eq!(audio.name, "audio");
    assert_eq!(audio.codec, AudioCodec::Opus);
    assert_eq!(audio.bitrate_bps, 64_000);
    assert_eq!(plan.segment_duration_ms, 6_000);
    assert!(!plan.uses_source_size);
}

#[test]
fn invalid_sources_and_options_are_rejected() {
    let ok = TranscodeOptions::default();
    assert_eq!(
        plan_transcode(&SourceMedia::new(640, 360, 0, false), &ok),
        Err(PlanError::ZeroDuration)
    );
    assert_eq!(
        plan_transcode(&SourceMedia::new(0, 0, 1000, false), &ok),
        Err(PlanError::AudioOnlyWithoutAudio)
    );
    assert_eq!(
        plan_transcode(&SourceMedia::new(640, 0, 1000, true), &ok),
        Err(PlanError::ZeroDimensions)
    );
    let mut bad_rot = SourceMedia::new(640, 360, 1000, false);
    bad_rot.rotation_deg = 45;
    assert_eq!(
        plan_transcode(&bad_rot, &ok),
        Err(PlanError::InvalidRotation(45))
    );
    let src = SourceMedia::new(640, 360, 1000, false);
    for (opts, expected) in [
        (
            TranscodeOptions {
                max_short_side: 0,
                ..Default::default()
            },
            PlanError::ZeroMaxShortSide,
        ),
        (
            TranscodeOptions {
                max_bitrate_bps: 0,
                ..Default::default()
            },
            PlanError::ZeroMaxBitrate,
        ),
        (
            TranscodeOptions {
                segment_duration_ms: 0,
                ..Default::default()
            },
            PlanError::ZeroSegment,
        ),
        (
            TranscodeOptions {
                audio_bitrate_bps: 0,
                ..Default::default()
            },
            PlanError::ZeroAudioBitrate,
        ),
    ] {
        assert_eq!(plan_transcode(&src, &opts), Err(expected));
    }
}

#[test]
fn plan_is_deterministic_and_roundtrips_json() {
    let src = SourceMedia::new(1920, 1080, 42_000, true);
    let opts = TranscodeOptions::default();
    let a = plan_transcode(&src, &opts).unwrap();
    let b = plan_transcode(&src, &opts).unwrap();
    assert_eq!(a, b);
    let json = serde_json::to_string(&a).unwrap();
    let back: TranscodePlan = serde_json::from_str(&json).unwrap();
    assert_eq!(a, back);
    assert_eq!(TranscodeOptions::default().video_codec, VideoCodec::H264);
}
