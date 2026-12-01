//! Покупка подписки на канал через заказ: что считается покупкой.
//!
//! Правило: право выдаётся по оплаченному заказу с принятой квитанцией и
//! позицией `channel:<id>:<months>`. Заявка без оплаты, оплата без квитанции
//! и чужая позиция покупкой не считаются — иначе доступ дарился бы словом.

use std::sync::Arc;

use social_app::{parse_channel_sku, Identity, SferaApp};
use social_model::post::public_key_hex;
use social_orders::OrderItem;
use social_receipt::{PaymentReceiptV1, DEFAULT_CURRENCY};
use social_sync::{Quota, RetryPolicy};
use storage_local::LocalStore;

const CLIENT_SEED: &str = "1500000000000000000000000000000000000000000000000000000000000000";
const SELLER_SEED: &str = "1600000000000000000000000000000000000000000000000000000000000000";
const PROVIDER_SEED: &str = "1700000000000000000000000000000000000000000000000000000000000000";

fn app(seed: &str, dir: &std::path::Path) -> SferaApp {
    SferaApp::new(
        Identity::from_seed(seed).unwrap(),
        Arc::new(LocalStore::new(dir).unwrap()),
        RetryPolicy::default(),
        Quota::new(60, 10 * 1024 * 1024, 60, 0),
    )
}

fn author(seed: &str) -> social_app::Author {
    social_app::Author::from_public_key_hex(&public_key_hex(seed).unwrap()).unwrap()
}

fn fp(seed: &str) -> social_app::Fingerprint {
    social_app::Fingerprint::from_public_key_hex(&public_key_hex(seed).unwrap()).unwrap()
}

fn items(sku: &str) -> Vec<OrderItem> {
    vec![OrderItem {
        sku: sku.into(),
        quantity: 1,
    }]
}

fn request(sku: &str) -> social_orders::SignedOrderEvent {
    social_orders::OrderEventV1::request(
        Identity::from_seed(CLIENT_SEED).unwrap().author().clone(),
        Some(fp(SELLER_SEED)),
        1_000,
        items(sku),
        None,
        None,
    )
    .unwrap()
    .sign(CLIENT_SEED)
    .unwrap()
}

/// Заявка, принята и выставлен счёт — но не оплачена.
#[test]
fn unpaid_order_is_not_a_purchase() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let order = request("channel:cafe:1");
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    seller
        .invoice_order(id.clone(), 1_200, 14_900, items("channel:cafe:1"))
        .unwrap();

    assert!(seller.channel_purchase(&id).is_none(), "счёт — не покупка");
}

/// Оплата без принятой квитанции тоже не покупка: слово вместо доказательства.
#[test]
fn payment_without_receipt_is_not_a_purchase() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_payment_provider(author(PROVIDER_SEED));
    let order = request("channel:cafe:1");
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    seller
        .invoice_order(id.clone(), 1_200, 14_900, items("channel:cafe:1"))
        .unwrap();
    seller.pay_order(id.clone(), 1_300, 14_900).unwrap();

    assert!(
        seller.channel_purchase(&id).is_none(),
        "«я оплатил» без квитанции не даёт права"
    );
}

/// Оплаченный заказ с квитанцией и позицией канала — покупка: видно, кто
/// платил, какой канал и на сколько месяцев.
#[test]
fn paid_order_with_receipt_becomes_a_purchase() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_payment_provider(author(PROVIDER_SEED));
    let order = request("channel:cafe:3");
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    seller
        .invoice_order(id.clone(), 1_200, 14_900, items("channel:cafe:3"))
        .unwrap();
    let receipt = PaymentReceiptV1::new(
        id.clone(),
        fp(SELLER_SEED).as_str(),
        "yk-ch-1",
        14_900,
        DEFAULT_CURRENCY,
        1_300,
        author(PROVIDER_SEED),
    )
    .unwrap()
    .sign(PROVIDER_SEED)
    .unwrap();
    seller
        .attach_payment_proof(id.clone(), receipt, &author(PROVIDER_SEED), 1_310)
        .unwrap();

    let purchase = seller.channel_purchase(&id).expect("покупка распознана");
    assert_eq!(purchase.channel_id, "cafe");
    assert_eq!(purchase.months, 3);
    assert_eq!(purchase.paid_kopecks, 14_900);
    assert_eq!(
        purchase.buyer.as_str(),
        fp(CLIENT_SEED).as_str(),
        "право выдаётся тому, кто заплатил"
    );
}

/// Позиция без формы `channel:<id>:<months>` покупкой канала не считается.
#[test]
fn foreign_sku_is_not_a_channel_purchase() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_payment_provider(author(PROVIDER_SEED));
    let order = request("coffee-1");
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    seller
        .invoice_order(id.clone(), 1_200, 29_900, items("coffee-1"))
        .unwrap();
    let receipt = PaymentReceiptV1::new(
        id.clone(),
        fp(SELLER_SEED).as_str(),
        "yk-c-1",
        29_900,
        DEFAULT_CURRENCY,
        1_300,
        author(PROVIDER_SEED),
    )
    .unwrap()
    .sign(PROVIDER_SEED)
    .unwrap();
    seller
        .attach_payment_proof(id.clone(), receipt, &author(PROVIDER_SEED), 1_310)
        .unwrap();

    assert!(seller.channel_purchase(&id).is_none());
}

#[test]
fn channel_sku_shape_is_enforced() {
    assert_eq!(
        parse_channel_sku("channel:cafe:1"),
        Some(("cafe".to_string(), 1))
    );
    assert_eq!(parse_channel_sku("channel:cafe"), None, "нет срока");
    assert_eq!(parse_channel_sku("channel::1"), None, "пустой id");
    assert_eq!(parse_channel_sku("channel:cafe:0"), None, "срок 0");
    assert_eq!(parse_channel_sku("channel:cafe:37"), None, "срок больше 36");
    assert_eq!(parse_channel_sku("coffee-1"), None);
}
