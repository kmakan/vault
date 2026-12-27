//! Локальная запись эфира для последующей публикации в VOD.
//!
//! Запись — это playable fragmented MP4: init-сегмент (ftyp+moov) и затем
//! медиасегменты в строгом порядке `seq = 0,1,2,…`. Сервер запись не хранит
//! и не делает; файл пишется у ведущего атомарно (`0600`).

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::{create_private_temp, PipelineError, MAX_RECORDING_BYTES};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordingStats {
    pub path: PathBuf,
    pub bytes: u64,
    pub segments: usize,
}

/// Инкрементальная локальная запись: `begin` пишет init, `append` добавляет
/// сегменты строго по порядку, `finish` публикует файл атомарным `rename`.
/// Незавершённая запись удаляет временный файл в `Drop`.
#[derive(Debug)]
pub struct LocalRecorder {
    tmp: PathBuf,
    final_path: PathBuf,
    file: Option<File>,
    next_seq: u64,
    bytes: u64,
    segments: usize,
    done: bool,
}

impl LocalRecorder {
    pub fn begin(out_path: &Path, init: &[u8]) -> Result<Self, PipelineError> {
        if out_path.as_os_str().is_empty() {
            return Err(PipelineError::BadOutputDir);
        }
        if init.is_empty() {
            return Err(PipelineError::EmptyInit);
        }
        if init.len() as u64 > MAX_RECORDING_BYTES {
            return Err(PipelineError::RecordingTooLarge);
        }
        let (tmp, mut file) = create_private_temp(out_path)?;
        if let Err(e) = file.write_all(init).and_then(|_| file.sync_all()) {
            let _ = std::fs::remove_file(&tmp);
            return Err(PipelineError::Io(format!("{}: {e}", tmp.display())));
        }
        Ok(Self {
            tmp,
            final_path: out_path.to_path_buf(),
            file: Some(file),
            next_seq: 0,
            bytes: init.len() as u64,
            segments: 0,
            done: false,
        })
    }

    /// Добавить очередной медиасегмент. `seq` обязан идти `0,1,2,…` без
    /// пропусков и повторов; пустой сегмент и переполнение лимита — ошибка.
    pub fn append(&mut self, seq: u64, data: &[u8]) -> Result<(), PipelineError> {
        if seq != self.next_seq {
            return Err(PipelineError::BadSeq {
                expected: self.next_seq,
                got: seq,
            });
        }
        if data.is_empty() {
            return Err(PipelineError::EmptyPlaintext(seq));
        }
        let new_bytes = self
            .bytes
            .checked_add(data.len() as u64)
            .ok_or(PipelineError::RecordingTooLarge)?;
        if new_bytes > MAX_RECORDING_BYTES {
            return Err(PipelineError::RecordingTooLarge);
        }
        let file = self
            .file
            .as_mut()
            .ok_or(PipelineError::Io("recording is already finished".into()))?;
        file.write_all(data)
            .map_err(|e| PipelineError::Io(format!("{}: {e}", self.tmp.display())))?;
        self.bytes = new_bytes;
        self.next_seq += 1;
        self.segments += 1;
        Ok(())
    }

    pub fn finish(mut self) -> Result<RecordingStats, PipelineError> {
        if self.segments == 0 {
            return Err(PipelineError::EmptyRecording);
        }
        let mut file = self
            .file
            .take()
            .ok_or(PipelineError::Io("recording is already finished".into()))?;
        file.flush()
            .and_then(|_| file.sync_all())
            .map_err(|e| PipelineError::Io(format!("{}: {e}", self.tmp.display())))?;
        drop(file);
        std::fs::rename(&self.tmp, &self.final_path)
            .map_err(|e| PipelineError::Io(format!("{}: {e}", self.final_path.display())))?;
        self.done = true;
        Ok(RecordingStats {
            path: self.final_path.clone(),
            bytes: self.bytes,
            segments: self.segments,
        })
    }

    pub fn bytes_written(&self) -> u64 {
        self.bytes
    }

    pub fn segments(&self) -> usize {
        self.segments
    }

    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }
}

impl Drop for LocalRecorder {
    fn drop(&mut self) {
        if !self.done {
            if let Some(mut file) = self.file.take() {
                let _ = file.flush();
            }
            let _ = std::fs::remove_file(&self.tmp);
        }
    }
}

/// Собрать запись из файлов на диске: `init` + `media` по порядку.
pub fn assemble_recording(
    init: &Path,
    media: &[PathBuf],
    out_path: &Path,
) -> Result<RecordingStats, PipelineError> {
    let init_bytes =
        std::fs::read(init).map_err(|e| PipelineError::Io(format!("{}: {e}", init.display())))?;
    let mut rec = LocalRecorder::begin(out_path, &init_bytes)?;
    for (seq, path) in media.iter().enumerate() {
        let bytes = std::fs::read(path)
            .map_err(|e| PipelineError::Io(format!("{}: {e}", path.display())))?;
        rec.append(seq as u64, &bytes)?;
    }
    rec.finish()
}
