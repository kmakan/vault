//! Vault Sfera — тонкий исполнитель плана видео (ADR-013, Phase 3).
//!
//! Здесь только две чистые вещи: разбор JSON от `ffprobe` в `SourceMedia`
//! и сборка детерминированных аргументов `ffmpeg` по готовому
//! `TranscodePlan`. Никаких вызовов процессов и решений о правах — сам запуск
//! и шифрование рендишенов живут в оболочке/раннере, который вызывает этот
//! crate. Так правила размера/битрейта остаются в `video-transcode`, а не
//! размазываются по строке команды.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use sha2::{Digest, Sha256};
use video_manifest::{VideoRendition, VideoSegment};
use video_transcode::{
    AudioCodec, AudioProfile, TranscodePlan, VideoCodec, VideoProfile,
};

pub const DEFAULT_AUDIO_ONLY_NAME: &str = "audio";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunnerError {
    InvalidJson(String),
    NoStreams,
    NoVideoDimensions,
    ZeroDuration,
    BadDuration(String),
    BadRotation(String),
    UnsupportedCodec(String),
    EmptyOutputPath,
    Io(String),
    Spawn(String),
    FfmpegFailed { status: Option<i32>, stderr: String },
    ProbeFailed(String),
    Encrypt(String),
    MissingPlaylist,
    EmptyPlaylist,
    MissingInit,
    UnsafePlaylistEntry(String),
    MissingSegment(String),
}

impl std::fmt::Display for RunnerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidJson(m) => write!(f, "ffprobe json: {m}"),
            Self::NoStreams => f.write_str("ffprobe: no audio/video streams"),
            Self::NoVideoDimensions => f.write_str("ffprobe: video stream has no width/height"),
            Self::ZeroDuration => f.write_str("ffprobe: duration is zero"),
            Self::BadDuration(m) => write!(f, "ffprobe: bad duration: {m}"),
            Self::BadRotation(m) => write!(f, "ffprobe: bad rotation: {m}"),
            Self::UnsupportedCodec(m) => write!(f, "unsupported codec: {m}"),
            Self::EmptyOutputPath => f.write_str("output path must not be empty"),
            Self::Io(m) => write!(f, "io failed: {m}"),
            Self::Spawn(m) => write!(f, "spawn failed: {m}"),
            Self::FfmpegFailed { status, stderr } => {
                write!(f, "ffmpeg failed (status {status:?}): {stderr}")
            }
            Self::ProbeFailed(m) => write!(f, "ffprobe failed: {m}"),
            Self::Encrypt(m) => write!(f, "encrypt failed: {m}"),
            Self::MissingPlaylist => f.write_str("hls: index.m3u8 not found"),
            Self::EmptyPlaylist => f.write_str("hls: playlist has no media segments"),
            Self::MissingInit => f.write_str("hls: init segment not found"),
            Self::UnsafePlaylistEntry(e) => write!(f, "hls: unsafe playlist entry: {e}"),
            Self::MissingSegment(e) => write!(f, "hls: segment not found: {e}"),
        }
    }
}

impl std::error::Error for RunnerError {}

fn parse_seconds_to_ms(value: &Value) -> Result<Option<u64>, RunnerError> {
    let text = match value {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => return Ok(None),
    };
    if text.is_empty() || text == "N/A" {
        return Ok(None);
    }
    let secs: f64 = text
        .parse()
        .map_err(|_| RunnerError::BadDuration(text.clone()))?;
    if !secs.is_finite() || secs < 0.0 {
        return Err(RunnerError::BadDuration(text));
    }
    Ok(Some((secs * 1000.0).round() as u64))
}

fn normalize_rotation(raw: i64) -> Result<u16, RunnerError> {
    let millis = raw.rem_euclid(360);
    if millis % 90 != 0 {
        return Err(RunnerError::BadRotation(raw.to_string()));
    }
    Ok(millis as u16)
}

fn read_rotation(stream: &Value) -> Result<u16, RunnerError> {
    if let Some(list) = stream.get("side_data_list").and_then(|v| v.as_array()) {
        for item in list {
            if let Some(rotation) = item.get("rotation") {
                if let Some(raw) = rotation.as_i64() {
                    return normalize_rotation(raw);
                }
                if let Some(raw) = rotation.as_f64() {
                    if raw.fract() == 0.0 {
                        return normalize_rotation(raw as i64);
                    }
                    return Err(RunnerError::BadRotation(raw.to_string()));
                }
            }
        }
    }
    if let Some(tags) = stream.get("tags") {
        if let Some(raw) = tags.get("rotate") {
            if let Some(text) = raw.as_str() {
                let parsed: i64 = text
                    .trim()
                    .parse()
                    .map_err(|_| RunnerError::BadRotation(text.to_string()))?;
                return normalize_rotation(parsed);
            }
            if let Some(parsed) = raw.as_i64() {
                return normalize_rotation(parsed);
            }
        }
    }
    Ok(0)
}

/// Разобрать JSON `ffprobe -print_format json -show_format -show_streams`.
/// Поворот читается из `side_data_list[].rotation` (современный ffprobe) или
/// `tags.rotate` (старый); отрицательный угол нормализуется (например, -90 → 270).
pub fn parse_probe_json(json: &str) -> Result<video_transcode::SourceMedia, RunnerError> {
    let root: Value = serde_json::from_str(json).map_err(|e| RunnerError::InvalidJson(e.to_string()))?;
    let streams = root
        .get("streams")
        .and_then(|v| v.as_array())
        .ok_or(RunnerError::NoStreams)?;
    let video = streams
        .iter()
        .find(|s| s.get("codec_type").and_then(|v| v.as_str()) == Some("video"));
    let audio = streams
        .iter()
        .any(|s| s.get("codec_type").and_then(|v| v.as_str()) == Some("audio"));
    let format = root.get("format").cloned().unwrap_or(Value::Null);

    let format_duration = parse_seconds_to_ms(format.get("duration").unwrap_or(&Value::Null))?;

    if let Some(v) = video {
        let width = v
            .get("width")
            .and_then(|x| x.as_u64())
            .ok_or(RunnerError::NoVideoDimensions)? as u32;
        let height = v
            .get("height")
            .and_then(|x| x.as_u64())
            .ok_or(RunnerError::NoVideoDimensions)? as u32;
        if width == 0 || height == 0 {
            return Err(RunnerError::NoVideoDimensions);
        }
        let stream_duration = parse_seconds_to_ms(v.get("duration").unwrap_or(&Value::Null))?;
        let duration_ms = stream_duration.or(format_duration).unwrap_or(0);
        if duration_ms == 0 {
            return Err(RunnerError::ZeroDuration);
        }
        let rotation = read_rotation(v)?;
        return Ok(video_transcode::SourceMedia {
            width,
            height,
            duration_ms,
            has_audio: audio,
            rotation_deg: rotation,
        });
    }

    if audio {
        let duration_ms = format_duration.unwrap_or(0);
        if duration_ms == 0 {
            return Err(RunnerError::ZeroDuration);
        }
        return Ok(video_transcode::SourceMedia::audio_only(duration_ms));
    }

    Err(RunnerError::NoStreams)
}

/// Аргументы `ffprobe` для получения JSON (без имени программы).
pub fn ffprobe_args(input: &Path) -> Vec<String> {
    vec![
        "-v".into(),
        "error".into(),
        "-print_format".into(),
        "json".into(),
        "-show_format".into(),
        "-show_streams".into(),
        input.to_string_lossy().to_string(),
    ]
}

fn video_encoder(codec: VideoCodec) -> Result<&'static str, RunnerError> {
    match codec {
        VideoCodec::H264 => Ok("libx264"),
        VideoCodec::H265 => Ok("libx265"),
        VideoCodec::Av1 => Ok("libsvtav1"),
    }
}

fn audio_encoder(codec: AudioCodec) -> Result<&'static str, RunnerError> {
    match codec {
        AudioCodec::Aac => Ok("aac"),
        AudioCodec::Opus => Ok("libopus"),
    }
}

fn segment_seconds(segment_ms: u32) -> String {
    format!("{:.3}", segment_ms as f64 / 1000.0)
}

fn common_hls_args(output: &Path, segment_ms: u32) -> Result<Vec<String>, RunnerError> {
    let output_str = output.to_string_lossy().to_string();
    if output_str.trim().is_empty() {
        return Err(RunnerError::EmptyOutputPath);
    }
    let seg = segment_seconds(segment_ms);
    let parent = output.parent().filter(|p| !p.as_os_str().is_empty());
    let segment_pattern = match parent {
        Some(dir) => dir.join("seg_%05d.m4s").to_string_lossy().to_string(),
        None => "seg_%05d.m4s".to_string(),
    };
    Ok(vec![
        "-f".into(),
        "hls".into(),
        "-hls_time".into(),
        seg.clone(),
        "-hls_segment_type".into(),
        "fmp4".into(),
        "-hls_playlist_type".into(),
        "vod".into(),
        "-hls_segment_filename".into(),
        segment_pattern,
        "-force_key_frames".into(),
        format!("expr:gte(t,n_forced*{seg})"),
        output_str,
    ])
}

/// Аргументы `ffmpeg` для одного видеорендишена (без имени программы).
/// Вход/выход — пути; масштаб, кодек, битрейт и сегменты берутся из плана.
pub fn video_ffmpeg_args(
    input: &Path,
    output: &Path,
    profile: &VideoProfile,
    segment_ms: u32,
) -> Result<Vec<String>, RunnerError> {
    if output.as_os_str().is_empty() {
        return Err(RunnerError::EmptyOutputPath);
    }
    let encoder = video_encoder(profile.codec)?;
    let mut args = vec![
        "-y".into(),
        "-i".into(),
        input.to_string_lossy().to_string(),
        "-vf".into(),
        format!("scale={}:{}:flags=lanczos", profile.width, profile.height),
        "-c:v".into(),
        encoder.into(),
        "-b:v".into(),
        profile.bitrate_bps.to_string(),
        "-pix_fmt".into(),
        "yuv420p".into(),
    ];
    match &profile.audio {
        Some(audio) => {
            let aenc = audio_encoder(audio.codec)?;
            args.extend([
                "-c:a".into(),
                aenc.into(),
                "-b:a".into(),
                audio.bitrate_bps.to_string(),
                "-ar".into(),
                "48000".into(),
            ]);
        }
        None => args.push("-an".into()),
    }
    args.extend(common_hls_args(output, segment_ms)?);
    Ok(args)
}

/// Аргументы `ffmpeg` для прогрессивного MP4 (один файл, faststart):
/// тот же профиль кодека/размера, что у HLS-рендишена, но без сегментов.
pub fn video_mp4_args(
    input: &Path,
    output: &Path,
    profile: &VideoProfile,
) -> Result<Vec<String>, RunnerError> {
    if output.as_os_str().is_empty() {
        return Err(RunnerError::EmptyOutputPath);
    }
    let encoder = video_encoder(profile.codec)?;
    let mut args = vec![
        "-y".into(),
        "-i".into(),
        input.to_string_lossy().to_string(),
        "-vf".into(),
        format!("scale={}:{}:flags=lanczos", profile.width, profile.height),
        "-c:v".into(),
        encoder.into(),
        "-b:v".into(),
        profile.bitrate_bps.to_string(),
        "-pix_fmt".into(),
        "yuv420p".into(),
    ];
    match &profile.audio {
        Some(audio) => {
            let aenc = audio_encoder(audio.codec)?;
            args.extend([
                "-c:a".into(),
                aenc.into(),
                "-b:a".into(),
                audio.bitrate_bps.to_string(),
                "-ar".into(),
                "48000".into(),
            ]);
        }
        None => args.push("-an".into()),
    }
    args.extend([
        "-movflags".into(),
        "+faststart".into(),
        "-f".into(),
        "mp4".into(),
        output.to_string_lossy().to_string(),
    ]);
    Ok(args)
}

/// Аргументы `ffmpeg` для аудио-только плана.
pub fn audio_ffmpeg_args(
    input: &Path,
    output: &Path,
    profile: &AudioProfile,
    segment_ms: u32,
) -> Result<Vec<String>, RunnerError> {
    if output.as_os_str().is_empty() {
        return Err(RunnerError::EmptyOutputPath);
    }
    let encoder = audio_encoder(profile.codec)?;
    let mut args = vec![
        "-y".into(),
        "-i".into(),
        input.to_string_lossy().to_string(),
        "-vn".into(),
        "-c:a".into(),
        encoder.into(),
        "-b:a".into(),
        profile.bitrate_bps.to_string(),
        "-ar".into(),
        "48000".into(),
    ];
    args.extend(common_hls_args(output, segment_ms)?);
    Ok(args)
}

/// Собрать список команд для всего плана: `(rendition_name, args)`.
pub fn plan_ffmpeg_args(
    input: &Path,
    output_dir: &Path,
    plan: &TranscodePlan,
) -> Result<Vec<(String, Vec<String>)>, RunnerError> {
    let mut out = Vec::new();
    if let Some(audio) = &plan.audio_only {
        let name = if audio.name.trim().is_empty() {
            DEFAULT_AUDIO_ONLY_NAME.to_string()
        } else {
            audio.name.clone()
        };
        let output = output_dir.join(format!("{name}/index.m3u8"));
        let args = audio_ffmpeg_args(input, &output, audio, plan.segment_duration_ms)?;
        out.push((name, args));
        return Ok(out);
    }
    for profile in &plan.video {
        let output = output_dir.join(format!("{}/index.m3u8", profile.name));
        let args = video_ffmpeg_args(input, &output, profile, plan.segment_duration_ms)?;
        out.push((profile.name.clone(), args));
    }
    Ok(out)
}


fn tail(text: &str, max: usize) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= max {
        trimmed.to_string()
    } else {
        trimmed[trimmed.len() - max..].to_string()
    }
}

/// Запустить внешнюю программу и вернуть её вывод; ошибка запуска отдельно от
/// ненулевого кода, чтобы различать «нет ffmpeg» и «ffmpeg упал».
fn run_command(program: &str, args: &[String]) -> Result<std::process::Output, RunnerError> {
    Command::new(program)
        .args(args)
        .output()
        .map_err(|e| RunnerError::Spawn(format!("{program}: {e}")))
}

/// Запустить ffmpeg с аргументами плана; ненулевой код — `FfmpegFailed` с
/// хвостом stderr (не более 600 символов, чтобы не тащить простыни в UI).
pub fn run_ffmpeg(program: &str, args: &[String]) -> Result<(), RunnerError> {
    let out = run_command(program, args)?;
    if !out.status.success() {
        return Err(RunnerError::FfmpegFailed {
            status: out.status.code(),
            stderr: tail(&String::from_utf8_lossy(&out.stderr), 600),
        });
    }
    Ok(())
}

/// Прочитать метаданные файла через ffprobe и разобрать в `SourceMedia`.
pub fn probe_file(
    ffprobe: &str,
    input: &Path,
) -> Result<video_transcode::SourceMedia, RunnerError> {
    let out = run_command(ffprobe, &ffprobe_args(input))?;
    if !out.status.success() {
        return Err(RunnerError::ProbeFailed(tail(
            &String::from_utf8_lossy(&out.stderr),
            600,
        )));
    }
    let json = String::from_utf8_lossy(&out.stdout);
    parse_probe_json(&json)
}

/// Выполнить весь план ffmpeg в `output_dir`: создаёт каталог на каждый
/// рендишен и возвращает пути к плейлистам. Шифрование сегментов вызывается
/// отдельно вызывающей стороной (ключи не пересекают границу раннера).
pub fn run_plan(
    ffmpeg: &str,
    input: &Path,
    output_dir: &Path,
    plan: &TranscodePlan,
) -> Result<Vec<(String, PathBuf)>, RunnerError> {
    let commands = plan_ffmpeg_args(input, output_dir, plan)?;
    let mut outputs = Vec::new();
    for (name, args) in commands {
        let dir = output_dir.join(&name);
        std::fs::create_dir_all(&dir).map_err(|e| RunnerError::Io(e.to_string()))?;
        run_ffmpeg(ffmpeg, &args)?;
        outputs.push((name, dir.join("index.m3u8")));
    }
    Ok(outputs)
}

/// Имя прогрессивного рендишена по имени HLS-профиля.
pub fn progressive_name(profile_name: &str) -> String {
    format!("{profile_name}-mp4")
}

/// Зашифровать прогрессивный MP4 в `single.blob` и вернуть рендишен манифеста
/// с `blob_id` (одиночный блоб для обычного `<video>`/Range-плеера).
pub fn encrypt_single_rendition(
    mp4_path: &Path,
    output_dir: &Path,
    profile: &VideoProfile,
    file_key: &[u8; 32],
) -> Result<VideoRendition, RunnerError> {
    if !mp4_path.is_file() {
        return Err(RunnerError::MissingSegment(
            mp4_path.to_string_lossy().to_string(),
        ));
    }
    std::fs::create_dir_all(output_dir).map_err(|e| RunnerError::Io(e.to_string()))?;
    let (blob_id, size) =
        encrypt_file_to_blob(mp4_path, &output_dir.join("single.blob"), file_key)?;
    Ok(VideoRendition {
        name: progressive_name(&profile.name),
        mime: "video/mp4".to_string(),
        blob_id: Some(blob_id),
        playlist_blob_id: None,
        init_blob_id: None,
        segments: Vec::new(),
        width: profile.width,
        height: profile.height,
        bitrate_bps: profile.bitrate_bps,
        size,
    })
}

/// Зашифровать файл рендишена/сегмента в `VAULTBLOB1` и записать рядом.
/// Ключ не логируется и не сериализуется; возвращается только `blob_id`.
pub fn encrypt_rendition_file(
    input: &Path,
    output: &Path,
    file_key: &[u8; 32],
) -> Result<storage_api::BlobId, RunnerError> {
    let plaintext = std::fs::read(input).map_err(|e| RunnerError::Io(e.to_string()))?;
    let nonce_prefix = social_media::generate_nonce_prefix();
    let blob = social_media::encrypt_blob(
        &plaintext,
        file_key,
        &nonce_prefix,
        social_media::DEFAULT_CHUNK_SIZE,
    )
    .map_err(|e| RunnerError::Encrypt(e.to_string()))?;
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| RunnerError::Io(e.to_string()))?;
        }
    }
    std::fs::write(output, &blob.bytes).map_err(|e| RunnerError::Io(e.to_string()))?;
    Ok(blob.blob_id)
}


/// Зашифровать файл в blob и вернуть `(blob_id, размер шифроблоба)`.
fn encrypt_file_to_blob(
    input: &Path,
    output: &Path,
    file_key: &[u8; 32],
) -> Result<(storage_api::BlobId, u64), RunnerError> {
    let plaintext = std::fs::read(input).map_err(|e| RunnerError::Io(e.to_string()))?;
    let nonce_prefix = social_media::generate_nonce_prefix();
    let blob = social_media::encrypt_blob(
        &plaintext,
        file_key,
        &nonce_prefix,
        social_media::DEFAULT_CHUNK_SIZE,
    )
    .map_err(|e| RunnerError::Encrypt(e.to_string()))?;
    if let Some(parent) = output.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| RunnerError::Io(e.to_string()))?;
        }
    }
    let size = blob.bytes.len() as u64;
    std::fs::write(output, &blob.bytes).map_err(|e| RunnerError::Io(e.to_string()))?;
    // Адрес в хранилище — SHA-256 всего файла VAULTBLOB1 (как в social-upload):
    // по нему провайдер проверяет целостность и отдаёт Range.
    let storage_id = storage_api::BlobId::from_bytes(Sha256::digest(&blob.bytes).into());
    Ok((storage_id, size))
}

fn safe_entry(name: &str) -> Result<(), RunnerError> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(RunnerError::UnsafePlaylistEntry(name.to_string()));
    }
    Ok(())
}

/// Разобрать HLS-плейлист: вернуть `(init_name, segment_names)` в порядке
/// воспроизведения. Комментарии и пустые строки пропускаются; строки-URI
/// обязаны быть простыми именами файлов (без путей/..).
fn parse_hls_playlist(text: &str) -> Result<(Option<String>, Vec<String>), RunnerError> {
    let mut init = None;
    let mut segments = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#EXT-X-MAP:") {
            if let Some(pos) = line.find("URI=\"") {
                let rest = &line[pos + 5..];
                if let Some(end) = rest.find('"') {
                    let name = &rest[..end];
                    safe_entry(name)?;
                    init = Some(name.to_string());
                }
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        safe_entry(line)?;
        segments.push(line.to_string());
    }
    if segments.is_empty() {
        return Err(RunnerError::EmptyPlaylist);
    }
    Ok((init, segments))
}

/// Зашифровать готовый HLS-каталог рендишена (`index.m3u8`, `init.mp4`,
/// `seg_*.m4s`) в blob'ы и собрать `VideoRendition` для манифеста.
///
/// Один `file_key` на рендишен: каждый сегмент — самостоятельный `VAULTBLOB1`
/// со своим nonce_prefix; порядок сегментов сохраняется из плейлиста; секрет
/// ключа не попадает в имена/ошибки/логи.
pub fn encrypt_hls_rendition(
    source_dir: &Path,
    output_dir: &Path,
    profile: &VideoProfile,
    file_key: &[u8; 32],
) -> Result<VideoRendition, RunnerError> {
    let playlist_path = source_dir.join("index.m3u8");
    if !playlist_path.is_file() {
        return Err(RunnerError::MissingPlaylist);
    }
    let playlist_text =
        std::fs::read_to_string(&playlist_path).map_err(|e| RunnerError::Io(e.to_string()))?;
    let (init_name, segment_names) = parse_hls_playlist(&playlist_text)?;
    let init_name = init_name.ok_or(RunnerError::MissingInit)?;
    let init_path = source_dir.join(&init_name);
    if !init_path.is_file() {
        return Err(RunnerError::MissingInit);
    }
    std::fs::create_dir_all(output_dir).map_err(|e| RunnerError::Io(e.to_string()))?;

    let mut total_size = 0u64;
    let (playlist_blob_id, playlist_size) = encrypt_file_to_blob(
        &playlist_path,
        &output_dir.join("playlist.blob"),
        file_key,
    )?;
    total_size = total_size.saturating_add(playlist_size);

    let (init_blob_id, init_size) =
        encrypt_file_to_blob(&init_path, &output_dir.join("init.blob"), file_key)?;
    total_size = total_size.saturating_add(init_size);

    let mut segments = Vec::with_capacity(segment_names.len());
    for (idx, name) in segment_names.iter().enumerate() {
        let segment_path = source_dir.join(name);
        if !segment_path.is_file() {
            return Err(RunnerError::MissingSegment(name.clone()));
        }
        let blob_path = output_dir.join(format!("seg_{idx:05}.blob"));
        let (blob_id, size) = encrypt_file_to_blob(&segment_path, &blob_path, file_key)?;
        total_size = total_size.saturating_add(size);
        segments.push(VideoSegment {
            blob_id,
            size,
        });
    }

    Ok(VideoRendition {
        name: profile.name.clone(),
        mime: "video/mp4".to_string(),
        blob_id: None,
        playlist_blob_id: Some(playlist_blob_id),
        init_blob_id: Some(init_blob_id),
        segments,
        width: profile.width,
        height: profile.height,
        bitrate_bps: profile.bitrate_bps,
        size: total_size,
    })
}
