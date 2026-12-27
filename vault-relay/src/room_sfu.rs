//! SFU-релей комнат: сервер ТОЛЬКО пересылает пакеты между участниками
//! одной комнаты и не декодирует их (медиа зашифровано сквозным ключом
//! комнаты; сервер оперирует непрозрачными байтами). Правила входа и потолок
//! участников приходят снаружи (из подписанного анонса комнаты в ядре Sfera:
//! mesh ≤ 4 и бесплатно, sfu — платно), здесь — учёт слотов и адресация.
//!
//! Модуль аддитивный: существующие маршруты релея его не используют, пока
//! не подключён WebSocket-маршрут `/ws/room` (следующий шаг).

use std::collections::HashMap;

/// Лимиты видеокомнаты (L7, план docs/design/video-streaming.md):
/// бесплатно mesh ≤ 4, платно SFU ≤ 32.
pub const VIDEO_MESH_MAX_PARTICIPANTS: u16 = 4;
pub const VIDEO_SFU_MAX_PARTICIPANTS: u16 = 32;

/// Потолок видеокомнаты по тарифу токена и запросу клиента.
/// Платный SFU без платного тарифа — ошибка (релей не даёт обойти оплату).
pub fn video_room_cap(
    paid_plan: bool,
    request_paid: bool,
    requested_cap: u16,
) -> Result<u16, &'static str> {
    if request_paid && !paid_plan {
        return Err("paid plan required for video sfu");
    }
    if request_paid {
        Ok(if requested_cap == 0 {
            VIDEO_SFU_MAX_PARTICIPANTS
        } else {
            requested_cap.min(VIDEO_SFU_MAX_PARTICIPANTS)
        })
    } else {
        if requested_cap > VIDEO_MESH_MAX_PARTICIPANTS {
            return Err("mesh video room supports at most 4 participants");
        }
        Ok(if requested_cap == 0 {
            VIDEO_MESH_MAX_PARTICIPANTS
        } else {
            requested_cap
        })
    }
}

/// Участник комнаты: id соединения (не личность) и ключ-маршрут получателя.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Participant {
    pub conn_id: u64,
}

#[derive(Debug, Default)]
struct RoomState {
    cap: u16,
    paid: bool,
    peers: Vec<Participant>,
    /// Счётчик пересланных пакетов — основа для платной тарификации SFU.
    forwarded: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum JoinError {
    UnknownRoom,
    RoomFull,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SfuStats {
    pub forwarded: u64,
}

/// Реестр комнат SFU. Комната создаётся хостом с явным потолком и признаком
/// платности; пакеты непрозрачны.
#[derive(Debug, Default)]
pub struct SfuRooms {
    rooms: HashMap<String, RoomState>,
}

impl SfuRooms {
    pub fn new() -> Self {
        Self::default()
    }

    /// Создать комнату (хост уже проверил подпись анонса в ядре).
    pub fn create_room(&mut self, room_id: &str, cap: u16, paid: bool) {
        if room_id.is_empty() || cap == 0 {
            return;
        }
        self.rooms.insert(
            room_id.to_string(),
            RoomState { cap, paid, peers: Vec::new(), forwarded: 0 },
        );
    }

    /// Войти в комнату. Потолок — жёсткий (слоты не перепродаются).
    pub fn join(&mut self, room_id: &str, conn_id: u64) -> Result<(), JoinError> {
        let room = self.rooms.get_mut(room_id).ok_or(JoinError::UnknownRoom)?;
        if room.peers.iter().any(|p| p.conn_id == conn_id) {
            return Ok(());
        }
        if room.peers.len() >= room.cap as usize {
            return Err(JoinError::RoomFull);
        }
        room.peers.push(Participant { conn_id });
        Ok(())
    }

    /// Выйти; пустая комната удаляется (сервер не держит состояние комнаты
    /// после ухода последнего — распределённая модель).
    pub fn leave(&mut self, room_id: &str, conn_id: u64) {
        if let Some(room) = self.rooms.get_mut(room_id) {
            room.peers.retain(|p| p.conn_id != conn_id);
            if room.peers.is_empty() {
                self.rooms.remove(room_id);
            }
        }
    }

    /// Разослать непрозрачный пакет остальным участникам комнаты. Возвращает
    /// id получателей (копия байтов не нужна — вызывающий рассылает тот же
    /// буфер). Пакет не разбирается и не изменяется.
    pub fn route(&mut self, room_id: &str, from: u64, payload: &[u8]) -> Vec<u64> {
        let Some(room) = self.rooms.get_mut(room_id) else {
            return Vec::new();
        };
        if !room.peers.iter().any(|p| p.conn_id == from) {
            return Vec::new();
        }
        let targets: Vec<u64> = room
            .peers
            .iter()
            .filter(|p| p.conn_id != from)
            .map(|p| p.conn_id)
            .collect();
        if !payload.is_empty() && !targets.is_empty() {
            room.forwarded = room.forwarded.saturating_add(1);
        }
        targets
    }

    pub fn stats(&self, room_id: &str) -> Option<SfuStats> {
        self.rooms.get(room_id).map(|r| SfuStats { forwarded: r.forwarded })
    }

    pub fn peers_in(&self, room_id: &str) -> usize {
        self.rooms.get(room_id).map(|r| r.peers.len()).unwrap_or(0)
    }

    pub fn is_paid(&self, room_id: &str) -> bool {
        self.rooms.get(room_id).map(|r| r.paid).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_is_enforced_and_empty_room_is_dropped() {
        let mut sfu = SfuRooms::new();
        sfu.create_room("r1", 2, true);
        assert_eq!(sfu.join("r1", 1), Ok(()));
        assert_eq!(sfu.join("r1", 2), Ok(()));
        assert_eq!(sfu.join("r1", 3), Err(JoinError::RoomFull));
        assert_eq!(sfu.peers_in("r1"), 2);
        sfu.leave("r1", 1);
        sfu.leave("r1", 2);
        assert_eq!(sfu.peers_in("r1"), 0);
        assert_eq!(sfu.join("r1", 4), Err(JoinError::UnknownRoom), "пустая комната удалена");
    }

    #[test]
    fn route_is_opaque_and_targets_other_peers_only() {
        let mut sfu = SfuRooms::new();
        sfu.create_room("r1", 3, true);
        sfu.join("r1", 10).unwrap();
        sfu.join("r1", 11).unwrap();
        sfu.join("r1", 12).unwrap();
        let payload = [0xAB, 0x00, 0xFF, 0x13];
        let mut targets = sfu.route("r1", 10, &payload);
        targets.sort();
        assert_eq!(targets, vec![11, 12]);
        assert_eq!(sfu.stats("r1").unwrap().forwarded, 1);
        // Не участник комнаты ничего не рассылает.
        assert!(sfu.route("r1", 99, &payload).is_empty());
        // И в другую комнату пакет не утекает.
        sfu.create_room("r2", 2, false);
        sfu.join("r2", 20).unwrap();
        assert!(sfu.route("r2", 10, &payload).is_empty());
        assert_eq!(sfu.stats("r2").unwrap().forwarded, 0);
    }

    #[test]
    fn paid_flag_and_unknown_room() {
        let mut sfu = SfuRooms::new();
        assert_eq!(sfu.join("nope", 1), Err(JoinError::UnknownRoom));
        assert!(!sfu.is_paid("nope"));
        sfu.create_room("free", 4, false);
        sfu.create_room("paid", 200, true);
        assert!(!sfu.is_paid("free"));
        assert!(sfu.is_paid("paid"));
        sfu.create_room("", 4, false);
        assert_eq!(sfu.join("", 1), Err(JoinError::UnknownRoom));
    }
    #[test]
    fn video_room_cap_enforces_mesh_and_paid_sfu_limits() {
        assert_eq!(video_room_cap(false, false, 0), Ok(4));
        assert_eq!(video_room_cap(false, false, 4), Ok(4));
        assert_eq!(
            video_room_cap(false, false, 5),
            Err("mesh video room supports at most 4 participants")
        );
        assert_eq!(
            video_room_cap(false, true, 8),
            Err("paid plan required for video sfu"),
            "SFU без платного тарифа закрыт"
        );
        assert_eq!(video_room_cap(true, true, 0), Ok(32));
        assert_eq!(video_room_cap(true, true, 16), Ok(16));
        assert_eq!(video_room_cap(true, true, 100), Ok(32), "потолок SFU 32");
        // платный тариф может открыть и mesh-комнату (не SFU)
        assert_eq!(video_room_cap(true, false, 0), Ok(4));
        assert_eq!(video_room_cap(true, false, 5), Err("mesh video room supports at most 4 participants"));
    }

}
