use social_rights::RelationState;
use video_policy::{
    evaluate, evaluate_embed, VideoAction, VideoCapabilities, VideoConstraints, VideoDenyReason,
    VideoPolicy, VideoRole, VideoVisibility, ViewerContext,
};

fn now() -> u64 {
    1_800_000_000
}

fn public_policy(caps: VideoCapabilities) -> VideoPolicy {
    VideoPolicy {
        owner_fp: "owner:00".into(),
        visibility: VideoVisibility::Public,
        spheres: Vec::new(),
        selected_fps: Vec::new(),
        channel_id: None,
        capabilities: caps,
        constraints: VideoConstraints::default(),
        updated_at: now(),
        previous_policy_hash: None,
    }
}

#[test]
fn owner_sees_private_and_manages_everything() {
    let policy = VideoPolicy::private("owner:00", now());
    let owner = ViewerContext {
        viewer_fp: Some("owner:00".into()),
        role: VideoRole::Owner,
        relation: RelationState::Blocked, // даже «заблокирован» не мешает владельцу
        spheres: Vec::new(),
        subscribed_channels: Vec::new(),
        link_access: false,
        password_unlocked: false,
        paid_entitlement: false,
        now: now(),
    };
    let access = evaluate(&policy, &owner);
    assert!(access.granted);
    assert_eq!(access.role, VideoRole::Owner);
    for action in [
        VideoAction::View,
        VideoAction::Download,
        VideoAction::Embed,
        VideoAction::Comment,
        VideoAction::React,
        VideoAction::ShareLink,
        VideoAction::ManageGrants,
        VideoAction::Edit,
        VideoAction::Delete,
        VideoAction::ViewStats,
    ] {
        assert!(access.allows(action), "owner must allow {action:?}");
    }
}

#[test]
fn public_anonymous_views_but_does_not_download_by_default() {
    let policy = public_policy(VideoCapabilities::public_read());
    let viewer = ViewerContext::anonymous(now());
    let access = evaluate(&policy, &viewer);
    assert!(access.granted);
    assert!(access.allows(VideoAction::View));
    assert!(!access.allows(VideoAction::Download));
    assert!(!access.allows(VideoAction::ManageGrants));
    assert_eq!(access.deny, None);
}

#[test]
fn blocked_is_stronger_than_public() {
    let policy = public_policy(VideoCapabilities::public_read());
    let mut viewer = ViewerContext::anonymous(now());
    viewer.relation = RelationState::Blocked;
    let access = evaluate(&policy, &viewer);
    assert!(!access.granted);
    assert_eq!(access.deny, Some(VideoDenyReason::Blocked));
    assert!(!access.allows(VideoAction::View));
}

#[test]
fn unlisted_requires_link_even_for_a_known_contact() {
    let mut policy = public_policy(VideoCapabilities::public_read());
    policy.visibility = VideoVisibility::Unlisted;
    let mut viewer = ViewerContext::contact("peer:01", vec![], now());
    let denied = evaluate(&policy, &viewer);
    assert!(!denied.granted);
    assert_eq!(denied.deny, Some(VideoDenyReason::LinkRequired));
    viewer.link_access = true;
    let allowed = evaluate(&policy, &viewer);
    assert!(allowed.granted);
    assert!(allowed.allows(VideoAction::View));
}

#[test]
fn contacts_require_contact_relation() {
    let mut policy = public_policy(VideoCapabilities::public_read());
    policy.visibility = VideoVisibility::Contacts;
    let anon = evaluate(&policy, &ViewerContext::anonymous(now()));
    assert_eq!(anon.deny, Some(VideoDenyReason::NotContact));
    let pending = ViewerContext {
        viewer_fp: Some("peer:01".into()),
        role: VideoRole::Viewer,
        relation: RelationState::Requested,
        spheres: Vec::new(),
        subscribed_channels: Vec::new(),
        link_access: true,
        password_unlocked: true,
        paid_entitlement: true,
        now: now(),
    };
    assert_eq!(
        evaluate(&policy, &pending).deny,
        Some(VideoDenyReason::NotContact)
    );
    let contact = ViewerContext::contact("peer:01", vec![], now());
    assert!(evaluate(&policy, &contact).granted);
}

#[test]
fn spheres_require_contact_and_membership() {
    let mut policy = public_policy(VideoCapabilities::public_read());
    policy.visibility = VideoVisibility::Spheres;
    policy.spheres = vec!["family".into(), "club".into()];
    let stranger = ViewerContext::contact("peer:01", vec!["family".into()], now());
    assert!(evaluate(&policy, &stranger).granted);
    let not_contact = ViewerContext {
        viewer_fp: Some("peer:02".into()),
        role: VideoRole::Viewer,
        relation: RelationState::None,
        spheres: vec!["family".into()],
        subscribed_channels: Vec::new(),
        link_access: false,
        password_unlocked: false,
        paid_entitlement: false,
        now: now(),
    };
    assert_eq!(
        evaluate(&policy, &not_contact).deny,
        Some(VideoDenyReason::NotContact)
    );
    let other_sphere = ViewerContext::contact("peer:03", vec!["work".into()], now());
    assert_eq!(
        evaluate(&policy, &other_sphere).deny,
        Some(VideoDenyReason::NotInSpheres)
    );
}

#[test]
fn selected_only_named_fingerprints() {
    let mut policy = public_policy(VideoCapabilities::public_read());
    policy.visibility = VideoVisibility::Selected;
    policy.selected_fps = vec!["peer:01".into()];
    let chosen = ViewerContext::contact("peer:01", vec![], now());
    assert!(evaluate(&policy, &chosen).granted);
    let other = ViewerContext::contact("peer:02", vec![], now());
    assert_eq!(
        evaluate(&policy, &other).deny,
        Some(VideoDenyReason::NotSelected)
    );
    let anon = evaluate(&policy, &ViewerContext::anonymous(now()));
    assert_eq!(anon.deny, Some(VideoDenyReason::NotSelected));
}

#[test]
fn private_only_owner_and_editor() {
    let policy = VideoPolicy::private("owner:00", now());
    let anon = evaluate(&policy, &ViewerContext::anonymous(now()));
    assert_eq!(anon.deny, Some(VideoDenyReason::Private));
    let mut editor = ViewerContext::anonymous(now());
    editor.role = VideoRole::Editor;
    let access = evaluate(&policy, &editor);
    assert!(access.granted);
    assert!(access.allows(VideoAction::Edit));
    assert!(access.allows(VideoAction::ViewStats));
    assert!(!access.allows(VideoAction::Delete));
    assert!(!access.allows(VideoAction::ManageGrants));
}

#[test]
fn password_blocks_until_unlocked() {
    let mut policy = public_policy(VideoCapabilities::public_read());
    policy.constraints.password_required = true;
    let mut viewer = ViewerContext::anonymous(now());
    assert_eq!(
        evaluate(&policy, &viewer).deny,
        Some(VideoDenyReason::PasswordRequired)
    );
    viewer.password_unlocked = true;
    assert!(evaluate(&policy, &viewer).granted);
}

#[test]
fn paid_blocks_until_entitlement() {
    let mut policy = public_policy(VideoCapabilities::public_read());
    policy.constraints.paid_required = true;
    let mut viewer = ViewerContext::anonymous(now());
    assert_eq!(
        evaluate(&policy, &viewer).deny,
        Some(VideoDenyReason::PaymentRequired)
    );
    viewer.paid_entitlement = true;
    assert!(evaluate(&policy, &viewer).granted);
}

#[test]
fn expired_policy_denies_at_boundary_and_allows_before() {
    let mut policy = public_policy(VideoCapabilities::public_read());
    policy.constraints.expires_at = Some(now() + 60);
    let before = ViewerContext::anonymous(now());
    assert!(evaluate(&policy, &before).granted);
    let at_boundary = ViewerContext::anonymous(now() + 60);
    let denied = evaluate(&policy, &at_boundary);
    assert!(!denied.granted);
    assert_eq!(denied.deny, Some(VideoDenyReason::Expired));
}

#[test]
fn view_capability_can_be_disabled_even_for_public() {
    let mut policy = public_policy(VideoCapabilities::public_read());
    policy.capabilities.view = false;
    let access = evaluate(&policy, &ViewerContext::anonymous(now()));
    assert!(!access.granted);
    assert_eq!(access.deny, Some(VideoDenyReason::ActionDisabled));
}

#[test]
fn download_requires_explicit_capability() {
    let policy = public_policy(VideoCapabilities::public_read());
    let viewer = ViewerContext::anonymous(now());
    assert!(!evaluate(&policy, &viewer).allows(VideoAction::Download));
    let mut policy_with_download = policy;
    policy_with_download.capabilities.download = true;
    assert!(evaluate(&policy_with_download, &viewer).allows(VideoAction::Download));
}

#[test]
fn embed_checks_capability_and_allowed_origins() {
    let mut policy = public_policy(VideoCapabilities::public_read());
    let viewer = ViewerContext::anonymous(now());
    assert_eq!(
        evaluate_embed(&policy, &viewer, "https://example.com"),
        Err(VideoDenyReason::EmbedDisabled)
    );
    policy.capabilities.embed = true;
    assert_eq!(
        evaluate_embed(&policy, &viewer, "https://example.com"),
        Ok(())
    );
    policy.constraints.allowed_origins = vec!["example.com".into()];
    assert_eq!(
        evaluate_embed(&policy, &viewer, "https://example.com:443/watch"),
        Ok(())
    );
    assert_eq!(
        evaluate_embed(&policy, &viewer, "https://sub.example.com"),
        Ok(())
    );
    assert_eq!(
        evaluate_embed(&policy, &viewer, "https://evil-example.com"),
        Err(VideoDenyReason::OriginNotAllowed)
    );
    assert_eq!(
        evaluate_embed(&policy, &viewer, "https://example.com.evil.net"),
        Err(VideoDenyReason::OriginNotAllowed)
    );
}

#[test]
fn policy_roundtrip_json_keeps_unknown_false_defaults() {
    let json = r#"{
        "owner_fp":"owner:00",
        "visibility":"spheres",
        "spheres":["family"],
        "capabilities":{"view":true,"download":false,"embed":false,"comment":true,"react":false,"share_link":true},
        "updated_at":1800000000
    }"#;
    let policy: VideoPolicy = serde_json::from_str(json).unwrap();
    assert_eq!(policy.visibility, VideoVisibility::Spheres);
    assert!(!policy.constraints.password_required);
    assert_eq!(policy.constraints.expires_at, None);
    let encoded = serde_json::to_string(&policy).unwrap();
    let back: VideoPolicy = serde_json::from_str(&encoded).unwrap();
    assert_eq!(policy, back);
}

#[test]
fn policy_hash_changes_with_visibility_and_caps() {
    let a = VideoPolicy::private("owner:00", now());
    let mut b = a.clone();
    assert_eq!(a.hash(), b.hash());
    assert_eq!(a.hash().len(), 64);
    b.visibility = VideoVisibility::Public;
    assert_ne!(a.hash(), b.hash());
    let c = public_policy(VideoCapabilities::public_read());
    assert_ne!(c.hash(), public_policy(VideoCapabilities::none()).hash());
}

#[test]
fn subscribers_visibility_requires_channel_membership() {
    let mut policy = VideoPolicy::private("owner:00", now());
    policy.visibility = VideoVisibility::Subscribers;
    policy.channel_id = Some("cafe".into());
    policy.capabilities = VideoCapabilities::public_read();

    let mut viewer = ViewerContext::anonymous(now());
    viewer.subscribed_channels = vec!["cafe".into()];
    let access = evaluate(&policy, &viewer);
    assert!(access.granted);
    assert!(access.allows(VideoAction::View));

    viewer.subscribed_channels = vec!["other".into()];
    let denied = evaluate(&policy, &viewer);
    assert!(!denied.granted);
    assert_eq!(denied.deny, Some(VideoDenyReason::NotSubscriber));

    // Без channel_id подписчики не определяются — доступ закрыт.
    let mut no_channel = policy.clone();
    no_channel.channel_id = None;
    viewer.subscribed_channels = vec!["cafe".into()];
    assert_eq!(evaluate(&no_channel, &viewer).deny, Some(VideoDenyReason::NotSubscriber));

    // Блокировка сильнее подписки.
    viewer.relation = RelationState::Blocked;
    assert_eq!(evaluate(&policy, &viewer).deny, Some(VideoDenyReason::Blocked));
}
