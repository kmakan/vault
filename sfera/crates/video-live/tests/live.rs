use social_delivery::RecipientKeyMaterial;
use social_keys::EncryptionIdentity;
use video_live::*;

const SEED_A: &str = "0100000000000000000000000000000000000000000000000000000000000000";
const SEED_B: &str = "0200000000000000000000000000000000000000000000000000000000000000";
const NOW: u64 = 1_800_000_000;

fn identity(entropy: u8) -> EncryptionIdentity {
    EncryptionIdentity::generate([entropy; 32]).unwrap()
}

fn recipient_material(id: &EncryptionIdentity) -> RecipientKeyMaterial {
    RecipientKeyMaterial {
        fp: id.fingerprint().unwrap(),
        x25519_public_hex: id.x25519_public_hex().to_string(),
        pq_ek_b64: id.pq_ek_b64().to_string(),
        address: "peer@example.org".into(),
    }
}

fn policy(visibility: LiveVisibility) -> LivePolicy {
    let mut constraints = LiveConstraints::default();
    if visibility == LiveVisibility::Password {
        constraints.password = true;
    }
    if visibility == LiveVisibility::Entitlement {
        constraints.paid = true;
    }
    let mut p = LivePolicy {
        visibility,
        constraints,
        dvr_seconds: 120,
        selected: vec![],
        subscribers_channel: None,
    };
    if visibility == LiveVisibility::Selected {
        p.selected = vec!["fp:alice".into()];
    }
    if visibility == LiveVisibility::Subscribers {
        p.subscribers_channel = Some("channel:news".into());
    }
    p
}

fn rendition() -> LiveRendition {
    LiveRendition {
        name: "src".into(),
        codec: "avc1.42E01F+mp4a.40.2".into(),
        width: 640,
        height: 360,
        bitrate_bps: 800_000,
    }
}

fn manifest(vis: LiveVisibility) -> LiveManifestV1 {
    LiveManifestV1 {
        v: LIVE_VERSION,
        kind: MANIFEST_KIND.into(),
        issuer: social_model::Author::from_public_key_hex(
            &social_model::post::public_key_hex(SEED_A).unwrap(),
        )
        .unwrap(),
        ts: NOW,
        title: "Утренний эфир".into(),
        segment_ms: DEFAULT_SEGMENT_MS,
        epoch_segments: DEFAULT_EPOCH_SEGMENTS,
        policy: policy(vis),
        renditions: vec![rendition()],
        recording: true,
        prev_manifest_hash: None,
        relay_store_id: "relay".into(),
    }
}

fn signed_manifest() -> SignedLiveManifest {
    let m = manifest(LiveVisibility::Public);
    let sig = social_model::post::sign_with_domain(MANIFEST_SIGN_DOMAIN, SEED_A, &m).unwrap();
    SignedLiveManifest { manifest: m, sig }
}

fn live_id_str() -> String {
    live_id(&signed_manifest().manifest).unwrap()
}

// ───────────── права ─────────────

#[test]
fn public_allows_anonymous_and_reports_dvr() {
    let p = policy(LiveVisibility::Public);
    let ctx = ViewerContext {
        now: NOW,
        ..Default::default()
    };
    assert_eq!(evaluate(&p, &ctx).unwrap(), LiveAccess { dvr: true });
    let mut p0 = p.clone();
    p0.dvr_seconds = 0;
    assert_eq!(evaluate(&p0, &ctx).unwrap(), LiveAccess { dvr: false });
}

#[test]
fn blocked_beats_public_and_owner() {
    let p = policy(LiveVisibility::Public);
    let mut ctx = ViewerContext {
        now: NOW,
        blocked: true,
        ..Default::default()
    };
    assert_eq!(evaluate(&p, &ctx), Err(LiveDeny::Blocked));
    ctx.is_owner = true;
    assert_eq!(evaluate(&p, &ctx), Err(LiveDeny::Blocked));
}

#[test]
fn owner_always_allowed_even_private_or_expired() {
    let mut p = policy(LiveVisibility::Private);
    p.constraints.password = true;
    p.constraints.paid = true;
    p.constraints.expires_at = Some(NOW);
    let ctx = ViewerContext {
        now: NOW + 10,
        is_owner: true,
        ..Default::default()
    };
    assert_eq!(evaluate(&p, &ctx).unwrap(), LiveAccess { dvr: true });
}

#[test]
fn expired_denies_non_owner() {
    let mut p = policy(LiveVisibility::Public);
    p.constraints.expires_at = Some(NOW);
    let ctx = ViewerContext {
        now: NOW + 1,
        ..Default::default()
    };
    assert_eq!(evaluate(&p, &ctx), Err(LiveDeny::Expired));
    let before = ViewerContext {
        now: NOW - 1,
        ..Default::default()
    };
    assert!(evaluate(&p, &before).is_ok());
}

#[test]
fn contacts_requires_contact_flag() {
    let p = policy(LiveVisibility::Contacts);
    let stranger = ViewerContext {
        now: NOW,
        ..Default::default()
    };
    assert_eq!(evaluate(&p, &stranger), Err(LiveDeny::ContactsOnly));
    let contact = ViewerContext {
        now: NOW,
        is_contact: true,
        ..Default::default()
    };
    assert!(evaluate(&p, &contact).is_ok());
}

#[test]
fn selected_matches_fingerprint_case_insensitively() {
    let p = policy(LiveVisibility::Selected);
    let ok = ViewerContext {
        now: NOW,
        viewer_fp: Some(" FP:ALICE ".into()),
        ..Default::default()
    };
    assert!(evaluate(&p, &ok).is_ok());
    let other = ViewerContext {
        now: NOW,
        viewer_fp: Some("fp:bob".into()),
        ..Default::default()
    };
    assert_eq!(evaluate(&p, &other), Err(LiveDeny::SelectedOnly));
    let missing = ViewerContext {
        now: NOW,
        viewer_fp: None,
        ..Default::default()
    };
    assert_eq!(evaluate(&p, &missing), Err(LiveDeny::SelectedOnly));
    let blank = ViewerContext {
        now: NOW,
        viewer_fp: Some("   ".into()),
        ..Default::default()
    };
    assert_eq!(evaluate(&p, &blank), Err(LiveDeny::SelectedOnly));
}

#[test]
fn subscribers_requires_matching_channel() {
    let p = policy(LiveVisibility::Subscribers);
    let ok = ViewerContext {
        now: NOW,
        subscribed_channels: vec!["channel:other".into(), "channel:news".into()],
        ..Default::default()
    };
    assert!(evaluate(&p, &ok).is_ok());
    let other = ViewerContext {
        now: NOW,
        subscribed_channels: vec!["channel:other".into()],
        ..Default::default()
    };
    assert_eq!(evaluate(&p, &other), Err(LiveDeny::SubscribersOnly));
}

#[test]
fn password_visibility_and_extra_password_barrier() {
    let p = policy(LiveVisibility::Password);
    let no_pw = ViewerContext {
        now: NOW,
        ..Default::default()
    };
    assert_eq!(evaluate(&p, &no_pw), Err(LiveDeny::PasswordRequired));
    let ok = ViewerContext {
        now: NOW,
        password_ok: true,
        ..Default::default()
    };
    assert!(evaluate(&p, &ok).is_ok());

    // Пароль — барьер поверх contacts: контакту без пароля отказано.
    let mut pc = policy(LiveVisibility::Contacts);
    pc.constraints.password = true;
    let contact_no_pw = ViewerContext {
        now: NOW,
        is_contact: true,
        ..Default::default()
    };
    assert_eq!(
        evaluate(&pc, &contact_no_pw),
        Err(LiveDeny::PasswordRequired)
    );
    let contact_pw = ViewerContext {
        now: NOW,
        is_contact: true,
        password_ok: true,
        ..Default::default()
    };
    assert!(evaluate(&pc, &contact_pw).is_ok());
}

#[test]
fn paid_barrier_and_entitlement_visibility() {
    let mut paid_public = policy(LiveVisibility::Public);
    paid_public.constraints.paid = true;
    let no = ViewerContext {
        now: NOW,
        ..Default::default()
    };
    assert_eq!(evaluate(&paid_public, &no), Err(LiveDeny::PaymentRequired));
    let yes = ViewerContext {
        now: NOW,
        has_entitlement: true,
        ..Default::default()
    };
    assert!(evaluate(&paid_public, &yes).is_ok());

    let p = policy(LiveVisibility::Entitlement);
    assert_eq!(evaluate(&p, &no), Err(LiveDeny::PaymentRequired));
    let with = ViewerContext {
        now: NOW,
        has_entitlement: true,
        ..Default::default()
    };
    assert!(evaluate(&p, &with).is_ok());
}

#[test]
fn unlisted_requires_link_and_private_denies() {
    let p = policy(LiveVisibility::UnlistedLink);
    let no = ViewerContext {
        now: NOW,
        ..Default::default()
    };
    assert_eq!(evaluate(&p, &no), Err(LiveDeny::LinkRequired));
    let yes = ViewerContext {
        now: NOW,
        has_link: true,
        ..Default::default()
    };
    assert!(evaluate(&p, &yes).is_ok());

    let priv_p = policy(LiveVisibility::Private);
    assert_eq!(evaluate(&priv_p, &yes), Err(LiveDeny::Private));
}

#[test]
fn policy_validate_rejects_bad_combinations() {
    let mut p = policy(LiveVisibility::Public);
    p.dvr_seconds = MAX_DVR_SECONDS + 1;
    assert!(matches!(p.validate(), Err(LiveError::BadDvrSeconds(_))));

    let mut p = policy(LiveVisibility::Selected);
    p.selected.clear();
    assert!(matches!(p.validate(), Err(LiveError::BadPolicy(_))));
    p.selected = vec!["  ".into()];
    assert!(matches!(p.validate(), Err(LiveError::BadPolicy(_))));

    let mut p = policy(LiveVisibility::Subscribers);
    p.subscribers_channel = None;
    assert!(matches!(p.validate(), Err(LiveError::BadPolicy(_))));

    let mut p = policy(LiveVisibility::Password);
    p.constraints.password = false;
    assert!(matches!(p.validate(), Err(LiveError::BadPolicy(_))));

    let mut p = policy(LiveVisibility::Entitlement);
    p.constraints.paid = false;
    assert!(matches!(p.validate(), Err(LiveError::BadPolicy(_))));

    let mut p = policy(LiveVisibility::Public);
    p.constraints.expires_at = Some(0);
    assert!(matches!(p.validate(), Err(LiveError::BadPolicy(_))));
    assert!(policy(LiveVisibility::Public).validate().is_ok());
    assert!(policy(LiveVisibility::Selected).validate().is_ok());
    assert!(policy(LiveVisibility::Subscribers).validate().is_ok());
}

// ───────────── манифест ─────────────

#[test]
fn compose_manifest_signs_and_verifies() {
    let signed = compose_manifest(
        SEED_A,
        NOW,
        "Эфир",
        DEFAULT_SEGMENT_MS,
        DEFAULT_EPOCH_SEGMENTS,
        policy(LiveVisibility::Public),
        vec![rendition()],
        true,
        "relay",
    )
    .unwrap();
    assert!(verify_manifest(&signed));
    assert_eq!(signed.manifest.kind, MANIFEST_KIND);
    assert_eq!(signed.manifest.v, LIVE_VERSION);
    assert_eq!(
        signed.manifest.issuer.pub_key,
        social_model::post::public_key_hex(SEED_A).unwrap()
    );
}

#[test]
fn live_id_is_deterministic_and_field_sensitive() {
    let m = manifest(LiveVisibility::Public);
    let id1 = live_id(&m).unwrap();
    let id2 = live_id(&m).unwrap();
    assert_eq!(id1, id2);
    assert_eq!(id1.len(), 64);
    let mut m2 = m.clone();
    m2.title = "Другое название".into();
    assert_ne!(live_id(&m2).unwrap(), id1);
    let mut m3 = m.clone();
    m3.segment_ms = 3_000;
    assert_ne!(live_id(&m3).unwrap(), id1);
    let mut m4 = m.clone();
    m4.policy.dvr_seconds = 60;
    assert_ne!(live_id(&m4).unwrap(), id1);
    assert_eq!(
        canonical_manifest(&m).unwrap(),
        canonical_manifest(&m).unwrap()
    );
}

#[test]
fn tampered_manifest_and_foreign_issuer_fail() {
    let mut signed = signed_manifest();
    assert!(verify_manifest(&signed));
    signed.manifest.title = "Подмена".into();
    assert!(!verify_manifest(&signed));

    let mut signed = signed_manifest();
    signed.sig = "00".repeat(64);
    assert!(!verify_manifest(&signed));

    // Подпись чужим ключом B при issuer A не проходит.
    let mut foreign = signed_manifest();
    let m = manifest(LiveVisibility::Public);
    foreign.sig = social_model::post::sign_with_domain(MANIFEST_SIGN_DOMAIN, SEED_B, &m).unwrap();
    assert!(!verify_manifest(&foreign));

    // Другой домен (подпись «как грант») не принимается за манифест.
    let mut wrong_domain = signed_manifest();
    wrong_domain.sig = social_model::post::sign_with_domain(GRANT_SIGN_DOMAIN, SEED_A, &m).unwrap();
    assert!(!verify_manifest(&wrong_domain));
}

#[test]
fn manifest_validate_checks_bounds_and_renditions() {
    let good = manifest(LiveVisibility::Public);
    assert!(good.validate().is_ok());

    let mut m = good.clone();
    m.v = 2;
    assert_eq!(m.validate(), Err(LiveError::InvalidVersion(2)));
    let mut m = good.clone();
    m.kind = "vault_video_manifest".into();
    assert!(matches!(m.validate(), Err(LiveError::InvalidKind(_))));
    let mut m = good.clone();
    m.title = "   ".into();
    assert_eq!(m.validate(), Err(LiveError::EmptyTitle));
    let mut m = good.clone();
    m.title = "я".repeat(MAX_TITLE_CHARS + 1);
    assert_eq!(m.validate(), Err(LiveError::TitleTooLong));
    let mut m = good.clone();
    m.ts = 0;
    assert_eq!(m.validate(), Err(LiveError::BadTime));
    let mut m = good.clone();
    m.segment_ms = MIN_SEGMENT_MS - 1;
    assert_eq!(
        m.validate(),
        Err(LiveError::BadSegmentMs(MIN_SEGMENT_MS - 1))
    );
    let mut m = good.clone();
    m.segment_ms = MAX_SEGMENT_MS + 1;
    assert!(matches!(m.validate(), Err(LiveError::BadSegmentMs(_))));
    let mut m = good.clone();
    m.epoch_segments = 0;
    assert_eq!(m.validate(), Err(LiveError::BadEpochSegments(0)));
    let mut m = good.clone();
    m.epoch_segments = MAX_EPOCH_SEGMENTS + 1;
    assert!(matches!(m.validate(), Err(LiveError::BadEpochSegments(_))));
    let mut m = good.clone();
    m.relay_store_id = " ".into();
    assert_eq!(m.validate(), Err(LiveError::EmptyRelayStore));
    let mut m = good.clone();
    m.prev_manifest_hash = Some("zz".into());
    assert_eq!(m.validate(), Err(LiveError::BadPrevHash));
    let mut m = good.clone();
    m.prev_manifest_hash = Some("ab".repeat(32));
    assert!(m.validate().is_ok());
}

#[test]
fn rendition_validate_rejects_bad_values() {
    let good = rendition();
    assert!(good.validate().is_ok());

    let mut r = good.clone();
    r.name = "1080p".into();
    assert!(matches!(r.validate(), Err(LiveError::BadRenditions(_))));
    let mut r = good.clone();
    r.codec = "".into();
    assert!(matches!(r.validate(), Err(LiveError::BadCodec(_))));
    let mut r = good.clone();
    r.codec = "h264-raw".into();
    assert!(matches!(r.validate(), Err(LiveError::BadCodec(_))));
    let mut r = good.clone();
    r.width = 0;
    assert_eq!(r.validate(), Err(LiveError::BadResolution(0, 360)));
    let mut r = good.clone();
    r.height = 361;
    assert_eq!(r.validate(), Err(LiveError::BadResolution(640, 361)));
    let mut r = good.clone();
    r.bitrate_bps = 0;
    assert_eq!(r.validate(), Err(LiveError::BadBitrate(0)));
    let mut r = good.clone();
    r.bitrate_bps = 20_000_001;
    assert_eq!(r.validate(), Err(LiveError::BadBitrate(20_000_001)));
    // Разрешён и 480p, и VP-кодек (запасной профиль).
    let mut alt = good.clone();
    alt.name = "480p".into();
    alt.codec = "vp09.00.10.08+opus".into();
    assert!(alt.validate().is_ok());
}

#[test]
fn manifest_requires_unique_known_renditions() {
    let mut m = manifest(LiveVisibility::Public);
    m.renditions.clear();
    assert!(matches!(m.validate(), Err(LiveError::BadRenditions(_))));
    let mut m = manifest(LiveVisibility::Public);
    m.renditions = vec![rendition(), rendition()];
    assert!(matches!(m.validate(), Err(LiveError::BadRenditions(_))));
    let mut m = manifest(LiveVisibility::Public);
    m.renditions = vec![
        rendition(),
        rendition(),
        rendition(),
        rendition(),
        rendition(),
    ];
    assert!(matches!(m.validate(), Err(LiveError::BadRenditions(_))));
    let mut alt = rendition();
    alt.name = "480p".into();
    let mut m = manifest(LiveVisibility::Public);
    m.renditions = vec![rendition(), alt];
    assert!(m.validate().is_ok());
}

// ───────────── ключи эпох ─────────────

#[test]
fn epoch_key_derivation_is_deterministic_and_separated() {
    let root = decode_root_key(&generate_root_key_hex()).unwrap();
    let k0 = derive_epoch_key(&root, "live:a", 0);
    assert_eq!(k0, derive_epoch_key(&root, "live:a", 0));
    assert_ne!(k0, derive_epoch_key(&root, "live:a", 1));
    assert_ne!(k0, derive_epoch_key(&root, "live:b", 0));
    let root2 = [9u8; 32];
    assert_ne!(k0, derive_epoch_key(&root2, "live:a", 0));
}

#[test]
fn epoch_for_seq_checks_bounds() {
    assert_eq!(epoch_for_seq(0, 10).unwrap(), 0);
    assert_eq!(epoch_for_seq(9, 10).unwrap(), 0);
    assert_eq!(epoch_for_seq(10, 10).unwrap(), 1);
    assert_eq!(epoch_for_seq(25, 10).unwrap(), 2);
    assert!(matches!(
        epoch_for_seq(0, 0),
        Err(LiveError::BadEpochSegments(0))
    ));
    assert!(matches!(
        epoch_for_seq(0, MAX_EPOCH_SEGMENTS + 1),
        Err(LiveError::BadEpochSegments(_))
    ));
    // seq/epoch_segments > u32::MAX — ошибка, а не обрезание.
    assert!(matches!(
        epoch_for_seq(u64::MAX, 1),
        Err(LiveError::BadEpochSegments(1))
    ));
}

#[test]
fn root_key_hex_roundtrip_and_bad_hex() {
    let hexk = generate_root_key_hex();
    assert_eq!(hexk.len(), 64);
    let key = decode_root_key(&hexk).unwrap();
    assert_eq!(hex::encode(key), hexk);
    assert_eq!(decode_root_key("zz"), Err(LiveError::InvalidKeyHex));
    assert_eq!(decode_root_key("00"), Err(LiveError::InvalidKeyHex));
    assert_ne!(generate_root_key_hex(), generate_root_key_hex());
}

// ───────────── контейнер сегмента ─────────────

#[test]
fn segment_seal_open_roundtrip() {
    let root = [5u8; 32];
    let key = derive_epoch_key(&root, "live:1", 0);
    let nonce = fresh_segment_nonce();
    let plaintext = b"moof+mdat payload".to_vec();
    let container = seal_segment("live:1", &key, 0, 7, 0, &plaintext, &nonce).unwrap();
    assert_eq!(&container[..10], SEGMENT_MAGIC);
    assert_eq!(container[10], SEGMENT_VERSION);
    let (hdr, out) = open_segment("live:1", &key, &container).unwrap();
    assert_eq!(
        hdr,
        SegmentHeader {
            epoch: 0,
            seq: 7,
            flags: 0
        }
    );
    assert_eq!(out, plaintext);
    assert_eq!(segment_header(&container).unwrap(), hdr);
    assert_eq!(segment_blob_id(&container), {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(&container);
        hex::encode(h.finalize())
    });
}

#[test]
fn segment_rejects_wrong_key_live_and_tampering() {
    let root = [5u8; 32];
    let key = derive_epoch_key(&root, "live:1", 0);
    let nonce = [3u8; SEGMENT_NONCE_LEN];
    let container = seal_segment("live:1", &key, 0, 1, 0, b"data", &nonce).unwrap();

    let wrong_key = derive_epoch_key(&root, "live:1", 1);
    assert_eq!(
        open_segment("live:1", &wrong_key, &container),
        Err(LiveError::SegmentAuth)
    );
    assert_eq!(
        open_segment("live:2", &key, &container),
        Err(LiveError::SegmentAuth)
    );

    let mut tampered = container.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 1;
    assert_eq!(
        open_segment("live:1", &key, &tampered),
        Err(LiveError::SegmentAuth)
    );

    // Подмена epoch/seq в заголовке ломает AAD.
    let mut hdr_epoch = container.clone();
    hdr_epoch[13..17].copy_from_slice(&1u32.to_be_bytes());
    assert_eq!(
        open_segment("live:1", &key, &hdr_epoch),
        Err(LiveError::SegmentAuth)
    );
    let mut hdr_seq = container.clone();
    hdr_seq[17..25].copy_from_slice(&2u64.to_be_bytes());
    assert_eq!(
        open_segment("live:1", &key, &hdr_seq),
        Err(LiveError::SegmentAuth)
    );
}

#[test]
fn segment_header_rejects_bad_container() {
    let key = [1u8; 32];
    let nonce = [0u8; SEGMENT_NONCE_LEN];
    let good = seal_segment("live:1", &key, 0, 0, 0, b"x", &nonce).unwrap();
    assert!(open_segment("live:1", &key, &good[..10]).is_err());
    let mut bad_magic = good.clone();
    bad_magic[0] = b'X';
    assert_eq!(
        open_segment("live:1", &key, &bad_magic),
        Err(LiveError::SegmentMagic)
    );
    let mut bad_ver = good.clone();
    bad_ver[10] = 9;
    assert_eq!(
        open_segment("live:1", &key, &bad_ver),
        Err(LiveError::SegmentVersion(9))
    );
    assert_eq!(
        seal_segment("  ", &key, 0, 0, 0, b"x", &nonce),
        Err(LiveError::EmptyLiveId)
    );
    // Лимит размера сегмента.
    let huge = vec![0u8; MAX_SEGMENT_BYTES + 1];
    assert_eq!(
        seal_segment("live:1", &key, 0, 0, 0, &huge, &nonce),
        Err(LiveError::SegmentTooLarge)
    );
    // Слишком длинный контейнер.
    let mut long = good.clone();
    long.resize(MAX_SEGMENT_BYTES + 64, 0);
    assert_eq!(
        open_segment("live:1", &key, &long),
        Err(LiveError::SegmentTooLarge)
    );
}

#[test]
fn open_segment_at_enforces_seq_epoch_and_key() {
    let root = [8u8; 32];
    let live = "live:abc";
    let k1 = derive_epoch_key(&root, live, 1);
    let nonce = [4u8; SEGMENT_NONCE_LEN];
    // seq=12 при epoch_segments=10 → эпоха 1.
    let c = seal_segment(live, &k1, 1, 12, 0, b"ok", &nonce).unwrap();
    let (hdr, out) = open_segment_at(&root, live, 10, 12, &c).unwrap();
    assert_eq!(hdr.seq, 12);
    assert_eq!(out, b"ok");
    assert_eq!(
        open_segment_at(&root, live, 10, 11, &c),
        Err(LiveError::SeqNotMatching)
    );
    // Неверная эпоха в заголовке при верном seq — ошибка эпохи/AAD.
    let c_bad_epoch = seal_segment(live, &k1, 0, 12, 0, b"ok", &nonce).unwrap();
    assert_eq!(
        open_segment_at(&root, live, 10, 12, &c_bad_epoch),
        Err(LiveError::EpochNotMatching)
    );
    // Зашифровано ключом не той эпохи.
    let k0 = derive_epoch_key(&root, live, 0);
    let c_wrong_key = seal_segment(live, &k0, 1, 12, 0, b"ok", &nonce).unwrap();
    assert_eq!(
        open_segment_at(&root, live, 10, 12, &c_wrong_key),
        Err(LiveError::SegmentAuth)
    );
    // Другой root — ключ другой.
    let root2 = [7u8; 32];
    assert_eq!(
        open_segment_at(&root2, live, 10, 12, &c),
        Err(LiveError::SegmentAuth)
    );
}

// ───────────── гранты ─────────────

#[test]
fn public_grant_roundtrip_and_checks() {
    let key_hex = generate_root_key_hex();
    let key = decode_root_key(&key_hex).unwrap();
    let wrap = wrap_key_public(&key_hex).unwrap();
    let signed = compose_grant(
        SEED_A,
        "grant:public:1",
        "live:abc",
        1,
        GrantSubjectKind::Public,
        "",
        NOW,
        None,
        wrap,
    )
    .unwrap();
    assert!(verify_grant(&signed));
    assert!(check_grant(&signed, "live:abc", NOW).is_ok());
    assert!(check_grant(&signed, "live:other", NOW).is_err());
    let unlocked = unlock_grant_key(&signed, "live:abc", NOW, None, None, None, None).unwrap();
    assert_eq!(unlocked, key);
    // Просроченный грант.
    let mut expired = signed.clone();
    expired.grant.expires_at = Some(NOW);
    assert!(check_grant(&expired, "live:abc", NOW).is_err());
    // Подпись чужая.
    let mut bad = signed.clone();
    bad.grant.grant_id = "grant:changed".into();
    assert!(!verify_grant(&bad));
    // Публичная обёртка с адресным типом — ошибка формы.
    assert!(matches!(
        compose_grant(
            SEED_A,
            "g",
            "live:abc",
            1,
            GrantSubjectKind::Fingerprint,
            "fp:alice",
            NOW,
            None,
            wrap_key_public(&generate_root_key_hex()).unwrap(),
        ),
        Err(LiveError::SubjectWrapMismatch)
    ));
}

#[test]
fn grant_validate_rejects_bad_fields() {
    let key_hex = generate_root_key_hex();
    let base = || {
        compose_grant(
            SEED_A,
            "grant:1",
            "live:abc",
            1,
            GrantSubjectKind::Public,
            "",
            NOW,
            None,
            wrap_key_public(&key_hex).unwrap(),
        )
        .unwrap()
    };
    let mut g = base();
    g.grant.v = 2;
    assert_eq!(g.grant.validate(), Err(LiveError::InvalidVersion(2)));
    let mut g = base();
    g.grant.kind = MANIFEST_KIND.into();
    assert!(matches!(g.grant.validate(), Err(LiveError::InvalidKind(_))));
    let mut g = base();
    g.grant.grant_id = " ".into();
    assert_eq!(g.grant.validate(), Err(LiveError::EmptyGrantId));
    let mut g = base();
    g.grant.live_id = "".into();
    assert_eq!(g.grant.validate(), Err(LiveError::EmptyLiveId));
    let mut g = base();
    g.grant.key_gen = 0;
    assert_eq!(g.grant.validate(), Err(LiveError::BadKeyGen));
    let mut g = base();
    g.grant.issued_at = 0;
    assert_eq!(g.grant.validate(), Err(LiveError::EmptyIssuedAt));
    let mut g = base();
    g.grant.expires_at = Some(NOW);
    assert_eq!(g.grant.validate(), Err(LiveError::ExpiresNotAfterIssued));
    let mut g = base();
    g.grant.issuer.pub_key = "".into();
    assert!(matches!(g.grant.validate(), Err(LiveError::BadAuthor(_))));
    assert_eq!(
        compose_grant(
            SEED_A,
            "g",
            "live:abc",
            1,
            GrantSubjectKind::Fingerprint,
            "  ",
            NOW,
            None,
            wrap_key_public(&key_hex).unwrap(),
        )
        .unwrap_err(),
        LiveError::EmptySubject
    );
}

#[test]
fn password_wrap_roundtrip_and_wrong_inputs() {
    let key_hex = generate_root_key_hex();
    let key = decode_root_key(&key_hex).unwrap();
    let wrap = wrap_key_password(&key_hex, "секрет-пароль", "live:abc", 1).unwrap();
    assert_eq!(
        unwrap_key_password(&wrap, "секрет-пароль", "live:abc", 1).unwrap(),
        key
    );
    assert_eq!(
        unwrap_key_password(&wrap, "неверный", "live:abc", 1),
        Err(LiveError::WrongPassword)
    );
    assert_eq!(
        unwrap_key_password(&wrap, "секрет-пароль", "live:other", 1),
        Err(LiveError::WrongPassword)
    );
    assert_eq!(
        unwrap_key_password(&wrap, "секрет-пароль", "live:abc", 2),
        Err(LiveError::WrongPassword)
    );
    assert_eq!(
        unwrap_key_password(&wrap, "", "live:abc", 1),
        Err(LiveError::WrongPassword)
    );
    assert!(matches!(
        wrap_key_password(&key_hex, "pw", "", 1),
        Err(LiveError::EmptyLiveId)
    ));
    assert!(matches!(
        wrap_key_password(&key_hex, "pw", "live:abc", 0),
        Err(LiveError::BadKeyGen)
    ));
    assert!(matches!(
        wrap_key_password(&key_hex, "", "live:abc", 1),
        Err(LiveError::WrongPassword)
    ));
    assert_eq!(
        unwrap_key_password(&wrap_key_public(&key_hex).unwrap(), "x", "live:abc", 1),
        Err(LiveError::SubjectWrapMismatch)
    );
}

#[test]
fn link_wrap_roundtrip_and_wrong_inputs() {
    let key_hex = generate_root_key_hex();
    let key = decode_root_key(&key_hex).unwrap();
    let secret = generate_link_secret();
    let id = link_id(&secret).unwrap();
    let wrap = wrap_key_link(&key_hex, &secret, "live:abc", 1).unwrap();
    assert_eq!(unwrap_key_link(&wrap, &secret, "live:abc", 1).unwrap(), key);
    // id ссылки в обёртке — это link_id(secret), секрета внутри нет.
    let json = serde_json::to_string(&wrap).unwrap();
    assert!(json.contains(&id));
    assert!(!json.contains(&secret));
    let other = generate_link_secret();
    assert_eq!(
        unwrap_key_link(&wrap, &other, "live:abc", 1),
        Err(LiveError::WrongLinkSecret)
    );
    assert_eq!(
        unwrap_key_link(&wrap, &secret, "live:other", 1),
        Err(LiveError::WrongLinkSecret)
    );
    assert_eq!(
        unwrap_key_link(&wrap, &secret, "live:abc", 2),
        Err(LiveError::WrongLinkSecret)
    );
    assert_eq!(link_id("bad"), Err(LiveError::InvalidKeyHex));
    assert!(matches!(
        wrap_key_link(&key_hex, "bad", "live:abc", 1),
        Err(LiveError::InvalidKeyHex)
    ));
    assert!(matches!(
        wrap_key_link(&key_hex, &secret, "", 1),
        Err(LiveError::EmptyLiveId)
    ));
    assert!(matches!(
        wrap_key_link(&key_hex, &secret, "live:abc", 0),
        Err(LiveError::BadKeyGen)
    ));
    assert_eq!(
        unwrap_key_link(&wrap_key_public(&key_hex).unwrap(), &secret, "live:abc", 1),
        Err(LiveError::SubjectWrapMismatch)
    );
}

#[test]
fn pq_wrap_roundtrip_wrong_recipient_and_dispatch() {
    let key_hex = generate_root_key_hex();
    let key = decode_root_key(&key_hex).unwrap();
    let sender = identity(11);
    let recipient_id = identity(22);
    let stranger = identity(33);
    let wrap = wrap_key_pq(
        &key_hex,
        &sender.sender_material(),
        &recipient_material(&recipient_id),
    )
    .unwrap();
    let signed = compose_grant(
        SEED_A,
        "grant:pq:1",
        "live:abc",
        3,
        GrantSubjectKind::Fingerprint,
        &recipient_id.fingerprint().unwrap().to_string(),
        NOW,
        Some(NOW + 3600),
        wrap,
    )
    .unwrap();
    assert!(verify_grant(&signed));
    let unlocked = unlock_grant_key(
        &signed,
        "live:abc",
        NOW + 1,
        None,
        None,
        Some(recipient_id.x25519_private_hex()),
        Some(recipient_id.pq_seed_hex()),
    )
    .unwrap();
    assert_eq!(unlocked, key);
    // Чужой получатель.
    assert!(unwrap_key_pq(
        &signed.grant.key_wrap,
        stranger.x25519_private_hex(),
        stranger.pq_seed_hex()
    )
    .is_err());
    // Нет ключей получателя — типизированная ошибка.
    assert_eq!(
        unlock_grant_key(&signed, "live:abc", NOW, None, None, None, None),
        Err(LiveError::RecipientNotReady)
    );
    // Не тот тип обёртки.
    let pub_wrap = wrap_key_public(&key_hex).unwrap();
    assert_eq!(
        unwrap_key_pq(&pub_wrap, "00", "00"),
        Err(LiveError::SubjectWrapMismatch)
    );
    // Entitlement-грант использует тот же PQ-конверт.
    let ent = compose_grant(
        SEED_A,
        "grant:ent:1",
        "live:abc",
        3,
        GrantSubjectKind::Entitlement,
        "order:42",
        NOW,
        None,
        wrap_key_pq(
            &key_hex,
            &sender.sender_material(),
            &recipient_material(&recipient_id),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(verify_grant(&ent));
    assert_eq!(ent.grant.subject_kind, GrantSubjectKind::Entitlement);
}

#[test]
fn unlock_grant_key_dispatches_by_wrap_and_requires_args() {
    let key_hex = generate_root_key_hex();
    let key = decode_root_key(&key_hex).unwrap();
    // password
    let pw = wrap_key_password(&key_hex, "pw", "live:abc", 1).unwrap();
    let g = compose_grant(
        SEED_A,
        "g:pw",
        "live:abc",
        1,
        GrantSubjectKind::Password,
        "",
        NOW,
        None,
        pw,
    )
    .unwrap();
    assert_eq!(
        unlock_grant_key(&g, "live:abc", NOW, None, None, None, None),
        Err(LiveError::WrongPassword)
    );
    assert_eq!(
        unlock_grant_key(&g, "live:abc", NOW, Some("pw"), None, None, None).unwrap(),
        key
    );
    // link
    let secret = generate_link_secret();
    let link = wrap_key_link(&key_hex, &secret, "live:abc", 1).unwrap();
    let g = compose_grant(
        SEED_A,
        "g:link",
        "live:abc",
        1,
        GrantSubjectKind::Link,
        link_id(&secret).unwrap(),
        NOW,
        None,
        link,
    )
    .unwrap();
    assert_eq!(
        unlock_grant_key(&g, "live:abc", NOW, None, None, None, None),
        Err(LiveError::WrongLinkSecret)
    );
    assert_eq!(
        unlock_grant_key(&g, "live:abc", NOW, None, Some(&secret), None, None).unwrap(),
        key
    );
    // expired link grant (пересобран с expires_at и подписан заново)
    let wrap2 = wrap_key_link(&key_hex, &secret, "live:abc", 1).unwrap();
    let exp = compose_grant(
        SEED_A,
        "g:link-exp",
        "live:abc",
        1,
        GrantSubjectKind::Link,
        link_id(&secret).unwrap(),
        NOW,
        Some(NOW + 1),
        wrap2,
    )
    .unwrap();
    assert!(check_grant(&exp, "live:abc", NOW).is_ok());
    assert!(check_grant(&exp, "live:abc", NOW + 1).is_err());
    // JSON shape: kind/type and alg tags
    let v: serde_json::Value = serde_json::from_str(&serde_json::to_string(&exp).unwrap()).unwrap();
    assert_eq!(v["grant"]["type"], "vault_video_live_grant");
    assert_eq!(v["grant"]["key_wrap"]["alg"], "link_hkdf");
    assert_eq!(v["grant"]["subject_kind"], "link");
}

#[test]
fn grant_key_gen_zero_and_expiry_edge_cases() {
    let key_hex = generate_root_key_hex();
    let signed = compose_grant(
        SEED_A,
        "g:gen",
        "live:abc",
        2,
        GrantSubjectKind::Public,
        "",
        NOW,
        Some(NOW + 10),
        wrap_key_public(&key_hex).unwrap(),
    )
    .unwrap();
    assert_eq!(
        unlock_grant_key(&signed, "live:abc", NOW + 9, None, None, None, None)
            .unwrap()
            .len(),
        32
    );
    assert!(unlock_grant_key(&signed, "live:abc", NOW + 10, None, None, None, None).is_err());
    // key_gen в гранте сохраняется как есть
    assert_eq!(signed.grant.key_gen, 2);
    assert!(matches!(
        compose_grant(
            SEED_A,
            "g:badgen",
            "live:abc",
            0,
            GrantSubjectKind::Public,
            "",
            NOW,
            None,
            wrap_key_public(&key_hex).unwrap(),
        ),
        Err(LiveError::BadKeyGen)
    ));
}

// ───────────── автомат состояния ─────────────

#[test]
fn session_full_lifecycle() {
    let mut s = LiveSession::new();
    assert_eq!(s.state, LiveState::Created);
    assert!(!s.is_watchable());
    assert_eq!(s.start(NOW).unwrap(), ());
    assert_eq!(s.state, LiveState::Live);
    assert!(s.is_watchable());
    assert_eq!(s.started_at, Some(NOW));
    s.publish(0, NOW + 1).unwrap();
    s.publish(1, NOW + 2000).unwrap();
    assert_eq!(s.last_seq, Some(1));
    s.end(NOW + 3000).unwrap();
    assert_eq!(s.state, LiveState::Ended);
    assert_eq!(s.ended_at, Some(NOW + 3000));
    assert!(s.is_watchable());
    assert!(!s.expire(NOW + 3000 + 119_999, 120));
    assert_eq!(s.state, LiveState::Ended);
    assert!(s.expire(NOW + 3000 + 120_000, 120));
    assert_eq!(s.state, LiveState::Expired);
    assert!(!s.is_watchable());
    assert!(!s.expire(NOW + 999_999, 120));
}

#[test]
fn session_rejects_bad_transitions_and_times() {
    let mut s = LiveSession::new();
    assert_eq!(s.publish(0, NOW), Err(LiveError::BadSessionState));
    assert_eq!(s.end(NOW), Err(LiveError::BadSessionState));
    assert_eq!(s.start(0), Err(LiveError::BadTime));
    s.start(NOW).unwrap();
    assert_eq!(s.start(NOW + 1), Err(LiveError::BadSessionState));
    assert_eq!(s.publish(0, NOW - 1), Err(LiveError::BadTime));
    s.publish(5, NOW + 1).unwrap();
    assert_eq!(s.publish(5, NOW + 2), Err(LiveError::SeqOutOfOrder));
    assert_eq!(s.publish(4, NOW + 2), Err(LiveError::SeqOutOfOrder));
    assert_eq!(s.end(NOW - 1), Err(LiveError::BadTime));
    s.end(NOW + 10).unwrap();
    assert_eq!(s.end(NOW + 11), Err(LiveError::BadSessionState));
    assert_eq!(s.publish(6, NOW + 12), Err(LiveError::BadSessionState));
}

#[test]
fn segment_flags_are_preserved_and_authenticated() {
    let key = [2u8; 32];
    let nonce = [1u8; SEGMENT_NONCE_LEN];
    let c = seal_segment("live:f", &key, 0, 0, 7, b"flags", &nonce).unwrap();
    let (hdr, out) = open_segment("live:f", &key, &c).unwrap();
    assert_eq!(hdr.flags, 7);
    assert_eq!(out, b"flags");
    // Смена flags в заголовке — вне AAD, но заголовок читается честно;
    // содержимое всё равно проверяется ключом.
    let mut bad = c.clone();
    bad[12] = 8;
    let (h2, _) = open_segment("live:f", &key, &bad).unwrap();
    assert_eq!(h2.flags, 8);
}

#[test]
fn grant_signature_uses_grant_domain_not_manifest_domain() {
    let key_hex = generate_root_key_hex();
    let wrap = wrap_key_public(&key_hex).unwrap();
    let g = compose_grant(
        SEED_A,
        "g:dom",
        "live:dom",
        1,
        GrantSubjectKind::Public,
        "",
        NOW,
        None,
        wrap,
    )
    .unwrap();
    assert!(verify_grant(&g));
    let mut wrong = g.clone();
    wrong.sig =
        social_model::post::sign_with_domain(MANIFEST_SIGN_DOMAIN, SEED_A, &g.grant).unwrap();
    assert!(!verify_grant(&wrong));
    let mut foreign = g.clone();
    foreign.grant.key_gen = 2;
    assert!(!verify_grant(&foreign));
}

#[test]
fn public_wrap_normalizes_root_key_case() {
    let upper = generate_root_key_hex().to_uppercase();
    let lower = upper.to_lowercase();
    let wrap = wrap_key_public(&upper).unwrap();
    let KeyWrap::Public { key_hex } = wrap else {
        panic!("expected public wrap");
    };
    assert_eq!(key_hex, lower);
    assert_eq!(
        decode_root_key(&upper).unwrap(),
        decode_root_key(&lower).unwrap()
    );
    assert!(matches!(
        wrap_key_public("not-hex"),
        Err(LiveError::InvalidKeyHex)
    ));
}

#[test]
fn dvr_and_relay_quota_limits_follow_tariff() {
    assert_eq!(dvr_limit_seconds(false), FREE_DVR_SECONDS);
    assert_eq!(dvr_limit_seconds(true), MAX_DVR_SECONDS);
    assert_eq!(clamp_dvr_seconds(MAX_DVR_SECONDS, false), FREE_DVR_SECONDS);
    assert_eq!(clamp_dvr_seconds(60, false), 60);
    assert_eq!(clamp_dvr_seconds(0, false), 0);
    assert_eq!(clamp_dvr_seconds(MAX_DVR_SECONDS, true), MAX_DVR_SECONDS);
    assert_eq!(clamp_dvr_seconds(MAX_DVR_SECONDS + 500, true), MAX_DVR_SECONDS);
    assert_eq!(relay_quota_bytes(false), FREE_RELAY_QUOTA_BYTES);
    assert_eq!(relay_quota_bytes(true), PRO_RELAY_QUOTA_BYTES);
    assert!(FREE_RELAY_QUOTA_BYTES < PRO_RELAY_QUOTA_BYTES);
}

#[test]
fn live_report_signs_verifies_and_rejects_tampering() {
    let live = "ab".repeat(32);
    let r = sign_report(SEED_A, &format!(" {} ", live.to_uppercase()), "aa:bb", LiveReportReason::Spam, "  bad stream  ", NOW).unwrap();
    assert_eq!(r.v, REPORT_VERSION);
    assert_eq!(r.kind, REPORT_KIND);
    assert_eq!(r.live_id, live);
    assert_eq!(r.detail, "bad stream");
    assert!(verify_report(&r));
    let mut bad_reason = r.clone();
    bad_reason.reason = LiveReportReason::Other;
    assert!(!verify_report(&bad_reason));
    let mut bad_detail = r.clone();
    bad_detail.detail = "changed".into();
    assert!(!verify_report(&bad_detail));
    // Правильно подписанные, но чужие kind/версия отклоняются самой проверкой полей
    let mut bad_kind = r.clone();
    bad_kind.kind = "vault_video_report".into();
    bad_kind.sig = social_model::post::sign_with_domain(REPORT_SIGN_DOMAIN, SEED_A, &bad_kind.unsigned()).unwrap();
    assert!(!verify_report(&bad_kind));
    let mut bad_version = r.clone();
    bad_version.v = 2;
    bad_version.sig = social_model::post::sign_with_domain(REPORT_SIGN_DOMAIN, SEED_A, &bad_version.unsigned()).unwrap();
    assert!(!verify_report(&bad_version));
    let long = "x".repeat(2000);
    let r2 = sign_report(SEED_A, &live, "aa:bb", LiveReportReason::Illegal, &long, NOW).unwrap();
    assert_eq!(r2.detail.chars().count(), 1000);
    assert!(matches!(
        sign_report(SEED_A, "  ", "aa:bb", LiveReportReason::Other, "", NOW),
        Err(LiveError::BadPolicy(_))
    ));
}

#[test]
fn replica_permission_signs_verifies_and_checks_scope() {
    let live = "cd".repeat(32);
    let p = sign_replica_permission(
        SEED_A,
        &live,
        " aa:bb ",
        1024 * 1024,
        Some(NOW + 3600),
        NOW,
    )
    .unwrap();
    assert_eq!(p.v, REPLICA_VERSION);
    assert_eq!(p.kind, REPLICA_KIND);
    assert_eq!(p.live_id, live);
    assert_eq!(p.replica, "aa:bb");
    assert!(verify_replica_permission(&p));
    assert!(check_replica_permission(&p, &live.to_uppercase(), "AA:BB", 1024 * 1024, NOW).is_ok());
    assert!(check_replica_permission(&p, &live, "cc:dd", 100, NOW).is_err());
    assert!(check_replica_permission(&p, &"ef".repeat(32), "aa:bb", 100, NOW).is_err());
    assert!(check_replica_permission(&p, &live, "aa:bb", 1024 * 1024 + 1, NOW).is_err());
    assert!(check_replica_permission(&p, &live, "aa:bb", 100, NOW + 3600).is_err());
    let mut bad = p.clone();
    bad.max_bytes = MAX_REPLICA_BYTES;
    assert!(!verify_replica_permission(&bad));
    // Правильно подписанные, но чужие kind/версия/границы max_bytes отклоняются
    let sign_forged = |x: &LiveReplicaPermissionV1| {
        let mut y = x.clone();
        y.sig = social_model::post::sign_with_domain(REPLICA_SIGN_DOMAIN, SEED_A, &y.unsigned())
            .unwrap();
        y
    };
    let mut bad_kind = p.clone();
    bad_kind.kind = "vault_video_live_grant".into();
    assert!(!verify_replica_permission(&sign_forged(&bad_kind)));
    let mut bad_ver = p.clone();
    bad_ver.v = 2;
    assert!(!verify_replica_permission(&sign_forged(&bad_ver)));
    let mut zero_max = p.clone();
    zero_max.max_bytes = 0;
    assert!(!verify_replica_permission(&sign_forged(&zero_max)));
    let mut huge_max = p.clone();
    huge_max.max_bytes = MAX_REPLICA_BYTES + 1;
    assert!(!verify_replica_permission(&sign_forged(&huge_max)));
    assert!(matches!(
        sign_replica_permission(SEED_A, &live, "aa:bb", 0, None, NOW),
        Err(LiveError::BadPolicy(_))
    ));
    assert!(matches!(
        sign_replica_permission(SEED_A, &live, "aa:bb", MAX_REPLICA_BYTES + 1, None, NOW),
        Err(LiveError::BadPolicy(_))
    ));
    assert!(matches!(
        sign_replica_permission(SEED_A, " ", "aa:bb", 1, None, NOW),
        Err(LiveError::BadPolicy(_))
    ));
}

#[test]
fn replica_blob_accepts_only_matching_sha256_and_limit() {
    let bytes = b"ciphertext-segment";
    let id = segment_blob_id(bytes);
    assert!(replica_blob_ok(&id, bytes));
    assert!(replica_blob_ok(&id.to_uppercase(), bytes));
    assert!(!replica_blob_ok("ab".repeat(32).as_str(), bytes));
    assert!(!replica_blob_ok("", bytes));
    assert!(!replica_blob_ok(&id, b""));
    assert!(!replica_blob_ok(&segment_blob_id(b""), b""));
    assert!(!replica_blob_ok(&segment_blob_id(&vec![0u8; MAX_SEGMENT_BYTES + 1]), &vec![0u8; MAX_SEGMENT_BYTES + 1]));
}
