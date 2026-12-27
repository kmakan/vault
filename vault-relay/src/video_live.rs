//! Видео-эфиры (план `docs/design/video-streaming.md`, этап L3): транспортный
//! слой релея для `/relay/live/*`.
//!
//! Сервер видит только шифроблобы `VAULTLIVE1` и минимум метаданных: `live_id`
//! (64 hex), `seq`, размер, время загрузки. Ключей и контента у релея нет.
//!
//! Правила:
//! - тикет `put` привязан к `(live_id, blob_id, seq)` и одноразовый (TTL 120 с);
//! - тикет `watch` привязан к `live_id` и многоразовый до TTL 300 с: листает
//!   `session` и читает сегменты этого эфира (200/206 Range);
//! - `PUT chunk` проверяет SHA-256(тело) == `blob_id`, лимит 8 МиБ, квоту на
//!   live и общую, пишет атомарно с правами 0600; повтор того же `(seq, blob)`
//!   идемпотентен и квоту не удваивает, другой blob на том же `seq` — 409;
//! - `GET session` отдаёт `{segments, latest_seq, ttl_ms}` без контента;
//! - GC удаляет сегменты старше окна удержания (DVR) и освобождает квоту.
//!
//! Чистые функции хеша/адреса/Range берутся из [`crate::video_chunks`] как
//! библиотека: семантика VOD-кеша не меняется.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rand::RngCore;
use serde::{Deserialize, Serialize};

use crate::video_chunks;

/// Максимальный размер одного сегмента эфира (8 МиБ).
pub const DEFAULT_MAX_SEGMENT_BYTES: u64 = 8 * 1024 * 1024;
/// Общая квота кеша эфиров на диске (2 ГиБ).
pub const DEFAULT_QUOTA_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Квота на один эфир (256 МиБ).
pub const DEFAULT_PER_LIVE_QUOTA_BYTES: u64 = 256 * 1024 * 1024;
/// Окно удержания сегментов (DVR-хвост), секунды.
pub const DEFAULT_RETENTION_SECS: u64 = 120;
/// TTL тикета `put`, секунды.
pub const DEFAULT_PUT_TICKET_TTL_SECS: u64 = 120;
/// TTL тикета `watch`, секунды.
pub const DEFAULT_WATCH_TICKET_TTL_SECS: u64 = 300;
/// Потолок одновременно живых тикетов (защита от роста памяти).
pub const MAX_TICKETS: usize = 4096;
/// Служебный `seq` init-сегмента эфира (`init.blob`): лежит в сессии рядом с
/// медиасегментами, в `segments` не попадает и окном DVR не вытесняется.
pub const LIVE_INIT_SEQ: u64 = u64::MAX;

const SESSION_FILE: &str = "session.json";
const SESSION_VERSION: u8 = 1;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// `live_id` — 64 hex в нижнем регистре (тот же формат, что адрес блоба).
pub fn is_live_id(s: &str) -> bool {
    video_chunks::is_blob_id(s)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveAction {
    Put,
    Watch,
}

impl LiveAction {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "put" => Some(LiveAction::Put),
            "watch" => Some(LiveAction::Watch),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            LiveAction::Put => "put",
            LiveAction::Watch => "watch",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveError {
    BadLiveId,
    BadBlobId,
    BadTicket,
    TicketExpired,
    TicketUsed,
    WrongAction,
    WrongLive,
    HashMismatch,
    EmptySegment,
    TooLarge,
    QuotaExceeded,
    SeqConflict,
    NotFound,
    BadRange,
    Busy,
    Io,
}

impl LiveError {
    pub fn code(&self) -> &'static str {
        match self {
            LiveError::BadLiveId => "bad live_id",
            LiveError::BadBlobId => "bad blob_id",
            LiveError::BadTicket => "bad ticket",
            LiveError::TicketExpired => "ticket expired",
            LiveError::TicketUsed => "ticket already used",
            LiveError::WrongAction => "wrong ticket action",
            LiveError::WrongLive => "blob belongs to another live",
            LiveError::HashMismatch => "blob hash mismatch",
            LiveError::EmptySegment => "empty segment",
            LiveError::TooLarge => "segment too large",
            LiveError::QuotaExceeded => "live cache quota exceeded",
            LiveError::SeqConflict => "seq already has another blob",
            LiveError::NotFound => "blob not found",
            LiveError::BadRange => "range not satisfiable",
            LiveError::Busy => "too many tickets",
            LiveError::Io => "live cache io error",
        }
    }
}

/// Настройки кеша эфиров (все лимиты задаются из env в main.rs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveCacheConfig {
    pub quota_bytes: u64,
    pub per_live_quota_bytes: u64,
    pub max_segment_bytes: u64,
    pub retention_secs: u64,
    pub put_ttl_secs: u64,
    pub watch_ttl_secs: u64,
}

impl Default for LiveCacheConfig {
    fn default() -> Self {
        Self {
            quota_bytes: DEFAULT_QUOTA_BYTES,
            per_live_quota_bytes: DEFAULT_PER_LIVE_QUOTA_BYTES,
            max_segment_bytes: DEFAULT_MAX_SEGMENT_BYTES,
            retention_secs: DEFAULT_RETENTION_SECS,
            put_ttl_secs: DEFAULT_PUT_TICKET_TTL_SECS,
            watch_ttl_secs: DEFAULT_WATCH_TICKET_TTL_SECS,
        }
    }
}

/// Метаданные сегмента в индексе эфира и в ответе `session`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveSegment {
    pub seq: u64,
    pub blob_id: String,
    pub size: u64,
    pub uploaded_at_ms: u64,
}

/// Ответ `GET /relay/live/session/:live_id`: без контента и ключей.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionView {
    pub live_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init: Option<LiveSegment>,
    pub segments: Vec<LiveSegment>,
    pub latest_seq: Option<u64>,
    pub ttl_ms: u64,
}

/// Результат `PUT chunk`: куда лёг сегмент и был ли он идемпотентным повтором.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutReceipt {
    pub live_id: String,
    pub seq: u64,
    pub blob_id: String,
    pub size: u64,
    pub idempotent: bool,
}

/// Выданный тикет (put — с blob_id/seq, watch — только live_id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuedTicket {
    pub ticket: String,
    pub action: LiveAction,
    pub live_id: String,
    pub blob_id: Option<String>,
    pub seq: Option<u64>,
    pub expires_at_ms: u64,
    pub ttl_secs: u64,
}

struct Ticket {
    live_id: String,
    blob_id: Option<String>,
    seq: Option<u64>,
    action: LiveAction,
    expires_at_ms: u64,
    used: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SessionFile {
    v: u8,
    live_id: String,
    #[serde(default)]
    init: Option<LiveSegment>,
    segments: Vec<LiveSegment>,
}

#[derive(Default)]
struct LiveState {
    init: Option<LiveSegment>,
    segments: BTreeMap<u64, LiveSegment>,
}

impl LiveState {
    fn used_bytes(&self) -> u64 {
        self.segments.values().map(|s| s.size).sum::<u64>()
            + self.init.as_ref().map(|i| i.size).unwrap_or(0)
    }
}

#[derive(Default)]
struct Inner {
    tickets: HashMap<String, Ticket>,
    lives: HashMap<String, LiveState>,
}

/// Файловый кеш сегментов эфиров: `<dir>/<live_id>/seg_<seq:010>.blob` +
/// `<dir>/<live_id>/session.json` (оба 0600, каталоги 0700).
pub struct LiveCache {
    dir: PathBuf,
    config: LiveCacheConfig,
    retention_ms: u64,
    inner: Mutex<Inner>,
}

impl LiveCache {
    pub fn new(dir: PathBuf, config: LiveCacheConfig) -> Self {
        create_private_dir(&dir);
        let retention_ms = config.retention_secs.saturating_mul(1000);
        let lives = load_lives(&dir);
        Self {
            dir,
            config,
            retention_ms,
            inner: Mutex::new(Inner {
                tickets: HashMap::new(),
                lives,
            }),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn config(&self) -> &LiveCacheConfig {
        &self.config
    }

    pub fn quota_bytes(&self) -> u64 {
        self.config.quota_bytes
    }

    pub fn per_live_quota_bytes(&self) -> u64 {
        self.config.per_live_quota_bytes
    }

    pub fn max_segment_bytes(&self) -> u64 {
        self.config.max_segment_bytes
    }

    pub fn retention_ms(&self) -> u64 {
        self.retention_ms
    }

    pub fn put_ttl_secs(&self) -> u64 {
        self.config.put_ttl_secs
    }

    pub fn watch_ttl_secs(&self) -> u64 {
        self.config.watch_ttl_secs
    }

    fn live_dir(&self, live_id: &str) -> PathBuf {
        self.dir.join(live_id)
    }

    fn segment_path(&self, live_id: &str, seq: u64) -> PathBuf {
        self.live_dir(live_id).join(format!("seg_{seq:010}.blob"))
    }

    fn init_path(&self, live_id: &str) -> PathBuf {
        self.live_dir(live_id).join("init.blob")
    }

    fn session_path(&self, live_id: &str) -> PathBuf {
        self.live_dir(live_id).join(SESSION_FILE)
    }

    fn new_ticket(&self, now_ms: u64) -> Result<String, LiveError> {
        let mut raw = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut raw);
        let _ = now_ms;
        Ok(hex::encode(raw))
    }

    fn issue(
        &self,
        live_id: &str,
        action: LiveAction,
        blob_id: Option<&str>,
        seq: Option<u64>,
        now_ms: u64,
    ) -> Result<IssuedTicket, LiveError> {
        let mut inner = self.inner.lock().map_err(|_| LiveError::Io)?;
        inner.tickets.retain(|_, t| t.expires_at_ms > now_ms);
        if inner.tickets.len() >= MAX_TICKETS {
            return Err(LiveError::Busy);
        }
        let ttl_secs = match action {
            LiveAction::Put => self.config.put_ttl_secs,
            LiveAction::Watch => self.config.watch_ttl_secs,
        };
        let expires_at_ms = now_ms.saturating_add(ttl_secs.saturating_mul(1000));
        let ticket = self.new_ticket(now_ms)?;
        inner.tickets.insert(
            ticket.clone(),
            Ticket {
                live_id: live_id.to_string(),
                blob_id: blob_id.map(str::to_string),
                seq,
                action,
                expires_at_ms,
                used: false,
            },
        );
        Ok(IssuedTicket {
            ticket,
            action,
            live_id: live_id.to_string(),
            blob_id: blob_id.map(str::to_string),
            seq,
            expires_at_ms,
            ttl_secs,
        })
    }

    /// Тикет `put` на загрузку сегмента `(live_id, blob_id, seq)`.
    pub fn issue_put(
        &self,
        live_id: &str,
        blob_id: &str,
        seq: u64,
        now_ms: u64,
    ) -> Result<IssuedTicket, LiveError> {
        if !is_live_id(live_id) {
            return Err(LiveError::BadLiveId);
        }
        if !is_live_id(blob_id) {
            return Err(LiveError::BadBlobId);
        }
        self.issue(live_id, LiveAction::Put, Some(blob_id), Some(seq), now_ms)
    }

    /// Тикет `watch` на чтение эфира `live_id`.
    pub fn issue_watch(&self, live_id: &str, now_ms: u64) -> Result<IssuedTicket, LiveError> {
        if !is_live_id(live_id) {
            return Err(LiveError::BadLiveId);
        }
        self.issue(live_id, LiveAction::Watch, None, None, now_ms)
    }

    /// GC: удалить сегменты старше окна удержания; вернуть освобождённые байты.
    pub fn gc(&self, now_ms: u64) -> u64 {
        let Ok(mut inner) = self.inner.lock() else {
            return 0;
        };
        self.gc_inner(&mut inner, now_ms)
    }

    fn gc_inner(&self, inner: &mut Inner, now_ms: u64) -> u64 {
        let mut freed = 0u64;
        let mut changed = Vec::new();
        let mut empty = Vec::new();
        for (live_id, st) in inner.lives.iter_mut() {
            let expired: Vec<u64> = st
                .segments
                .iter()
                .filter(|(_, seg)| now_ms.saturating_sub(seg.uploaded_at_ms) > self.retention_ms)
                .map(|(seq, _)| *seq)
                .collect();
            if expired.is_empty() {
                continue;
            }
            for seq in expired {
                if let Some(seg) = st.segments.remove(&seq) {
                    let _ = fs::remove_file(self.segment_path(live_id, seq));
                    freed = freed.saturating_add(seg.size);
                }
            }
            if st.segments.is_empty() {
                empty.push(live_id.clone());
            } else {
                changed.push(live_id.clone());
            }
        }
        for live_id in changed {
            if let Some(st) = inner.lives.get(&live_id) {
                let _ = write_session(&self.live_dir(&live_id), &live_id, st);
            }
        }
        for live_id in empty {
            inner.lives.remove(&live_id);
            let _ = fs::remove_file(self.session_path(&live_id));
            let _ = fs::remove_dir_all(self.live_dir(&live_id));
        }
        freed
    }

    /// Принять зашифрованный сегмент по одноразовому тикету `put`.
    pub fn put(
        &self,
        blob_id: &str,
        ticket: &str,
        bytes: &[u8],
        now_ms: u64,
    ) -> Result<PutReceipt, LiveError> {
        if !is_live_id(blob_id) {
            return Err(LiveError::BadBlobId);
        }
        if bytes.is_empty() {
            return Err(LiveError::EmptySegment);
        }
        let len = bytes.len() as u64;
        if len > self.config.max_segment_bytes {
            return Err(LiveError::TooLarge);
        }
        if video_chunks::sha256_hex(bytes) != blob_id {
            return Err(LiveError::HashMismatch);
        }
        let mut inner = self.inner.lock().map_err(|_| LiveError::Io)?;
        let (live_id, seq) = {
            let t = inner.tickets.get(ticket).ok_or(LiveError::BadTicket)?;
            if t.action != LiveAction::Put {
                return Err(LiveError::WrongAction);
            }
            if t.blob_id.as_deref() != Some(blob_id) {
                return Err(LiveError::BadTicket);
            }
            if t.used {
                return Err(LiveError::TicketUsed);
            }
            if now_ms >= t.expires_at_ms {
                return Err(LiveError::TicketExpired);
            }
            (t.live_id.clone(), t.seq.unwrap_or(0))
        };
        self.gc_inner(&mut inner, now_ms);

        // Тот же (seq, blob) — идемпотентный повтор: квоту не удваивает.
        let existing_blob = inner.lives.get(&live_id).and_then(|st| {
            if seq == LIVE_INIT_SEQ {
                st.init.as_ref()
            } else {
                st.segments.get(&seq)
            }
        });
        if let Some(existing) = existing_blob {
            if existing.blob_id == blob_id {
                let size = existing.size;
                if let Some(t) = inner.tickets.get_mut(ticket) {
                    t.used = true;
                }
                return Ok(PutReceipt {
                    live_id,
                    seq,
                    blob_id: blob_id.to_string(),
                    size,
                    idempotent: true,
                });
            }
            return Err(LiveError::SeqConflict);
        }

        let total_used: u64 = inner.lives.values().map(|st| st.used_bytes()).sum();
        if total_used.saturating_add(len) > self.config.quota_bytes {
            return Err(LiveError::QuotaExceeded);
        }
        let live_used = inner
            .lives
            .get(&live_id)
            .map(|st| st.used_bytes())
            .unwrap_or(0);
        if live_used.saturating_add(len) > self.config.per_live_quota_bytes {
            return Err(LiveError::QuotaExceeded);
        }

        if seq == LIVE_INIT_SEQ {
            write_atomic_private(&self.init_path(&live_id), bytes)?;
        } else {
            write_atomic_private(&self.segment_path(&live_id, seq), bytes)?;
        }
        let st = inner.lives.entry(live_id.clone()).or_default();
        let seg = LiveSegment {
            seq,
            blob_id: blob_id.to_string(),
            size: len,
            uploaded_at_ms: now_ms,
        };
        if seq == LIVE_INIT_SEQ {
            st.init = Some(seg);
        } else {
            st.segments.insert(seq, seg);
        }
        write_session(&self.live_dir(&live_id), &live_id, st)?;
        if let Some(t) = inner.tickets.get_mut(ticket) {
            t.used = true;
        }
        Ok(PutReceipt {
            live_id,
            seq,
            blob_id: blob_id.to_string(),
            size: len,
            idempotent: false,
        })
    }

    /// Отдать сегмент (или Range) по тикету `watch` из эфира тикета.
    pub fn get(
        &self,
        blob_id: &str,
        ticket: &str,
        range_header: Option<&str>,
        now_ms: u64,
    ) -> Result<video_chunks::Chunk, LiveError> {
        if !is_live_id(blob_id) {
            return Err(LiveError::BadBlobId);
        }
        let mut inner = self.inner.lock().map_err(|_| LiveError::Io)?;
        let live_id = {
            let t = inner.tickets.get(ticket).ok_or(LiveError::BadTicket)?;
            if t.action != LiveAction::Watch {
                return Err(LiveError::WrongAction);
            }
            if now_ms >= t.expires_at_ms {
                return Err(LiveError::TicketExpired);
            }
            t.live_id.clone()
        };
        self.gc_inner(&mut inner, now_ms);
        let seq = inner
            .lives
            .get(&live_id)
            .and_then(|st| {
                if st.init.as_ref().is_some_and(|i| i.blob_id == blob_id) {
                    Some(LIVE_INIT_SEQ)
                } else {
                    st.segments
                        .iter()
                        .find(|(_, s)| s.blob_id == blob_id)
                        .map(|(seq, _)| *seq)
                }
            })
            .ok_or_else(|| {
                let other = inner.lives.iter().any(|(lid, st)| {
                    lid != &live_id && st.segments.values().any(|s| s.blob_id == blob_id)
                });
                if other {
                    LiveError::WrongLive
                } else {
                    LiveError::NotFound
                }
            })?;
        drop(inner);

        let path = if seq == LIVE_INIT_SEQ {
            self.init_path(&live_id)
        } else {
            self.segment_path(&live_id, seq)
        };
        let mut f = fs::File::open(&path).map_err(|_| LiveError::NotFound)?;
        let total = f.metadata().map_err(|_| LiveError::Io)?.len();
        let (start, end, partial) = match range_header {
            None => {
                if total == 0 {
                    (0, 0, false)
                } else {
                    (0, total - 1, false)
                }
            }
            Some(h) => {
                let (s, e) =
                    video_chunks::parse_range_header(h, total).map_err(|_| LiveError::BadRange)?;
                (s, e, true)
            }
        };
        let len = if total == 0 { 0 } else { end - start + 1 };
        let mut buf = vec![0u8; len as usize];
        if len > 0 {
            f.seek(SeekFrom::Start(start)).map_err(|_| LiveError::Io)?;
            f.read_exact(&mut buf).map_err(|_| LiveError::Io)?;
        }
        Ok(video_chunks::Chunk {
            bytes: buf,
            total,
            start,
            end,
            partial,
        })
    }

    /// Метаданные эфира по тикету `watch`: `{segments, latest_seq, ttl_ms}`.
    pub fn session(
        &self,
        live_id: &str,
        ticket: &str,
        now_ms: u64,
    ) -> Result<SessionView, LiveError> {
        if !is_live_id(live_id) {
            return Err(LiveError::BadLiveId);
        }
        let mut inner = self.inner.lock().map_err(|_| LiveError::Io)?;
        {
            let t = inner.tickets.get(ticket).ok_or(LiveError::BadTicket)?;
            if t.action != LiveAction::Watch {
                return Err(LiveError::WrongAction);
            }
            if t.live_id != live_id {
                return Err(LiveError::WrongLive);
            }
            if now_ms >= t.expires_at_ms {
                return Err(LiveError::TicketExpired);
            }
        }
        self.gc_inner(&mut inner, now_ms);
        let init = inner
            .lives
            .get(live_id)
            .and_then(|st| st.init.clone());
        let segments: Vec<LiveSegment> = inner
            .lives
            .get(live_id)
            .map(|st| st.segments.values().cloned().collect())
            .unwrap_or_default();
        let latest_seq = segments.iter().map(|s| s.seq).max();
        Ok(SessionView {
            live_id: live_id.to_string(),
            init,
            segments,
            latest_seq,
            ttl_ms: self.retention_ms,
        })
    }

    pub fn live_sessions(&self) -> usize {
        self.inner.lock().map(|i| i.lives.len()).unwrap_or(0)
    }

    pub fn used_bytes(&self) -> u64 {
        self.inner
            .lock()
            .map(|i| i.lives.values().map(|st| st.used_bytes()).sum())
            .unwrap_or(0)
    }

    pub fn has_segment(&self, live_id: &str, seq: u64) -> bool {
        self.segment_path(live_id, seq).is_file()
    }
}

fn create_private_dir(dir: &Path) {
    let _ = fs::create_dir_all(dir);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
}

fn temp_path(dir: &Path, tag: &str) -> PathBuf {
    let mut raw = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut raw);
    dir.join(format!(
        ".tmp-{tag}-{}-{}",
        std::process::id(),
        hex::encode(raw)
    ))
}

fn write_atomic_private(path: &Path, bytes: &[u8]) -> Result<(), LiveError> {
    let parent = path.parent().ok_or(LiveError::Io)?;
    create_private_dir(parent);
    let tmp = temp_path(parent, "seg");
    {
        let mut f = fs::File::create(&tmp).map_err(|_| LiveError::Io)?;
        f.write_all(bytes).map_err(|_| LiveError::Io)?;
        f.sync_all().ok();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        }
    }
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
        return Err(LiveError::Io);
    }
    Ok(())
}

fn write_session(dir: &Path, live_id: &str, st: &LiveState) -> Result<(), LiveError> {
    create_private_dir(dir);
    let file = SessionFile {
        v: SESSION_VERSION,
        live_id: live_id.to_string(),
        init: st.init.clone(),
        segments: st.segments.values().cloned().collect(),
    };
    let bytes = serde_json::to_vec(&file).map_err(|_| LiveError::Io)?;
    let tmp = temp_path(dir, "session");
    {
        let mut f = fs::File::create(&tmp).map_err(|_| LiveError::Io)?;
        f.write_all(&bytes).map_err(|_| LiveError::Io)?;
        f.sync_all().ok();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        }
    }
    if fs::rename(&tmp, dir.join(SESSION_FILE)).is_err() {
        let _ = fs::remove_file(&tmp);
        return Err(LiveError::Io);
    }
    Ok(())
}

fn segment_seq_from_file_name(name: &str) -> Option<u64> {
    let rest = name.strip_prefix("seg_")?;
    let digits = rest.strip_suffix(".blob")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()
}

/// Загрузить эфиры с диска: `session.json` + существующие файлы сегментов;
/// сироты (`seg_*.blob` вне индекса, `.tmp-*`) удаляются.
fn load_lives(dir: &Path) -> HashMap<String, LiveState> {
    let mut lives = HashMap::new();
    let Ok(rd) = fs::read_dir(dir) else {
        return lives;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let live_dir = e.path();
        if !is_live_id(&name) || !live_dir.is_dir() {
            continue;
        }
        // Убрать недоигранные временные файлы прошлого запуска.
        if let Ok(files) = fs::read_dir(&live_dir) {
            for f in files.flatten() {
                let fname = f.file_name().to_string_lossy().to_string();
                if fname.starts_with(".tmp-") {
                    let _ = fs::remove_file(f.path());
                }
            }
        }
        let mut st = LiveState::default();
        let mut valid = false;
        if let Ok(text) = fs::read_to_string(live_dir.join(SESSION_FILE)) {
            if let Ok(sf) = serde_json::from_str::<SessionFile>(&text) {
                if sf.v == SESSION_VERSION && sf.live_id == name {
                    valid = true;
                    if let Some(mut init) = sf.init {
                        if is_live_id(&init.blob_id) {
                            let path = live_dir.join("init.blob");
                            if let Ok(meta) = fs::metadata(&path) {
                                if meta.is_file() && meta.len() > 0 {
                                    init.size = meta.len();
                                    st.init = Some(init);
                                }
                            }
                        }
                    }
                    for mut seg in sf.segments {
                        if !is_live_id(&seg.blob_id) {
                            continue;
                        }
                        let path = live_dir.join(format!("seg_{:010}.blob", seg.seq));
                        let Ok(meta) = fs::metadata(&path) else {
                            continue;
                        };
                        if !meta.is_file() || meta.len() == 0 {
                            continue;
                        }
                        seg.size = meta.len();
                        st.segments.insert(seg.seq, seg);
                    }
                }
            }
        }
        // Сироты: файлы сегментов/init, не попавшие в индекс (в т.ч. при
        // битом session.json), не должны жечь диск.
        if let Ok(files) = fs::read_dir(&live_dir) {
            for f in files.flatten() {
                let fname = f.file_name().to_string_lossy().to_string();
                if fname == "init.blob" {
                    if st.init.is_none() {
                        let _ = fs::remove_file(f.path());
                    }
                } else if let Some(seq) = segment_seq_from_file_name(&fname) {
                    if !st.segments.contains_key(&seq) {
                        let _ = fs::remove_file(f.path());
                    }
                }
            }
        }
        if valid && (!st.segments.is_empty() || st.init.is_some()) {
            lives.insert(name, st);
        } else {
            let _ = fs::remove_file(live_dir.join(SESSION_FILE));
            let _ = fs::remove_dir(&live_dir);
        }
    }
    lives
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "vault-video-live-{tag}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = fs::remove_dir_all(&p);
        p
    }

    fn cfg() -> LiveCacheConfig {
        LiveCacheConfig {
            quota_bytes: 4096,
            per_live_quota_bytes: 2048,
            max_segment_bytes: 1024,
            retention_secs: 120,
            put_ttl_secs: 120,
            watch_ttl_secs: 300,
        }
    }

    fn cache(tag: &str) -> (LiveCache, PathBuf) {
        let dir = tmp_dir(tag);
        (LiveCache::new(dir.clone(), cfg()), dir)
    }

    fn live(byte: char) -> String {
        byte.to_string().repeat(64)
    }

    fn payload(tag: u8) -> Vec<u8> {
        format!("encrypted-live-segment-{tag}").into_bytes()
    }

    fn blob_of(bytes: &[u8]) -> String {
        video_chunks::sha256_hex(bytes)
    }

    fn put_one(c: &LiveCache, live_id: &str, seq: u64, bytes: &[u8], now_ms: u64) -> PutReceipt {
        let id = blob_of(bytes);
        let t = c.issue_put(live_id, &id, seq, now_ms).expect("put ticket");
        c.put(&id, &t.ticket, bytes, now_ms).expect("put segment")
    }

    #[test]
    fn ids_must_be_64_lowercase_hex() {
        assert!(is_live_id(&live('a')));
        assert!(is_live_id(&video_chunks::sha256_hex(b"live")));
        assert!(!is_live_id(&"A".repeat(64)));
        assert!(!is_live_id(&"a".repeat(63)));
        assert!(!is_live_id("../../etc/passwd"));
        let (c, _dir) = cache("ids");
        assert_eq!(c.issue_watch("bad", 1), Err(LiveError::BadLiveId));
        assert_eq!(
            c.issue_put("bad", &live('a'), 0, 1),
            Err(LiveError::BadLiveId)
        );
        assert_eq!(
            c.issue_put(&live('a'), "bad", 0, 1),
            Err(LiveError::BadBlobId)
        );
        assert_eq!(LiveAction::parse("put"), Some(LiveAction::Put));
        assert_eq!(LiveAction::parse("watch"), Some(LiveAction::Watch));
        assert_eq!(LiveAction::parse("get"), None);
        assert_eq!(LiveAction::Put.as_str(), "put");
        assert_eq!(LiveAction::Watch.as_str(), "watch");
    }

    #[test]
    fn tickets_have_bound_ttl_and_single_use_put() {
        let (c, _dir) = cache("tickets");
        let live_id = live('a');
        let bytes = payload(1);
        let blob = blob_of(&bytes);
        let now = 1_000_000;
        let tp = c.issue_put(&live_id, &blob, 0, now).unwrap();
        assert_eq!(tp.action, LiveAction::Put);
        assert_eq!(tp.blob_id.as_deref(), Some(blob.as_str()));
        assert_eq!(tp.seq, Some(0));
        assert_eq!(tp.ttl_secs, 120);
        assert_eq!(tp.expires_at_ms, now + 120_000);

        let tw = c.issue_watch(&live_id, now).unwrap();
        assert_eq!(tw.action, LiveAction::Watch);
        assert_eq!(tw.ttl_secs, 300);
        assert_eq!(tw.expires_at_ms, now + 300_000);
        assert!(tw.blob_id.is_none());

        let r = c.put(&blob, &tp.ticket, &bytes, now).unwrap();
        assert_eq!(r.size, bytes.len() as u64);
        assert!(!r.idempotent);
        // одноразовый put-тикет
        assert_eq!(
            c.put(&blob, &tp.ticket, &bytes, now + 1),
            Err(LiveError::TicketUsed)
        );
        // watch многоразовый: листинг и два чтения подряд
        let s1 = c.session(&live_id, &tw.ticket, now + 2).unwrap();
        let s2 = c.session(&live_id, &tw.ticket, now + 3).unwrap();
        assert_eq!(s1, s2);
        let g1 = c.get(&blob, &tw.ticket, None, now + 4).unwrap();
        let g2 = c.get(&blob, &tw.ticket, None, now + 5).unwrap();
        assert_eq!(g1.bytes, bytes);
        assert_eq!(g2.bytes, bytes);
    }

    #[test]
    fn tickets_expire_on_boundary_and_errors_are_exact() {
        let (c, _dir) = cache("expiry");
        let live_id = live('b');
        let bytes = payload(2);
        let blob = blob_of(&bytes);
        let now = 50_000;
        let tp = c.issue_put(&live_id, &blob, 0, now).unwrap();
        assert_eq!(
            c.put(&blob, &tp.ticket, &bytes, tp.expires_at_ms),
            Err(LiveError::TicketExpired)
        );
        // до границы тикет жив
        let r = c
            .put(&blob, &tp.ticket, &bytes, tp.expires_at_ms - 1)
            .unwrap();
        assert_eq!(r.seq, 0);
        let tw = c.issue_watch(&live_id, now).unwrap();
        assert_eq!(
            c.session(&live_id, &tw.ticket, tw.expires_at_ms),
            Err(LiveError::TicketExpired)
        );
        assert_eq!(
            c.get(&blob, &tw.ticket, None, tw.expires_at_ms),
            Err(LiveError::TicketExpired)
        );
        // неизвестный тикет
        assert_eq!(c.get(&blob, "nope", None, now), Err(LiveError::BadTicket));
        assert_eq!(c.session(&live_id, "nope", now), Err(LiveError::BadTicket));
        assert_eq!(c.put(&blob, "nope", &bytes, now), Err(LiveError::BadTicket));
    }

    #[test]
    fn put_get_roundtrip_ranges_and_listing() {
        let (c, _dir) = cache("roundtrip");
        let live_id = live('c');
        let now = 1_000_000;
        let p0 = payload(10);
        let p1 = payload(11);
        let r0 = put_one(&c, &live_id, 0, &p0, now);
        let r1 = put_one(&c, &live_id, 1, &p1, now + 2000);
        assert_eq!((r0.seq, r0.live_id.as_str()), (0, live_id.as_str()));
        assert_eq!(r1.seq, 1);
        assert_eq!(c.live_sessions(), 1);
        assert_eq!(c.used_bytes(), (p0.len() + p1.len()) as u64);

        let tw = c.issue_watch(&live_id, now).unwrap();
        let s = c.session(&live_id, &tw.ticket, now + 4000).unwrap();
        assert_eq!(s.live_id, live_id);
        assert_eq!(s.ttl_ms, 120_000);
        assert_eq!(s.latest_seq, Some(1));
        assert_eq!(s.segments.len(), 2);
        assert_eq!(s.segments[0].seq, 0);
        assert_eq!(s.segments[0].blob_id, blob_of(&p0));
        assert_eq!(s.segments[0].size, p0.len() as u64);
        assert_eq!(s.segments[0].uploaded_at_ms, now);
        assert_eq!(s.segments[1].uploaded_at_ms, now + 2000);

        let b1 = blob_of(&p1);
        let full = c.get(&b1, &tw.ticket, None, now + 4000).unwrap();
        assert_eq!(full.bytes, p1);
        assert_eq!(full.total, p1.len() as u64);
        assert!(!full.partial);
        let part = c
            .get(&b1, &tw.ticket, Some("bytes=2-6"), now + 4001)
            .unwrap();
        assert_eq!(part.bytes, &p1[2..=6]);
        assert!(part.partial);
        assert_eq!((part.start, part.end), (2, 6));
        let tail = c
            .get(&b1, &tw.ticket, Some("bytes=-4"), now + 4002)
            .unwrap();
        assert_eq!(tail.bytes, &p1[p1.len() - 4..]);
        assert_eq!(
            c.get(&b1, &tw.ticket, Some("bytes=999-1000"), now + 4003),
            Err(LiveError::BadRange)
        );
        assert_eq!(
            c.get(&blob_of(b"absent"), &tw.ticket, None, now),
            Err(LiveError::NotFound)
        );
        assert_eq!(c.has_segment(&live_id, 0), true);
        assert_eq!(c.has_segment(&live_id, 7), false);
    }

    #[test]
    fn put_rejects_bad_input_and_foreign_tickets() {
        let (c, _dir) = cache("guards");
        let live_a = live('d');
        let live_b = live('e');
        let now = 100;
        let p = payload(20);
        let id = blob_of(&p);
        let tp = c.issue_put(&live_a, &id, 0, now).unwrap();

        // хеш не совпадает с адресом — тикет не сгорает
        assert_eq!(
            c.put(&id, &tp.ticket, b"wrong-bytes", now),
            Err(LiveError::HashMismatch)
        );
        // пустой сегмент
        assert_eq!(
            c.put(&blob_of(b""), &tp.ticket, b"", now),
            Err(LiveError::EmptySegment)
        );
        assert!(c.put(&id, &tp.ticket, b"x", now).is_err());
        // чужой blob по этому тикету
        let p2 = payload(21);
        let id2 = blob_of(&p2);
        assert_eq!(c.put(&id2, &tp.ticket, &p2, now), Err(LiveError::BadTicket));
        // watch-тикет не грузит, put-тикет не читает и не листит
        let tw = c.issue_watch(&live_a, now).unwrap();
        assert_eq!(c.put(&id, &tw.ticket, &p, now), Err(LiveError::WrongAction));
        assert_eq!(
            c.put(&id, &tp.ticket, &p, now).unwrap().size,
            p.len() as u64
        );
        assert_eq!(
            c.get(&id, &tp.ticket, None, now),
            Err(LiveError::WrongAction)
        );
        assert_eq!(
            c.session(&live_a, &tp.ticket, now),
            Err(LiveError::WrongAction)
        );
        // watch на другой эфир не листает чужой и не отдаёт чужие блобы
        let tw_b = c.issue_watch(&live_b, now).unwrap();
        assert_eq!(
            c.session(&live_a, &tw_b.ticket, now),
            Err(LiveError::WrongLive)
        );
        assert_eq!(
            c.get(&id, &tw_b.ticket, None, now),
            Err(LiveError::WrongLive)
        );
        // слишком большой сегмент
        let big = vec![5u8; 1025];
        let big_id = blob_of(&big);
        let tb = c.issue_put(&live_b, &big_id, 0, now).unwrap();
        assert_eq!(
            c.put(&big_id, &tb.ticket, &big, now),
            Err(LiveError::TooLarge)
        );
    }

    #[test]
    fn quotas_per_live_total_and_idempotent_put() {
        let dir = tmp_dir("quota");
        let cfg = LiveCacheConfig {
            quota_bytes: 100,
            per_live_quota_bytes: 70,
            max_segment_bytes: 1024,
            retention_secs: 120,
            put_ttl_secs: 120,
            watch_ttl_secs: 300,
        };
        let c = LiveCache::new(dir.clone(), cfg);
        let live_a = live('1');
        let live_b = live('2');
        let now = 10;
        let p40 = vec![1u8; 40];
        let p40b = vec![2u8; 40];
        let p30 = vec![3u8; 30];

        // идемпотентный повтор того же (seq, blob) не удваивает квоту
        let r = put_one(&c, &live_a, 0, &p40, now);
        assert!(!r.idempotent);
        let dup_ticket = c.issue_put(&live_a, &blob_of(&p40), 0, now).unwrap();
        let r2 = c
            .put(&blob_of(&p40), &dup_ticket.ticket, &p40, now + 1)
            .unwrap();
        assert!(r2.idempotent);
        assert_eq!(r2.size, 40);
        assert_eq!(c.used_bytes(), 40);
        // идемпотентный повтор тоже сжигает свой put-тикет
        assert_eq!(
            c.put(&blob_of(&p40), &dup_ticket.ticket, &p40, now + 2),
            Err(LiveError::TicketUsed)
        );

        // тот же seq с другим blob — конфликт (сегмент неизменяем)
        let conflict_id = blob_of(&p40b);
        let ct = c.issue_put(&live_a, &conflict_id, 0, now).unwrap();
        assert_eq!(
            c.put(&conflict_id, &ct.ticket, &p40b, now),
            Err(LiveError::SeqConflict)
        );
        assert_eq!(c.used_bytes(), 40);

        // per-live квота 70: 40 + 40 > 70
        let p_id = blob_of(&p40b);
        let t = c.issue_put(&live_a, &p_id, 1, now).unwrap();
        assert_eq!(
            c.put(&p_id, &t.ticket, &p40b, now),
            Err(LiveError::QuotaExceeded)
        );
        // другой эфир упирается в общую квоту 100: 40 + 40 > 100? 80 <= 100 — проходит
        put_one(&c, &live_b, 0, &p40b, now);
        assert_eq!(c.used_bytes(), 80);
        // +30 в live_a: per-live 70 проходит, но общая 110 > 100
        let t30 = c.issue_put(&live_a, &blob_of(&p30), 1, now).unwrap();
        assert_eq!(
            c.put(&blob_of(&p30), &t30.ticket, &p30, now),
            Err(LiveError::QuotaExceeded)
        );
        assert_eq!(c.used_bytes(), 80);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gc_removes_segments_after_retention_and_frees_quota() {
        let (c, dir) = cache("gc");
        let live_id = live('f');
        let t0 = 1_000_000;
        let p0 = payload(30);
        let p1 = payload(31);
        put_one(&c, &live_id, 0, &p0, t0);
        put_one(&c, &live_id, 1, &p1, t0 + 60_000);
        let used_two = (p0.len() + p1.len()) as u64;
        assert_eq!(c.used_bytes(), used_two);

        // ровно на границе окна (120 с) сегмент ещё жив
        assert_eq!(c.gc(t0 + 120_000), 0);
        assert_eq!(c.used_bytes(), used_two);

        // +1 мс — первый сегмент удалён, квота вернулась
        let freed = c.gc(t0 + 120_001);
        assert_eq!(freed, p0.len() as u64);
        assert_eq!(c.used_bytes(), p1.len() as u64);
        assert!(!c.has_segment(&live_id, 0));
        assert!(c.has_segment(&live_id, 1));

        let tw = c.issue_watch(&live_id, t0 + 120_001).unwrap();
        let s = c.session(&live_id, &tw.ticket, t0 + 120_001).unwrap();
        assert_eq!(s.segments.len(), 1);
        assert_eq!(s.latest_seq, Some(1));
        assert_eq!(
            c.get(&blob_of(&p0), &tw.ticket, None, t0 + 120_001),
            Err(LiveError::NotFound)
        );

        // последний сегмент ушёл — эфир и каталог удалены
        let freed2 = c.gc(t0 + 60_000 + 120_001);
        assert_eq!(freed2, p1.len() as u64);
        assert_eq!(c.used_bytes(), 0);
        assert_eq!(c.live_sessions(), 0);
        assert!(!dir.join(&live_id).exists());
        let s2 = c
            .session(&live_id, &tw.ticket, t0 + 60_000 + 120_001)
            .unwrap();
        assert!(s2.segments.is_empty());
        assert_eq!(s2.latest_seq, None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persistence_reloads_sessions_and_cleans_orphans() {
        let dir = tmp_dir("reload");
        let live_id = live('9');
        let now = 1_000_000;
        let p0 = payload(40);
        let p1 = payload(41);
        {
            let c = LiveCache::new(dir.clone(), cfg());
            put_one(&c, &live_id, 0, &p0, now);
            put_one(&c, &live_id, 1, &p1, now);
        }
        // сирота: файл сегмента без записи в индексе + временный мусор
        fs::write(dir.join(&live_id).join("seg_0000000099.blob"), b"ghost").unwrap();
        fs::write(dir.join(&live_id).join(".tmp-seg-dead"), b"junk").unwrap();
        let c2 = LiveCache::new(dir.clone(), cfg());
        assert!(!dir.join(&live_id).join("seg_0000000099.blob").exists());
        assert!(!dir.join(&live_id).join(".tmp-seg-dead").exists());
        assert_eq!(c2.live_sessions(), 1);
        assert_eq!(c2.used_bytes(), (p0.len() + p1.len()) as u64);
        let tw = c2.issue_watch(&live_id, now).unwrap();
        let s = c2.session(&live_id, &tw.ticket, now).unwrap();
        assert_eq!(s.segments.len(), 2);
        assert_eq!(s.segments[1].uploaded_at_ms, now);
        let g = c2.get(&blob_of(&p0), &tw.ticket, None, now).unwrap();
        assert_eq!(g.bytes, p0);

        // битый session.json игнорируется
        fs::write(dir.join(&live_id).join(SESSION_FILE), b"not-json").unwrap();
        let c3 = LiveCache::new(dir.clone(), cfg());
        assert_eq!(c3.live_sessions(), 0);
        // и файлы сегментов без индекса вычищены
        assert!(!dir.join(&live_id).join("seg_0000000000.blob").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_permissions_are_private() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let (c, dir) = cache("perms");
            let live_id = live('8');
            put_one(&c, &live_id, 0, b"secret-bytes", 10);
            let mode_of = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode_of(&dir), 0o700);
            assert_eq!(mode_of(&dir.join(&live_id)), 0o700);
            assert_eq!(
                mode_of(&dir.join(&live_id).join("seg_0000000000.blob")),
                0o600
            );
            assert_eq!(mode_of(&dir.join(&live_id).join(SESSION_FILE)), 0o600);
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn init_blob_is_stored_listed_and_served_separately_from_segments() {
        let (c, dir) = cache("init-blob");
        let live_id = live('c');
        let now = 10_000;
        let init = b"init-container-bytes";
        let init_id = video_chunks::sha256_hex(init);
        let t = c.issue_put(&live_id, &init_id, LIVE_INIT_SEQ, now).unwrap();
        let r = c.put(&init_id, &t.ticket, init, now).unwrap();
        assert_eq!(r.seq, LIVE_INIT_SEQ);
        assert!(!r.idempotent);

        // Повтор того же init идемпотентен, другой init на тот же слот — 409.
        let t2 = c.issue_put(&live_id, &init_id, LIVE_INIT_SEQ, now).unwrap();
        assert!(c.put(&init_id, &t2.ticket, init, now).unwrap().idempotent);
        let other = b"another-init";
        let other_id = video_chunks::sha256_hex(other);
        let t3 = c
            .issue_put(&live_id, &other_id, LIVE_INIT_SEQ, now)
            .unwrap();
        assert_eq!(
            c.put(&other_id, &t3.ticket, other, now),
            Err(LiveError::SeqConflict)
        );

        // Сегмент 0 и init живут вместе: init в сессии отдельно, в segments не входит.
        let seg = payload(3);
        let seg_id = video_chunks::sha256_hex(&seg);
        let ts = c.issue_put(&live_id, &seg_id, 0, now).unwrap();
        c.put(&seg_id, &ts.ticket, &seg, now).unwrap();
        let w = c.issue_watch(&live_id, now).unwrap();
        let view = c.session(&live_id, &w.ticket, now).unwrap();
        assert_eq!(view.init.as_ref().unwrap().blob_id, init_id);
        assert_eq!(view.init.as_ref().unwrap().seq, LIVE_INIT_SEQ);
        assert_eq!(view.segments.len(), 1);
        assert_eq!(view.latest_seq, Some(0));
        assert_eq!(c.get(&init_id, &w.ticket, None, now).unwrap().bytes, init);

        // Рестарт кеша перечитывает init из session.json.
        drop(c);
        let c2 = LiveCache::new(dir.clone(), cfg());
        let w2 = c2.issue_watch(&live_id, now).unwrap();
        let view2 = c2.session(&live_id, &w2.ticket, now).unwrap();
        assert_eq!(view2.init.as_ref().unwrap().blob_id, init_id);
        assert_eq!(view2.segments.len(), 1);

        // init учитывается в квоте, но не вытесняется вместе со старым сегментом:
        // seg0 (возраст 121 с) уходит по DVR, seg1 (свежий) жив, init остаётся.
        let seg2 = payload(4);
        let seg2_id = video_chunks::sha256_hex(&seg2);
        let ts2 = c2.issue_put(&live_id, &seg2_id, 1, now + 60_000).unwrap();
        c2.put(&seg2_id, &ts2.ticket, &seg2, now + 60_000).unwrap();
        c2.gc(now + 121_000);
        let w3 = c2.issue_watch(&live_id, now + 121_000).unwrap();
        let view3 = c2.session(&live_id, &w3.ticket, now + 121_000).unwrap();
        assert_eq!(view3.init.as_ref().unwrap().blob_id, init_id);
        assert_eq!(view3.segments.len(), 1);
        assert_eq!(view3.segments[0].seq, 1);
        assert_eq!(c2.get(&init_id, &w3.ticket, None, now + 121_000).unwrap().bytes, init);
        let _ = fs::remove_dir_all(&dir);
    }
}
