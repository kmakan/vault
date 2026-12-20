//! Покупка платного видео через заказ: форма позиции `video:<id>:<days>`,
//! оплата+квитанция без возврата. Слово вместо оплаты правом не является.
use std::sync::Arc;

use social_app::{parse_video_sku, Identity, SferaApp};
use social_model::post::public_key_hex;
use social_orders::OrderItem;
use social_receipt::{PaymentReceiptV1, DEFAULT_CURRENCY};
use social_sync::{Quota, RetryPolicy};
use storage_local::LocalStore;

const CLIENT_SEED: &str = "1500000000000000000000000000000000000000000000000000000000000000";
const SELLER_SEED: &str = "1600000000000000000000000000000000000000000000000000000000000000";
const PROVIDER_SEED: &str = "1700000000000000000000000000000000000000000000000000000000000000";
const VIDEO_ID: &str = "abababababababababababababababababababababababababababababababab";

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
    vec![OrderItem { sku: sku.into(), quantity: 1 }]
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

#[test]
fn video_sku_shape_is_enforced() {
    let sku = format!("video:{VIDEO_ID}:30");
    assert_eq!(parse_video_sku(&sku), Some((VIDEO_ID.to_string(), 30)));
    assert_eq!(parse_video_sku("video:short:30"), None);
    assert_eq!(parse_video_sku(&format!("video:{VIDEO_ID}:3651")), None);
    assert_eq!(parse_video_sku(&format!("video:{VIDEO_ID}")), None);
    assert_eq!(parse_video_sku(&format!("channel:{VIDEO_ID}:1")), None);
}

#[test]
fn paid_video_order_with_receipt_becomes_a_purchase() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_payment_provider(author(PROVIDER_SEED));
    let sku = format!("video:{VIDEO_ID}:30");
    let order = request(&sku);
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    seller.invoice_order(id.clone(), 1_200, 14_900, items(&sku)).unwrap();
    // Без оплаты — не покупка.
    assert!(seller.video_purchase(&id).is_none());
    let receipt = PaymentReceiptV1::new(
        id.clone(),
        fp(SELLER_SEED).as_str(),
        "yk-v-1",
        14_900,
        DEFAULT_CURRENCY,
        1_300,
        author(PROVIDER_SEED),
    )
    .unwrap()
    .sign(PROVIDER_SEED)
    .unwrap();
    seller.attach_payment_proof(id.clone(), receipt, &author(PROVIDER_SEED), 1_310).unwrap();
    let purchase = seller.video_purchase(&id).expect("покупка видео распознана");
    assert_eq!(purchase.video_id, VIDEO_ID);
    assert_eq!(purchase.days, 30);
    assert_eq!(purchase.paid_kopecks, 14_900);
    assert_eq!(purchase.buyer.as_str(), fp(CLIENT_SEED).as_str());
}
