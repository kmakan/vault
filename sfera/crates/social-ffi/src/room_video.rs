//! Тонкий FFI видеокадров комнаты (L7, план `docs/design/video-streaming.md`):
//! только base64 и вызовы чистых правил `room-video`. Ключ комнаты приходит
//! из существующей команды ключа комнаты и в DTO не возвращается.

use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::{check, CommandError, API_VERSION};

fn b64() -> &'static base64::engine::GeneralPurpose {
    &base64::engine::general_purpose::STANDARD
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoomVideoSealRequest {
    pub v: u8,
    pub key_hex: String,
    pub room_id: String,
    pub sender: String,
    pub seq: u64,
    pub ts_ms: u64,
    #[serde(default)]
    pub keyframe: bool,
    pub payload_base64: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoomVideoFrameDto {
    pub v: u8,
    pub frame_base64: String,
    pub frame_size: u64,
}

/// Зашифровать видеокадр комнаты ключом `RoomKeyV1` (ключ остаётся в Rust).
pub fn seal_at(req: RoomVideoSealRequest) -> Result<RoomVideoFrameDto, CommandError> {
    check(req.v)?;
    let payload = b64()
        .decode(req.payload_base64.as_bytes())
        .map_err(|e| CommandError::input(format!("room video payload base64: {e}")))?;
    let frame = room_video::seal_video_frame(
        &req.key_hex,
        &req.room_id,
        &req.sender,
        req.seq,
        req.ts_ms,
        req.keyframe,
        &payload,
    )
    .map_err(CommandError::input)?;
    Ok(RoomVideoFrameDto {
        v: API_VERSION,
        frame_base64: b64().encode(&frame),
        frame_size: frame.len() as u64,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoomVideoOpenRequest {
    pub v: u8,
    pub key_hex: String,
    pub room_id: String,
    pub frame_base64: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoomVideoOpenedDto {
    pub v: u8,
    pub seq: u64,
    pub ts_ms: u64,
    pub keyframe: bool,
    pub sender: String,
    pub payload_base64: String,
    pub payload_size: u64,
}

/// Расшифровать и проверить видеокадр комнаты (чужая комната/ключ/подмена — ошибка).
pub fn open_at(req: RoomVideoOpenRequest) -> Result<RoomVideoOpenedDto, CommandError> {
    check(req.v)?;
    let frame = b64()
        .decode(req.frame_base64.as_bytes())
        .map_err(|e| CommandError::input(format!("room video frame base64: {e}")))?;
    let opened = room_video::open_video_frame(&req.key_hex, &req.room_id, &frame)
        .map_err(CommandError::input)?;
    Ok(RoomVideoOpenedDto {
        v: API_VERSION,
        seq: opened.seq,
        ts_ms: opened.ts_ms,
        keyframe: opened.keyframe,
        sender: opened.sender,
        payload_size: opened.payload.len() as u64,
        payload_base64: b64().encode(&opened.payload),
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoomVideoPlanRequest {
    pub v: u8,
    pub paid: bool,
    pub participants: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoomVideoPlanDto {
    pub v: u8,
    pub mode: String,
    pub allowed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Режим комнаты по тарифу: бесплатно mesh ≤ 4, Pro SFU ≤ 32.
pub fn plan_at(req: RoomVideoPlanRequest) -> Result<RoomVideoPlanDto, CommandError> {
    check(req.v)?;
    let mode = room_video::room_video_mode(req.paid).to_string();
    match room_video::check_room_video_plan(req.paid, req.participants as usize) {
        Ok(mode) => Ok(RoomVideoPlanDto {
            v: API_VERSION,
            mode: mode.to_string(),
            allowed: true,
            error: None,
        }),
        Err(e) => Ok(RoomVideoPlanDto {
            v: API_VERSION,
            mode,
            allowed: false,
            error: Some(e),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> String {
        "ab".repeat(32)
    }

    #[test]
    fn seal_open_roundtrip_and_dto_hides_key() {
        let payload = b64().encode(b"video-frame-payload");
        let sealed = seal_at(RoomVideoSealRequest {
            v: API_VERSION,
            key_hex: key(),
            room_id: "room0001aa".into(),
            sender: "aa:bb".into(),
            seq: 5,
            ts_ms: 777,
            keyframe: true,
            payload_base64: payload.clone(),
        })
        .unwrap();
        assert!(sealed.frame_size > 16);
        let json = serde_json::to_string(&sealed).unwrap();
        assert!(!json.contains(&key()), "ключ комнаты не выходит в DTO");
        let opened = open_at(RoomVideoOpenRequest {
            v: API_VERSION,
            key_hex: key(),
            room_id: "room0001aa".into(),
            frame_base64: sealed.frame_base64.clone(),
        })
        .unwrap();
        assert_eq!(opened.seq, 5);
        assert_eq!(opened.ts_ms, 777);
        assert!(opened.keyframe);
        assert_eq!(opened.sender, "aa:bb");
        assert_eq!(opened.payload_base64, payload);
        assert_eq!(opened.payload_size, 19);
    }

    #[test]
    fn open_rejects_wrong_room_and_bad_base64() {
        let sealed = seal_at(RoomVideoSealRequest {
            v: API_VERSION,
            key_hex: key(),
            room_id: "room0001aa".into(),
            sender: "aa:bb".into(),
            seq: 1,
            ts_ms: 2,
            keyframe: false,
            payload_base64: b64().encode(b"x"),
        })
        .unwrap();
        assert!(open_at(RoomVideoOpenRequest {
            v: API_VERSION,
            key_hex: key(),
            room_id: "room0002bb".into(),
            frame_base64: sealed.frame_base64.clone(),
        })
        .is_err());
        assert!(open_at(RoomVideoOpenRequest {
            v: API_VERSION,
            key_hex: key(),
            room_id: "room0001aa".into(),
            frame_base64: "!!!not-base64".into(),
        })
        .is_err());
        assert!(seal_at(RoomVideoSealRequest {
            v: API_VERSION,
            key_hex: key(),
            room_id: "room0001aa".into(),
            sender: "aa:bb".into(),
            seq: 0,
            ts_ms: 0,
            keyframe: false,
            payload_base64: "!!!".into(),
        })
        .is_err());
        assert!(seal_at(RoomVideoSealRequest {
            v: 2,
            key_hex: key(),
            room_id: "room0001aa".into(),
            sender: "aa:bb".into(),
            seq: 0,
            ts_ms: 0,
            keyframe: false,
            payload_base64: b64().encode(b"x"),
        })
        .is_err());
    }

    #[test]
    fn plan_mode_and_limits() {
        let mesh = plan_at(RoomVideoPlanRequest { v: API_VERSION, paid: false, participants: 4 }).unwrap();
        assert!(mesh.allowed);
        assert_eq!(mesh.mode, "mesh");
        assert!(mesh.error.is_none());
        let mesh5 = plan_at(RoomVideoPlanRequest { v: API_VERSION, paid: false, participants: 5 }).unwrap();
        assert!(!mesh5.allowed);
        assert_eq!(mesh5.mode, "mesh");
        assert!(mesh5.error.unwrap().contains("mesh"));
        let sfu = plan_at(RoomVideoPlanRequest { v: API_VERSION, paid: true, participants: 32 }).unwrap();
        assert!(sfu.allowed);
        assert_eq!(sfu.mode, "sfu");
        let sfu33 = plan_at(RoomVideoPlanRequest { v: API_VERSION, paid: true, participants: 33 }).unwrap();
        assert!(!sfu33.allowed);
        assert_eq!(sfu33.mode, "sfu");
    }
}
