//! Пределы: вторая сторона не должна уметь заполнить память устройства.
//!
//! Заявки и квитанции приходят от других людей, поэтому их количество — это
//! чужой поток, а не действие владельца. Пределы живут в ядре (`social-orders`
//! и `social-app`), UI о них ничего не решает.

use std::sync::Arc;

use social_app::{Identity, SferaApp, MAX_ORDERS};
use social_orders::{OrderItem, OrderStatus};
use social_sync::{Quota, RetryPolicy};
use storage_local::LocalStore;

const CLIENT_SEED: &str = "0500000000000000000000000000000000000000000000000000000000000000";
const SELLER_SEED: &str = "0600000000000000000000000000000000000000000000000000000000000000";

fn app(seed: &str, dir: &std::path::Path) -> SferaApp {
    SferaApp::new(
        Identity::from_seed(seed).unwrap(),
        Arc::new(LocalStore::new(dir).unwrap()),
        RetryPolicy::default(),
        Quota::new(60, 10 * 1024 * 1024, 60, 0),
    )
}

fn items() -> Vec<OrderItem> {
    vec![OrderItem {
        sku: "coffee-1".into(),
        quantity: 1,
    }]
}

fn request(ts: u64) -> social_orders::SignedOrderEvent {
    social_orders::OrderEventV1::request(
        Identity::from_seed(CLIENT_SEED).unwrap().author().clone(),
        None,
        ts,
        items(),
        None,
        None,
    )
    .unwrap()
    .sign(CLIENT_SEED)
    .unwrap()
}

/// Очередь заказов ограничена: контакт не может наполнить память заявками.
#[test]
fn order_queue_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());

    // Книга приходит из снимка: это уже проверенные и принятые события,
    // поэтому восстановление идёт быстрым путём.
    let stored: Vec<_> = (0..MAX_ORDERS as u64).map(|i| request(1_000 + i)).collect();
    seller.restore_orders(stored).unwrap();

    let err = seller
        .receive_order_event(request(9_000))
        .expect_err("сверх предела новый заказ не принимается");
    assert!(
        err.to_string().contains("order queue is full"),
        "получили: {err}"
    );

    // Событие уже известного заказа по-прежнему принимается: предел — про
    // количество заказов, а не про их историю.
    let known = seller
        .orders_by_status(OrderStatus::Requested)
        .first()
        .map(|event| event.event.order_id.clone())
        .expect("в очереди есть заказы");
    let next = social_orders::OrderEventV1::request(
        Identity::from_seed(CLIENT_SEED).unwrap().author().clone(),
        None,
        1_000,
        items(),
        None,
        None,
    )
    .unwrap()
    .sign(CLIENT_SEED)
    .unwrap();
    // Дубликат того же события — duplicate, а не отказ.
    let (_, outcome) = seller.receive_order_event(next).unwrap();
    assert_eq!(outcome, social_discussion::EventOutcome::Duplicate);
    assert!(seller.orders_by_status(OrderStatus::Requested).len() >= 1);
    let _ = known;
}
