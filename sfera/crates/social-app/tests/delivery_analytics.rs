//! Аналитика доставки: что автор узнаёт о собственной рассылке.
//!
//! Проверяется на пути приложения (`post_delivery::publish`), потому что
//! именно там считается, кому конверт построен, а кому материала не хватило.
//! Тест не дёргает `DeliveryBook` напрямую — иначе он мерил бы не то, что
//! работает в жизни.

use std::sync::Arc;

use social_app::{Identity, RecipientOutcome, SferaApp};
use social_contacts::ContactRecord;
use social_model::post::public_key_hex;
use social_post::PostAudience;
use social_rights::{Audience, Role};
use social_sync::{Quota, RetryPolicy};
use storage_local::LocalStore;

const AUTHOR_SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";
const PEER_A_SEED: &str = "0200000000000000000000000000000000000000000000000000000000000000";
const PEER_B_SEED: &str = "0300000000000000000000000000000000000000000000000000000000000000";

fn app(seed: &str, dir: &std::path::Path) -> SferaApp {
    let store = LocalStore::new(dir).unwrap();
    let mut app = SferaApp::new(
        Identity::from_seed(seed).unwrap(),
        Arc::new(store),
        RetryPolicy::default(),
        Quota::new(60, 10 * 1024 * 1024, 60, 0),
    );
    let enc = social_keys::EncryptionIdentity::generate([9u8; 32]).unwrap();
    app.set_encryption_identity(enc.sender_material());
    app
}

fn fingerprint(seed: &str) -> social_model::Fingerprint {
    social_model::Fingerprint::from_public_key_hex(&public_key_hex(seed).unwrap()).unwrap()
}

/// Контакт в книге есть, но адресного материала нет: конверт не построить.
/// Именно этот случай раньше уходил только в stderr.
fn add_unreachable_peer(app: &mut SferaApp, seed: &str) {
    let fp = fingerprint(seed);
    app.put_contact(ContactRecord::contact(fp.clone(), Role::Friend, vec![], true));
    app.merge_link_contacts([social_link::LinkedContact {
        fp,
        pub_key: public_key_hex(seed).unwrap(),
        label: String::new(),
        x25519_pub: String::new(),
        pq_ek: String::new(),
        address: String::new(),
    }]);
}

fn audience(seeds: &[&str]) -> PostAudience {
    PostAudience {
        id: "friends".into(),
        epoch: 1,
        spec: Audience::Selected {
            fps: seeds.iter().map(|seed| fingerprint(seed)).collect(),
        },
    }
}

/// Без согласия автор всё равно видит счётчики: часть контактов пост не получит.
#[test]
fn counters_report_unreachable_recipients_without_consent() {
    let dir = tempfile::tempdir().unwrap();
    let mut author = app(AUTHOR_SEED, dir.path());
    add_unreachable_peer(&mut author, PEER_A_SEED);
    add_unreachable_peer(&mut author, PEER_B_SEED);

    let post = author.publish_post(
        1_000,
        "Пост",
        audience(&[PEER_A_SEED, PEER_B_SEED]),
        vec![],
        1_000,
    )
    .unwrap();
    let post_id = social_app::PostId::from_post(&post.post).unwrap().to_hex();

    let report = author
        .delivery_report(&post_id)
        .expect("отчёт по своему посту должен быть");
    assert_eq!(report.sealed, 0);
    assert_eq!(report.skipped, 2, "оба получателя без материала");
    assert_eq!(report.failed, 0);
    assert_eq!(report.delivered_percent(), Some(0));
    assert!(report.has_problems());
    assert!(
        report.recipients.is_empty(),
        "без согласия имена получателей не хранятся"
    );
    assert_eq!(author.delivery_totals(), (0, 2, 0));
}

/// Согласие включает поимённый разбор — только отпечатки, без адресов.
#[test]
fn consent_lists_recipients_by_fingerprint_only() {
    let dir = tempfile::tempdir().unwrap();
    let mut author = app(AUTHOR_SEED, dir.path());
    add_unreachable_peer(&mut author, PEER_A_SEED);
    add_unreachable_peer(&mut author, PEER_B_SEED);
    author.set_delivery_analytics(true);

    let post = author.publish_post(
        1_000,
        "Пост",
        audience(&[PEER_A_SEED, PEER_B_SEED]),
        vec![],
        1_000,
    )
    .unwrap();
    let post_id = social_app::PostId::from_post(&post.post).unwrap().to_hex();

    let report = author.delivery_report(&post_id).unwrap();
    assert_eq!(report.recipients.len(), 2);
    let mut fps: Vec<String> = report.recipients.iter().map(|r| r.fp.clone()).collect();
    fps.sort();
    let mut expected = vec![
        fingerprint(PEER_A_SEED).as_str().to_string(),
        fingerprint(PEER_B_SEED).as_str().to_string(),
    ];
    expected.sort();
    assert_eq!(fps, expected, "в отчёте только отпечатки получателей");
    assert!(report
        .recipients
        .iter()
        .all(|r| r.outcome == RecipientOutcome::SkippedNoMaterial));
}

/// Отзыв согласия стирает уже собранные имена, но не счётчики.
#[test]
fn revoking_consent_wipes_collected_names() {
    let dir = tempfile::tempdir().unwrap();
    let mut author = app(AUTHOR_SEED, dir.path());
    add_unreachable_peer(&mut author, PEER_A_SEED);
    author.set_delivery_analytics(true);
    let post = author.publish_post(
        1_000,
        "Пост",
        audience(&[PEER_A_SEED]),
        vec![],
        1_000,
    )
    .unwrap();
    let post_id = social_app::PostId::from_post(&post.post).unwrap().to_hex();
    assert_eq!(author.delivery_report(&post_id).unwrap().recipients.len(), 1);

    author.set_delivery_analytics(false);
    let report = author.delivery_report(&post_id).unwrap();
    assert!(
        report.recipients.is_empty(),
        "отзыв согласия обязан стереть уже собранные имена"
    );
    assert_eq!(report.skipped, 1, "счётчики остаются");
    assert!(!author.delivery_analytics_enabled());
}

/// Публичный пост по книге контактов не рассылается — отчёт пустой,
/// и это не «проблема доставки».
#[test]
fn public_post_reports_no_recipients() {
    let dir = tempfile::tempdir().unwrap();
    let mut author = app(AUTHOR_SEED, dir.path());
    add_unreachable_peer(&mut author, PEER_A_SEED);
    let post = author.publish_post(
        1_000,
        "Публичный",
        PostAudience {
            id: "public".into(),
            epoch: 1,
            spec: Audience::Public,
        },
        vec![],
        1_000,
    )
    .unwrap();
    let post_id = social_app::PostId::from_post(&post.post).unwrap().to_hex();
    let report = author.delivery_report(&post_id).unwrap();
    assert_eq!((report.sealed, report.skipped, report.failed), (0, 0, 0));
    assert_eq!(report.delivered_percent(), None);
    assert!(!report.has_problems());
}

/// Отчёты принадлежат своим постам: чужой ID не выдаёт чужую статистику.
#[test]
fn report_is_keyed_by_post() {
    let dir = tempfile::tempdir().unwrap();
    let mut author = app(AUTHOR_SEED, dir.path());
    add_unreachable_peer(&mut author, PEER_A_SEED);
    author
        .publish_post(1_000, "Пост", audience(&[PEER_A_SEED]), vec![], 1_000)
        .unwrap();
    assert!(author.delivery_report("нет-такого-поста").is_none());
    assert_eq!(author.delivery_reports().len(), 1);
}

/// Ответы не должны исчезать молча, пока отчёт умеет говорить только о постах.
#[test]
fn comment_and_reaction_delivery_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let mut author = app(AUTHOR_SEED, dir.path());
    add_unreachable_peer(&mut author, PEER_A_SEED);
    add_unreachable_peer(&mut author, PEER_B_SEED);
    let post = author
        .publish_post(
            1_000,
            "Пост",
            audience(&[PEER_A_SEED, PEER_B_SEED]),
            vec![],
            1_000,
        )
        .unwrap();
    let id = social_app::PostId::from_post(&post.post).unwrap();

    let comment = author
        .comment_on_post(&id, None, 1_100, "Ответ", vec![], 1_100)
        .unwrap();
    let comment_report = author
        .delivery_report(&format!("comment:{}", comment.comment.id))
        .expect("отчёт по комментарию");
    assert_eq!(comment_report.kind, social_app::DeliveryKind::Comment);
    assert_eq!(comment_report.skipped, 2, "никто из двоих не получил ответ");

    author.react_to_post(&id, "👍", false, 1_200).unwrap();
    let reaction_report = author
        .delivery_report(&format!("reaction:{}", id.to_hex()))
        .expect("отчёт по реакции привязан к посту");
    assert_eq!(reaction_report.kind, social_app::DeliveryKind::Reaction);
    assert_eq!(reaction_report.skipped, 2);

    // Три отчёта в книге: пост, ответ и реакция — пост не вытеснен.
    assert_eq!(author.delivery_reports().len(), 3);
    assert!(author
        .delivery_report(&id.to_hex())
        .is_some_and(|report| report.kind == social_app::DeliveryKind::Post));
}
