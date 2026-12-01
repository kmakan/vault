//! Автоответ — правило CRM, а не текст, который UI подставляет «как получится».
//!
//! Проверяется на настоящем событии `Accepted`: текст попадает в подписанное
//! тело, поэтому выбор шаблона виден клиенту и не может разойтись между
//! двумя устройствами продавца.

use std::sync::Arc;

use social_app::{Identity, SferaApp};
use social_orders::OrderItem;
use social_sync::{Quota, RetryPolicy};
use storage_local::LocalStore;

const SEED: &str = "0300000000000000000000000000000000000000000000000000000000000000";

fn app(dir: &std::path::Path) -> SferaApp {
    SferaApp::new(
        Identity::from_seed(SEED).unwrap(),
        Arc::new(LocalStore::new(dir).unwrap()),
        RetryPolicy::default(),
        Quota::new(60, 10 * 1024 * 1024, 60, 0),
    )
}

fn items() -> Vec<OrderItem> {
    vec![OrderItem {
        sku: "cake".into(),
        quantity: 1,
    }]
}

/// Заказ без доставки: цепочка нужна локально, чтобы принять заявку.
fn requested(app: &mut SferaApp) -> String {
    app.create_order_to(1_000, items(), None, None, None)
        .unwrap()
        .event
        .order_id
}

#[test]
fn accept_uses_template_for_the_label() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path());
    app.set_auto_reply(Some("торт".into()), "Торт в работе, позвоним утром");
    let id = requested(&mut app);

    let accepted = app
        .accept_order(id, 1_100, vec!["торт".into()], None)
        .unwrap();
    assert_eq!(
        accepted.event.auto_reply.as_deref(),
        Some("Торт в работе, позвоним утром")
    );
}

#[test]
fn explicit_text_wins_over_template() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path());
    app.set_auto_reply(None, "шаблон");
    let id = requested(&mut app);

    let accepted = app
        .accept_order(id, 1_100, vec![], Some("Сам напишу клиенту".into()))
        .unwrap();
    assert_eq!(accepted.event.auto_reply.as_deref(), Some("Сам напишу клиенту"));
}

/// Шаблон без метки не подставляется заказу с меткой, у которой своего
/// шаблона нет? Нет — подставляется: запасной шаблон для этого и нужен.
/// А вот заказ БЕЗ меток шаблон конкретной метки не получает.
#[test]
fn label_template_does_not_leak_to_unlabelled_orders() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path());
    app.set_auto_reply(Some("торт".into()), "торт в работе");
    let id = requested(&mut app);

    let accepted = app.accept_order(id, 1_100, vec![], None).unwrap();
    assert_eq!(accepted.event.auto_reply, None, "чужой шаблон не подставлен");
}

#[test]
fn no_template_and_no_text_means_no_auto_reply() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path());
    let id = requested(&mut app);

    let accepted = app.accept_order(id, 1_100, vec!["торт".into()], None).unwrap();
    assert_eq!(accepted.event.auto_reply, None);
    assert!(app.auto_reply_rules().is_empty());
}
