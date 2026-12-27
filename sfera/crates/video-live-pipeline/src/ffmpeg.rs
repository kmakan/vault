//! Сегментатор ffmpeg: детерминированные аргументы и запуск (fMP4 2 с).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use video_live::{MAX_SEGMENT_MS, MIN_SEGMENT_MS};

use crate::playlist::{collect_raw_segments, RawSegments};
use crate::{
    ensure_private_dir, PipelineError, DEFAULT_AUDIO_FREQ_HZ, INIT_NAME, MAX_BITRATE_BPS,
    MAX_CAPTURE_DURATION_MS, MAX_CAPTURE_FPS, MIN_CAPTURE_FPS, PLAYLIST_NAME,
};

/// Источник эфира на десктопе.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveSource {
    /// Синтетический `testsrc` + `sine` (для тест-харнесса и тестов).
    TestPattern {
        width: u32,
        height: u32,
        fps: u32,
        duration_ms: u64,
    },
    /// Реальный файл (mp4/mkv/…), нарезается ffmpeg.
    File(PathBuf),
    /// Камера/устройство захвата v4l2; длительность ограничена `duration_ms`.
    Camera {
        device: String,
        width: u32,
        height: u32,
        fps: u32,
        duration_ms: u64,
    },
}

impl LiveSource {
    pub fn validate(&self) -> Result<(), PipelineError> {
        match self {
            LiveSource::TestPattern {
                width,
                height,
                fps,
                duration_ms,
            } => {
                validate_frame(*width, *height)?;
                validate_fps(*fps)?;
                validate_duration(*duration_ms)?;
            }
            LiveSource::File(path) => {
                if path.as_os_str().is_empty() {
                    return Err(PipelineError::BadSourceSpec(
                        "file source needs a non-empty path".into(),
                    ));
                }
            }
            LiveSource::Camera {
                device,
                width,
                height,
                fps,
                duration_ms,
            } => {
                if device.trim().is_empty() {
                    return Err(PipelineError::BadSourceSpec(
                        "camera source needs a non-empty device".into(),
                    ));
                }
                validate_frame(*width, *height)?;
                validate_fps(*fps)?;
                validate_duration(*duration_ms)?;
            }
        }
        Ok(())
    }

    /// Известная частота кадров (есть только у тест-паттерна и камеры).
    pub fn fps(&self) -> Option<u32> {
        match self {
            LiveSource::TestPattern { fps, .. } | LiveSource::Camera { fps, .. } => Some(*fps),
            LiveSource::File(_) => None,
        }
    }

    /// Заданная длительность (у файла её нет — пока источник не кончится).
    pub fn duration_ms(&self) -> Option<u64> {
        match self {
            LiveSource::TestPattern { duration_ms, .. }
            | LiveSource::Camera { duration_ms, .. } => Some(*duration_ms),
            LiveSource::File(_) => None,
        }
    }
}

/// Параметры кодирования сегментатора.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmenterConfig {
    pub segment_ms: u32,
    pub video_bitrate_bps: u32,
    pub audio_bitrate_bps: u32,
}

impl Default for SegmenterConfig {
    fn default() -> Self {
        Self {
            segment_ms: video_live::DEFAULT_SEGMENT_MS,
            video_bitrate_bps: 600_000,
            audio_bitrate_bps: 64_000,
        }
    }
}

impl SegmenterConfig {
    pub fn validate(&self) -> Result<(), PipelineError> {
        if !(MIN_SEGMENT_MS..=MAX_SEGMENT_MS).contains(&self.segment_ms) {
            return Err(PipelineError::BadSegmentMs(self.segment_ms));
        }
        if self.video_bitrate_bps == 0 || self.video_bitrate_bps > MAX_BITRATE_BPS {
            return Err(PipelineError::BadBitrate(self.video_bitrate_bps));
        }
        if self.audio_bitrate_bps == 0 || self.audio_bitrate_bps > MAX_BITRATE_BPS {
            return Err(PipelineError::BadBitrate(self.audio_bitrate_bps));
        }
        Ok(())
    }
}

pub fn validate_frame(width: u32, height: u32) -> Result<(), PipelineError> {
    if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
        return Err(PipelineError::BadDimensions(width, height));
    }
    Ok(())
}

pub fn validate_fps(fps: u32) -> Result<(), PipelineError> {
    if !(MIN_CAPTURE_FPS..=MAX_CAPTURE_FPS).contains(&fps) {
        return Err(PipelineError::BadFps(fps));
    }
    Ok(())
}

pub fn validate_duration(duration_ms: u64) -> Result<(), PipelineError> {
    if duration_ms == 0 || duration_ms > MAX_CAPTURE_DURATION_MS {
        return Err(PipelineError::BadDuration(duration_ms));
    }
    Ok(())
}

/// Длина GOP в кадрах, при которой граница каждого `segment_ms` попадает на
/// ключевой кадр: `fps * segment_ms` обязано делиться на 1000 нацело.
pub fn gop_frames(fps: u32, segment_ms: u32) -> Result<u32, PipelineError> {
    validate_fps(fps)?;
    if !(MIN_SEGMENT_MS..=MAX_SEGMENT_MS).contains(&segment_ms) {
        return Err(PipelineError::BadSegmentMs(segment_ms));
    }
    let frames_x1000 = fps as u64 * segment_ms as u64;
    if frames_x1000 % 1000 != 0 {
        return Err(PipelineError::BadGopAlignment { fps, segment_ms });
    }
    let gop = frames_x1000 / 1000;
    if gop == 0 || gop > u32::MAX as u64 {
        return Err(PipelineError::BadGopAlignment { fps, segment_ms });
    }
    Ok(gop as u32)
}

/// Детерминированные аргументы `ffmpeg` (без имени программы): fMP4-HLS с
/// init-сегментом `init.mp4`, медиасегментами `seg_%05d.m4s` и плейлистом
/// `live.m3u8` в `out_dir`.
pub fn segmenter_ffmpeg_args(
    source: &LiveSource,
    cfg: &SegmenterConfig,
    out_dir: &Path,
) -> Result<Vec<String>, PipelineError> {
    cfg.validate()?;
    source.validate()?;
    if out_dir.as_os_str().is_empty() {
        return Err(PipelineError::BadOutputDir);
    }
    let secs = format!("{:.3}", cfg.segment_ms as f64 / 1000.0);
    let mut args: Vec<String> = ["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut has_audio = true;
    let mut fps_known: Option<u32> = None;
    match source {
        LiveSource::TestPattern {
            width,
            height,
            fps,
            duration_ms,
        } => {
            let dur = format!("{:.3}", *duration_ms as f64 / 1000.0);
            args.extend([
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                format!("testsrc=size={width}x{height}:rate={fps}:duration={dur}"),
                "-f".into(),
                "lavfi".into(),
                "-i".into(),
                format!("sine=frequency={DEFAULT_AUDIO_FREQ_HZ}:duration={dur}"),
            ]);
            fps_known = Some(*fps);
        }
        LiveSource::File(path) => {
            args.extend(["-i".into(), path.to_string_lossy().into_owned()]);
        }
        LiveSource::Camera {
            device,
            width,
            height,
            fps,
            duration_ms,
        } => {
            // v4l2 без звука: микрофон камеры в MVP не захватываем.
            let dur = format!("{:.3}", *duration_ms as f64 / 1000.0);
            args.extend([
                "-f".into(),
                "v4l2".into(),
                "-framerate".into(),
                fps.to_string(),
                "-video_size".into(),
                format!("{width}x{height}"),
                "-i".into(),
                device.clone(),
                "-t".into(),
                dur,
            ]);
            fps_known = Some(*fps);
            has_audio = false;
        }
    }
    args.extend(
        [
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-tune",
            "zerolatency",
            "-sc_threshold",
            "0",
            "-pix_fmt",
            "yuv420p",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    if let Some(fps) = fps_known {
        let gop = gop_frames(fps, cfg.segment_ms)?.to_string();
        args.extend(["-g".into(), gop.clone(), "-keyint_min".into(), gop]);
    }
    args.extend([
        "-force_key_frames".into(),
        format!("expr:gte(t,n_forced*{secs})"),
    ]);
    args.extend(["-b:v".into(), cfg.video_bitrate_bps.to_string()]);
    if has_audio {
        args.extend(
            [
                "-c:a",
                "aac",
                "-b:a",
                &cfg.audio_bitrate_bps.to_string(),
                "-ar",
                "48000",
                "-ac",
                "2",
            ]
            .iter()
            .map(|s| s.to_string()),
        );
    } else {
        args.push("-an".into());
    }
    let seg_pattern = out_dir.join("seg_%05d.m4s");
    let playlist_path = out_dir.join(PLAYLIST_NAME);
    args.extend([
        "-f".into(),
        "hls".into(),
        "-hls_time".into(),
        secs,
        "-hls_segment_type".into(),
        "fmp4".into(),
        "-hls_list_size".into(),
        "0".into(),
        "-hls_fmp4_init_filename".into(),
        INIT_NAME.into(),
        "-hls_segment_filename".into(),
        seg_pattern.to_string_lossy().into_owned(),
        playlist_path.to_string_lossy().into_owned(),
    ]);
    Ok(args)
}

fn tail(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        s.to_string()
    } else {
        s.chars().skip(count - max_chars).collect()
    }
}

/// Убрать выходные файлы прошлого запуска (`init.mp4`, `live.m3u8`,
/// `seg_*.m4s`), чтобы старые сегменты не попали в новый эфир.
fn clear_stale_outputs(out_dir: &Path) -> Result<(), PipelineError> {
    let entries = std::fs::read_dir(out_dir)
        .map_err(|e| PipelineError::Io(format!("{}: {e}", out_dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|e| PipelineError::Io(format!("{}: {e}", out_dir.display())))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let stale = name == INIT_NAME
            || name == PLAYLIST_NAME
            || (name.starts_with("seg_") && name.ends_with(".m4s"));
        if stale {
            let path = entry.path();
            std::fs::remove_file(&path)
                .map_err(|e| PipelineError::Io(format!("{}: {e}", path.display())))?;
        }
    }
    Ok(())
}

/// Запустить сегментатор и вернуть проверенный список raw-сегментов.
pub fn run_segmenter(
    ffmpeg: &str,
    source: &LiveSource,
    cfg: &SegmenterConfig,
    out_dir: &Path,
) -> Result<RawSegments, PipelineError> {
    let args = segmenter_ffmpeg_args(source, cfg, out_dir)?;
    ensure_private_dir(out_dir)?;
    clear_stale_outputs(out_dir)?;
    let output = Command::new(ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| PipelineError::FfmpegSpawn(format!("{ffmpeg}: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(PipelineError::FfmpegFailed {
            code: output.status.code(),
            stderr: tail(stderr.trim(), 2000),
        });
    }
    collect_raw_segments(out_dir)
}
