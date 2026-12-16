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
/// Домен подписи билета на вход в комнату (выдаёт хост комнаты).
pub const TICKET_DOMAIN: &[u8] = b"sfera-room-ticket:v1\0";
/// Срок жизни билета: 5 минут (вход в комнату — короткое действие).
pub const TICKET_TTL_MS: u64 = 5 * 60 * 1000;
/// Домен подписи ключа комнаты (общий секрет шифрования аудио).
pub const ROOM_KEY_DOMAIN: &[u8] = b"sfera-room-key:v1\0";
/// Срок жизни выданного ключа комнаты: 6 часов (перевыпускается хостом).
pub const ROOM_KEY_TTL_MS: u64 = 6 * 60 * 60 * 1000;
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

/// Билет на вход: хост подписывает «участник <peer> может войти в комнату
/// <room_id> до <expires_at>». Нужен, чтобы вход в SFU-комнату не был открыт
/// всем (платная комната пускает только оплативших — билет выдаётся после
/// оплаты; mesh — только по билету от хоста).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomTicket {
    pub host: Author,
    pub room_id: String,
    pub peer: Author,
    pub issued_at: u64,
    pub expires_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRoomTicket {
    pub ticket: RoomTicket,
    pub sig: String,
}

/// Выдать билет участнику. Срок — ровно TICKET_TTL_MS.
pub fn issue_ticket(
    seed_hex: &str,
    room_id: &str,
    peer_pub_hex: &str,
    now_ms: u64,
) -> Result<SignedRoomTicket, String> {
    let host = Author::from_public_key_hex(&signing::public_key_hex(seed_hex)?)?;
    let peer = Author::from_public_key_hex(peer_pub_hex)?;
    let ticket = RoomTicket {
        host,
        room_id: room_id.to_string(),
        peer,
        issued_at: now_ms,
        expires_at: now_ms.saturating_add(TICKET_TTL_MS),
    };
    let sig = signing::sign_with_domain(TICKET_DOMAIN, seed_hex, &ticket)?;
    Ok(SignedRoomTicket { ticket, sig })
}

/// Билет верен: подпись хоста, срок не вышел, комната та же.
pub fn ticket_valid(signed: &SignedRoomTicket, room_id: &str, now_ms: u64) -> bool {
    signed.ticket.room_id == room_id
        && now_ms < signed.ticket.expires_at
        && signing::verify_with_domain(TICKET_DOMAIN, &signed.ticket, &signed.ticket.host, &signed.sig)
}

/// Можно ли пустить ещё одного участника: для mesh — жёсткий потолок 4,
/// для SFU — общий потолок max_peers. Подпись комнаты обязательна.
pub fn room_has_slot(signed: &SignedRoom, current_peers: u16, now_ms: u64) -> bool {
    if !is_room_open(signed, now_ms) {
        return false;
    }
    let cap = match signed.room.mode {
        RoomMode::Mesh => MESH_MAX_PEERS.min(signed.room.max_peers),
        RoomMode::Sfu => signed.room.max_peers,
    };
    current_peers < cap
}

/// Сигнальные кадры комнаты (управляющие, НЕ аудио): вход подтверждён,
/// комната полна, микрофон выключен/включён, участник вышел. Аудио идёт
/// отдельными непрозрачными кадрами (шифр — ключом комнаты), и релей их не
/// разбирает; разбирать управляющие кадры — задача клиентского ядра.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum RoomSignal {
    Joined { conn: u64, room: String },
    Full,
    Mute { conn: u64, muted: bool },
    Left { conn: u64 },
}

impl RoomSignal {
    /// Разобрать управляющий кадр. Неизвестное/битое — None (такой кадр
    /// считается медиа-данными и не должен ломать разбор управляющих).
    pub fn parse(text: &str) -> Option<RoomSignal> {
        serde_json::from_str(text).ok()
    }

    /// Управляющий это кадр или нет — по первому полю `t` из белого списка.
    pub fn is_control(text: &str) -> bool {
        matches!(
            serde_json::from_str::<serde_json::Value>(text)
                .ok()
                .and_then(|v| v.get("t").and_then(|t| t.as_str()).map(str::to_string))
                .as_deref(),
            Some("joined") | Some("full") | Some("mute") | Some("left")
        )
    }
}

/// Транспорт комнаты, выбранный по подписанному анонсу: mesh — прямой P2P
/// между участниками (≤4), sfu — через платный релей (`/relay/room-ws`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoomTransport {
    Mesh { max_peers: u16 },
    Sfu { max_peers: u16, paid: bool },
}

/// Почему вход в комнату невозможен (решение принимает ядро, адаптер только
/// показывает причину).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinDenied {
    RoomClosed,
    TicketInvalid,
    WrongPeer,
}

/// План входа участника `peer_fp` в комнату: комната открыта, билет выдан
/// именно этому участнику, подписан хостом и не истёк. Возвращает транспорт.
pub fn plan_join(
    room: &SignedRoom,
    ticket: &SignedRoomTicket,
    peer_fp: &str,
    now_ms: u64,
) -> Result<RoomTransport, JoinDenied> {
    if !is_room_open(room, now_ms) {
        return Err(JoinDenied::RoomClosed);
    }
    if !ticket_valid(ticket, &room.room.room_id, now_ms) {
        return Err(JoinDenied::TicketInvalid);
    }
    if ticket.ticket.peer.fp.as_str() != peer_fp
        || ticket.ticket.host.fp.as_str() != room.room.author.fp.as_str()
    {
        return Err(JoinDenied::WrongPeer);
    }
    Ok(match room.room.mode {
        RoomMode::Mesh => RoomTransport::Mesh { max_peers: room.room.max_peers.min(MESH_MAX_PEERS) },
        RoomMode::Sfu => RoomTransport::Sfu { max_peers: room.room.max_peers, paid: room.room.paid },
    })
}

/// Ключ комнаты: общий 32-байтный секрет шифрования аудио. Хост подписывает
/// его в конверте (домен `sfera-room-key:v1`) и раздаёт участникам адресно —
/// релей видит только шифрованные кадры и ключа не знает. Ключ живёт 6 часов,
/// затем хост перевыпускает его (ротация).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomKeyV1 {
    pub host: Author,
    pub room_id: String,
    /// 64 hex (32 байта), не все нули.
    pub key_hex: String,
    pub issued_at: u64,
    pub expires_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRoomKey {
    pub key: RoomKeyV1,
    pub sig: String,
}

fn normalize_room_key(key_hex: &str) -> Result<String, String> {
    let k = key_hex.trim().to_ascii_lowercase();
    if k.len() != 64 || !k.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("room key must be 32 bytes hex".to_string());
    }
    if k.bytes().all(|b| b == b'0') {
        return Err("room key must not be all zeros".to_string());
    }
    Ok(k)
}

/// Выдать подписанный ключ комнаты (хост комнаты). `now_ms` — момент выдачи.
pub fn issue_room_key(
    seed_hex: &str,
    room_id: &str,
    key_hex: &str,
    now_ms: u64,
) -> Result<SignedRoomKey, String> {
    if room_id.len() < 8 {
        return Err("room_id too short".to_string());
    }
    let host = Author::from_public_key_hex(&signing::public_key_hex(seed_hex)?)?;
    let key = RoomKeyV1 {
        host,
        room_id: room_id.to_string(),
        key_hex: normalize_room_key(key_hex)?,
        issued_at: now_ms,
        expires_at: now_ms.saturating_add(ROOM_KEY_TTL_MS),
    };
    let sig = signing::sign_with_domain(ROOM_KEY_DOMAIN, seed_hex, &key)?;
    Ok(SignedRoomKey { key, sig })
}

/// Ключ комнаты верен: подпись хоста, та же комната, не истёк.
pub fn room_key_valid(signed: &SignedRoomKey, room_id: &str, host_fp: &str, now_ms: u64) -> bool {
    signed.key.room_id == room_id
        && signed.key.host.fp.as_str() == host_fp
        && now_ms >= signed.key.issued_at
        && now_ms < signed.key.expires_at
        && signing::verify_with_domain(ROOM_KEY_DOMAIN, &signed.key, &signed.key.host, &signed.sig)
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
    fn plan_join_checks_room_ticket_host_and_peer() {
        let host_seed = seed();
        let peer_seed = "66".repeat(32);
        let peer_pub = signing::public_key_hex(&peer_seed).unwrap();
        let peer_fp = Author::from_public_key_hex(&peer_pub).unwrap().fp;
        let mesh = compose_room(&host_seed, 100, "aabbccdd11", "m", RoomMode::Mesh, 4).unwrap();
        let t = issue_ticket(&host_seed, "aabbccdd11", &peer_pub, 1_000).unwrap();
        assert_eq!(
            plan_join(&mesh, &t, peer_fp.as_str(), 1_001),
            Ok(RoomTransport::Mesh { max_peers: 4 }),
            "mesh-транспорт всегда упирается в 4"
        );
        // Просроченный билет и чужая комната — отказ.
        assert_eq!(plan_join(&mesh, &t, peer_fp.as_str(), 1_000 + TICKET_TTL_MS), Err(JoinDenied::TicketInvalid));
        let mut t2 = t.clone();
        t2.ticket.room_id = "другая".into();
        assert_eq!(plan_join(&mesh, &t2, peer_fp.as_str(), 1_001), Err(JoinDenied::TicketInvalid));
        // Закрытая комната — отказ (даже с валидным билетом).
        let mut closed = compose_room(&host_seed, 100, "aabbccdd11", "m", RoomMode::Mesh, 2).unwrap();
        closed.room.ends_at = Some(1_500);
        let csig = signing::sign_with_domain(ROOM_DOMAIN, &host_seed, &closed.room).unwrap();
        let closed = SignedRoom { room: closed.room, sig: csig };
        assert_eq!(plan_join(&closed, &t, peer_fp.as_str(), 1_600), Err(JoinDenied::RoomClosed));
        // SFU: транспорт платный.
        let sfu = compose_room(&host_seed, 100, "aabbccdd22", "s", RoomMode::Sfu, 100).unwrap();
        let ts = issue_ticket(&host_seed, "aabbccdd22", &peer_pub, 1_000).unwrap();
        assert_eq!(
            plan_join(&sfu, &ts, peer_fp.as_str(), 1_001),
            Ok(RoomTransport::Sfu { max_peers: 100, paid: true })
        );
    }

    #[test]
    fn room_signals_roundtrip_and_reject_foreign_frames() {
        let s = RoomSignal::Joined { conn: 7, room: "r1".into() };
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(text, r#"{"t":"joined","conn":7,"room":"r1"}"#);
        assert_eq!(RoomSignal::parse(&text), Some(s));
        assert!(RoomSignal::is_control(&text));
        assert_eq!(RoomSignal::parse(r#"{"t":"full"}"#), Some(RoomSignal::Full));
        assert!(RoomSignal::is_control(r#"{"t":"mute","conn":1,"muted":true}"#));
        // Медиа-кадр (не JSON или чужой тег) не управляющий и не ломает разбор.
        assert!(!RoomSignal::is_control("\u{0}binary-audio"));
        assert!(RoomSignal::parse(r#"{"t":"audio","data":1}"#).is_none());
        assert!(!RoomSignal::is_control(r#"{"t":"audio","data":1}"#));
    }

    #[test]
    fn room_key_is_signed_rotates_and_rejects_bad_keys() {
        let host_seed = seed();
        let host_fp = Author::from_public_key_hex(&signing::public_key_hex(&host_seed).unwrap()).unwrap().fp;
        let k = "ab".repeat(32);
        let s = issue_room_key(&host_seed, "aabbccdd11", &k, 1_000).unwrap();
        assert!(room_key_valid(&s, "aabbccdd11", host_fp.as_str(), 1_001));
        assert!(room_key_valid(&s, "aabbccdd11", host_fp.as_str(), 1_000 + ROOM_KEY_TTL_MS - 1));
        assert!(!room_key_valid(&s, "aabbccdd11", host_fp.as_str(), 1_000 + ROOM_KEY_TTL_MS), "ключ истёк — ротация");
        assert!(!room_key_valid(&s, "другая_комната", host_fp.as_str(), 1_001));
        assert!(!room_key_valid(&s, "aabbccdd11", "чужой_хост", 1_001));
        let mut bad = s.clone();
        bad.key.key_hex = "cd".repeat(32);
        assert!(!room_key_valid(&bad, "aabbccdd11", host_fp.as_str(), 1_001), "подмена ключа ломает подпись");
        assert!(issue_room_key(&host_seed, "aabbccdd11", &"00".repeat(32), 1).is_err());
        assert!(issue_room_key(&host_seed, "aabbccdd11", "zz", 1).is_err());
        assert!(issue_room_key(&host_seed, "short", &k, 1).is_err());
    }

    #[test]
    fn ticket_is_short_lived_and_bound_to_room() {
        let peer_seed = "66".repeat(32);
        let peer_pub = signing::public_key_hex(&peer_seed).unwrap();
        let t = issue_ticket(&seed(), "aabbccdd11", &peer_pub, 1_000).unwrap();
        assert!(ticket_valid(&t, "aabbccdd11", 1_000));
        assert!(ticket_valid(&t, "aabbccdd11", 1_000 + TICKET_TTL_MS - 1));
        assert!(!ticket_valid(&t, "aabbccdd11", 1_000 + TICKET_TTL_MS));
        assert!(!ticket_valid(&t, "другая_комната", 1_000));
        let mut bad = t.clone();
        bad.ticket.peer = t.ticket.host.clone();
        assert!(!ticket_valid(&bad, "aabbccdd11", 1_000));
    }

    #[test]
    fn room_slots_follow_mode_cap() {
        let mesh = compose_room(&seed(), 10, "aabbccdd11", "m", RoomMode::Mesh, 4).unwrap();
        assert!(room_has_slot(&mesh, 3, 10));
        assert!(!room_has_slot(&mesh, 4, 10), "mesh: пятый не войдёт");
        let sfu = compose_room(&seed(), 10, "aabbccdd11", "s", RoomMode::Sfu, 200).unwrap();
        assert!(room_has_slot(&sfu, 199, 10));
        assert!(!room_has_slot(&sfu, 200, 10));
        assert!(!room_has_slot(&mesh, 0, 10) == false);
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
