//! Vault Sfera — видеокадры комнаты (L7, план `docs/design/video-streaming.md`):
//! зашифрованный контейнер кадра и лимиты комнаты. Это отдельная фича, не эфир.
//!
//! Ключ комнаты — `RoomKeyV1` (подписан хостом; библиотечный контракт
//! `social-model::room`), известен только участникам. Контейнер кадра:
//! `magic[8] "SFVIDEO1" ‖ ver u8 ‖ flags u8 ‖ seq u64 BE ‖ ts_ms u64 BE ‖
//!  sender_len u16 BE ‖ sender[..] ‖ ciphertext+tag(16)`.
//! Nonce = `sha256(sender)[..4] ‖ seq u64 BE` (у разных отправителей разные
//! nonce при одном seq), AAD = домен `sfera-room-video:v1\0` ‖ `room_id` ‖ 0 ‖
//! заголовок — кадр нельзя подсунуть в другую комнату, подменить отправителя,
//! seq, время или флаг ключевого кадра. Релей кадры не расшифровывает.

use std::collections::BTreeSet;

use aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use social_model::room::RoomKeyV1;

/// Домен AAD видеокадра комнаты.
pub const ROOM_VIDEO_AAD: &[u8] = b"sfera-room-video:v1\0";
/// Домен вывода ключа видео-дорожки из ключа комнаты (`RoomKeyV1`):
/// аудио-дорожка использует ключ комнаты напрямую, видео — отдельный ключ,
/// выведенный из ключа комнаты и `room_id` (утечка/повтор nonce в одной
/// дорожке не затрагивает другую).
pub const ROOM_VIDEO_KEY_DOMAIN: &[u8] = b"sfera-room-video-key:v1\0";
/// Магия контейнера кадра.
pub const FRAME_MAGIC: &[u8; 8] = b"SFVIDEO1";
pub const FRAME_VERSION: u8 = 1;
pub const FLAG_KEYFRAME: u8 = 0x01;
/// Потолок одного зашифрованного кадра (короткий видео-чанк, не файл).
pub const MAX_VIDEO_FRAME: usize = 256 * 1024;
pub const MAX_SENDER_LEN: usize = 64;
/// Лимиты комнаты: бесплатная mesh-комната до 4, платная SFU до 32.
pub const ROOM_MESH_MAX_PARTICIPANTS: usize = 4;
pub const ROOM_SFU_MAX_PARTICIPANTS: usize = 32;
/// Окно защиты от повторов по умолчанию (кадров на отправителя).
pub const SEQ_WINDOW_DEFAULT: u64 = 256;

const NONCE_PREFIX_LEN: usize = 4;
const TAG_LEN: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenedVideoFrame {
    pub seq: u64,
    pub ts_ms: u64,
    pub keyframe: bool,
    pub sender: String,
    pub payload: Vec<u8>,
}

fn parse_key_bytes(key_hex: &str) -> Result<[u8; 32], String> {
    let k = key_hex.trim().to_ascii_lowercase();
    let bytes = hex::decode(&k).map_err(|_| "room key must be hex".to_string())?;
    if bytes.len() != 32 {
        return Err("room key must be 32 bytes".to_string());
    }
    if bytes.iter().all(|b| *b == 0) {
        return Err("room key must not be all zeros".to_string());
    }
    let mut raw = [0u8; 32];
    raw.copy_from_slice(&bytes);
    Ok(raw)
}

/// Ключ видео-дорожки: SHA-256(домен ‖ ключ комнаты ‖ room_id), 32 байта.
fn derive_key(raw: &[u8; 32], room_id: &str) -> Key {
    let mut h = Sha256::new();
    h.update(ROOM_VIDEO_KEY_DOMAIN);
    h.update(raw);
    h.update(room_id.as_bytes());
    let digest = h.finalize();
    let mut key = Key::default();
    key.copy_from_slice(&digest[..32]);
    key
}

fn nonce_for(sender: &str, seq: u64) -> Nonce {
    let hash = Sha256::digest(sender.as_bytes());
    let mut n = [0u8; 12];
    n[..NONCE_PREFIX_LEN].copy_from_slice(&hash[..NONCE_PREFIX_LEN]);
    n[NONCE_PREFIX_LEN..].copy_from_slice(&seq.to_be_bytes());
    Nonce::from(n)
}

fn aad_for(room_id: &str, header: &[u8]) -> Vec<u8> {
    let mut aad = Vec::with_capacity(ROOM_VIDEO_AAD.len() + room_id.len() + 1 + header.len());
    aad.extend_from_slice(ROOM_VIDEO_AAD);
    aad.extend_from_slice(room_id.as_bytes());
    aad.push(0);
    aad.extend_from_slice(header);
    aad
}

fn encode_header(sender: &str, seq: u64, ts_ms: u64, keyframe: bool) -> Vec<u8> {
    let sb = sender.as_bytes();
    let mut h = Vec::with_capacity(8 + 1 + 1 + 8 + 8 + 2 + sb.len());
    h.extend_from_slice(FRAME_MAGIC);
    h.push(FRAME_VERSION);
    h.push(if keyframe { FLAG_KEYFRAME } else { 0 });
    h.extend_from_slice(&seq.to_be_bytes());
    h.extend_from_slice(&ts_ms.to_be_bytes());
    h.extend_from_slice(&(sb.len() as u16).to_be_bytes());
    h.extend_from_slice(sb);
    h
}

struct Header {
    seq: u64,
    ts_ms: u64,
    keyframe: bool,
    sender: String,
}

fn parse_header(frame: &[u8]) -> Result<(Header, usize), String> {
    if frame.len() < 8 + 1 + 1 + 8 + 8 + 2 + TAG_LEN {
        return Err("bad video frame length".to_string());
    }
    if &frame[..8] != FRAME_MAGIC {
        return Err("bad video frame magic".to_string());
    }
    if frame[8] != FRAME_VERSION {
        return Err("unsupported video frame version".to_string());
    }
    let flags = frame[9];
    if flags & !FLAG_KEYFRAME != 0 {
        return Err("unknown video frame flags".to_string());
    }
    let seq = u64::from_be_bytes(frame[10..18].try_into().unwrap());
    let ts_ms = u64::from_be_bytes(frame[18..26].try_into().unwrap());
    let sender_len = u16::from_be_bytes([frame[26], frame[27]]) as usize;
    if sender_len == 0 || sender_len > MAX_SENDER_LEN {
        return Err("bad sender length".to_string());
    }
    let header_len = 28 + sender_len;
    if frame.len() < header_len + TAG_LEN {
        return Err("truncated video frame".to_string());
    }
    let sender = std::str::from_utf8(&frame[28..header_len])
        .map_err(|_| "sender is not utf-8".to_string())?
        .to_string();
    Ok((
        Header {
            seq,
            ts_ms,
            keyframe: flags & FLAG_KEYFRAME != 0,
            sender,
        },
        header_len,
    ))
}

/// Зашифровать видеокадр комнаты. `keyframe` — флаг ключевого кадра.
#[allow(clippy::too_many_arguments)]
pub fn seal_video_frame(
    key_hex: &str,
    room_id: &str,
    sender: &str,
    seq: u64,
    ts_ms: u64,
    keyframe: bool,
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    if room_id.trim().is_empty() {
        return Err("room_id required".to_string());
    }
    if sender.trim().is_empty() || sender.len() > MAX_SENDER_LEN {
        return Err("bad sender".to_string());
    }
    if plaintext.is_empty() {
        return Err("empty video frame".to_string());
    }
    let header = encode_header(sender, seq, ts_ms, keyframe);
    if header.len() + plaintext.len() + TAG_LEN > MAX_VIDEO_FRAME {
        return Err("video frame too large".to_string());
    }
    let raw = parse_key_bytes(key_hex)?;
    let key = derive_key(&raw, room_id);
    let cipher = ChaCha20Poly1305::new(&key);
    let aad = aad_for(room_id, &header);
    let ct = cipher
        .encrypt(
            &nonce_for(sender, seq),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| "video seal failed".to_string())?;
    let mut out = Vec::with_capacity(header.len() + ct.len());
    out.extend_from_slice(&header);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Расшифровать и проверить кадр комнаты. Чужой ключ/комната, подмена
/// заголовка (отправитель, seq, время, флаг), обрезка или мусор — ошибка.
pub fn open_video_frame(
    key_hex: &str,
    room_id: &str,
    frame: &[u8],
) -> Result<OpenedVideoFrame, String> {
    if room_id.trim().is_empty() {
        return Err("room_id required".to_string());
    }
    if frame.len() > MAX_VIDEO_FRAME {
        return Err("video frame too large".to_string());
    }
    let (header, header_len) = parse_header(frame)?;
    let raw = parse_key_bytes(key_hex)?;
    let key = derive_key(&raw, room_id);
    let cipher = ChaCha20Poly1305::new(&key);
    let aad = aad_for(room_id, &frame[..header_len]);
    let pt = cipher
        .decrypt(
            &nonce_for(&header.sender, header.seq),
            Payload {
                msg: &frame[header_len..],
                aad: &aad,
            },
        )
        .map_err(|_| "video open failed".to_string())?;
    if pt.is_empty() {
        return Err("empty video payload".to_string());
    }
    Ok(OpenedVideoFrame {
        seq: header.seq,
        ts_ms: header.ts_ms,
        keyframe: header.keyframe,
        sender: header.sender,
        payload: pt,
    })
}

/// Ключ комнаты из библиотечного контракта `RoomKeyV1`: та же комната,
/// не истёк, ключ — 32 ненулевых байта hex.
pub fn key_from_room_key(key: &RoomKeyV1, room_id: &str, now_ms: u64) -> Result<String, String> {
    let rid = room_id.trim();
    if rid.is_empty() || key.room_id != rid {
        return Err("room key is for another room".to_string());
    }
    if key.expires_at <= now_ms {
        return Err("room key expired".to_string());
    }
    parse_key_bytes(&key.key_hex)?;
    Ok(key.key_hex.trim().to_ascii_lowercase())
}

/// Режим комнаты по тарифу: бесплатно — mesh (≤4), Pro — SFU (≤32).
pub fn room_video_mode(paid: bool) -> &'static str {
    if paid {
        "sfu"
    } else {
        "mesh"
    }
}

/// Проверка числа участников по тарифу (1..=лимит).
pub fn check_room_video_plan(paid: bool, participants: usize) -> Result<&'static str, String> {
    let max = if paid {
        ROOM_SFU_MAX_PARTICIPANTS
    } else {
        ROOM_MESH_MAX_PARTICIPANTS
    };
    if participants == 0 || participants > max {
        return Err(format!(
            "room video {} supports 1..={max} participants, got {participants}",
            room_video_mode(paid)
        ));
    }
    Ok(room_video_mode(paid))
}

/// Защита от повторов/старых кадров отправителя в окне `width`.
#[derive(Clone, Debug)]
pub struct SeqWindow {
    width: u64,
    highest: Option<u64>,
    seen: BTreeSet<u64>,
}

impl SeqWindow {
    pub fn new(width: u64) -> Self {
        Self {
            width: width.max(1),
            highest: None,
            seen: BTreeSet::new(),
        }
    }

    /// Принять seq, если он новый и не старше окна; иначе `false`.
    pub fn accept(&mut self, seq: u64) -> bool {
        if self.seen.contains(&seq) {
            return false;
        }
        if let Some(h) = self.highest {
            if seq.saturating_add(self.width) <= h {
                return false;
            }
        }
        self.seen.insert(seq);
        if self.highest.map_or(true, |h| seq > h) {
            self.highest = Some(seq);
            let cutoff = seq.saturating_sub(self.width);
            self.seen.retain(|s| *s > cutoff);
        }
        true
    }

    pub fn highest(&self) -> Option<u64> {
        self.highest
    }
}
