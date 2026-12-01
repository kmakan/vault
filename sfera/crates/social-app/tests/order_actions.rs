//! Какие шаги по заказу доступны каждой стороне.
//!
//! Экран заказов не выводит кнопки из статуса сам: список шагов считает ядро
//! (`SferaApp::order_actions`), иначе UI повторял бы правила перехода и
//! «чья сторона», а они должны жить в одном месте.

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

fn contains(actions: &[&str], step: &str) -> bool {
    actions.contains(&step)
}

/// Заявка: продавец видит «принять» и «отменить», покупатель — нет.
#[test]
fn requested_order_offers_accept_only_to_the_seller() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let mut client = app(CLIENT_SEED, dir.path());

    let order = client
        .create_order_to(1_000, items("coffee-1"), None, None, Some(fp(SELLER_SEED).as_str()))
        .unwrap();
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();

    let seller_actions = seller.order_actions(&id);
    assert!(contains(&seller_actions, "accept"), "продавец принимает заявку");
    assert!(contains(&seller_actions, "cancel"), "до оплаты отменить может и продавец");
    assert!(contains(&seller_actions, "deliver"), "отправка второй стороне доступна всегда");
    assert!(!contains(&seller_actions, "pay"), "платить по невыставленному счёту нельзя");

    let client_actions = client.order_actions(&id);
    assert!(!contains(&client_actions, "accept"), "покупатель не принимает свою же заявку");
    assert!(contains(&client_actions, "cancel"), "покупатель отменяет до оплаты");
    assert!(client.order_actions("unknown-order").is_empty());
}

/// Счёт выставлен: покупатель видит «оплатить», но не «выставить счёт».
#[test]
fn invoice_offers_payment_to_the_buyer() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let mut client = app(CLIENT_SEED, dir.path());

    let order = client
        .create_order_to(1_000, items("coffee-1"), None, None, Some(fp(SELLER_SEED).as_str()))
        .unwrap();
    let id = order.event.order_id.clone();
    seller.receive_order_event(order.clone()).unwrap();
    let accepted = seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    let invoice = seller
        .invoice_order(id.clone(), 1_200, 29_900, items("coffee-1"))
        .unwrap();

    client.receive_order_event(order).unwrap();
    client.receive_order_event(accepted).unwrap();
    client.receive_order_event(invoice).unwrap();

    let actions = client.order_actions(&id);
    assert!(contains(&actions, "pay"), "платить можно по счёту");
    assert!(!contains(&actions, "accept"), "принимает продавец");
    assert!(!contains(&actions, "invoice"), "счёт выставляет продавец");
}

/// Оплаченный заказ: «выполнено» и возврат вместо обычной отмены.
#[test]
fn paid_order_offers_fulfill_and_refund_instead_of_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_payment_provider(author(PROVIDER_SEED));

    let order = app(CLIENT_SEED, dir.path())
        .create_order_to(1_000, items("coffee-1"), None, None, Some(fp(SELLER_SEED).as_str()))
        .unwrap();
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    seller
        .invoice_order(id.clone(), 1_200, 29_900, items("coffee-1"))
        .unwrap();
    let receipt = PaymentReceiptV1::new(
        id.clone(),
        fp(SELLER_SEED).as_str(),
        "yk-actions-1",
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

    let actions = seller.order_actions(&id);
    assert!(contains(&actions, "fulfill"), "оплаченный заказ выполняется продавцом");
    assert!(contains(&actions, "refund"), "возврат — документом провайдера");
    assert!(!contains(&actions, "cancel"), "оплаченный заказ обычной отменой не закрывается");
    assert!(!contains(&actions, "pay"), "он уже оплачен");

    // Оплата наличными без доверенного провайдера: вернуть деньги документом
    // нечем, поэтому шага возврата нет — только «выполнено».
    let mut bare = app(SELLER_SEED, dir.path());
    let bare_order = app(CLIENT_SEED, dir.path())
        .create_order_to(2_000, items("tea-1"), None, None, Some(fp(SELLER_SEED).as_str()))
        .unwrap();
    let bare_id = bare_order.event.order_id.clone();
    bare.receive_order_event(bare_order).unwrap();
    bare.accept_order(bare_id.clone(), 2_100, vec![], None).unwrap();
    bare.invoice_order(bare_id.clone(), 2_200, 9_900, items("tea-1"))
        .unwrap();
    bare.pay_order(bare_id.clone(), 2_300, 9_900).unwrap();
    let bare_actions = bare.order_actions(&bare_id);
    assert!(!contains(&bare_actions, "refund"), "без провайдера возврат не подтвердить");
    assert!(contains(&bare_actions, "fulfill"));
}

/// Форма SKU не влияет на шаги: это отдельное правило, и оно остаётся в ядре.
#[test]
fn sku_shape_is_not_part_of_the_ui() {
    assert_eq!(parse_channel_sku("channel:cafe:1"), Some(("cafe".to_string(), 1)));
}
