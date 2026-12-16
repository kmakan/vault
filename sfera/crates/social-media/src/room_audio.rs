//! Аудио-кадры голосовой комнаты: AEAD ChaCha20-Poly1305 ключом комнаты.
//!
//! Распределённая модель: ключ `key_hex` (32 байта из `RoomKeyV1`, подписан
//! хостом) известен только участникам; релей `/relay/room-ws` пересылает
//! непрозрачные кадры и не может ни расшифровать, ни подменить их. Кадр:
//! `seq(8 байт BE) || ciphertext || tag(16)`. Nonce = `0^4 || seq(8)`;
//! AAD = домен `sfera-room-audio:v1\0` + `room_id` — кадр одной комнаты нельзя
//! подсунуть в другую, повтор/перестановка seq отклоняются получателем.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};

/// Домен AAD аудио-кадра комнаты.
pub const ROOM_AUDIO_AAD: &[u8] = b"sfera-room-audio:v1\0";
/// Максимум зашифрованного кадра (короткий аудио-чанк, не файл).
pub const MAX_AUDIO_FRAME: usize = 16 * 1024;

fn parse_key(key_hex: &str) -> Result<Key, String> {
    let k = key_hex.trim().to_ascii_lowercase();
    let bytes = hex::decode(&k).map_err(|_| "room key must be hex".to_string())?;
    if bytes.len() != 32 {
        return Err("room key must be 32 bytes".to_string());
    }
    let mut key = Key::default();
    key.copy_from_slice(&bytes);
    Ok(key)
}

fn nonce_for(seq: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&seq.to_be_bytes());
    Nonce::from(n)
}

fn aad_for(room_id: &str) -> Vec<u8> {
    let mut aad = Vec::with_capacity(ROOM_AUDIO_AAD.len() + room_id.len());
    aad.extend_from_slice(ROOM_AUDIO_AAD);
    aad.extend_from_slice(room_id.as_bytes());
    aad
}

/// Зашифровать кадр: `seq(8 BE) || ciphertext || tag`.
pub fn seal_audio_frame(
    key_hex: &str,
    room_id: &str,
    seq: u64,
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    if room_id.is_empty() {
        return Err("room_id required".to_string());
    }
    if plaintext.is_empty() {
        return Err("empty audio frame".to_string());
    }
    if plaintext.len() + 16 + 8 > MAX_AUDIO_FRAME {
        return Err("audio frame too large".to_string());
    }
    let key = parse_key(key_hex)?;
    let cipher = ChaCha20Poly1305::new(&key);
    let aad = aad_for(room_id);
    let ct = cipher
        .encrypt(&nonce_for(seq), Payload { msg: plaintext, aad: &aad })
        .map_err(|_| "audio seal failed".to_string())?;
    let mut out = Vec::with_capacity(8 + ct.len());
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Расшифровать кадр и вернуть `(seq, plaintext)`. Чужой ключ/комната,
/// подмена байтов или длины — ошибка (AEAD тег не сходится).
pub fn open_audio_frame(
    key_hex: &str,
    room_id: &str,
    frame: &[u8],
) -> Result<(u64, Vec<u8>), String> {
    if room_id.is_empty() {
        return Err("room_id required".to_string());
    }
    if frame.len() < 8 + 16 || frame.len() > MAX_AUDIO_FRAME {
        return Err("bad audio frame length".to_string());
    }
    let key = parse_key(key_hex)?;
    let cipher = ChaCha20Poly1305::new(&key);
    let seq = u64::from_be_bytes(frame[..8].try_into().unwrap());
    let aad = aad_for(room_id);
    let pt = cipher
        .decrypt(&nonce_for(seq), Payload { msg: &frame[8..], aad: &aad })
        .map_err(|_| "audio open failed".to_string())?;
    Ok((seq, pt))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> String {
        "ab".repeat(32)
    }

    #[test]
    fn frame_roundtrip_and_seq_is_bound() {
        let pcm = vec![1u8, 2, 3, 250, 0, 42];
        let frame = seal_audio_frame(&key(), "room0001aa", 7, &pcm).unwrap();
        let (seq, out) = open_audio_frame(&key(), "room0001aa", &frame).unwrap();
        assert_eq!(seq, 7);
        assert_eq!(out, pcm);
        // Подмена seq в заголовке ломает расшифровку (nonce другой).
        let mut bad = frame.clone();
        bad[7] = 8;
        assert!(open_audio_frame(&key(), "room0001aa", &bad).is_err());
    }

    #[test]
    fn wrong_key_or_room_or_tamper_fails() {
        let frame = seal_audio_frame(&key(), "room0001aa", 1, b"audio").unwrap();
        assert!(open_audio_frame(&"cd".repeat(32), "room0001aa", &frame).is_err());
        assert!(open_audio_frame(&key(), "room0002bb", &frame).is_err(), "кадр другой комнаты");
        let mut bad = frame.clone();
        let n = bad.len();
        bad[n - 1] ^= 1;
        assert!(open_audio_frame(&key(), "room0001aa", &bad).is_err(), "подмена байта");
    }

    #[test]
    fn validation_edges() {
        assert!(seal_audio_frame("zz", "r", 0, b"x").is_err());
        assert!(seal_audio_frame(&key(), "", 0, b"x").is_err());
        assert!(seal_audio_frame(&key(), "r", 0, b"").is_err());
        let big = vec![0u8; MAX_AUDIO_FRAME];
        assert!(seal_audio_frame(&key(), "r", 0, &big).is_err());
        assert!(open_audio_frame(&key(), "r", &[0u8; 4]).is_err());
    }
}
