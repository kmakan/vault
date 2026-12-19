use social_delivery::RecipientKeyMaterial;
use social_keys::EncryptionIdentity;
use video_grant::{
    check_grant, compose_grant, generate_file_key_hex, generate_link_secret, link_id, sign_grant,
    unlock_grant_key, unwrap_key_link, unwrap_key_password, unwrap_key_pq, unwrap_key_public,
    verify_grant, wrap_key_link, wrap_key_password, wrap_key_pq, wrap_key_public, GrantError,
    GrantSubjectKind, KeyWrap, SignedGrant, VideoGrantV1, GRANT_KIND, GRANT_VERSION,
};
use video_policy::VideoCapabilities;

const SEED_A: &str = "0100000000000000000000000000000000000000000000000000000000000000";
const SEED_B: &str = "0200000000000000000000000000000000000000000000000000000000000000";
const VIDEO_ID: &str = "video:abc";
const POLICY_HASH: &str = "policy:abc";
const NOW: u64 = 1_800_000_000;

fn caps() -> VideoCapabilities {
    VideoCapabilities::public_read()
}

fn public_grant(seed: &str) -> SignedGrant {
    let key = generate_file_key_hex();
    compose_grant(
        seed,
        "grant:1",
        VIDEO_ID,
        POLICY_HASH,
        GrantSubjectKind::Public,
        "",
        caps(),
        NOW,
        None,
        wrap_key_public(&key).unwrap(),
    )
    .unwrap()
}

fn identity(entropy_byte: u8) -> EncryptionIdentity {
    EncryptionIdentity::generate([entropy_byte; 32]).unwrap()
}

fn recipient(identity: &EncryptionIdentity) -> RecipientKeyMaterial {
    RecipientKeyMaterial {
        fp: identity.fingerprint().unwrap(),
        x25519_public_hex: identity.x25519_public_hex().to_string(),
        pq_ek_b64: identity.pq_ek_b64().to_string(),
        address: "peer@example.org".into(),
    }
}

#[test]
fn public_grant_roundtrip_and_signature() {
    let signed = public_grant(SEED_A);
    assert!(verify_grant(&signed));
    check_grant(&signed, VIDEO_ID, POLICY_HASH, NOW).unwrap();
    let key = unlock_grant_key(&signed, VIDEO_ID, POLICY_HASH, NOW, None, None, None, None).unwrap();
    assert_eq!(key.len(), 32);
    let json = serde_json::to_string(&signed).unwrap();
    let back: SignedGrant = serde_json::from_str(&json).unwrap();
    assert!(verify_grant(&back));
    assert_eq!(
        unlock_grant_key(&back, VIDEO_ID, POLICY_HASH, NOW, None, None, None, None).unwrap(),
        key
    );
}

#[test]
fn tampering_grant_fields_breaks_signature() {
    let signed = public_grant(SEED_A);
    let mut cases: Vec<VideoGrantV1> = Vec::new();
    let mut g = signed.grant.clone();
    g.subject = "attacker".into();
    cases.push(g);
    let mut g = signed.grant.clone();
    g.policy_hash = "policy:other".into();
    cases.push(g);
    let mut g = signed.grant.clone();
    g.video_id = "video:other".into();
    cases.push(g);
    let mut g = signed.grant.clone();
    g.capabilities.download = true;
    cases.push(g);
    let mut g = signed.grant.clone();
    g.expires_at = Some(NOW + 100);
    cases.push(g);
    for grant in cases {
        let forged = SignedGrant {
            grant,
            sig: signed.sig.clone(),
        };
        assert!(!verify_grant(&forged));
    }
    let mut relabeled = signed.clone();
    relabeled.grant.issuer = social_model::Author::from_public_key_hex(
        &social_model::post::public_key_hex(SEED_B).unwrap(),
    )
    .unwrap();
    assert!(!verify_grant(&relabeled));
}

#[test]
fn valid_signature_does_not_bypass_validation() {
    let mut bad = public_grant(SEED_A).grant;
    bad.grant_id = " ".into();
    let sig = social_model::post::sign_with_domain(
        video_grant::GRANT_SIGN_DOMAIN,
        SEED_A,
        &bad,
    )
    .unwrap();
    let signed = SignedGrant { grant: bad, sig };
    assert!(!verify_grant(&signed));
}

#[test]
fn another_domain_is_rejected() {
    let signed = public_grant(SEED_A);
    let foreign_sig = social_model::post::sign_with_domain(
        social_model::post::SIGN_DOMAIN,
        SEED_A,
        &signed.grant,
    )
    .unwrap();
    let foreign = SignedGrant {
        grant: signed.grant.clone(),
        sig: foreign_sig,
    };
    assert!(!verify_grant(&foreign));
}

#[test]
fn grant_checks_video_policy_expiry_and_validation() {
    let signed = public_grant(SEED_A);
    assert_eq!(
        check_grant(&signed, "video:other", POLICY_HASH, NOW),
        Err(GrantError::WrongVideo)
    );
    assert_eq!(
        check_grant(&signed, VIDEO_ID, "policy:other", NOW),
        Err(GrantError::WrongPolicyHash)
    );
    let mut expired = signed.grant.clone();
    expired.expires_at = Some(NOW + 10);
    let expired = sign_grant(SEED_A, &expired).unwrap();
    assert_eq!(
        check_grant(&expired, VIDEO_ID, POLICY_HASH, NOW + 10),
        Err(GrantError::Expired)
    );
    assert!(check_grant(&expired, VIDEO_ID, POLICY_HASH, NOW + 9).is_ok());

    let base = signed.grant.clone();
    let mut bad = base.clone();
    bad.v = 2;
    assert_eq!(bad.validate(), Err(GrantError::InvalidVersion(2)));
    let mut bad = base.clone();
    bad.kind = "social_post".into();
    assert!(matches!(bad.validate(), Err(GrantError::InvalidKind(_))));
    let mut bad = base.clone();
    bad.grant_id = " ".into();
    assert_eq!(bad.validate(), Err(GrantError::EmptyGrantId));
    let mut bad = base.clone();
    bad.video_id = " ".into();
    assert_eq!(bad.validate(), Err(GrantError::EmptyVideoId));
    let mut bad = base.clone();
    bad.policy_hash = " ".into();
    assert_eq!(bad.validate(), Err(GrantError::EmptyPolicyHash));
    let mut bad = base.clone();
    bad.issued_at = 0;
    assert_eq!(bad.validate(), Err(GrantError::ZeroIssuedAt));
    let mut bad = base.clone();
    bad.expires_at = Some(NOW);
    assert_eq!(bad.validate(), Err(GrantError::ExpiresNotAfterIssued));
    let mut bad = base.clone();
    bad.subject_kind = GrantSubjectKind::Fingerprint;
    bad.subject = " ".into();
    assert_eq!(bad.validate(), Err(GrantError::EmptySubject));
    let mut bad = base.clone();
    bad.subject_kind = GrantSubjectKind::Fingerprint;
    bad.subject = "peer:01".into();
    assert!(matches!(
        bad.validate(),
        Err(GrantError::BadKeyMaterial(_))
    ));
}

#[test]
fn password_wrap_unwraps_only_with_right_password_and_binding() {
    let key_hex = generate_file_key_hex();
    let expected = hex::decode(&key_hex).unwrap();
    let wrap = wrap_key_password(&key_hex, "correct horse", VIDEO_ID, POLICY_HASH).unwrap();
    assert!(matches!(wrap, KeyWrap::Password { .. }));
    assert_eq!(
        unwrap_key_password(&wrap, "correct horse", VIDEO_ID, POLICY_HASH).unwrap(),
        expected.as_slice()
    );
    assert_eq!(
        unwrap_key_password(&wrap, "wrong", VIDEO_ID, POLICY_HASH),
        Err(GrantError::WrongPassword)
    );
    assert_eq!(
        unwrap_key_password(&wrap, "correct horse", "video:other", POLICY_HASH),
        Err(GrantError::WrongPassword)
    );
    assert_eq!(
        unwrap_key_password(&wrap, "correct horse", VIDEO_ID, "policy:other"),
        Err(GrantError::WrongPassword)
    );
    assert!(matches!(
        wrap_key_password(&key_hex, "", VIDEO_ID, POLICY_HASH),
        Err(GrantError::WrongPassword)
    ));
    // В JSON нет пароля/открытого ключа, только соль/нонс/шифротекст.
    let json = serde_json::to_string(&wrap).unwrap();
    assert!(!json.contains(&key_hex));
    assert!(!json.contains("correct horse"));
}

#[test]
fn password_grant_uses_unlock_path() {
    let key_hex = generate_file_key_hex();
    let wrap = wrap_key_password(&key_hex, "secret", VIDEO_ID, POLICY_HASH).unwrap();
    let signed = compose_grant(
        SEED_A,
        "grant:pw",
        VIDEO_ID,
        POLICY_HASH,
        GrantSubjectKind::Password,
        "",
        caps(),
        NOW,
        None,
        wrap,
    )
    .unwrap();
    let key = unlock_grant_key(
        &signed,
        VIDEO_ID,
        POLICY_HASH,
        NOW,
        Some("secret"),
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(key, hex::decode(&key_hex).unwrap().as_slice());
    assert_eq!(
        unlock_grant_key(&signed, VIDEO_ID, POLICY_HASH, NOW, None, None, None, None),
        Err(GrantError::WrongPassword)
    );
    assert_eq!(
        unlock_grant_key(&signed, VIDEO_ID, POLICY_HASH, NOW, Some("bad"), None, None, None),
        Err(GrantError::WrongPassword)
    );
}

#[test]
fn link_wrap_roundtrip_and_secret_rotation() {
    let key_hex = generate_file_key_hex();
    let expected = hex::decode(&key_hex).unwrap();
    let secret = generate_link_secret();
    let id = link_id(&secret).unwrap();
    let wrap = wrap_key_link(&key_hex, &secret, VIDEO_ID, POLICY_HASH).unwrap();
    match &wrap {
        KeyWrap::LinkHkdf { link_id: stored, .. } => assert_eq!(stored, &id),
        _ => panic!("expected link wrap"),
    }
    assert_eq!(
        unwrap_key_link(&wrap, &secret, VIDEO_ID, POLICY_HASH).unwrap(),
        expected.as_slice()
    );
    let other_secret = generate_link_secret();
    assert_ne!(link_id(&other_secret).unwrap(), id);
    assert_eq!(
        unwrap_key_link(&wrap, &other_secret, VIDEO_ID, POLICY_HASH),
        Err(GrantError::WrongLinkSecret)
    );
    assert_eq!(
        unwrap_key_link(&wrap, &secret, "video:other", POLICY_HASH),
        Err(GrantError::WrongLinkSecret)
    );
    let json = serde_json::to_string(&wrap).unwrap();
    assert!(!json.contains(&secret));
    assert!(!json.contains(&key_hex));
    let signed = compose_grant(
        SEED_A,
        "grant:link",
        VIDEO_ID,
        POLICY_HASH,
        GrantSubjectKind::Link,
        &id,
        caps(),
        NOW,
        None,
        wrap,
    )
    .unwrap();
    assert!(verify_grant(&signed));
    assert_eq!(
        unlock_grant_key(&signed, VIDEO_ID, POLICY_HASH, NOW, None, Some(&secret), None, None)
            .unwrap(),
        expected.as_slice()
    );
}

#[test]
fn pq_wrap_roundtrip_wrong_recipient_rejected() {
    let key_hex = generate_file_key_hex();
    let expected = hex::decode(&key_hex).unwrap();
    let sender = identity(11);
    let recipient_id = identity(22);
    let stranger = identity(33);
    let wrap = wrap_key_pq(
        &key_hex,
        &sender.sender_material(),
        &recipient(&recipient_id),
        VIDEO_ID,
        POLICY_HASH,
    )
    .unwrap();
    assert_eq!(
        unwrap_key_pq(&wrap, recipient_id.x25519_private_hex(), recipient_id.pq_seed_hex())
            .unwrap(),
        expected.as_slice()
    );
    assert!(unwrap_key_pq(
        &wrap,
        stranger.x25519_private_hex(),
        stranger.pq_seed_hex()
    )
    .is_err());
    let signed = compose_grant(
        SEED_A,
        "grant:pq",
        VIDEO_ID,
        POLICY_HASH,
        GrantSubjectKind::Fingerprint,
        "peer:01",
        caps(),
        NOW,
        None,
        wrap,
    )
    .unwrap();
    assert_eq!(
        unlock_grant_key(
            &signed,
            VIDEO_ID,
            POLICY_HASH,
            NOW,
            None,
            None,
            Some(recipient_id.x25519_private_hex()),
            Some(recipient_id.pq_seed_hex()),
        )
        .unwrap(),
        expected.as_slice()
    );
    assert_eq!(
        unlock_grant_key(&signed, VIDEO_ID, POLICY_HASH, NOW, None, None, None, None),
        Err(GrantError::BadKeyMaterial("recipient keys are required"))
    );
}

#[test]
fn public_wrap_requires_public_subject_and_valid_key() {
    let key_hex = generate_file_key_hex();
    let wrap = wrap_key_public(&key_hex).unwrap();
    assert_eq!(
        unwrap_key_public(&wrap).unwrap(),
        hex::decode(&key_hex).unwrap().as_slice()
    );
    assert!(matches!(
        wrap_key_public("not-hex"),
        Err(GrantError::InvalidKeyHex)
    ));
    assert_eq!(
        unwrap_key_public(&KeyWrap::Password {
            salt_hex: "00".into(),
            nonce_hex: "00".into(),
            ciphertext_hex: "00".into(),
        }),
        Err(GrantError::BadKeyMaterial("not a public wrap"))
    );
}

#[test]
fn grant_json_roundtrip() {
    let signed = public_grant(SEED_A);
    let json = serde_json::to_string(&signed).unwrap();
    assert!(json.contains(GRANT_KIND));
    let back: SignedGrant = serde_json::from_str(&json).unwrap();
    assert_eq!(back.grant.v, GRANT_VERSION);
    assert!(verify_grant(&back));
}
