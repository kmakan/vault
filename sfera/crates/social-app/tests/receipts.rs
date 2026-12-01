//! Квитанция провайдера в заказе: что она доказывает и чего не даёт.
//!
//! Все проверки идут через путь приложения (`attach_payment_proof`,
//! `fulfill_order`), а не через крейт квитанции напрямую: интересна
//! фактическая семантика продавца, а не форма конверта.

use std::sync::Arc;

use social_app::{Identity, SferaApp};
use social_model::post::public_key_hex;
use social_model::Author;
use social_orders::{OrderItem, OrderStatus};
use social_receipt::{PaymentReceiptV1, SignedPaymentReceipt, DEFAULT_CURRENCY};
use social_sync::{Quota, RetryPolicy};
use storage_local::LocalStore;

const SELLER_SEED: &str = "1100000000000000000000000000000000000000000000000000000000000000";
const CLIENT_SEED: &str = "1200000000000000000000000000000000000000000000000000000000000000";
const PROVIDER_SEED: &str = "0700000000000000000000000000000000000000000000000000000000000000";
const OTHER_PROVIDER_SEED: &str = "0800000000000000000000000000000000000000000000000000000000000000";
const ROGUE_SEED: &str = "0900000000000000000000000000000000000000000000000000000000000000";

fn app(seed: &str, dir: &std::path::Path) -> SferaApp {
    let store = LocalStore::new(dir).unwrap();
    SferaApp::new(
        Identity::from_seed(seed).unwrap(),
        Arc::new(store),
        RetryPolicy::default(),
        Quota::new(60, 10 * 1024 * 1024, 60, 0),
    )
}

fn author(seed: &str) -> Author {
    Author::from_public_key_hex(&public_key_hex(seed).unwrap()).unwrap()
}

fn items() -> Vec<OrderItem> {
    vec![OrderItem {
        sku: "coffee-1".into(),
        quantity: 1,
    }]
}

/// Заказ доведён до счёта; возвращаем id и сумму.
///
/// Заявку оформляет клиент, а не продавец: «принято» — шаг второй стороны,
/// и принимать собственную заявку приложение больше не даёт.
fn invoiced(seller: &mut SferaApp) -> (String, u64) {
    let request = social_orders::OrderEventV1::request(
        author(CLIENT_SEED),
        Some(seller.identity().fingerprint().clone()),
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
        .invoice_order(id.clone(), 1_200, 150_000, items())
        .unwrap();
    (id, 150_000)
}

fn receipt(order_id: &str, seller: &SferaApp, amount: u64, provider_seed: &str) -> SignedPaymentReceipt {
    PaymentReceiptV1::new(
        order_id,
        seller.identity().fingerprint().as_str(),
        "yookassa-42",
        amount,
        DEFAULT_CURRENCY,
        1_700_000_000,
        author(provider_seed),
    )
    .unwrap()
    .sign(provider_seed)
    .unwrap()
}

/// Правильная квитанция подтверждает оплату и позволяет закрыть заказ.
#[test]
fn provider_receipt_confirms_payment() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let (id, amount) = invoiced(&mut seller);

    let signed = receipt(&id, &seller, amount, PROVIDER_SEED);
    let event = seller
        .attach_payment_proof(id.clone(), signed, &author(PROVIDER_SEED), 1_300)
        .unwrap();
    assert_eq!(event.event.status, OrderStatus::Paid);

    seller.fulfill_order(id.clone(), 1_400).unwrap();
    assert_eq!(
        seller.orders_by_status(OrderStatus::Fulfilled).len(),
        1,
        "заказ должен быть выполнен"
    );
}

/// Клиент подписал «я оплатил», а квитанции нет — при включённом требовании
/// закрыть заказ нельзя. Это и есть разница между словом и доказательством.
#[test]
fn declared_payment_is_not_enough_when_receipt_required() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let (id, _) = invoiced(&mut seller);
    seller.set_require_receipt(true);

    seller.pay_order(id.clone(), 1_300, 150_000).unwrap();
    let attempt = seller.fulfill_order(id.clone(), 1_400);
    assert!(attempt.is_err(), "без квитанции выполнение запрещено");

    // Квитанция приходит — заказ закрывается.
    let signed = receipt(&id, &seller, 150_000, PROVIDER_SEED);
    seller
        .attach_payment_proof(id.clone(), signed, &author(PROVIDER_SEED), 1_500)
        .unwrap();
    assert!(seller.fulfill_order(id.clone(), 1_600).is_ok());
}

/// Квитанция на меньшую сумму не гасит счёт.
#[test]
fn underpaid_receipt_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let (id, _) = invoiced(&mut seller);

    let signed = receipt(&id, &seller, 1_000, PROVIDER_SEED);
    assert!(seller
        .attach_payment_proof(id, signed, &author(PROVIDER_SEED), 1_300)
        .is_err());
}

/// Квитанция от чужого ключа — не от нашего провайдера.
#[test]
fn foreign_provider_receipt_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let (id, amount) = invoiced(&mut seller);

    let signed = receipt(&id, &seller, amount, ROGUE_SEED);
    assert!(seller
        .attach_payment_proof(id.clone(), signed, &author(PROVIDER_SEED), 1_300)
        .is_err());

    // И даже если «доверенным» объявить самого самозванца, подпись сходится,
    // но продавец здесь другой — проверка суммы и продавца всё равно стоит.
    let wrong_seller = receipt(&id, &app(ROGUE_SEED, dir.path()), amount, PROVIDER_SEED);
    assert!(seller
        .attach_payment_proof(id, wrong_seller, &author(PROVIDER_SEED), 1_300)
        .is_err());
}

/// Квитанция по чужому заказу не оплачивает этот.
#[test]
fn receipt_for_other_order_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let (id, amount) = invoiced(&mut seller);

    let signed = receipt("another-order", &seller, amount, PROVIDER_SEED);
    assert!(seller
        .attach_payment_proof(id, signed, &author(PROVIDER_SEED), 1_300)
        .is_err());
}

/// Повторная подача той же квитанции не плодит событий в цепочке.
#[test]
fn duplicate_receipt_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let (id, amount) = invoiced(&mut seller);

    let signed = receipt(&id, &seller, amount, PROVIDER_SEED);
    seller
        .attach_payment_proof(id.clone(), signed.clone(), &author(PROVIDER_SEED), 1_300)
        .unwrap();
    seller
        .attach_payment_proof(id.clone(), signed, &author(PROVIDER_SEED), 1_400)
        .unwrap();

    assert_eq!(seller.order_history(&id).len(), 4, "request/accept/invoice/payment");
    assert_eq!(seller.receipts_snapshot().len(), 1);
}

/// Аудит фиксирует, кто и по какой ссылке провайдера принял оплату.
#[test]
fn receipt_is_recorded_in_audit() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let (id, amount) = invoiced(&mut seller);

    let signed = receipt(&id, &seller, amount, PROVIDER_SEED);
    seller
        .attach_payment_proof(id.clone(), signed, &author(PROVIDER_SEED), 1_300)
        .unwrap();

    let log = seller.audit_log();
    let actions: Vec<&str> = log.iter().map(|e| e.entry.action.as_str()).collect();
    assert!(actions.contains(&"order.payment"), "actions: {actions:?}");
    let entry = log
        .iter()
        .find(|e| e.entry.action == "order.payment")
        .unwrap();
    assert_eq!(entry.entry.subject, id);
    assert!(entry
        .entry
        .note
        .as_deref()
        .is_some_and(|n| n.contains("yookassa-42")));
}

/// Квитанция переживает снимок: после восстановления продавец видит, чем
/// оплачен заказ.
#[test]
fn receipt_survives_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let (id, amount) = invoiced(&mut seller);

    let signed = receipt(&id, &seller, amount, PROVIDER_SEED);
    seller
        .attach_payment_proof(id.clone(), signed, &author(PROVIDER_SEED), 1_300)
        .unwrap();
    let snapshot = seller.receipts_snapshot();

    let mut restored = app(SELLER_SEED, dir.path());
    restored.restore_receipts(snapshot).unwrap();
    let kept = restored.receipt_for(&id).expect("квитанция должна сохраниться");
    assert_eq!(kept.receipt.amount_kopecks, amount);
    assert_eq!(kept.receipt.provider_ref, "yookassa-42");
}

/// Оплатить заказ можно только по выставленному счёту.
#[test]
fn receipt_before_invoice_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let order = seller.create_order(1_000, items(), None, None).unwrap();
    let id = order.event.order_id.clone();

    let signed = receipt(&id, &seller, 150_000, PROVIDER_SEED);
    assert!(seller
        .attach_payment_proof(id, signed, &author(PROVIDER_SEED), 1_300)
        .is_err());
}

/// Книга квитанций ограничена: серия платежей от второй стороны не должна
/// расти без предела.
#[test]
fn receipt_book_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_payment_provider(author(PROVIDER_SEED));
    let (id, amount) = invoiced(&mut seller);

    for i in 0..(social_app::MAX_RECEIPTS + 5) {
        let signed = PaymentReceiptV1::new(
            id.clone(),
            seller.identity().fingerprint().as_str(),
            format!("yk-{i}"),
            amount,
            DEFAULT_CURRENCY,
            1_700_000_000 + i as u64,
            author(PROVIDER_SEED),
        )
        .unwrap()
        .sign(PROVIDER_SEED)
        .unwrap();
        assert!(seller.accept_payment_receipt(signed), "квитанция {i} проходит проверку");
    }

    let book = seller.receipts_snapshot();
    assert_eq!(book.len(), social_app::MAX_RECEIPTS, "книга не растёт без предела");
    assert!(
        !book.iter().any(|r| r.receipt.provider_ref == "yk-0"),
        "старейшая квитанция вытеснена"
    );
    assert!(
        book.iter().any(|r| r.receipt.provider_ref == format!("yk-{}", social_app::MAX_RECEIPTS + 4)),
        "свежая квитанция на месте"
    );
}
