//! Возврат денег по оплаченному заказу.
//!
//! Правило, которое здесь проверяется: оплаченный заказ нельзя закрыть
//! отменой без документа возврата. Иначе у покупателя деньги списаны, а заказ
//! просто исчез — и доказать нечего ни ему, ни продавцу.

use std::sync::Arc;

use social_app::{Identity, SferaApp};
use social_model::post::public_key_hex;
use social_orders::{OrderItem, OrderStatus};
use social_receipt::{PaymentReceiptV1, RefundReceiptV1, DEFAULT_CURRENCY};
use social_sync::{Quota, RetryPolicy};
use storage_local::LocalStore;

const CLIENT_SEED: &str = "1300000000000000000000000000000000000000000000000000000000000000";
const SELLER_SEED: &str = "1400000000000000000000000000000000000000000000000000000000000000";
const PROVIDER_SEED: &str = "1700000000000000000000000000000000000000000000000000000000000000";
const OTHER_PROVIDER_SEED: &str = "1800000000000000000000000000000000000000000000000000000000000000";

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

fn items() -> Vec<OrderItem> {
    vec![OrderItem {
        sku: "coffee-1".into(),
        quantity: 1,
    }]
}

/// Заказ, доведённый до оплаты квитанцией провайдера.
fn paid_order(seller: &mut SferaApp) -> (String, u64) {
    let request = social_orders::OrderEventV1::request(
        Identity::from_seed(CLIENT_SEED).unwrap().author().clone(),
        Some(fp(SELLER_SEED)),
        1_000,
        items(),
        None,
        None,
    )
    .unwrap()
    .sign(CLIENT_SEED)
    .unwrap();
    let id = request.event.order_id.clone();
    seller.receive_order_event(request).unwrap();
    seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    seller
        .invoice_order(id.clone(), 1_200, 29_900, items())
        .unwrap();
    seller.set_payment_provider(author(PROVIDER_SEED));
    let receipt = PaymentReceiptV1::new(
        id.clone(),
        fp(SELLER_SEED).as_str(),
        "yk-77",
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
    (id, 29_900)
}

/// Отмена оплаченного заказа без квитанции возврата невозможна.
#[test]
fn paid_order_cannot_be_cancelled_without_a_refund() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let (id, _) = paid_order(&mut seller);

    let err = seller
        .cancel_order(id, 1_400, Some("вернул наличными".into()))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("refund receipt"),
        "слово о возврате — не возврат: {err}"
    );
}

/// Возврат с квитанцией закрывает заказ и оставляет доказательство.
#[test]
fn refund_with_a_receipt_closes_the_paid_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let (id, paid) = paid_order(&mut seller);

    let refund = RefundReceiptV1::new(
        id.clone(),
        fp(SELLER_SEED).as_str(),
        "yk-refund-1",
        paid,
        DEFAULT_CURRENCY,
        1_400,
        author(PROVIDER_SEED),
    )
    .unwrap()
    .sign(PROVIDER_SEED)
    .unwrap();

    let event = seller
        .refund_order(id.clone(), refund, &author(PROVIDER_SEED), 1_410)
        .unwrap();
    assert_eq!(event.event.status, OrderStatus::Cancelled);
    assert_eq!(
        seller.refund_for(&id).map(|r| r.receipt.provider_ref.clone()),
        Some("yk-refund-1".to_string())
    );
    assert!(
        seller.audit_log().iter().any(|e| e.entry.action == "order.refund"),
        "возврат попадает в аудит"
    );
}

/// Возврат проверяется так же строго, как оплата: чужая сумма, чужой
/// провайдер и квитанция оплаты вместо возврата не проходят.
#[test]
fn refund_is_verified_like_a_payment() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let (id, paid) = paid_order(&mut seller);

    let bad_amount = RefundReceiptV1::new(
        id.clone(),
        fp(SELLER_SEED).as_str(),
        "yk-r2",
        paid - 100,
        DEFAULT_CURRENCY,
        1_400,
        author(PROVIDER_SEED),
    )
    .unwrap()
    .sign(PROVIDER_SEED)
    .unwrap();
    let err = seller
        .refund_order(id.clone(), bad_amount, &author(PROVIDER_SEED), 1_410)
        .unwrap_err()
        .to_string();
    // Неполный возврат не закрывает заказ: провайдер вернул меньше остатка,
    // и «полный возврат» с недоплатой означал бы деньги, оставшиеся у него.
    assert!(
        err.contains("remaining amount") && err.contains("left 29900"),
        "неполный возврат назван с остатком: {err}"
    );

    let right = RefundReceiptV1::new(
        id.clone(),
        fp(SELLER_SEED).as_str(),
        "yk-r3",
        paid,
        DEFAULT_CURRENCY,
        1_400,
        author(OTHER_PROVIDER_SEED),
    )
    .unwrap()
    .sign(OTHER_PROVIDER_SEED)
    .unwrap();
    let err = seller
        .refund_order(id.clone(), right, &author(OTHER_PROVIDER_SEED), 1_410)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("not the trusted one"),
        "чужой провайдер не возвращает деньги: {err}"
    );

    // Квитанция оплаты, выданная за возврат: домен подписи другой.
    let paid_receipt = PaymentReceiptV1::new(
        id.clone(),
        fp(SELLER_SEED).as_str(),
        "yk-77",
        paid,
        DEFAULT_CURRENCY,
        1_300,
        author(PROVIDER_SEED),
    )
    .unwrap()
    .sign(PROVIDER_SEED)
    .unwrap();
    let forged: social_receipt::SignedRefundReceipt = serde_json::from_value(serde_json::json!({
        "receipt": {
            "v": 1,
            "type": "social_refund_receipt",
            "order_id": id,
            "seller_fp": fp(SELLER_SEED).as_str(),
            "provider_ref": "yk-77",
            "amount_kopecks": paid,
            "currency": DEFAULT_CURRENCY,
            "refunded_at": 1_400,
            "issuer": author(PROVIDER_SEED),
        },
        "sig": paid_receipt.sig,
    }))
    .unwrap();
    let err = seller
        .refund_order(id, forged, &author(PROVIDER_SEED), 1_410)
        .unwrap_err()
        .to_string();
    assert!(err.contains("refund receipt"), "подпись из домена оплаты: {err}");
}

/// Возврат доезжает до покупателя вместе с событием отмены: у него остаётся
/// документ, а не только строка «refund …» в тексте.
#[test]
fn refund_reaches_the_buyer_with_the_cancellation() {
    let dir = tempfile::tempdir().unwrap();
    let client_keys = social_keys::EncryptionIdentity::generate([3u8; 32]).unwrap();
    let seller_keys = social_keys::EncryptionIdentity::generate([4u8; 32]).unwrap();

    let mut client = app(CLIENT_SEED, &dir.path().join("client"));
    client.set_encryption_identity(client_keys.sender_material());
    client.merge_link_contacts([social_link::LinkedContact {
        fp: fp(SELLER_SEED),
        pub_key: public_key_hex(SELLER_SEED).unwrap(),
        label: String::new(),
        x25519_pub: seller_keys.x25519_public_hex().to_string(),
        pq_ek: seller_keys.pq_ek_b64().to_string(),
        address: "seller@example.org".into(),
    }]);
    let mut seller = app(SELLER_SEED, &dir.path().join("seller"));
    seller.set_encryption_identity(seller_keys.sender_material());
    seller.merge_link_contacts([social_link::LinkedContact {
        fp: fp(CLIENT_SEED),
        pub_key: public_key_hex(CLIENT_SEED).unwrap(),
        label: String::new(),
        x25519_pub: client_keys.x25519_public_hex().to_string(),
        pq_ek: client_keys.pq_ek_b64().to_string(),
        address: "client@example.org".into(),
    }]);
    seller.set_payment_provider(author(PROVIDER_SEED));

    // Заявка уходит продавцу, он выставляет счёт и получает его у себя.
    let request = client
        .create_order_to(1_000, items(), None, None, Some(fp(SELLER_SEED).as_str()))
        .unwrap();
    let id = request.event.order_id.clone();
    client.deliver_order(&id, 1_050).unwrap();
    let envelope = client
        .outbox()
        .due(1_050)
        .last()
        .and_then(|i| i.envelope.clone())
        .map(|w| serde_json::from_str::<social_delivery::SealedEnvelope>(&w).unwrap())
        .unwrap();
    seller
        .receive_order_envelope(&envelope, seller_keys.x25519_private_hex(), seller_keys.pq_seed_hex())
        .unwrap();

    seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    seller
        .invoice_order(id.clone(), 1_200, 29_900, items())
        .unwrap();
    seller.deliver_order(&id, 1_250).unwrap();
    let envelope = seller
        .outbox()
        .due(1_250)
        .last()
        .and_then(|i| i.envelope.clone())
        .map(|w| serde_json::from_str::<social_delivery::SealedEnvelope>(&w).unwrap())
        .unwrap();
    client
        .receive_order_envelope(&envelope, client_keys.x25519_private_hex(), client_keys.pq_seed_hex())
        .unwrap();

    let receipt = PaymentReceiptV1::new(
        id.clone(),
        fp(SELLER_SEED).as_str(),
        "yk-90",
        29_900,
        DEFAULT_CURRENCY,
        1_300,
        author(PROVIDER_SEED),
    )
    .unwrap()
    .sign(PROVIDER_SEED)
    .unwrap();
    client
        .attach_payment_proof(id.clone(), receipt, &author(PROVIDER_SEED), 1_310)
        .unwrap();
    client.deliver_order(&id, 1_320).unwrap();
    let envelope = client
        .outbox()
        .due(1_320)
        .last()
        .and_then(|i| i.envelope.clone())
        .map(|w| serde_json::from_str::<social_delivery::SealedEnvelope>(&w).unwrap())
        .unwrap();
    seller
        .receive_order_envelope(&envelope, seller_keys.x25519_private_hex(), seller_keys.pq_seed_hex())
        .unwrap();

    // Продавец возвращает деньги и отменяет заказ.
    let refund = RefundReceiptV1::new(
        id.clone(),
        fp(SELLER_SEED).as_str(),
        "yk-refund-9",
        29_900,
        DEFAULT_CURRENCY,
        1_400,
        author(PROVIDER_SEED),
    )
    .unwrap()
    .sign(PROVIDER_SEED)
    .unwrap();
    seller
        .refund_order(id.clone(), refund, &author(PROVIDER_SEED), 1_410)
        .unwrap();
    seller.deliver_order(&id, 1_420).unwrap();
    let envelope = seller
        .outbox()
        .due(1_420)
        .last()
        .and_then(|i| i.envelope.clone())
        .map(|w| serde_json::from_str::<social_delivery::SealedEnvelope>(&w).unwrap())
        .unwrap();

    // Покупатель знает провайдера — иначе квитанцию не примет.
    client.set_payment_provider(author(PROVIDER_SEED));
    let status = client
        .receive_order_envelope(&envelope, client_keys.x25519_private_hex(), client_keys.pq_seed_hex())
        .unwrap();
    assert_eq!(status, OrderStatus::Cancelled);
    assert_eq!(
        client
            .refund_for(&id)
            .map(|r| r.receipt.provider_ref.clone()),
        Some("yk-refund-9".to_string()),
        "у покупателя остаётся документ возврата"
    );
}
