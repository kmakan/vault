//! Разбор HLS-плейлиста fMP4 и проверка raw-сегментов на диске.
//!
//! Плейлист — источник правды о порядке сегментов и init-файле: порядок строк
//! в `live.m3u8` задаёт `seq`, а не сортировка имён каталога. Имя каждого
//! сегмента обязано соответствовать номеру (`seg_<NNNNN>.m4s`), а плейлист —
//! быть завершённым (`#EXT-X-ENDLIST`), иначе запись неполная.

use std::path::{Path, PathBuf};

use crate::{PipelineError, PLAYLIST_NAME};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistSegment {
    pub name: String,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playlist {
    pub init: String,
    pub segments: Vec<PlaylistSegment>,
    pub ended: bool,
}

/// Проверенный набор raw-файлов ffmpeg: init + медиасегменты в порядке `seq`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawSegments {
    pub dir: PathBuf,
    pub init: PathBuf,
    pub media: Vec<PathBuf>,
}

impl RawSegments {
    pub fn init_bytes(&self) -> Result<Vec<u8>, PipelineError> {
        let bytes = std::fs::read(&self.init)
            .map_err(|e| PipelineError::Io(format!("{}: {e}", self.init.display())))?;
        if bytes.is_empty() {
            return Err(PipelineError::EmptyInit);
        }
        Ok(bytes)
    }

    pub fn segment_count(&self) -> usize {
        self.media.len()
    }

    pub fn read_segment(&self, seq: u64) -> Result<Vec<u8>, PipelineError> {
        let path = self
            .media
            .get(seq as usize)
            .ok_or_else(|| PipelineError::MissingSegment(format!("seg_{seq:05}.m4s")))?;
        std::fs::read(path).map_err(|e| PipelineError::Io(format!("{}: {e}", path.display())))
    }
}

fn is_safe_file_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." {
        return false;
    }
    !name.contains('/') && !name.contains('\\') && !name.contains('\0')
}

fn attr_value(attrs: &str, key: &str) -> Option<String> {
    for part in attrs.split(',') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        if k.trim() == key {
            let value = v.trim();
            let unquoted = value
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(value);
            return Some(unquoted.to_string());
        }
    }
    None
}

/// Номер сегмента из имени `seg_<digits>.m4s` (иначе `None`).
pub fn segment_index_from_name(name: &str) -> Option<usize> {
    let rest = name.strip_prefix("seg_")?;
    let digits = rest.strip_suffix(".m4s")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<usize>().ok()
}

/// Разобрать плейлист fMP4-HLS в строгий список сегментов.
pub fn parse_playlist(text: &str) -> Result<Playlist, PipelineError> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines
        .next()
        .ok_or_else(|| PipelineError::BadPlaylist("пустой плейлист".into()))?;
    if first != "#EXTM3U" {
        return Err(PipelineError::BadPlaylist(format!(
            "первая строка должна быть #EXTM3U, а не {first:?}"
        )));
    }
    let mut init: Option<String> = None;
    let mut segments: Vec<PlaylistSegment> = Vec::new();
    let mut ended = false;
    let mut pending_ms: Option<u64> = None;
    for line in lines {
        if ended {
            return Err(PipelineError::BadPlaylist(format!(
                "строки после #EXT-X-ENDLIST: {line:?}"
            )));
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
            if init.is_some() {
                return Err(PipelineError::BadPlaylist("повторный #EXT-X-MAP".into()));
            }
            let uri = attr_value(rest, "URI")
                .ok_or_else(|| PipelineError::BadPlaylist(format!("#EXT-X-MAP без URI: {line}")))?;
            if !is_safe_file_name(&uri) {
                return Err(PipelineError::BadPlaylist(format!(
                    "недопустимое имя init-сегмента: {uri:?}"
                )));
            }
            init = Some(uri);
        } else if let Some(rest) = line.strip_prefix("#EXTINF:") {
            if pending_ms.is_some() {
                return Err(PipelineError::BadPlaylist(
                    "#EXTINF без сегмента между двумя #EXTINF".into(),
                ));
            }
            let dur_str = rest.trim_end_matches(',').trim();
            let secs: f64 = dur_str.parse().map_err(|_| {
                PipelineError::BadPlaylist(format!("длительность не число: {rest}"))
            })?;
            if !secs.is_finite() || secs <= 0.0 {
                return Err(PipelineError::BadPlaylist(format!(
                    "длительность сегмента должна быть > 0: {rest}"
                )));
            }
            let ms = (secs * 1000.0).round() as u64;
            if ms == 0 {
                return Err(PipelineError::BadPlaylist(format!(
                    "длительность сегмента меньше миллисекунды: {rest}"
                )));
            }
            pending_ms = Some(ms);
        } else if line == "#EXT-X-ENDLIST" {
            if pending_ms.is_some() {
                return Err(PipelineError::BadPlaylist(
                    "#EXTINF без сегмента перед концом плейлиста".into(),
                ));
            }
            ended = true;
        } else if line.starts_with('#') {
            // VERSION / TARGETDURATION / MEDIA-SEQUENCE — метаданные.
        } else {
            let ms = pending_ms.take().ok_or_else(|| {
                PipelineError::BadPlaylist(format!("сегмент без #EXTINF: {line:?}"))
            })?;
            if !is_safe_file_name(line) {
                return Err(PipelineError::BadPlaylist(format!(
                    "недопустимое имя сегмента: {line:?}"
                )));
            }
            if segments.iter().any(|s| s.name == line) {
                return Err(PipelineError::DuplicateSegment(line.to_string()));
            }
            segments.push(PlaylistSegment {
                name: line.to_string(),
                duration_ms: ms,
            });
        }
    }
    if pending_ms.is_some() {
        return Err(PipelineError::BadPlaylist(
            "#EXTINF без сегмента в конце плейлиста".into(),
        ));
    }
    let init = init.ok_or_else(|| PipelineError::BadPlaylist("нет #EXT-X-MAP".into()))?;
    if segments.is_empty() {
        return Err(PipelineError::BadPlaylist(
            "в плейлисте нет сегментов".into(),
        ));
    }
    if !ended {
        return Err(PipelineError::PlaylistNotEnded);
    }
    Ok(Playlist {
        init,
        segments,
        ended,
    })
}

fn ensure_init_file(path: &Path, name: &str) -> Result<(), PipelineError> {
    let meta = std::fs::metadata(path).map_err(|_| PipelineError::MissingInit(name.to_string()))?;
    if !meta.is_file() {
        return Err(PipelineError::MissingInit(name.to_string()));
    }
    if meta.len() == 0 {
        return Err(PipelineError::EmptyInit);
    }
    if meta.len() > video_live::MAX_SEGMENT_BYTES as u64 {
        return Err(PipelineError::SegmentTooLarge {
            name: name.to_string(),
            size: meta.len() as usize,
        });
    }
    Ok(())
}

fn ensure_media_file(path: &Path, name: &str) -> Result<(), PipelineError> {
    let meta =
        std::fs::metadata(path).map_err(|_| PipelineError::MissingSegment(name.to_string()))?;
    if !meta.is_file() {
        return Err(PipelineError::MissingSegment(name.to_string()));
    }
    if meta.len() == 0 {
        return Err(PipelineError::EmptySegment(name.to_string()));
    }
    if meta.len() > video_live::MAX_SEGMENT_BYTES as u64 {
        return Err(PipelineError::SegmentTooLarge {
            name: name.to_string(),
            size: meta.len() as usize,
        });
    }
    Ok(())
}

/// Собрать и проверить raw-сегменты каталога по `live.m3u8`.
pub fn collect_raw_segments(dir: &Path) -> Result<RawSegments, PipelineError> {
    let playlist_path = dir.join(PLAYLIST_NAME);
    let text = std::fs::read_to_string(&playlist_path)
        .map_err(|e| PipelineError::Io(format!("{}: {e}", playlist_path.display())))?;
    let playlist = parse_playlist(&text)?;
    let init_path = dir.join(&playlist.init);
    ensure_init_file(&init_path, &playlist.init)?;
    let mut media = Vec::with_capacity(playlist.segments.len());
    for (idx, seg) in playlist.segments.iter().enumerate() {
        match segment_index_from_name(&seg.name) {
            Some(got) if got == idx => {}
            _ => {
                return Err(PipelineError::BadPlaylist(format!(
                    "имя сегмента {} не соответствует номеру {idx}",
                    seg.name
                )))
            }
        }
        let path = dir.join(&seg.name);
        ensure_media_file(&path, &seg.name)?;
        media.push(path);
    }
    Ok(RawSegments {
        dir: dir.to_path_buf(),
        init: init_path,
        media,
    })
}
