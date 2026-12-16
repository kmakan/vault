//! Голосовая комната (`room_v1`): подписанный анонс аудио-комнаты.
//!
//! Распределённая модель: комната — подписанная запись автора (домен
//! `sfera-room:v1\0`). Сервер в комнате только транспорт для крупных комнат
//! (SFU-релей, пакеты без декодирования); малые комнаты (≤ 4 участников) идут
//! P2P mesh бесплатно. Модель задаёт правило: mesh-комната не может быть
//! больше 4 участников, а SFU-режим — платный (`paid: true`), это и есть
//! канал дохода.

use serde::{Deserialize, Serialize};

use crate::post as signing;
use crate::Author;

/// Домен подписи анонса комнаты.
pub const ROOM_DOMAIN: &[u8] = b"sfera-room:v1\0";
/// Потолок бесплатной mesh-комнаты.
pub const MESH_MAX_PEERS: u16 = 4;
/// Абсолютный потолок комнаты.
pub const ROOM_MAX_PEERS: u16 = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoomMode {
    Mesh,
    Sfu,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomV1 {
    pub author: Author,
    /// Когда создана (мс Unix).
    pub ts: u64,
    /// Когда закрывается (мс Unix); None — пока хост не закроет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<u64>,
    /// Идентификатор комнаты (hex, из случайного числа хоста).
    pub room_id: String,
    pub title: String,
    pub mode: RoomMode,
    pub max_peers: u16,
    /// Комната платная (SFU-режим обязан быть платным).
    pub paid: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRoom {
    pub room: RoomV1,
    pub sig: String,
}

impl RoomV1 {
    pub fn validate(&self) -> Result<(), String> {
        if self.title.trim().is_empty() {
            return Err("room title is empty".to_string());
        }
        if self.room_id.len() < 8 {
            return Err("room_id too short".to_string());
        }
        if self.max_peers == 0 || self.max_peers > ROOM_MAX_PEERS {
            return Err("room max_peers out of range".to_string());
        }
        if let Some(end) = self.ends_at {
            if end <= self.ts {
                return Err("room ends_at must be after ts".to_string());
            }
        }
        match self.mode {
            RoomMode::Mesh => {
                if self.max_peers > MESH_MAX_PEERS {
                    return Err("mesh room cannot exceed 4 peers".to_string());
                }
                if self.paid {
                    return Err("mesh room must be free".to_string());
                }
            }
            RoomMode::Sfu => {
                if !self.paid {
                    return Err("sfu room must be paid".to_string());
                }
            }
        }
        if self.author.pub_key.is_empty() {
            return Err("room author has no key".to_string());
        }
        Ok(())
    }
}

/// Собрать и подписать анонс комнаты.
pub fn compose_room(
    seed_hex: &str,
    ts: u64,
    room_id: &str,
    title: &str,
    mode: RoomMode,
    max_peers: u16,
) -> Result<SignedRoom, String> {
    let pub_hex = signing::public_key_hex(seed_hex)?;
    let author = Author::from_public_key_hex(&pub_hex)?;
    let room = RoomV1 {
        author,
        ts,
        ends_at: None,
        room_id: room_id.to_string(),
        title: title.to_string(),
        mode,
        max_peers,
        paid: mode == RoomMode::Sfu,
    };
    room.validate()?;
    let sig = signing::sign_with_domain(ROOM_DOMAIN, seed_hex, &room)?;
    Ok(SignedRoom { room, sig })
}

pub fn verify_room(signed: &SignedRoom) -> bool {
    signed.room.validate().is_ok()
        && signing::verify_with_domain(ROOM_DOMAIN, &signed.room, &signed.room.author, &signed.sig)
}

/// Комната открыта в момент now_ms: подпись верна и (если есть конец) не вышла.
pub fn is_room_open(signed: &SignedRoom, now_ms: u64) -> bool {
    verify_room(signed) && signed.room.ends_at.map(|e| now_ms < e).unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed() -> String { "77".repeat(32) }

    #[test]
    fn mesh_room_is_free_and_capped_at_four() {
        let r = compose_room(&seed(), 10, "aabbccdd11", "Вечерний эфир", RoomMode::Mesh, 4).unwrap();
        assert!(verify_room(&r));
        assert!(!r.room.paid);
        assert!(compose_room(&seed(), 10, "aabbccdd11", "x", RoomMode::Mesh, 5).is_err());
        assert!(is_room_open(&r, 10));
    }

    #[test]
    fn sfu_room_is_paid_and_has_no_small_cap() {
        let r = compose_room(&seed(), 10, "aabbccdd11", "Прямой эфир", RoomMode::Sfu, 200).unwrap();
        assert!(r.room.paid, "SFU-комната всегда платная");
        let mut free = r.clone();
        free.room.paid = false;
        assert!(!verify_room(&free), "бесплатный SFU отклоняется проверкой");
    }

    #[test]
    fn room_validation_edges() {
        assert!(compose_room(&seed(), 10, "short", "x", RoomMode::Mesh, 2).is_err());
        assert!(compose_room(&seed(), 10, "aabbccdd11", "  ", RoomMode::Mesh, 2).is_err());
        assert!(compose_room(&seed(), 10, "aabbccdd11", "x", RoomMode::Mesh, 0).is_err());
    }

    #[test]
    fn closed_and_tampered_room_fail() {
        let mut r = compose_room(&seed(), 10, "aabbccdd11", "x", RoomMode::Mesh, 2).unwrap();
        r.room.ends_at = Some(100);
        let sig = signing::sign_with_domain(ROOM_DOMAIN, &seed(), &r.room).unwrap();
        let r = SignedRoom { room: r.room, sig };
        assert!(is_room_open(&r, 99));
        assert!(!is_room_open(&r, 100));
        let mut bad = r.clone();
        bad.room.title = "подмена".into();
        assert!(!verify_room(&bad));
    }
}
