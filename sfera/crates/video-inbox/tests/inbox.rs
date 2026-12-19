use social_delivery::{RecipientKeyMaterial, SenderKeyMaterial};
use social_keys::EncryptionIdentity;
use social_rights::RelationState;
use tempfile::tempdir;
use video_grant::{compose_grant, wrap_key_public, GrantSubjectKind, SignedGrant};
use video_inbox::{
    entry_at, list_at, load_at, put_at, remove_at, InboxError, PackageError, PutOutcome,
    VideoAccessPackage, INBOX_FILE, PACKAGE_KIND, PACKAGE_VERSION,
};
use video_issue::issue_recipient;
use video_manifest::{
    manifest_id, sign_manifest, SignedManifest, VideoManifestV1, VideoRendition, MANIFEST_KIND,
    MANIFEST_VERSION,
};
use video_policy::{
    VideoCapabilities, VideoDenyReason, VideoPolicy, VideoVisibility, ViewerContext,
};

const SEED_A: &str = "0100000000000000000000000000000000000000000000000000000000000000";
const FILE_KEY: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const NOW: u64 = 1_800_000_000;

fn policy(visibility: VideoVisibility) -> VideoPolicy {
    let mut p = VideoPolicy::private("owner:00", NOW);
    p.visibility = visibility;
    p.capabilities = VideoCapabilities::public_read();
    p
}

fn manifest_for(p: &VideoPolicy) -> SignedManifest {
    let pub_key = social_model::post::public_key_hex(SEED_A).unwrap();
    let author = social_model::Author::from_public_key_hex(&pub_key).unwrap();
    let m = VideoManifestV1 {
        v: MANIFEST_VERSION,
        kind: MANIFEST_KIND.into(),
        author,
        ts: NOW,
        title: "Inbox video".into(),
        description: "desc".into(),
        duration_ms: 1_000,
        width: 640,
        height: 360,
        renditions: vec![VideoRendition {
            name: "360p".into(),
            mime: "video/mp4".into(),
            blob_id: Some(storage_api::BlobId::from_bytes([1u8; 32])),
            playlist_blob_id: None,
            init_blob_id: None,
            segments: Vec::new(),
            width: 640,
            height: 360,
            bitrate_bps: 600_000,
            size: 100,
        }],
        poster_blob_id: None,
        storyboard_blob_id: None,
        captions: Vec::new(),
        chapters: Vec::new(),
        policy_hash: p.hash(),
    };
    sign_manifest(SEED_A, &m).unwrap()
}

fn public_package() -> (VideoAccessPackage, VideoPolicy, SignedManifest) {
    let p = policy(VideoVisibility::Public);
    let m = manifest_for(&p);
    let video_id = manifest_id(&m.manifest).unwrap();
    let grant = compose_grant(
        SEED_A,
        "g:pub",
        video_id,
        p.hash(),
        GrantSubjectKind::Public,
        "",
        p.capabilities,
        NOW - 1,
        None,
        wrap_key_public(FILE_KEY).unwrap(),
    )
    .unwrap();
    let pkg = VideoAccessPackage::new(m.clone(), p.clone(), grant).unwrap();
    (pkg, p, m)
}

#[test]
fn package_roundtrip_and_validation() {
    let (pkg, p, m) = public_package();
    assert_eq!(pkg.v, PACKAGE_VERSION);
    assert_eq!(pkg.kind, PACKAGE_KIND);
    assert_eq!(pkg.video_id().unwrap(), manifest_id(&m.manifest).unwrap());
    let json = pkg.to_json().unwrap();
    let back = VideoAccessPackage::parse_json(&json).unwrap();
    assert_eq!(back.to_json().unwrap(), json);
    assert_eq!(back.video_id().unwrap(), pkg.video_id().unwrap());
    assert_eq!(back.policy, pkg.policy);
    assert!(back.verify_for_recipient(&ViewerContext::anonymous(NOW)).is_ok());

    let mut wrong_kind = pkg.clone();
    wrong_kind.kind = "other".into();
    assert!(matches!(wrong_kind.validate(), Err(PackageError::InvalidKind(_))));
    let mut wrong_version = pkg.clone();
    wrong_version.v = 2;
    assert!(matches!(wrong_version.validate(), Err(PackageError::UnsupportedVersion(2))));

    let mut bad_manifest = pkg.clone();
    bad_manifest.manifest.manifest.title = "evil".into();
    assert!(matches!(bad_manifest.validate(), Err(PackageError::InvalidManifest(_))));

    let mut bad_grant = pkg.clone();
    bad_grant.grant.sig = "00".repeat(64);
    assert!(matches!(bad_grant.validate(), Err(PackageError::InvalidGrant)));

    let mut wrong_policy = pkg.clone();
    wrong_policy.policy.visibility = VideoVisibility::Private;
    assert!(matches!(wrong_policy.validate(), Err(PackageError::PolicyHashMismatch)));

    let mut wrong_grant_policy = pkg.clone();
    wrong_grant_policy.grant.grant.policy_hash = "other".into();
    assert!(wrong_grant_policy.validate().is_err());
    // Валидно подписанный грант под другую политику не проходит проверку.
    let foreign_grant = compose_grant(
        SEED_A,
        "g:foreign",
        pkg.video_id().unwrap(),
        "other-policy-hash",
        GrantSubjectKind::Public,
        "",
        p.capabilities,
        NOW - 1,
        None,
        wrap_key_public(FILE_KEY).unwrap(),
    )
    .unwrap();
    let foreign_pkg = VideoAccessPackage {
        v: PACKAGE_VERSION,
        kind: PACKAGE_KIND.into(),
        manifest: m.clone(),
        policy: p.clone(),
        grant: foreign_grant,
        blob_locators: Vec::new(),
    };
    assert_eq!(foreign_pkg.validate(), Err(PackageError::WrongPolicyHash));

    // Грант не может давать прав больше политики.
    let mut wider = p.clone();
    wider.capabilities.download = false;
    let m2 = manifest_for(&wider);
    let vid2 = manifest_id(&m2.manifest).unwrap();
    let mut wide_caps = p.capabilities;
    wide_caps.download = true;
    let grant = compose_grant(
        SEED_A,
        "g:wide",
        &vid2,
        wider.hash(),
        GrantSubjectKind::Public,
        "",
        wide_caps,
        NOW - 1,
        None,
        wrap_key_public(FILE_KEY).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        VideoAccessPackage::new(m2, wider, grant),
        Err(PackageError::CapabilitiesExceedPolicy)
    ));
    assert_eq!(p.visibility, VideoVisibility::Public);
}

#[test]
fn recipient_verification_and_wrong_recipient() {
    let (pkg, _p, _m) = public_package();
    let mut blocked = ViewerContext::anonymous(NOW);
    blocked.relation = RelationState::Blocked;
    assert_eq!(
        pkg.verify_for_recipient(&blocked),
        Err(PackageError::NotEligible(VideoDenyReason::Blocked))
    );

    let alice = EncryptionIdentity::generate([1u8; 32]).unwrap();
    let owner = EncryptionIdentity::generate([2u8; 32]).unwrap();
    let material = RecipientKeyMaterial {
        fp: alice.fingerprint().unwrap(),
        x25519_public_hex: alice.x25519_public_hex().to_string(),
        pq_ek_b64: alice.pq_ek_b64().to_string(),
        address: "alice@example.org".into(),
    };
    let sender: SenderKeyMaterial = owner.sender_material();
    let p = policy(VideoVisibility::Public);
    let m = manifest_for(&p);
    let vid = manifest_id(&m.manifest).unwrap();
    let mut viewer = ViewerContext::anonymous(NOW);
    viewer.viewer_fp = Some("alice:fp".into());
    let grant = issue_recipient(
        SEED_A,
        "g:alice",
        &vid,
        &p,
        FILE_KEY,
        "alice:fp",
        &material,
        &sender,
        &viewer,
        NOW,
    )
    .unwrap();
    let pkg = VideoAccessPackage::new(m, p, grant).unwrap();
    assert!(pkg.check_subject_fp("alice:fp").is_ok());
    assert_eq!(pkg.check_subject_fp("bob:fp"), Err(PackageError::WrongRecipient));
    assert_eq!(
        pkg.verify_for_recipient(&viewer),
        Ok(())
    );
    let mut bob = ViewerContext::anonymous(NOW);
    bob.viewer_fp = Some("bob:fp".into());
    assert_eq!(pkg.verify_for_recipient(&bob), Err(PackageError::WrongRecipient));
    let anon = ViewerContext::anonymous(NOW);
    assert_eq!(pkg.verify_for_recipient(&anon), Err(PackageError::WrongRecipient));
}

#[test]
fn expired_grant_is_rejected_for_recipient() {
    let p = policy(VideoVisibility::Public);
    let m = manifest_for(&p);
    let vid = manifest_id(&m.manifest).unwrap();
    let grant = compose_grant(
        SEED_A,
        "g:exp",
        vid,
        p.hash(),
        GrantSubjectKind::Public,
        "",
        p.capabilities,
        NOW - 10,
        Some(NOW + 10),
        wrap_key_public(FILE_KEY).unwrap(),
    )
    .unwrap();
    let pkg = VideoAccessPackage::new(m, p, grant).unwrap();
    let viewer = ViewerContext::anonymous(NOW + 10);
    assert_eq!(pkg.verify_for_recipient(&viewer), Err(PackageError::GrantExpired));
    assert!(pkg.verify_for_recipient(&ViewerContext::anonymous(NOW + 9)).is_ok());
}

#[test]
fn inbox_put_list_dedupe_and_remove() {
    let dir = tempdir().unwrap();
    let (pkg, _p, _m) = public_package();
    let outcome = put_at(dir.path(), pkg.clone(), NOW).unwrap();
    assert_eq!(outcome, PutOutcome::Inserted);
    let outcome = put_at(dir.path(), pkg.clone(), NOW + 5).unwrap();
    assert_eq!(outcome, PutOutcome::Updated);
    assert_eq!(load_at(dir.path()).unwrap().len(), 1);
    assert_eq!(entry_at(dir.path(), &pkg.video_id().unwrap()).unwrap().unwrap().received_at, NOW + 5);
    let list = list_at(dir.path()).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].title, "Inbox video");
    assert_eq!(list[0].grant_id, "g:pub");
    assert_eq!(list[0].subject_kind, GrantSubjectKind::Public);
    assert!(list[0].capabilities.view);
    assert!(!list[0].capabilities.download);
    assert!(entry_at(dir.path(), "missing").unwrap().is_none());
    assert!(remove_at(dir.path(), &pkg.video_id().unwrap()).unwrap());
    assert!(!remove_at(dir.path(), &pkg.video_id().unwrap()).unwrap());
    assert!(list_at(dir.path()).unwrap().is_empty());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Файл после put имел 0600; remove его перезаписывает — проверим на новом.
        let (pkg2, _, _) = public_package();
        put_at(dir.path(), pkg2, NOW).unwrap();
        let mode = std::fs::metadata(dir.path().join(INBOX_FILE)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn inbox_rejects_tampered_package_and_bad_version() {
    let dir = tempdir().unwrap();
    let (pkg, _p, _m) = public_package();
    let mut bad = pkg.clone();
    bad.grant.sig = "00".repeat(64);
    assert!(matches!(put_at(dir.path(), bad, NOW), Err(InboxError::Package(PackageError::InvalidGrant))));
    std::fs::write(dir.path().join(INBOX_FILE), r#"{"v":9,"entries":[]}"#).unwrap();
    assert!(matches!(load_at(dir.path()), Err(InboxError::UnsupportedVersion(9))));
    std::fs::write(dir.path().join(INBOX_FILE), "not json").unwrap();
    assert!(matches!(load_at(dir.path()), Err(InboxError::Json(_))));
}

#[test]
fn inbox_orders_newest_first_and_keeps_distinct_grants() {
    let dir = tempdir().unwrap();
    let (pkg, p, m) = public_package();
    let vid = manifest_id(&m.manifest).unwrap();
    let grant2 = compose_grant(
        SEED_A,
        "g:pub2",
        &vid,
        p.hash(),
        GrantSubjectKind::Public,
        "",
        p.capabilities,
        NOW - 1,
        None,
        wrap_key_public(FILE_KEY).unwrap(),
    )
    .unwrap();
    let pkg2 = VideoAccessPackage::new(m, p, grant2).unwrap();
    put_at(dir.path(), pkg, NOW).unwrap();
    put_at(dir.path(), pkg2, NOW + 10).unwrap();
    let list = list_at(dir.path()).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].grant_id, "g:pub2");
    let e = entry_at(dir.path(), &vid).unwrap().unwrap();
    assert_eq!(e.package.grant.grant.grant_id, "g:pub2");
    assert_eq!(e.received_at, NOW + 10);
}
