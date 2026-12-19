use social_delivery::{RecipientKeyMaterial, SenderKeyMaterial};
use social_keys::EncryptionIdentity;
use social_rights::RelationState;
use video_grant::{
    check_grant, unlock_grant_key, verify_grant, GrantSubjectKind, KeyWrap, SignedGrant,
};
use video_issue::{
    fresh_grant_id, generate_link_grant, issue_addressed, issue_entitlement, issue_link,
    issue_password, issue_public, issue_recipient, IssueError, LinkGrant,
};
use video_policy::{
    VideoCapabilities, VideoConstraints, VideoDenyReason, VideoPolicy, VideoRole, VideoVisibility,
    ViewerContext,
};

const SEED_A: &str = "0100000000000000000000000000000000000000000000000000000000000000";
const VIDEO_ID: &str = "video:issue";
const FILE_KEY: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const NOW: u64 = 1_800_000_000;

fn policy(visibility: VideoVisibility) -> VideoPolicy {
    let mut p = VideoPolicy::private("owner:00", NOW);
    p.visibility = visibility;
    p.capabilities = VideoCapabilities::public_read();
    p
}

fn viewer(fp: &str) -> ViewerContext {
    ViewerContext::contact(fp, vec![], NOW)
}

fn identity(byte: u8) -> EncryptionIdentity {
    EncryptionIdentity::generate([byte; 32]).unwrap()
}

fn recipient(identity: &EncryptionIdentity) -> RecipientKeyMaterial {
    RecipientKeyMaterial {
        fp: identity.fingerprint().unwrap(),
        x25519_public_hex: identity.x25519_public_hex().to_string(),
        pq_ek_b64: identity.pq_ek_b64().to_string(),
        address: "peer@example.org".into(),
    }
}

fn sender(identity: &EncryptionIdentity) -> SenderKeyMaterial {
    identity.sender_material()
}

fn key_of(grant: &SignedGrant, now: u64) -> [u8; 32] {
    unlock_grant_key(grant, VIDEO_ID, &grant.grant.policy_hash, now, None, None, None, None)
        .unwrap()
}

#[test]
fn public_grant_only_for_clean_public_policy() {
    let p = policy(VideoVisibility::Public);
    let grant = issue_public(SEED_A, "g:pub", VIDEO_ID, &p, FILE_KEY, NOW).unwrap();
    assert!(verify_grant(&grant));
    check_grant(&grant, VIDEO_ID, &p.hash(), NOW).unwrap();
    assert_eq!(grant.grant.subject_kind, GrantSubjectKind::Public);
    assert_eq!(hex::encode(key_of(&grant, NOW)), FILE_KEY);
    assert_eq!(grant.grant.capabilities, p.capabilities);

    let mut contacts = p.clone();
    contacts.visibility = VideoVisibility::Contacts;
    assert!(matches!(
        issue_public(SEED_A, "g:2", VIDEO_ID, &contacts, FILE_KEY, NOW),
        Err(IssueError::WrongVisibility(_))
    ));

    let mut with_password = p.clone();
    with_password.constraints.password_required = true;
    assert!(matches!(
        issue_public(SEED_A, "g:3", VIDEO_ID, &with_password, FILE_KEY, NOW),
        Err(IssueError::ConstraintConflict(_))
    ));

    let mut paid = p.clone();
    paid.constraints.paid_required = true;
    assert!(matches!(
        issue_public(SEED_A, "g:4", VIDEO_ID, &paid, FILE_KEY, NOW),
        Err(IssueError::ConstraintConflict(_))
    ));

    let mut no_view = p.clone();
    no_view.capabilities.view = false;
    assert!(matches!(
        issue_public(SEED_A, "g:5", VIDEO_ID, &no_view, FILE_KEY, NOW),
        Err(IssueError::ViewDisabled)
    ));
}

#[test]
fn link_grant_requires_unlisted_and_secret_unlocks_it() {
    let p = policy(VideoVisibility::Unlisted);
    let LinkGrant { grant, link_secret_hex, link_id } =
        generate_link_grant(SEED_A, "g:link", VIDEO_ID, &p, FILE_KEY, NOW).unwrap();
    assert!(verify_grant(&grant));
    assert_eq!(grant.grant.subject_kind, GrantSubjectKind::Link);
    assert_eq!(grant.grant.subject, link_id);
    assert!(matches!(grant.grant.key_wrap, KeyWrap::LinkHkdf { .. }));
    let key = unlock_grant_key(
        &grant,
        VIDEO_ID,
        &p.hash(),
        NOW,
        None,
        Some(&link_secret_hex),
        None,
        None,
    )
    .unwrap();
    assert_eq!(hex::encode(key), FILE_KEY);

    let wrong = "22".repeat(32);
    assert!(unlock_grant_key(&grant, VIDEO_ID, &p.hash(), NOW, None, Some(&wrong), None, None).is_err());

    let dbg = format!("{grant:?} {:?}", LinkGrant { grant: grant.clone(), link_secret_hex: link_secret_hex.clone(), link_id: link_id.clone() });
    assert!(!dbg.contains(&link_secret_hex));
    assert!(dbg.contains("<redacted>"));

    let public = policy(VideoVisibility::Public);
    assert!(matches!(
        issue_link(SEED_A, "g:2", VIDEO_ID, &public, FILE_KEY, &link_secret_hex, NOW),
        Err(IssueError::WrongVisibility(_))
    ));

    let mut with_password = p.clone();
    with_password.constraints.password_required = true;
    assert!(matches!(
        issue_link(SEED_A, "g:3", VIDEO_ID, &with_password, FILE_KEY, &link_secret_hex, NOW),
        Err(IssueError::ConstraintConflict(_))
    ));
}

#[test]
fn password_grant_requires_password_policy_and_unlocks_with_password() {
    let mut p = policy(VideoVisibility::Unlisted);
    p.constraints.password_required = true;
    let grant = issue_password(SEED_A, "g:pw", VIDEO_ID, &p, FILE_KEY, "s3cret pass", NOW).unwrap();
    assert!(verify_grant(&grant));
    assert_eq!(grant.grant.subject_kind, GrantSubjectKind::Password);
    let key = unlock_grant_key(&grant, VIDEO_ID, &p.hash(), NOW, Some("s3cret pass"), None, None, None)
        .unwrap();
    assert_eq!(hex::encode(key), FILE_KEY);
    assert!(unlock_grant_key(&grant, VIDEO_ID, &p.hash(), NOW, Some("wrong"), None, None, None).is_err());
    let json = serde_json::to_string(&grant).unwrap();
    assert!(!json.contains("s3cret pass"));

    let no_pw = policy(VideoVisibility::Public);
    assert!(matches!(
        issue_password(SEED_A, "g:2", VIDEO_ID, &no_pw, FILE_KEY, "x", NOW),
        Err(IssueError::PasswordNotRequired)
    ));

    let mut private_pw = VideoPolicy::private("owner:00", NOW);
    private_pw.capabilities.view = true;
    private_pw.constraints.password_required = true;
    assert!(matches!(
        issue_password(SEED_A, "g:3", VIDEO_ID, &private_pw, FILE_KEY, "x", NOW),
        Err(IssueError::PrivateNotPasswordAccessible)
    ));

    let mut paid_pw = p.clone();
    paid_pw.constraints.paid_required = true;
    assert!(matches!(
        issue_password(SEED_A, "g:4", VIDEO_ID, &paid_pw, FILE_KEY, "x", NOW),
        Err(IssueError::ConstraintConflict(_))
    ));
}

#[test]
fn selected_contact_gets_addressed_grant_only_when_selected() {
    let alice = identity(1);
    let bob = identity(2);
    let owner = identity(3);
    let mut p = policy(VideoVisibility::Selected);
    p.selected_fps = vec!["alice:fp".into()];
    let alice_material = recipient(&alice);
    let bob_material = recipient(&bob);
    let sender_material = sender(&owner);

    let grant = issue_recipient(
        SEED_A,
        "g:sel",
        VIDEO_ID,
        &p,
        FILE_KEY,
        "alice:fp",
        &alice_material,
        &sender_material,
        &viewer("alice:fp"),
        NOW,
    )
    .unwrap();
    assert!(verify_grant(&grant));
    assert_eq!(grant.grant.subject_kind, GrantSubjectKind::Fingerprint);
    assert_eq!(grant.grant.subject, "alice:fp");
    assert!(matches!(grant.grant.key_wrap, KeyWrap::PqHybrid { .. }));
    let key = unlock_grant_key(
        &grant,
        VIDEO_ID,
        &p.hash(),
        NOW,
        None,
        None,
        Some(alice.x25519_private_hex()),
        Some(alice.pq_seed_hex()),
    )
    .unwrap();
    assert_eq!(hex::encode(key), FILE_KEY);
    // Чужой закрытый ключ не открывает конверт.
    assert!(unlock_grant_key(
        &grant,
        VIDEO_ID,
        &p.hash(),
        NOW,
        None,
        None,
        Some(bob.x25519_private_hex()),
        Some(bob.pq_seed_hex()),
    )
    .is_err());

    // Не выбранный контакт грант не получает.
    let err = issue_recipient(
        SEED_A,
        "g:sel2",
        VIDEO_ID,
        &p,
        FILE_KEY,
        "bob:fp",
        &bob_material,
        &sender_material,
        &viewer("bob:fp"),
        NOW,
    )
    .unwrap_err();
    assert!(matches!(err, IssueError::NotEligible(VideoDenyReason::NotSelected)));

    // Заблокированный не получает даже если указан в selected.
    let mut blocked = viewer("alice:fp");
    blocked.relation = RelationState::Blocked;
    assert!(matches!(
        issue_recipient(SEED_A, "g:sel3", VIDEO_ID, &p, FILE_KEY, "alice:fp", &alice_material, &sender_material, &blocked, NOW),
        Err(IssueError::NotEligible(VideoDenyReason::Blocked))
    ));
}

#[test]
fn contacts_spheres_and_subscribers_follow_policy_and_viewer() {
    let bob = identity(4);
    let owner = identity(5);
    let material = recipient(&bob);
    let sender_material = sender(&owner);

    // Все контакты: контакт проходит, не-контакт нет.
    let contacts = policy(VideoVisibility::Contacts);
    let grant = issue_recipient(SEED_A, "g:c1", VIDEO_ID, &contacts, FILE_KEY, "bob:fp", &material, &sender_material, &viewer("bob:fp"), NOW).unwrap();
    assert!(verify_grant(&grant));
    let stranger = ViewerContext::anonymous(NOW);
    assert!(matches!(
        issue_recipient(SEED_A, "g:c2", VIDEO_ID, &contacts, FILE_KEY, "bob:fp", &material, &sender_material, &stranger, NOW),
        Err(IssueError::NotEligible(VideoDenyReason::NotContact))
    ));

    // Сфера: нужен контакт и членство.
    let mut spheres = policy(VideoVisibility::Spheres);
    spheres.spheres = vec!["family".into()];
    let mut in_sphere = viewer("bob:fp");
    in_sphere.spheres = vec!["family".into()];
    assert!(issue_recipient(SEED_A, "g:s1", VIDEO_ID, &spheres, FILE_KEY, "bob:fp", &material, &sender_material, &in_sphere, NOW).is_ok());
    let mut other_sphere = viewer("bob:fp");
    other_sphere.spheres = vec!["work".into()];
    assert!(matches!(
        issue_recipient(SEED_A, "g:s2", VIDEO_ID, &spheres, FILE_KEY, "bob:fp", &material, &sender_material, &other_sphere, NOW),
        Err(IssueError::NotEligible(VideoDenyReason::NotInSpheres))
    ));

    // Подписчики канала: подписанный проходит, неподписанный нет.
    let mut subs = policy(VideoVisibility::Subscribers);
    subs.channel_id = Some("cafe".into());
    let mut subscribed = viewer("bob:fp");
    subscribed.subscribed_channels = vec!["cafe".into()];
    assert!(issue_recipient(SEED_A, "g:sub1", VIDEO_ID, &subs, FILE_KEY, "bob:fp", &material, &sender_material, &subscribed, NOW).is_ok());
    let mut not_subscribed = viewer("bob:fp");
    not_subscribed.subscribed_channels = vec!["other".into()];
    assert!(matches!(
        issue_recipient(SEED_A, "g:sub2", VIDEO_ID, &subs, FILE_KEY, "bob:fp", &material, &sender_material, &not_subscribed, NOW),
        Err(IssueError::NotEligible(VideoDenyReason::NotSubscriber))
    ));
}

#[test]
fn paid_entitlement_grant_and_password_required_viewer() {
    let bob = identity(6);
    let owner = identity(7);
    let material = recipient(&bob);
    let sender_material = sender(&owner);
    let mut p = policy(VideoVisibility::Contacts);
    p.constraints.paid_required = true;

    let mut unpaid = viewer("bob:fp");
    assert!(matches!(
        issue_recipient(SEED_A, "g:unpaid", VIDEO_ID, &p, FILE_KEY, "bob:fp", &material, &sender_material, &unpaid, NOW),
        Err(IssueError::NotEligible(VideoDenyReason::PaymentRequired))
    ));

    unpaid.paid_entitlement = true;
    let grant = issue_entitlement(
        SEED_A,
        "g:paid",
        VIDEO_ID,
        &p,
        FILE_KEY,
        "entitlement:order-1",
        &material,
        &sender_material,
        &unpaid,
        NOW,
    )
    .unwrap();
    assert_eq!(grant.grant.subject_kind, GrantSubjectKind::Entitlement);
    assert_eq!(grant.grant.subject, "entitlement:order-1");
    let key = unlock_grant_key(
        &grant,
        VIDEO_ID,
        &p.hash(),
        NOW,
        None,
        None,
        Some(bob.x25519_private_hex()),
        Some(bob.pq_seed_hex()),
    )
    .unwrap();
    assert_eq!(hex::encode(key), FILE_KEY);

    // Пароль в политике: неподтверждённый пароль не получает грант.
    let mut pw = policy(VideoVisibility::Contacts);
    pw.constraints.password_required = true;
    let mut locked = viewer("bob:fp");
    assert!(matches!(
        issue_recipient(SEED_A, "g:pw1", VIDEO_ID, &pw, FILE_KEY, "bob:fp", &material, &sender_material, &locked, NOW),
        Err(IssueError::NotEligible(VideoDenyReason::PasswordRequired))
    ));
    locked.password_unlocked = true;
    assert!(issue_recipient(SEED_A, "g:pw2", VIDEO_ID, &pw, FILE_KEY, "bob:fp", &material, &sender_material, &locked, NOW).is_ok());
}

#[test]
fn expiry_and_recipient_readiness_are_enforced() {
    let bob = identity(8);
    let owner = identity(9);
    let material = recipient(&bob);
    let sender_material = sender(&owner);
    let mut p = policy(VideoVisibility::Public);
    p.constraints.expires_at = Some(NOW + 60);
    let grant = issue_public(SEED_A, "g:exp", VIDEO_ID, &p, FILE_KEY, NOW).unwrap();
    assert_eq!(grant.grant.expires_at, Some(NOW + 60));
    assert!(check_grant(&grant, VIDEO_ID, &p.hash(), NOW + 60).is_err());

    let mut expired = p.clone();
    expired.constraints.expires_at = Some(NOW);
    assert!(matches!(
        issue_public(SEED_A, "g:exp2", VIDEO_ID, &expired, FILE_KEY, NOW),
        Err(IssueError::PolicyExpired)
    ));

    let mut no_keys = material.clone();
    no_keys.x25519_public_hex.clear();
    let p = policy(VideoVisibility::Contacts);
    assert!(matches!(
        issue_recipient(SEED_A, "g:nokey", VIDEO_ID, &p, FILE_KEY, "bob:fp", &no_keys, &sender_material, &viewer("bob:fp"), NOW),
        Err(IssueError::RecipientNotReady)
    ));
    assert!(fresh_grant_id("g").starts_with("g:"));
    assert_eq!(
        fresh_grant_id("g").len(),
        2 + 32
    );
}

#[test]
fn wrong_subject_kind_for_addressed_is_rejected() {
    let bob = identity(10);
    let owner = identity(11);
    let p = policy(VideoVisibility::Contacts);
    let err = issue_addressed(
        SEED_A,
        "g:badkind",
        VIDEO_ID,
        &p,
        FILE_KEY,
        GrantSubjectKind::Public,
        "",
        &recipient(&bob),
        &sender(&owner),
        &viewer("bob:fp"),
        NOW,
    )
    .unwrap_err();
    assert!(matches!(err, IssueError::ConstraintConflict(_)));
    assert_eq!(p.constraints, VideoConstraints::default());
    assert_eq!(p.visibility, VideoVisibility::Contacts);
    let _ = VideoRole::Owner;
}
