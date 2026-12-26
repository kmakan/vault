//! Phase 6.1 (ADR-013): релейный кеш шифрованных сегментов видео.
//!
//! Сервер видит только шифроблобы `VAULTBLOB1` и адрес блоба — SHA-256 всего
//! зашифрованного файла. Ключа видео на сервере нет и быть не может: контент
//! расшифровывает только клиент, у которого есть грант владельца.
//!
//! Доступ — короткоживущий тикет (`TTL` по умолчанию 120 с), который выписывает
//! `/relay/video/ticket` по read-токену. Тикет привязан к `blob_id` и действию:
//! `put` одноразовый, `get` можно повторять в пределах TTL (плеер делает
//! несколько Range-запросов). Без тикета blob не получить и не загрузить;
//! чужой `blob_id` по тикету не отдаётся.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rand::RngCore;
use sha2::{Digest, Sha256};

/// Срок жизни тикета, секунды.
pub const DEFAULT_TTL_SECS: u64 = 120;
/// Максимальный размер одного сегмента, байт.
pub const DEFAULT_MAX_CHUNK_BYTES: u64 = 32 * 1024 * 1024;
/// Общая квота кеша на диске, байт.
pub const DEFAULT_QUOTA_BYTES: u64 = 1024 * 1024 * 1024;
/// Потолок одновременно живых тикетов (защита от роста памяти).
pub const MAX_TICKETS: usize = 4096;

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Put,
    Get,
    Delete,
}

impl Action {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "put" => Some(Action::Put),
            "get" => Some(Action::Get),
            "delete" => Some(Action::Delete),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Action::Put => "put",
            Action::Get => "get",
            Action::Delete => "delete",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheError {
    BadBlobId,
    BadTicket,
    TicketExpired,
    TicketUsed,
    WrongAction,
    HashMismatch,
    TooLarge,
    QuotaExceeded,
    NotFound,
    BadRange,
    Busy,
    Io,
}

impl CacheError {
    pub fn code(&self) -> &'static str {
        match self {
            CacheError::BadBlobId => "bad blob_id",
            CacheError::BadTicket => "bad ticket",
            CacheError::TicketExpired => "ticket expired",
            CacheError::TicketUsed => "ticket already used",
            CacheError::WrongAction => "wrong ticket action",
            CacheError::HashMismatch => "blob hash mismatch",
            CacheError::TooLarge => "chunk too large",
            CacheError::QuotaExceeded => "video cache quota exceeded",
            CacheError::NotFound => "blob not found",
            CacheError::BadRange => "range not satisfiable",
            CacheError::Busy => "too many tickets",
            CacheError::Io => "video cache io error",
        }
    }
}

/// `blob_id` — SHA-256 зашифрованного файла: 64 hex в нижнем регистре.
pub fn is_blob_id(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Разобрать `Range: bytes=...` для файла размера `total`.
/// Поддерживаются `start-end`, `start-` и суффикс `-N`; множественные
/// диапазоны не поддерживаются (416) — плееру они не нужны.
pub fn parse_range_header(header: &str, total: u64) -> Result<(u64, u64), CacheError> {
    let h = header.trim();
    let spec = h.strip_prefix("bytes=").ok_or(CacheError::BadRange)?;
    if spec.contains(',') {
        return Err(CacheError::BadRange);
    }
    let (a, b) = spec.split_once('-').ok_or(CacheError::BadRange)?;
    let a = a.trim();
    let b = b.trim();
    if total == 0 {
        return Err(CacheError::BadRange);
    }
    if a.is_empty() {
        let n: u64 = b.parse().map_err(|_| CacheError::BadRange)?;
        if n == 0 {
            return Err(CacheError::BadRange);
        }
        let n = n.min(total);
        return Ok((total - n, total - 1));
    }
    let start: u64 = a.parse().map_err(|_| CacheError::BadRange)?;
    if start >= total {
        return Err(CacheError::BadRange);
    }
    if b.is_empty() {
        Ok((start, total - 1))
    } else {
        let end: u64 = b.parse().map_err(|_| CacheError::BadRange)?;
        if end < start || end >= total {
            return Err(CacheError::BadRange);
        }
        Ok((start, end))
    }
}

struct Ticket {
    blob_id: String,
    action: Action,
    expires_at: u64,
    used: bool,
}

#[derive(Default)]
struct Inner {
    tickets: HashMap<String, Ticket>,
    sizes: HashMap<String, u64>,
}

/// Файл-кеш шифрованных сегментов на диске (`<blob_id>.blob`, права 0600).
pub struct VideoChunkCache {
    dir: PathBuf,
    quota_bytes: u64,
    max_chunk_bytes: u64,
    ttl_secs: u64,
    inner: Mutex<Inner>,
}

/// Выданный кусок файла для HTTP-ответа (200/206).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    pub bytes: Vec<u8>,
    pub total: u64,
    pub start: u64,
    pub end: u64,
    pub partial: bool,
}

impl VideoChunkCache {
    pub fn new(dir: PathBuf, quota_bytes: u64, max_chunk_bytes: u64, ttl_secs: u64) -> Self {
        let _ = fs::create_dir_all(&dir);
        let mut sizes = HashMap::new();
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if let Some(id) = name.strip_suffix(".blob") {
                    if is_blob_id(id) {
                        if let Ok(md) = e.metadata() {
                            if md.is_file() {
                                sizes.insert(id.to_string(), md.len());
                            }
                        }
                    }
                }
            }
        }
        Self {
            dir,
            quota_bytes,
            max_chunk_bytes,
            ttl_secs,
            inner: Mutex::new(Inner {
                tickets: HashMap::new(),
                sizes,
            }),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn max_chunk_bytes(&self) -> u64 {
        self.max_chunk_bytes
    }

    pub fn ttl_secs(&self) -> u64 {
        self.ttl_secs
    }

    pub fn quota_bytes(&self) -> u64 {
        self.quota_bytes
    }

    fn blob_path(&self, blob_id: &str) -> PathBuf {
        self.dir.join(format!("{blob_id}.blob"))
    }

    fn purge(inner: &mut Inner, now: u64) {
        inner.tickets.retain(|_, t| t.expires_at > now);
    }

    /// Выписать короткоживущий тикет на blob (действие `put` или `get`).
    pub fn issue(&self, blob_id: &str, action: Action, now: u64) -> Result<(String, u64), CacheError> {
        if !is_blob_id(blob_id) {
            return Err(CacheError::BadBlobId);
        }
        let mut inner = self.inner.lock().map_err(|_| CacheError::Io)?;
        Self::purge(&mut inner, now);
        if inner.tickets.len() >= MAX_TICKETS {
            return Err(CacheError::Busy);
        }
        let mut raw = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut raw);
        let ticket = hex::encode(raw);
        let expires_at = now.saturating_add(self.ttl_secs);
        inner.tickets.insert(
            ticket.clone(),
            Ticket {
                blob_id: blob_id.to_string(),
                action,
                expires_at,
                used: false,
            },
        );
        Ok((ticket, expires_at))
    }

    /// Принять шифроблоб по одноразовому тикету `put`.
    /// Содержимое проверяется по SHA-256: адрес — это хеш зашифрованного файла.
    pub fn put(&self, blob_id: &str, ticket: &str, bytes: &[u8], now: u64) -> Result<u64, CacheError> {
        if !is_blob_id(blob_id) {
            return Err(CacheError::BadBlobId);
        }
        let len = bytes.len() as u64;
        if len > self.max_chunk_bytes {
            return Err(CacheError::TooLarge);
        }
        if sha256_hex(bytes) != blob_id {
            return Err(CacheError::HashMismatch);
        }
        let mut inner = self.inner.lock().map_err(|_| CacheError::Io)?;
        {
            let t = inner.tickets.get_mut(ticket).ok_or(CacheError::BadTicket)?;
            if t.action != Action::Put {
                return Err(CacheError::WrongAction);
            }
            if t.blob_id != blob_id {
                return Err(CacheError::BadTicket);
            }
            if t.used {
                return Err(CacheError::TicketUsed);
            }
            if now >= t.expires_at {
                return Err(CacheError::TicketExpired);
            }
            t.used = true;
        }
        // Контент-адресация: тот же blob_id = те же байты. Повторная
        // загрузка идемпотентна и квоту не удваивает.
        if inner.sizes.contains_key(blob_id) && self.blob_path(blob_id).is_file() {
            return Ok(len);
        }
        let total: u64 = inner.sizes.values().sum();
        if total.saturating_add(len) > self.quota_bytes {
            return Err(CacheError::QuotaExceeded);
        }
        let tmp = self.dir.join(format!(".tmp-{ticket}"));
        let path = self.blob_path(blob_id);
        {
            let mut f = fs::File::create(&tmp).map_err(|_| CacheError::Io)?;
            f.write_all(bytes).map_err(|_| CacheError::Io)?;
            f.sync_all().ok();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
            }
        }
        if fs::rename(&tmp, &path).is_err() {
            let _ = fs::remove_file(&tmp);
            return Err(CacheError::Io);
        }
        inner.sizes.insert(blob_id.to_string(), len);
        Ok(len)
    }

    /// Отдать blob (или его Range) по тикету `get`.
    /// Тикет `get` многоразовый до истечения TTL, но привязан к одному blob_id.
    pub fn get(
        &self,
        blob_id: &str,
        ticket: &str,
        range_header: Option<&str>,
        now: u64,
    ) -> Result<Chunk, CacheError> {
        if !is_blob_id(blob_id) {
            return Err(CacheError::BadBlobId);
        }
        {
            let inner = self.inner.lock().map_err(|_| CacheError::Io)?;
            let t = inner.tickets.get(ticket).ok_or(CacheError::BadTicket)?;
            if t.action != Action::Get {
                return Err(CacheError::WrongAction);
            }
            if t.blob_id != blob_id {
                return Err(CacheError::BadTicket);
            }
            if now >= t.expires_at {
                return Err(CacheError::TicketExpired);
            }
        }
        let path = self.blob_path(blob_id);
        let mut f = fs::File::open(&path).map_err(|_| CacheError::NotFound)?;
        let total = f.metadata().map_err(|_| CacheError::Io)?.len();
        let (start, end, partial) = match range_header {
            None => {
                if total == 0 {
                    (0, 0, false)
                } else {
                    (0, total - 1, false)
                }
            }
            Some(h) => {
                let (s, e) = parse_range_header(h, total)?;
                (s, e, true)
            }
        };
        let len = if total == 0 { 0 } else { end - start + 1 };
        let mut buf = vec![0u8; len as usize];
        if len > 0 {
            f.seek(SeekFrom::Start(start)).map_err(|_| CacheError::Io)?;
            f.read_exact(&mut buf).map_err(|_| CacheError::Io)?;
        }
        Ok(Chunk {
            bytes: buf,
            total,
            start,
            end,
            partial,
        })
    }

    /// Удалить блоб из кеша по одноразовому тикету `delete`.
    ///
    /// Нужен для клиентского провайдера хранилища «relay» (Pro-кэш): контракт
    /// `BlobStore` требует, чтобы после `delete` блоб перестал существовать, а
    /// квота вернулась. Отсутствующий блоб — `NotFound` (не тихий успех).
    pub fn delete(&self, blob_id: &str, ticket: &str, now: u64) -> Result<u64, CacheError> {
        if !is_blob_id(blob_id) {
            return Err(CacheError::BadBlobId);
        }
        let mut inner = self.inner.lock().map_err(|_| CacheError::Io)?;
        {
            let t = inner.tickets.get_mut(ticket).ok_or(CacheError::BadTicket)?;
            if t.action != Action::Delete { return Err(CacheError::WrongAction); }
            if t.blob_id != blob_id { return Err(CacheError::BadTicket); }
            if t.used { return Err(CacheError::TicketUsed); }
            if now >= t.expires_at { return Err(CacheError::TicketExpired); }
            t.used = true;
        }
        let path = self.blob_path(blob_id);
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(CacheError::NotFound),
            Err(_) => return Err(CacheError::Io),
        }
        Ok(inner.sizes.remove(blob_id).unwrap_or(0))
    }

    pub fn has_blob(&self, blob_id: &str) -> bool {
        self.blob_path(blob_id).is_file()
    }

    pub fn used_bytes(&self) -> u64 {
        self.inner
            .lock()
            .map(|i| i.sizes.values().sum())
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "vault-video-chunks-{tag}-{}-{}",
            std::process::id(),
            now_unix()
        ));
        let _ = fs::remove_dir_all(&p);
        p
    }

    fn cache(tag: &str) -> (VideoChunkCache, PathBuf) {
        let dir = tmp_dir(tag);
        let c = VideoChunkCache::new(dir.clone(), 4096, 1024, 120);
        (c, dir)
    }

    #[test]
    fn blob_id_must_be_sha256_hex() {
        assert!(is_blob_id(&"a".repeat(64)));
        assert!(is_blob_id(&sha256_hex(b"x")));
        assert!(!is_blob_id(&"A".repeat(64)));
        assert!(!is_blob_id(&"a".repeat(63)));
        assert!(!is_blob_id("zz"));
    }

    #[test]
    fn put_then_get_roundtrip_and_range() {
        let (c, dir) = cache("roundtrip");
        let payload = b"encrypted-segment-bytes";
        let id = sha256_hex(payload);
        let now = 1000;
        let (tp, _) = c.issue(&id, Action::Put, now).expect("put ticket");
        assert_eq!(c.put(&id, &tp, payload, now).expect("put"), payload.len() as u64);
        assert!(c.has_blob(&id));
        let (tg, _) = c.issue(&id, Action::Get, now).expect("get ticket");
        let full = c.get(&id, &tg, None, now).expect("get full");
        assert_eq!(full.bytes, payload);
        assert_eq!((full.start, full.end, full.total, full.partial), (0, payload.len() as u64 - 1, payload.len() as u64, false));
        // Тикет get многоразовый до TTL (плеер делает несколько Range).
        let part = c.get(&id, &tg, Some("bytes=0-4"), now + 1).expect("range");
        assert_eq!(part.bytes, &payload[..5]);
        assert!(part.partial);
        assert_eq!(part.bytes.len(), 5);
        let tail = c.get(&id, &tg, Some("bytes=3-"), now + 2).expect("tail");
        assert_eq!(tail.bytes, &payload[3..]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn get_requires_ticket_and_rejects_foreign_blob() {
        let (c, dir) = cache("ticket");
        let a = b"alpha";
        let b = b"beta!!";
        let ida = sha256_hex(a);
        let idb = sha256_hex(b);
        let now = 500;
        let (tp, _) = c.issue(&ida, Action::Put, now).unwrap();
        c.put(&ida, &tp, a, now).unwrap();
        // без тикета
        assert_eq!(c.get(&ida, "", None, now), Err(CacheError::BadTicket));
        assert_eq!(c.get(&ida, "deadbeef", None, now), Err(CacheError::BadTicket));
        // тикет на другой blob
        let (tb, _) = c.issue(&idb, Action::Put, now).unwrap();
        assert_eq!(c.get(&ida, &tb, None, now), Err(CacheError::WrongAction));
        let (tga, _) = c.issue(&ida, Action::Get, now).unwrap();
        assert_eq!(c.get(&idb, &tga, None, now), Err(CacheError::BadTicket));
        // чужой put-тикет не отдаёт и не принимает чужой blob
        let (tb2, _) = c.issue(&idb, Action::Put, now).unwrap();
        assert_eq!(c.put(&ida, &tb2, a, now), Err(CacheError::BadTicket));
        // тот же blob с уже использованным put-тикетом — TicketUsed
        assert_eq!(c.put(&ida, &tp, a, now), Err(CacheError::TicketUsed));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ticket_expires_and_put_is_single_use() {
        let (c, dir) = cache("expiry");
        let payload = b"chunk";
        let id = sha256_hex(payload);
        let (tp, exp) = c.issue(&id, Action::Put, 100).unwrap();
        assert_eq!(exp, 220);
        assert_eq!(c.put(&id, &tp, payload, 220), Err(CacheError::TicketExpired));
        let (tp2, _) = c.issue(&id, Action::Put, 300).unwrap();
        assert_eq!(c.put(&id, &tp2, payload, 300).unwrap(), payload.len() as u64);
        assert_eq!(c.put(&id, &tp2, payload, 301), Err(CacheError::TicketUsed));
        let (tg, _) = c.issue(&id, Action::Get, 300).unwrap();
        assert_eq!(c.get(&id, &tg, None, 420), Err(CacheError::TicketExpired));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn put_rejects_wrong_hash_and_oversize_and_quota() {
        let (c, dir) = cache("limits");
        let payload = b"payload-data";
        let id = sha256_hex(payload);
        let (tp, _) = c.issue(&id, Action::Put, 10).unwrap();
        assert_eq!(c.put(&id, &tp, b"payload-datX", 10), Err(CacheError::HashMismatch));
        // тикет не сгорел на отказе: верные байты проходят
        assert_eq!(c.put(&id, &tp, payload, 10).unwrap(), payload.len() as u64);

        // больше max_chunk_bytes
        let big = vec![7u8; 1025];
        let big_id = sha256_hex(&big);
        let (tb, _) = c.issue(&big_id, Action::Put, 10).unwrap();
        assert_eq!(c.put(&big_id, &tb, &big, 10), Err(CacheError::TooLarge));

        // квота 100: уже занято 12, добавляем чанк на 95 → отказ
        let tight = VideoChunkCache::new(tmp_dir("quota"), 100, 1024, 120);
        let (tp, _) = tight.issue(&id, Action::Put, 10).unwrap();
        assert_eq!(tight.put(&id, &tp, payload, 10).unwrap(), payload.len() as u64);
        let more = vec![9u8; 95];
        let more_id = sha256_hex(&more);
        let (tm, _) = tight.issue(&more_id, Action::Put, 10).unwrap();
        assert_eq!(tight.put(&more_id, &tm, &more, 10), Err(CacheError::QuotaExceeded));
        assert_eq!(tight.used_bytes(), payload.len() as u64);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sizes_reload_from_disk_and_put_is_idempotent() {
        let dir = tmp_dir("reload");
        let payload = b"persisted-chunk";
        let id = sha256_hex(payload);
        {
            let c = VideoChunkCache::new(dir.clone(), 4096, 1024, 120);
            let (tp, _) = c.issue(&id, Action::Put, 1).unwrap();
            c.put(&id, &tp, payload, 1).unwrap();
        }
        let c2 = VideoChunkCache::new(dir.clone(), 4096, 1024, 120);
        assert_eq!(c2.used_bytes(), payload.len() as u64);
        assert!(c2.has_blob(&id));
        let (tp, _) = c2.issue(&id, Action::Put, 2).unwrap();
        assert_eq!(c2.put(&id, &tp, payload, 2).unwrap(), payload.len() as u64);
        assert_eq!(c2.used_bytes(), payload.len() as u64);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn range_parser_handles_forms_and_rejects_bad() {
        assert_eq!(parse_range_header("bytes=0-9", 100), Ok((0, 9)));
        assert_eq!(parse_range_header("bytes=10-", 100), Ok((10, 99)));
        assert_eq!(parse_range_header("bytes=-10", 100), Ok((90, 99)));
        assert_eq!(parse_range_header("bytes=-1000", 100), Ok((0, 99)));
        assert_eq!(parse_range_header("bytes=100-", 100), Err(CacheError::BadRange));
        assert_eq!(parse_range_header("bytes=9-3", 100), Err(CacheError::BadRange));
        assert_eq!(parse_range_header("bytes=0-100", 100), Err(CacheError::BadRange));
        assert_eq!(parse_range_header("bytes=0-1,5-6", 100), Err(CacheError::BadRange));
        assert_eq!(parse_range_header("items=0-1", 100), Err(CacheError::BadRange));
        assert_eq!(parse_range_header("bytes=0-0", 0), Err(CacheError::BadRange));
    }

    #[test]
    fn get_missing_blob_is_not_found() {
        let (c, dir) = cache("missing");
        let payload = b"ghost";
        let id = sha256_hex(payload);
        let (tg, _) = c.issue(&id, Action::Get, 5).unwrap();
        assert_eq!(c.get(&id, &tg, None, 5).map(|_| ()), Err(CacheError::NotFound));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_ticket_removes_blob_and_frees_quota() {
        let dir = tmp_dir("delete");
        let cache = VideoChunkCache::new(dir.clone(), 1024, 1024, 60);
        let payload = b"blob-for-delete".to_vec();
        let id = sha256_hex(&payload);
        let now = 100;
        let (tp, _) = cache.issue(&id, Action::Put, now).unwrap();
        cache.put(&id, &tp, &payload, now).unwrap();
        assert_eq!(cache.used_bytes(), payload.len() as u64);
        // delete-тикет нужен именно на delete: get-тикет не удаляет
        let (tg, _) = cache.issue(&id, Action::Get, now).unwrap();
        assert!(matches!(
            cache.delete(&id, &tg, now),
            Err(CacheError::WrongAction)
        ));
        assert!(cache.has_blob(&id), "чужой тикет не трогает блоб");
        let (td, _) = cache.issue(&id, Action::Delete, now).unwrap();
        let freed = cache.delete(&id, &td, now).unwrap();
        assert_eq!(freed, payload.len() as u64);
        assert_eq!(cache.used_bytes(), 0, "квота освобождена");
        assert!(!cache.has_blob(&id), "блоб удалён с диска");
        assert!(matches!(cache.delete(&id, &td, now), Err(CacheError::TicketUsed)));
    }
}
