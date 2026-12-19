//! Vault Sfera — сквозной конвейер видео (ADR-013, Phase 3).
//!
//! Связывает уже проверенные части: `video-runner` читает метаданные и
//! исполняет ffmpeg, `video-transcode` решает лестницу, `video-runner::
//! encrypt_hls_rendition` шифрует сегменты, `video-manifest` подписывает
//! манифест. Здесь нет ни решений о правах, ни доступа к ключам из UI:
//! конвейер получает seed владельца и ключ файла от вызывающей стороны.

use std::path::{Path, PathBuf};

use video_manifest::{compose, manifest_id, ManifestError, SignedManifest};
use video_runner::{
    encrypt_hls_rendition, encrypt_single_rendition, probe_file, progressive_name, run_ffmpeg,
    run_plan, video_mp4_args, RunnerError,
};
use video_transcode::{plan_transcode, PlanError, SourceMedia, TranscodeOptions, TranscodePlan};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PipelineError {
    Runner(RunnerError),
    Plan(PlanError),
    Manifest(ManifestError),
    AudioOnlyUnsupported,
    EmptyRenditions,
}

impl std::fmt::Display for PipelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Runner(e) => write!(f, "runner: {e}"),
            Self::Plan(e) => write!(f, "plan: {e}"),
            Self::Manifest(e) => write!(f, "manifest: {e}"),
            Self::AudioOnlyUnsupported => {
                f.write_str("audio-only pipeline is not supported by video manifest yet")
            }
            Self::EmptyRenditions => f.write_str("pipeline produced no renditions"),
        }
    }
}

impl std::error::Error for PipelineError {}

impl From<RunnerError> for PipelineError {
    fn from(e: RunnerError) -> Self {
        Self::Runner(e)
    }
}

impl From<PlanError> for PipelineError {
    fn from(e: PlanError) -> Self {
        Self::Plan(e)
    }
}

impl From<ManifestError> for PipelineError {
    fn from(e: ManifestError) -> Self {
        Self::Manifest(e)
    }
}

/// Входные метаданные конвейера. `ts` — время публикации; `title`/
/// `description` уйдут в подписанный манифест как есть.
pub struct ProduceRequest<'a> {
    pub input: &'a Path,
    pub work_dir: &'a Path,
    pub file_key: &'a [u8; 32],
    pub seed_hex: &'a str,
    pub title: &'a str,
    pub description: &'a str,
    pub policy_hash: &'a str,
    pub ts: u64,
    pub options: &'a TranscodeOptions,
}

/// Результат конвейера: подписанный манифест и путь к зашифрованным блокам.
#[derive(Clone, Debug)]
pub struct ProducedVideo {
    pub manifest: SignedManifest,
    pub video_id: String,
    pub source: SourceMedia,
    pub plan: TranscodePlan,
    pub encrypted_dir: PathBuf,
}

/// Полный проход: probe → plan → ffmpeg (HLS) → encrypt (HLS blobs) → sign
/// manifest. В `work_dir` создаются `hls/<rendition>/` и `enc/<rendition>/`.
pub fn produce_video(
    ffmpeg: &str,
    ffprobe: &str,
    req: &ProduceRequest<'_>,
) -> Result<ProducedVideo, PipelineError> {
    produce_internal(ffmpeg, ffprobe, req, false)
}

/// Полный проход + дополнительный прогрессивный MP4 (`<профиль>-mp4`, один
/// `blob_id`): его играет обычный `<video>` через Range, без HLS-плеера.
pub fn produce_video_with_progressive(
    ffmpeg: &str,
    ffprobe: &str,
    req: &ProduceRequest<'_>,
) -> Result<ProducedVideo, PipelineError> {
    produce_internal(ffmpeg, ffprobe, req, true)
}

fn produce_internal(
    ffmpeg: &str,
    ffprobe: &str,
    req: &ProduceRequest<'_>,
    progressive: bool,
) -> Result<ProducedVideo, PipelineError> {
    let source = probe_file(ffprobe, req.input)?;
    let plan = plan_transcode(&source, req.options)?;
    if plan.video.is_empty() {
        return Err(PipelineError::AudioOnlyUnsupported);
    }

    let hls_root = req.work_dir.join("hls");
    let enc_root = req.work_dir.join("enc");
    run_plan(ffmpeg, req.input, &hls_root, &plan)?;

    let mut renditions = Vec::with_capacity(plan.video.len());
    for profile in &plan.video {
        let src_dir = hls_root.join(&profile.name);
        let out_dir = enc_root.join(&profile.name);
        let rendition = encrypt_hls_rendition(&src_dir, &out_dir, profile, req.file_key)?;
        renditions.push(rendition);
    }
    if progressive {
        let profile = plan
            .video
            .last()
            .cloned()
            .ok_or(PipelineError::EmptyRenditions)?;
        let mp4_dir = req.work_dir.join("mp4");
        std::fs::create_dir_all(&mp4_dir)
            .map_err(|e| PipelineError::Runner(RunnerError::Io(e.to_string())))?;
        let name = progressive_name(&profile.name);
        let mp4_path = mp4_dir.join(format!("{name}.mp4"));
        let args = video_mp4_args(req.input, &mp4_path, &profile)
            .map_err(PipelineError::Runner)?;
        run_ffmpeg(ffmpeg, &args).map_err(PipelineError::Runner)?;
        let out_dir = enc_root.join(&name);
        let rendition = encrypt_single_rendition(&mp4_path, &out_dir, &profile, req.file_key)
            .map_err(PipelineError::Runner)?;
        renditions.push(rendition);
    }
    if renditions.is_empty() {
        return Err(PipelineError::EmptyRenditions);
    }

    let (width, height) = source.display_dimensions();
    let signed = compose(
        req.seed_hex,
        req.ts,
        req.title,
        req.description,
        source.duration_ms,
        width,
        height,
        renditions,
        None,
        None,
        Vec::new(),
        Vec::new(),
        req.policy_hash,
    )?;
    let video_id = manifest_id(&signed.manifest)?;

    Ok(ProducedVideo {
        manifest: signed,
        video_id,
        source,
        plan,
        encrypted_dir: enc_root,
    })
}
