//! «Сколько просили» и «сколько заплатили» — разные суммы.
//!
//! В истории заказа сумма живёт в двух событиях: счёт и оплата. Пока их читали
//! одним `find_map`, оплата затирала счёт: продавец видел «оплачено 1 ₽» и
//! терял сумму, которую сам выставил, а недоплата проходила молча. Тесты держат
//! три вещи: обе суммы видны по отдельности, недоплата попадает в аудит один
//! раз, а оплата без счёта (наличные) не считается ошибкой.

use std::sync::Arc;

use social_app::{Identity, SferaApp};
use social_model::post::public_key_hex;
use social_orders::OrderItem;
use social_sync::{Quota, RetryPolicy};
use storage_local::LocalStore;

const SELLER_SEED: &str = "0200000000000000000000000000000000000000000000000000000000000000";
const BUYER_SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";

fn app(seed: &str, dir: &std::path::Path) -> SferaApp {
    SferaApp::new(
        Identity::from_seed(seed).unwrap(),
        Arc::new(LocalStore::new(dir).unwrap()),
        RetryPolicy::default(),
        Quota::new(60, 10 * 1024 * 1024, 60, 0),
    )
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

fn mismatches(app: &SferaApp) -> Vec<String> {
    app.audit_log()
        .iter()
        .filter(|entry| entry.entry.action == "order.payment.mismatch")
        .map(|entry| entry.entry.note.clone().unwrap_or_default())
        .collect()
}

/// Покупатель заявил оплату меньше счёта: обе суммы видны, недоплата в аудите.
#[test]
fn payment_below_invoice_keeps_both_sums_and_is_audited() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let mut buyer = app(BUYER_SEED, dir.path());

    let order = buyer
        .create_order_to(1_000, items(), None, None, Some(fp(SELLER_SEED).as_str()))
        .unwrap();
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    let accepted = seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    let invoice = seller
        .invoice_order(id.clone(), 1_200, 29_900, items())
        .unwrap();
    buyer.receive_order_event(accepted).unwrap();
    buyer.receive_order_event(invoice).unwrap();

    // Покупатель вписал «я оплатил 100 ₽» — подписать можно что угодно.
    let paid = buyer.pay_order(id.clone(), 1_300, 100).unwrap();
    seller.receive_order_event(paid).unwrap();

    for side in [&buyer, &seller] {
        let amounts = side.order_amounts(&id);
        assert_eq!(amounts.invoice_kopecks, Some(29_900), "счёт не затёрт оплатой");
        assert_eq!(amounts.paid_kopecks, Some(100));
        assert_eq!(amounts.difference_kopecks, Some(-29_800));
        assert!(amounts.short, "100 ₽ против счёта 299 ₽ — недоплата");
        let notes = mismatches(side);
        assert_eq!(notes.len(), 1, "недоплата записана один раз");
        assert!(
            notes[0].contains("paid=100") && notes[0].contains("invoiced=29900"),
            "в аудите обе суммы, иначе запись бесполезна: {}",
            notes[0]
        );
    }
}

/// Оплата ровно по счёту: суммы равны, аудит молчит.
#[test]
fn exact_payment_writes_no_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let mut buyer = app(BUYER_SEED, dir.path());

    let order = buyer
        .create_order_to(1_000, items(), None, None, Some(fp(SELLER_SEED).as_str()))
        .unwrap();
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    let accepted = seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    let invoice = seller
        .invoice_order(id.clone(), 1_200, 29_900, items())
        .unwrap();
    buyer.receive_order_event(accepted).unwrap();
    buyer.receive_order_event(invoice).unwrap();
    let paid = buyer.pay_order(id.clone(), 1_300, 29_900).unwrap();
    seller.receive_order_event(paid).unwrap();

    let amounts = seller.order_amounts(&id);
    assert_eq!(amounts.invoice_kopecks, Some(29_900));
    assert_eq!(amounts.paid_kopecks, Some(29_900));
    assert_eq!(amounts.difference_kopecks, Some(0));
    assert!(!amounts.short);
    assert!(mismatches(&seller).is_empty(), "равная оплата не шумит");
    assert!(mismatches(&buyer).is_empty());
}

/// Переплата (чаевые, округление) — не ошибка: разница положительная, аудита нет.
#[test]
fn overpayment_is_not_a_defect() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let mut buyer = app(BUYER_SEED, dir.path());

    let order = buyer
        .create_order_to(1_000, items(), None, None, Some(fp(SELLER_SEED).as_str()))
        .unwrap();
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    let accepted = seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    let invoice = seller
        .invoice_order(id.clone(), 1_200, 29_900, items())
        .unwrap();
    buyer.receive_order_event(accepted).unwrap();
    buyer.receive_order_event(invoice).unwrap();
    let paid = buyer.pay_order(id.clone(), 1_300, 30_000).unwrap();
    seller.receive_order_event(paid).unwrap();

    let amounts = seller.order_amounts(&id);
    assert_eq!(amounts.difference_kopecks, Some(100));
    assert!(!amounts.short);
    assert!(mismatches(&seller).is_empty(), "чаевые — не недоплата");
}

/// Пока счёта нет, сверять нечего: ядро не выдумывает сумму и не шумит.
///
/// Заплатить до счёта нельзя (переход `Accepted → Paid` запрещён), поэтому
/// «оплата без счёта» — это не ошибка ввода, а состояние до счёта: обе суммы
/// `None`, разницы тоже нет, аудит молчит.
#[test]
fn before_invoice_there_is_nothing_to_compare() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let mut buyer = app(BUYER_SEED, dir.path());

    let order = buyer
        .create_order_to(1_000, items(), None, None, Some(fp(SELLER_SEED).as_str()))
        .unwrap();
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();

    for side in [&seller, &buyer] {
        let amounts = side.order_amounts(&id);
        assert_eq!(amounts.invoice_kopecks, None, "счёта ещё нет");
        assert_eq!(amounts.paid_kopecks, None, "оплаты ещё нет");
        assert_eq!(amounts.difference_kopecks, None, "сравнивать не с чем");
        assert!(!amounts.short);
        assert!(mismatches(side).is_empty(), "нечего ругать — молчим");
    }
}
