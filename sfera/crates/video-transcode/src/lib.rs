//! Vault Sfera — чистый план транскодирования видео (ADR-013, Phase 3).
//!
//! Никакого FFmpeg и ввода-вывода: только детерминированное решение, какие
//! рендишены получатся из исходника. Исполнитель (локальный runner или
//! доверенный транскодер) получает уже готовый план и не выбирает размеры,
//! битрейты или число профилей сам.

use serde::{Deserialize, Serialize};

pub const PLAN_VERSION: u8 = 1;
pub const DEFAULT_MAX_SHORT_SIDE: u32 = 2160;
pub const DEFAULT_MAX_BITRATE_BPS: u32 = 16_000_000;
pub const DEFAULT_SEGMENT_MS: u32 = 4_000;
pub const DEFAULT_AUDIO_BITRATE_BPS: u32 = 128_000;

/// Стандартная лестница: короткая сторона (p) → видеобитрейт (bps).
/// Отсортирована по возрастанию; менять состав без мажорной версии плана
/// нельзя — он входит в контракт с плеером/манифестом.
pub const LADDER: &[(u32, u32)] = &[
    (240, 300_000),
    (360, 600_000),
    (480, 1_000_000),
    (720, 2_500_000),
    (1080, 4_500_000),
    (1440, 8_000_000),
    (2160, 16_000_000),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoCodec {
    H264,
    H265,
    Av1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioCodec {
    Aac,
    Opus,
}

/// Исходник, как его прочитал ffprobe/парсер на устройстве владельца.
/// `rotation_deg` — метаданные поворота телефона (0/90/180/270); план
/// применяет их к эффективным размерам, чтобы вертикальное видео не стало
/// горизонтальным. `width=height=0, has_audio=true` — только аудио.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceMedia {
    pub width: u32,
    pub height: u32,
    pub duration_ms: u64,
    pub has_audio: bool,
    #[serde(default)]
    pub rotation_deg: u16,
}

impl SourceMedia {
    pub fn new(width: u32, height: u32, duration_ms: u64, has_audio: bool) -> Self {
        Self {
            width,
            height,
            duration_ms,
            has_audio,
            rotation_deg: 0,
        }
    }

    pub fn audio_only(duration_ms: u64) -> Self {
        Self {
            width: 0,
            height: 0,
            duration_ms,
            has_audio: true,
            rotation_deg: 0,
        }
    }

    /// Размеры после применения поворота.
    pub fn display_dimensions(&self) -> (u32, u32) {
        if self.rotation_deg == 90 || self.rotation_deg == 270 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
}

/// Набор решений владельца/плеера о транскоде.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscodeOptions {
    /// Максимальная короткая сторона любого рендишена (защита от 4K/8K на
    /// телефоне). Дополнительно план не делает апскейл исходника.
    pub max_short_side: u32,
    /// Потолок видеобитрейта для всех рендишенов.
    pub max_bitrate_bps: u32,
    /// Длительность сегмента HLS/CMAF; ключевые кадры ставятся на границы.
    pub segment_duration_ms: u32,
    pub video_codec: VideoCodec,
    pub audio_codec: AudioCodec,
    pub audio_bitrate_bps: u32,
}

impl Default for TranscodeOptions {
    fn default() -> Self {
        Self {
            max_short_side: DEFAULT_MAX_SHORT_SIDE,
            max_bitrate_bps: DEFAULT_MAX_BITRATE_BPS,
            segment_duration_ms: DEFAULT_SEGMENT_MS,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            audio_bitrate_bps: DEFAULT_AUDIO_BITRATE_BPS,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioSettings {
    pub codec: AudioCodec,
    pub bitrate_bps: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoProfile {
    /// Имя рендишена: `240p`, `360p`, …, либо `source` для очень маленького
    /// исходника, который не попадает в стандартную лестницу.
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub codec: VideoCodec,
    pub bitrate_bps: u32,
    /// Звук в этом рендишене; `None` — у исходника нет звука.
    #[serde(default)]
    pub audio: Option<AudioSettings>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioProfile {
    pub name: String,
    pub codec: AudioCodec,
    pub bitrate_bps: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscodePlan {
    pub v: u8,
    pub source: SourceMedia,
    /// Пустой список для аудио-только исходника.
    #[serde(default)]
    pub video: Vec<VideoProfile>,
    /// Заполнено только для аудио-только исходника.
    #[serde(default)]
    pub audio_only: Option<AudioProfile>,
    pub segment_duration_ms: u32,
    /// Означает, что единственный профиль — исходный размер (апскейл запрещён).
    pub uses_source_size: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    ZeroDuration,
    ZeroDimensions,
    InvalidRotation(u16),
    AudioOnlyWithoutAudio,
    NoSmallSide,
    ZeroMaxShortSide,
    ZeroMaxBitrate,
    ZeroSegment,
    ZeroAudioBitrate,
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ZeroDuration => f.write_str("duration must be > 0"),
            Self::ZeroDimensions => f.write_str("exactly one of width/height is zero"),
            Self::InvalidRotation(r) => write!(f, "rotation must be 0/90/180/270, got {r}"),
            Self::AudioOnlyWithoutAudio => f.write_str("zero-size source has no audio"),
            Self::NoSmallSide => f.write_str("video source has no positive short side"),
            Self::ZeroMaxShortSide => f.write_str("max_short_side must be > 0"),
            Self::ZeroMaxBitrate => f.write_str("max_bitrate_bps must be > 0"),
            Self::ZeroSegment => f.write_str("segment_duration_ms must be > 0"),
            Self::ZeroAudioBitrate => f.write_str("audio_bitrate_bps must be > 0"),
        }
    }
}

impl std::error::Error for PlanError {}

/// Чётное положительное измерение: кодеки/масштабирование требуют чётных
/// сторон, иначе некоторые Android-декодеры отказываются играть поток.
fn even_round(value: f64) -> u32 {
    let rounded = value.round() as u32;
    let at_least_two = rounded.max(2);
    if at_least_two % 2 == 0 {
        at_least_two
    } else {
        at_least_two + 1
    }
}

/// Размеры рендишена, сохраняющие пропорции исходника. `short_side` — целевая
/// короткая сторона; ориентация (портрет/ландшафт) сохраняется.
fn scaled_dimensions(eff_w: u32, eff_h: u32, short_side: u32) -> (u32, u32) {
    if eff_w >= eff_h {
        let w = even_round(eff_w as f64 * short_side as f64 / eff_h as f64);
        (w.max(2), short_side.max(2))
    } else {
        let h = even_round(eff_h as f64 * short_side as f64 / eff_w as f64);
        (short_side.max(2), h.max(2))
    }
}

/// Построить детерминированный план транскодирования.
pub fn plan_transcode(
    source: &SourceMedia,
    options: &TranscodeOptions,
) -> Result<TranscodePlan, PlanError> {
    if source.duration_ms == 0 {
        return Err(PlanError::ZeroDuration);
    }
    if !matches!(source.rotation_deg, 0 | 90 | 180 | 270) {
        return Err(PlanError::InvalidRotation(source.rotation_deg));
    }
    if options.max_short_side == 0 {
        return Err(PlanError::ZeroMaxShortSide);
    }
    if options.max_bitrate_bps == 0 {
        return Err(PlanError::ZeroMaxBitrate);
    }
    if options.segment_duration_ms == 0 {
        return Err(PlanError::ZeroSegment);
    }
    if options.audio_bitrate_bps == 0 {
        return Err(PlanError::ZeroAudioBitrate);
    }

    // Аудио-только: обе стороны нулевые и звук есть.
    if source.width == 0 && source.height == 0 {
        if !source.has_audio {
            return Err(PlanError::AudioOnlyWithoutAudio);
        }
        return Ok(TranscodePlan {
            v: PLAN_VERSION,
            source: source.clone(),
            video: Vec::new(),
            audio_only: Some(AudioProfile {
                name: "audio".to_string(),
                codec: options.audio_codec,
                bitrate_bps: options.audio_bitrate_bps,
            }),
            segment_duration_ms: options.segment_duration_ms,
            uses_source_size: false,
        });
    }
    // Одна сторона нулевая при непустой другой — битый исходник.
    if source.width == 0 || source.height == 0 {
        return Err(PlanError::ZeroDimensions);
    }

    let (eff_w, eff_h) = source.display_dimensions();
    let short_side = eff_w.min(eff_h);
    if short_side == 0 {
        return Err(PlanError::NoSmallSide);
    }
    let max_target = short_side.min(options.max_short_side);

    let audio = if source.has_audio {
        Some(AudioSettings {
            codec: options.audio_codec,
            bitrate_bps: options.audio_bitrate_bps,
        })
    } else {
        None
    };

    let mut video = Vec::new();
    let mut uses_source_size = false;
    for &(rung, rung_bitrate) in LADDER {
        if rung > max_target {
            continue;
        }
        let (width, height) = scaled_dimensions(eff_w, eff_h, rung);
        video.push(VideoProfile {
            name: format!("{rung}p"),
            width,
            height,
            codec: options.video_codec,
            bitrate_bps: rung_bitrate.min(options.max_bitrate_bps),
            audio,
        });
    }

    // Исходник меньше нижней ступени (например, 320×180): не апскейлим,
    // отдаём один рендишен исходного размера с минимальным битрейтом лестницы.
    if video.is_empty() {
        let width = even_round(eff_w as f64);
        let height = even_round(eff_h as f64);
        let fallback_bitrate = LADDER[0].1.min(options.max_bitrate_bps);
        video.push(VideoProfile {
            name: "source".to_string(),
            width,
            height,
            codec: options.video_codec,
            bitrate_bps: fallback_bitrate,
            audio,
        });
        uses_source_size = true;
    }

    Ok(TranscodePlan {
        v: PLAN_VERSION,
        source: source.clone(),
        video,
        audio_only: None,
        segment_duration_ms: options.segment_duration_ms,
        uses_source_size,
    })
}
