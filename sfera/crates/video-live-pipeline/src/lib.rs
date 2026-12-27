//! Vault Sfera — локальный конвейер эфира (план `docs/design/video-streaming.md`,
//! этап L2).
//!
//! `video-live-pipeline` — «ведущий» на десктопе без сети и UI:
//! 1) `ffmpeg` нарезает источник (`testsrc`/файл/камера) на fMP4-сегменты по
//!    `segment_ms` (`ffmpeg`);
//! 2) плейлист разбирается в упорядоченный список сегментов (`playlist`);
//! 3) каждый сегмент шифруется контейнером `VAULTLIVE1` ключом эпохи через
//!    `video-live` и атомарно пишется в каталог (`sealing`);
//! 4) локальная запись эфира (`recording`) собирает playable fMP4
//!    (init + медиасегменты) для последующей публикации в VOD существующим путём.
//!
//! Крейт не зависит от VOD-крейтов и комнат: только `video-live` (свои типы
//! эфира), `serde` и стандартная библиотека. Так правка эфира не трогает VOD,
//! а правка VOD не ломает эфир (границу проверяет
//! `scripts/video-live-boundary-check.mjs`).

pub mod ffmpeg;
pub mod playlist;
pub mod recording;
pub mod sealing;

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub use ffmpeg::{gop_frames, run_segmenter, segmenter_ffmpeg_args, LiveSource, SegmenterConfig};
pub use playlist::{
    collect_raw_segments, parse_playlist, segment_index_from_name, Playlist, PlaylistSegment,
    RawSegments,
};
pub use recording::{assemble_recording, LocalRecorder, RecordingStats};
pub use sealing::{
    media_blob_name, open_init, seal_init_at, seal_media_at, write_index, BlobRef, LiveIndex,
    SealedSegmentIndex,
};

pub const LIVE_INDEX_VERSION: u8 = 1;
pub const PLAYLIST_NAME: &str = "live.m3u8";
pub const INIT_NAME: &str = "init.mp4";
pub const INIT_BLOB_NAME: &str = "init.blob";
pub const INDEX_NAME: &str = "index.json";
pub const RECORDING_NAME: &str = "recording.mp4";
pub const SEGMENT_FLAG_MEDIA: u16 = 0;
pub const SEGMENT_FLAG_INIT: u16 = 0x0001;
pub const INIT_SEQ: u64 = 0;
pub const INIT_EPOCH: u32 = 0;
pub const DEFAULT_AUDIO_FREQ_HZ: u32 = 440;
pub const MIN_CAPTURE_FPS: u32 = 1;
pub const MAX_CAPTURE_FPS: u32 = 120;
pub const MAX_CAPTURE_DURATION_MS: u64 = 12 * 60 * 60 * 1000;
pub const MAX_BITRATE_BPS: u32 = 20_000_000;
/// Потолок локальной записи эфира (4 ГиБ): защита от тихой перезаписи диска.
pub const MAX_RECORDING_BYTES: u64 = 4 * 1024 * 1024 * 1024;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_tmp_id() -> u64 {
    TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
}

// ─────────────────────────── ошибки ───────────────────────────

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PipelineError {
    Live(video_live::LiveError),
    BadSegmentMs(u32),
    BadDimensions(u32, u32),
    BadFps(u32),
    BadGopAlignment { fps: u32, segment_ms: u32 },
    BadDuration(u64),
    BadBitrate(u32),
    BadSourceSpec(String),
    BadOutputDir,
    BadPlaylist(String),
    PlaylistNotEnded,
    MissingInit(String),
    MissingSegment(String),
    DuplicateSegment(String),
    EmptySegment(String),
    EmptyInit,
    EmptyPlaintext(u64),
    SegmentTooLarge { name: String, size: usize },
    DuplicateInit,
    BadInitHeader,
    BadSeq { expected: u64, got: u64 },
    EmptyRecording,
    RecordingTooLarge,
    FfmpegSpawn(String),
    FfmpegFailed { code: Option<i32>, stderr: String },
    Io(String),
}

impl std::fmt::Display for PipelineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Live(e) => write!(f, "live: {e}"),
            Self::BadSegmentMs(v) => write!(f, "segment_ms {v} out of range"),
            Self::BadDimensions(w, h) => write!(f, "bad frame size {w}x{h}"),
            Self::BadFps(v) => write!(f, "fps {v} out of range"),
            Self::BadGopAlignment { fps, segment_ms } => write!(
                f,
                "fps {fps} and segment_ms {segment_ms} do not meet on a keyframe boundary"
            ),
            Self::BadDuration(v) => write!(f, "duration_ms {v} out of range"),
            Self::BadBitrate(v) => write!(f, "bitrate {v} bps out of range"),
            Self::BadSourceSpec(m) => write!(f, "bad source: {m}"),
            Self::BadOutputDir => f.write_str("output directory must not be empty"),
            Self::BadPlaylist(m) => write!(f, "bad playlist: {m}"),
            Self::PlaylistNotEnded => f.write_str("playlist has no #EXT-X-ENDLIST"),
            Self::MissingInit(n) => write!(f, "init segment not found: {n}"),
            Self::MissingSegment(n) => write!(f, "segment not found: {n}"),
            Self::DuplicateSegment(n) => write!(f, "duplicate segment in playlist: {n}"),
            Self::EmptySegment(n) => write!(f, "segment is empty: {n}"),
            Self::EmptyInit => f.write_str("init segment is empty"),
            Self::EmptyPlaintext(seq) => write!(f, "segment {seq} plaintext is empty"),
            Self::SegmentTooLarge { name, size } => {
                write!(f, "segment {name} is {size} bytes, larger than the limit")
            }
            Self::DuplicateInit => f.write_str("init segment is already sealed"),
            Self::BadInitHeader => f.write_str("init blob has wrong header flags/seq/epoch"),
            Self::BadSeq { expected, got } => {
                write!(f, "segment seq {got} is not the expected {expected}")
            }
            Self::EmptyRecording => f.write_str("recording has no media segments"),
            Self::RecordingTooLarge => f.write_str("recording exceeds the size limit"),
            Self::FfmpegSpawn(m) => write!(f, "failed to start ffmpeg: {m}"),
            Self::FfmpegFailed { code, stderr } => {
                write!(f, "ffmpeg failed (code {code:?}): {stderr}")
            }
            Self::Io(m) => write!(f, "io: {m}"),
        }
    }
}

impl std::error::Error for PipelineError {}

impl From<video_live::LiveError> for PipelineError {
    fn from(e: video_live::LiveError) -> Self {
        Self::Live(e)
    }
}

impl From<std::io::Error> for PipelineError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

// ─────────────────────────── приватные файлы и каталоги ───────────────────────────

/// Создать каталог (если нужно) и сделать его приватным (`0700` на Unix).
pub fn ensure_private_dir(path: &Path) -> Result<(), PipelineError> {
    std::fs::create_dir_all(path)
        .map_err(|e| PipelineError::Io(format!("{}: {e}", path.display())))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| PipelineError::Io(format!("{}: {e}", path.display())))?;
    }
    Ok(())
}

/// Создать временный файл рядом с целевым (`create_new`, `0600` на Unix).
pub(crate) fn create_private_temp(path: &Path) -> Result<(PathBuf, File), PipelineError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    ensure_private_dir(parent)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let tmp = parent.join(format!(
        ".{name}.tmp-{}-{}",
        std::process::id(),
        next_tmp_id()
    ));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts
        .open(&tmp)
        .map_err(|e| PipelineError::Io(format!("{}: {e}", tmp.display())))?;
    Ok((tmp, file))
}

/// Атомарно записать файл: временный файл `0600` → `sync_all` → `rename`.
/// При любой ошибке временный файл удаляется, целевой не остаётся частичным.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), PipelineError> {
    let (tmp, mut file) = create_private_temp(path)?;
    let res = (|| -> std::io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    drop(file);
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(PipelineError::Io(format!("{}: {e}", tmp.display())));
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(PipelineError::Io(format!("{}: {e}", path.display())));
    }
    Ok(())
}

// ─────────────────────────── loopback-эфир целиком ───────────────────────────

/// Параметры локального (loopback) эфира: подписанный манифест строит
/// `video-live`, сюда приходят только данные владельца и каталог сегментов.
pub struct LoopbackConfig<'a> {
    pub seed_hex: &'a str,
    pub root_key: [u8; video_live::ROOT_KEY_LEN],
    pub title: &'a str,
    pub ts: u64,
    pub segment_ms: u32,
    pub epoch_segments: u32,
    pub policy: video_live::LivePolicy,
    pub rendition: video_live::LiveRendition,
    pub recording: bool,
    pub relay_store_id: &'a str,
    pub out_dir: &'a Path,
}

/// Движок локального эфира: манифест → init-блоб → медиасегменты → индекс.
/// Ключ эпохи для каждого `seq` выводится из `root_key`; `seq` идёт строго
/// `0,1,2,…` через автомат `video-live::LiveSession`.
#[derive(Debug)]
pub struct LoopbackLive {
    signed: video_live::SignedLiveManifest,
    live_id: String,
    root_key: [u8; video_live::ROOT_KEY_LEN],
    segment_ms: u32,
    epoch_segments: u32,
    session: video_live::LiveSession,
    out_dir: PathBuf,
    init: Option<BlobRef>,
    segments: Vec<SealedSegmentIndex>,
    next_seq: u64,
}

impl LoopbackLive {
    pub fn start(cfg: LoopbackConfig<'_>) -> Result<Self, PipelineError> {
        if cfg.segment_ms < video_live::MIN_SEGMENT_MS
            || cfg.segment_ms > video_live::MAX_SEGMENT_MS
        {
            return Err(PipelineError::BadSegmentMs(cfg.segment_ms));
        }
        if cfg.epoch_segments == 0 || cfg.epoch_segments > video_live::MAX_EPOCH_SEGMENTS {
            return Err(PipelineError::Live(
                video_live::LiveError::BadEpochSegments(cfg.epoch_segments),
            ));
        }
        let signed = video_live::compose_manifest(
            cfg.seed_hex,
            cfg.ts,
            cfg.title,
            cfg.segment_ms,
            cfg.epoch_segments,
            cfg.policy,
            vec![cfg.rendition],
            cfg.recording,
            cfg.relay_store_id,
        )?;
        if !video_live::verify_manifest(&signed) {
            return Err(PipelineError::Live(video_live::LiveError::Sign(
                "manifest signature check failed".into(),
            )));
        }
        let live_id = video_live::live_id(&signed.manifest)?;
        let mut session = video_live::LiveSession::new();
        session.start(cfg.ts)?;
        ensure_private_dir(cfg.out_dir)?;
        Ok(Self {
            signed,
            live_id,
            root_key: cfg.root_key,
            segment_ms: cfg.segment_ms,
            epoch_segments: cfg.epoch_segments,
            session,
            out_dir: cfg.out_dir.to_path_buf(),
            init: None,
            segments: Vec::new(),
            next_seq: 0,
        })
    }

    fn spec(&self) -> sealing::SealSpec<'_> {
        sealing::SealSpec {
            live_id: &self.live_id,
            root_key: &self.root_key,
            segment_ms: self.segment_ms,
            epoch_segments: self.epoch_segments,
        }
    }

    /// Зашифровать init-сегмент (epoch 0, флаг `INIT`) и записать `init.blob`.
    pub fn seal_init(&mut self, plaintext: &[u8]) -> Result<BlobRef, PipelineError> {
        if self.init.is_some() {
            return Err(PipelineError::DuplicateInit);
        }
        let (blob, container) = self.spec().seal_init(plaintext)?;
        write_atomic(&self.out_dir.join(INIT_BLOB_NAME), &container)?;
        self.init = Some(blob.clone());
        Ok(blob)
    }

    /// Зашифровать очередной медиасегмент и записать `seg_<seq>.blob`.
    /// Сначала шифрование (проверяет данные), потом автомат (проверяет
    /// состояние/время/монотонность), потом атомарная запись.
    pub fn publish(
        &mut self,
        plaintext: &[u8],
        now: u64,
    ) -> Result<SealedSegmentIndex, PipelineError> {
        let seq = self.next_seq;
        let (entry, container) = self.spec().seal_media(seq, plaintext)?;
        self.session.publish(seq, now)?;
        write_atomic(&self.out_dir.join(&entry.blob.file), &container)?;
        self.segments.push(entry.clone());
        self.next_seq += 1;
        Ok(entry)
    }

    /// Завершить эфир и записать `index.json` (0600): init-блоб + сегменты.
    pub fn end(&mut self, now: u64) -> Result<LiveIndex, PipelineError> {
        let init = self
            .init
            .clone()
            .ok_or_else(|| PipelineError::MissingInit(INIT_BLOB_NAME.to_string()))?;
        self.session.end(now)?;
        let index = LiveIndex {
            v: LIVE_INDEX_VERSION,
            live_id: self.live_id.clone(),
            segment_ms: self.segment_ms,
            epoch_segments: self.epoch_segments,
            init,
            segments: self.segments.clone(),
        };
        write_index(&self.out_dir, &index)?;
        Ok(index)
    }

    pub fn live_id(&self) -> &str {
        &self.live_id
    }

    pub fn signed_manifest(&self) -> &video_live::SignedLiveManifest {
        &self.signed
    }

    pub fn session(&self) -> &video_live::LiveSession {
        &self.session
    }

    pub fn out_dir(&self) -> &Path {
        &self.out_dir
    }

    pub fn init(&self) -> Option<&BlobRef> {
        self.init.as_ref()
    }

    pub fn segments(&self) -> &[SealedSegmentIndex] {
        &self.segments
    }

    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }
}
