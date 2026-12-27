//! Шифрование сегментов эфира контейнером `VAULTLIVE1` и индекс эфира.
//!
//! Ключ эпохи выводит `video-live` (`K_e = HKDF(root_key, live_id, epoch)`);
//! init-сегмент шифруется ключом эпохи 0 с флагом `SEGMENT_FLAG_INIT`, каждый
//! медиасегмент — ключом своей эпохи (`seq / epoch_segments`) с флагом 0.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    write_atomic, PipelineError, INDEX_NAME, INIT_BLOB_NAME, INIT_EPOCH, INIT_SEQ,
    LIVE_INDEX_VERSION, SEGMENT_FLAG_INIT, SEGMENT_FLAG_MEDIA,
};

/// Ссылка на зашифрованный блоб: адрес (SHA-256 контейнера), размеры и имя файла.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobRef {
    pub blob_id: String,
    /// Размер контейнера `VAULTLIVE1` в байтах.
    pub size: u64,
    /// Размер открытого сегмента в байтах.
    pub plain_size: u64,
    pub file: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedSegmentIndex {
    pub seq: u64,
    pub epoch: u32,
    pub blob: BlobRef,
}

/// Индекс завершённого локального эфира (`index.json`, 0600).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveIndex {
    pub v: u8,
    pub live_id: String,
    pub segment_ms: u32,
    pub epoch_segments: u32,
    pub init: BlobRef,
    pub segments: Vec<SealedSegmentIndex>,
}

/// Имя файла зашифрованного медиасегмента: `seg_<seq:05>.blob`.
pub fn media_blob_name(seq: u64) -> String {
    format!("seg_{seq:05}.blob")
}

pub(crate) struct SealSpec<'a> {
    pub live_id: &'a str,
    pub root_key: &'a [u8; video_live::ROOT_KEY_LEN],
    pub segment_ms: u32,
    pub epoch_segments: u32,
}

impl SealSpec<'_> {
    pub fn validate(&self) -> Result<(), PipelineError> {
        if self.live_id.trim().is_empty() {
            return Err(PipelineError::Live(video_live::LiveError::EmptyLiveId));
        }
        if self.segment_ms < video_live::MIN_SEGMENT_MS
            || self.segment_ms > video_live::MAX_SEGMENT_MS
        {
            return Err(PipelineError::BadSegmentMs(self.segment_ms));
        }
        if self.epoch_segments == 0 || self.epoch_segments > video_live::MAX_EPOCH_SEGMENTS {
            return Err(PipelineError::Live(
                video_live::LiveError::BadEpochSegments(self.epoch_segments),
            ));
        }
        Ok(())
    }

    pub fn epoch_for(&self, seq: u64) -> Result<u32, PipelineError> {
        Ok(video_live::epoch_for_seq(seq, self.epoch_segments)?)
    }

    fn seal_plaintext(
        &self,
        seq: u64,
        epoch: u32,
        flags: u16,
        plaintext: &[u8],
        name: &str,
    ) -> Result<(BlobRef, Vec<u8>), PipelineError> {
        if plaintext.is_empty() {
            return Err(PipelineError::EmptyPlaintext(seq));
        }
        if plaintext.len() > video_live::MAX_SEGMENT_BYTES {
            return Err(PipelineError::SegmentTooLarge {
                name: name.to_string(),
                size: plaintext.len(),
            });
        }
        let key = video_live::derive_epoch_key(self.root_key, self.live_id, epoch);
        let nonce = video_live::fresh_segment_nonce();
        let container =
            video_live::seal_segment(self.live_id, &key, epoch, seq, flags, plaintext, &nonce)?;
        let blob = BlobRef {
            blob_id: video_live::segment_blob_id(&container),
            size: container.len() as u64,
            plain_size: plaintext.len() as u64,
            file: name.to_string(),
        };
        Ok((blob, container))
    }

    pub fn seal_init(&self, plaintext: &[u8]) -> Result<(BlobRef, Vec<u8>), PipelineError> {
        self.validate()?;
        self.seal_plaintext(
            INIT_SEQ,
            INIT_EPOCH,
            SEGMENT_FLAG_INIT,
            plaintext,
            INIT_BLOB_NAME,
        )
    }

    pub fn seal_media(
        &self,
        seq: u64,
        plaintext: &[u8],
    ) -> Result<(SealedSegmentIndex, Vec<u8>), PipelineError> {
        self.validate()?;
        let epoch = self.epoch_for(seq)?;
        let name = media_blob_name(seq);
        let (blob, container) =
            self.seal_plaintext(seq, epoch, SEGMENT_FLAG_MEDIA, plaintext, &name)?;
        Ok((SealedSegmentIndex { seq, epoch, blob }, container))
    }
}

/// Зашифровать init-сегмент для уже подписанного эфира (`root_key`, `live_id`,
/// `segment_ms`, `epoch_segments` из манифеста): чистая функция для FFI-публикатора.
pub fn seal_init_at(
    root_key: &[u8; video_live::ROOT_KEY_LEN],
    live_id: &str,
    segment_ms: u32,
    epoch_segments: u32,
    plaintext: &[u8],
) -> Result<(BlobRef, Vec<u8>), PipelineError> {
    let spec = SealSpec {
        live_id,
        root_key,
        segment_ms,
        epoch_segments,
    };
    spec.seal_init(plaintext)
}

/// Зашифровать медиасегмент `seq` для уже подписанного эфира: чистая функция
/// для FFI-публикатора (та же семантика, что у `LoopbackLive::publish`).
pub fn seal_media_at(
    root_key: &[u8; video_live::ROOT_KEY_LEN],
    live_id: &str,
    segment_ms: u32,
    epoch_segments: u32,
    seq: u64,
    plaintext: &[u8],
) -> Result<(SealedSegmentIndex, Vec<u8>), PipelineError> {
    let spec = SealSpec {
        live_id,
        root_key,
        segment_ms,
        epoch_segments,
    };
    spec.seal_media(seq, plaintext)
}

/// Расшифровать init-блоб и проверить его заголовок (флаг init, seq/epoch 0):
/// AAD контейнера не покрывает `flags`, поэтому форма проверяется здесь.
pub fn open_init(
    root_key: &[u8; video_live::ROOT_KEY_LEN],
    live_id: &str,
    container: &[u8],
) -> Result<Vec<u8>, PipelineError> {
    let key = video_live::derive_epoch_key(root_key, live_id, INIT_EPOCH);
    let (header, plain) = video_live::open_segment(live_id, &key, container)?;
    if header.seq != INIT_SEQ || header.epoch != INIT_EPOCH || header.flags != SEGMENT_FLAG_INIT {
        return Err(PipelineError::BadInitHeader);
    }
    Ok(plain)
}

/// Записать `index.json` в каталог сегментов (атомарно, 0600).
pub fn write_index(dir: &Path, index: &LiveIndex) -> Result<PathBuf, PipelineError> {
    if index.v != LIVE_INDEX_VERSION {
        return Err(PipelineError::Io(format!(
            "unsupported index version {}",
            index.v
        )));
    }
    let path = dir.join(INDEX_NAME);
    let bytes = serde_json::to_vec_pretty(index)
        .map_err(|e| PipelineError::Io(format!("{INDEX_NAME}: {e}")))?;
    write_atomic(&path, &bytes)?;
    Ok(path)
}
