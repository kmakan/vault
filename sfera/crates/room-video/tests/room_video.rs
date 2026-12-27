use room_video::*;
use social_model::room::RoomKeyV1;
use social_model::Author;

const SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";

fn key() -> String {
    "ab".repeat(32)
}

fn room_key(room_id: &str, expires_at: u64) -> RoomKeyV1 {
    let pk = social_model::post::public_key_hex(SEED).unwrap();
    RoomKeyV1 {
        host: Author::from_public_key_hex(&pk).unwrap(),
        room_id: room_id.to_string(),
        key_hex: key(),
        issued_at: 1000,
        expires_at,
    }
}

#[test]
fn video_frame_roundtrip_and_header_is_authenticated() {
    let payload = vec![1u8, 2, 3, 4, 250, 0, 42];
    let frame = seal_video_frame(&key(), "room0001aa", "aa:bb", 7, 123_456, true, &payload).unwrap();
    assert_eq!(&frame[..8], FRAME_MAGIC);
    assert_eq!(frame[8], FRAME_VERSION);
    assert_eq!(frame[9], FLAG_KEYFRAME);
    let opened = open_video_frame(&key(), "room0001aa", &frame).unwrap();
    assert_eq!(opened.seq, 7);
    assert_eq!(opened.ts_ms, 123_456);
    assert!(opened.keyframe);
    assert_eq!(opened.sender, "aa:bb");
    assert_eq!(opened.payload, payload);

    // без флага ключевого кадра
    let normal = seal_video_frame(&key(), "room0001aa", "aa:bb", 8, 9, false, b"p").unwrap();
    assert!(!open_video_frame(&key(), "room0001aa", &normal).unwrap().keyframe);

    // подмена seq ломает AEAD (nonce/заголовок)
    let mut bad = frame.clone();
    bad[17] ^= 1;
    assert!(open_video_frame(&key(), "room0001aa", &bad).is_err());
    // подмена времени
    let mut bad_ts = frame.clone();
    bad_ts[25] ^= 1;
    assert!(open_video_frame(&key(), "room0001aa", &bad_ts).is_err());
    // подмена флага
    let mut bad_flags = frame.clone();
    bad_flags[9] = 0;
    assert!(open_video_frame(&key(), "room0001aa", &bad_flags).is_err());
    // подмена отправителя (та же длина)
    let mut bad_sender = frame.clone();
    bad_sender[28] = b'b';
    assert!(open_video_frame(&key(), "room0001aa", &bad_sender).is_err());
    // битый байт шифротекста
    let mut bad_ct = frame.clone();
    let n = bad_ct.len();
    bad_ct[n - 1] ^= 1;
    assert!(open_video_frame(&key(), "room0001aa", &bad_ct).is_err());
}

#[test]
fn video_frame_rejects_wrong_key_room_and_malformed_header() {
    let frame = seal_video_frame(&key(), "room0001aa", "aa:bb", 1, 2, false, b"video").unwrap();
    assert!(open_video_frame(&"cd".repeat(32), "room0001aa", &frame).is_err());
    assert!(open_video_frame(&key(), "room0002bb", &frame).is_err());

    // обрезка
    assert!(open_video_frame(&key(), "room0001aa", &frame[..10]).is_err());
    assert!(open_video_frame(&key(), "room0001aa", &frame[..frame.len() - 1]).is_err());
    // магия/версия/неизвестные флаги/длина отправителя — с конкретной ошибкой
    let mut bad = frame.clone();
    bad[0] = b'X';
    let e = open_video_frame(&key(), "room0001aa", &bad).unwrap_err();
    assert!(e.contains("magic"), "{e}");
    let mut bad = frame.clone();
    bad[8] = 2;
    let e = open_video_frame(&key(), "room0001aa", &bad).unwrap_err();
    assert!(e.contains("version"), "{e}");
    let mut bad = frame.clone();
    bad[9] = 0x80;
    let e = open_video_frame(&key(), "room0001aa", &bad).unwrap_err();
    assert!(e.contains("flags"), "{e}");
    let mut bad = frame.clone();
    bad[26] = 0;
    bad[27] = 0;
    let e = open_video_frame(&key(), "room0001aa", &bad).unwrap_err();
    assert!(e.contains("sender length"), "{e}");
    // обрезка заголовка — "bad video frame length"
    let e = open_video_frame(&key(), "room0001aa", &frame[..15]).unwrap_err();
    assert!(e.contains("length"), "{e}");

    // ошибки на входе seal
    assert!(seal_video_frame(&key(), "", "aa:bb", 0, 0, false, b"p").is_err());
    assert!(seal_video_frame(&key(), "room0001aa", "", 0, 0, false, b"p").is_err());
    assert!(seal_video_frame(&key(), "room0001aa", &"s".repeat(MAX_SENDER_LEN + 1), 0, 0, false, b"p").is_err());
    assert!(seal_video_frame(&key(), "room0001aa", "aa:bb", 0, 0, false, b"").is_err());
    assert!(seal_video_frame(&"00".repeat(32), "room0001aa", "aa:bb", 0, 0, false, b"p").is_err());
    assert!(seal_video_frame("not-hex", "room0001aa", "aa:bb", 0, 0, false, b"p").is_err());
    assert!(seal_video_frame(&key(), "room0001aa", "aa:bb", 0, 0, false, &vec![0u8; MAX_VIDEO_FRAME]).is_err());
}

#[test]
fn room_key_contract_and_plan_limits() {
    let rk = room_key("room0001aa", 10_000);
    assert_eq!(key_from_room_key(&rk, "room0001aa", 9_999).unwrap(), key());
    assert!(key_from_room_key(&rk, "room0002bb", 1).is_err());
    assert!(key_from_room_key(&rk, "room0001aa", 10_000).is_err());
    let mut zero = rk.clone();
    zero.key_hex = "00".repeat(32);
    assert!(key_from_room_key(&zero, "room0001aa", 1).is_err());
    assert!(key_from_room_key(&rk, " ", 1).is_err());

    assert_eq!(room_video_mode(false), "mesh");
    assert_eq!(room_video_mode(true), "sfu");
    assert_eq!(check_room_video_plan(false, 1).unwrap(), "mesh");
    assert_eq!(check_room_video_plan(false, 4).unwrap(), "mesh");
    assert!(check_room_video_plan(false, 5).is_err());
    assert!(check_room_video_plan(false, 0).is_err());
    assert_eq!(check_room_video_plan(true, 32).unwrap(), "sfu");
    assert!(check_room_video_plan(true, 33).is_err());
    assert!(check_room_video_plan(true, 0).is_err());
}

#[test]
fn seq_window_rejects_duplicates_and_old_frames() {
    let mut w = SeqWindow::new(4);
    assert!(w.accept(0));
    assert!(w.accept(2));
    assert!(!w.accept(2), "повтор отклонён");
    assert!(w.accept(3), "в пределах окна можно");
    assert_eq!(w.highest(), Some(3));
    assert!(w.accept(4));
    assert_eq!(w.highest(), Some(4));
    assert!(!w.accept(0), "слишком старый кадр (0 + 4 <= 4) отклонён");
    assert!(w.accept(1), "1 ещё в окне (1 + 4 > 4) и не встречался");
    assert!(!w.accept(1), "повтор отклонён");
    assert!(!w.accept(3), "повтор отклонён");
    // нулевая ширина трактуется как 1
    let mut narrow = SeqWindow::new(0);
    assert!(narrow.accept(1));
    assert!(!narrow.accept(0));
    assert!(!narrow.accept(1));
}

#[test]
fn video_frame_stable_vector() {
    // Вектор фиксирует вывод отдельного ключа видео-дорожки
    // (SHA-256(домен ‖ ключ комнаты ‖ room_id)), nonce и AAD: любое изменение
    // криптосхемы ломает байты кадра, а не только «открывается/не открывается».
    let payload = vec![1u8, 2, 3, 4, 250, 0, 42];
    let frame = seal_video_frame(&key(), "room0001aa", "aa:bb", 7, 123_456, true, &payload).unwrap();
    let hexed: String = frame.iter().map(|b| format!("{:02x}", b)).collect();
    assert_eq!(
        hexed,
        "5346564944454f3101010000000000000007000000000001e240000561613a6262d1c0203c732a9ffeca4f2cf5757d2b9cd8aabe57445db2"
    );
    let opened = open_video_frame(&key(), "room0001aa", &frame).unwrap();
    assert_eq!(opened.payload, payload);
}
