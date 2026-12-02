//! Частичный возврат: деньги вернули не целиком, и это не повод врать.
//!
//! Раньше квитанция возврата обязана была совпасть с оплатой ровно, а возврат
//! закрывал заказ отменой. Продавец, вернувший цену испорченного латте, не мог
//! сделать правильно: провайдер подписывает фактически возвращённую сумму.
//! Тесты держат четыре вещи: частичный возврат проходит и виден в остатке,
//! вернуть больше остатка нельзя, два частичных не складываются в переплату, а
//! полный возврат по-прежнему закрывает заказ.

use std::sync::Arc;

use social_app::{Identity, SferaApp};
use social_model::post::public_key_hex;
use social_orders::OrderItem;
use social_receipt::{RefundReceiptV1, DEFAULT_CURRENCY};
use social_sync::{Quota, RetryPolicy};
use storage_local::LocalStore;

const SELLER_SEED: &str = "0200000000000000000000000000000000000000000000000000000000000000";
const BUYER_SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";
const PROVIDER_SEED: &str = "0700000000000000000000000000000000000000000000000000000000000000";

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

fn author(seed: &str) -> social_app::Author {
    social_app::Author::from_public_key_hex(&public_key_hex(seed).unwrap()).unwrap()
}

fn items() -> Vec<OrderItem> {
    vec![OrderItem {
        sku: "coffee-1".into(),
        quantity: 1,
    }]
}

/// Заказ, доведённый до оплаты: заявка → принятие → счёт → оплата.
fn paid_order(seller: &mut SferaApp, buyer: &mut SferaApp, amount: u64) -> String {
    paid_order_with(seller, buyer, amount, items())
}

/// То же, но с произвольными позициями: покупка доступа отличается только SKU.
fn paid_order_with(
    seller: &mut SferaApp,
    buyer: &mut SferaApp,
    amount: u64,
    items: Vec<OrderItem>,
) -> String {
    let order = buyer
        .create_order_to(1_000, items.clone(), None, None, Some(fp(SELLER_SEED).as_str()))
        .unwrap();
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    let accepted = seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    let invoice = seller
        .invoice_order(id.clone(), 1_200, amount, items)
        .unwrap();
    buyer.receive_order_event(accepted).unwrap();
    buyer.receive_order_event(invoice).unwrap();
    let paid = buyer.pay_order(id.clone(), 1_300, amount).unwrap();
    seller.receive_order_event(paid).unwrap();
    id
}

fn refund(
    provider: &str,
    order_id: &str,
    amount: u64,
    provider_ref: &str,
) -> social_receipt::SignedRefundReceipt {
    RefundReceiptV1::new(
        order_id,
        fp(SELLER_SEED).as_str(),
        provider_ref,
        amount,
        DEFAULT_CURRENCY,
        1_400,
        author(provider),
    )
    .unwrap()
    .sign(provider)
    .unwrap()
}

fn partial_audits(app: &SferaApp) -> Vec<String> {
    app.audit_log()
        .iter()
        .filter(|entry| entry.entry.action == "order.refund.partial")
        .map(|entry| entry.entry.note.clone().unwrap_or_default())
        .collect()
}

/// Частичный возврат проходит, остаток уменьшается, аудит несёт обе цифры.
#[test]
fn partial_refund_is_accepted_and_leaves_a_remainder() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_payment_provider(author(PROVIDER_SEED));
    let mut buyer = app(BUYER_SEED, dir.path());
    let id = paid_order(&mut seller, &mut buyer, 29_900);

    let left = seller
        .partial_refund_order(
            id.clone(),
            refund(PROVIDER_SEED, &id, 10_000, "yk-partial-1"),
            1_400,
        )
        .unwrap();
    assert_eq!(left, 19_900, "остаток к возврату");

    let summary = seller.refund_summary(&id);
    assert_eq!(summary.paid_kopecks, Some(29_900));
    assert_eq!(summary.refunded_kopecks, 10_000);
    assert_eq!(summary.refundable_kopecks, Some(19_900));
    assert!(!summary.complete);
    assert!(
        seller.order_actions(&id).contains(&"fulfill"),
        "заказ остаётся оплаченным: частичный возврат не отменяет сделку"
    );
    let notes = partial_audits(&seller);
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].contains("amount=10000") && notes[0].contains("left=19900"),
        "в аудите сумма возврата и остаток: {}",
        notes[0]
    );
}

/// Вернуть больше остатка нельзя: подписанная квитанция на другую сумму — не
/// повод её «округлить».
#[test]
fn refund_above_remaining_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_payment_provider(author(PROVIDER_SEED));
    let mut buyer = app(BUYER_SEED, dir.path());
    let id = paid_order(&mut seller, &mut buyer, 29_900);

    seller
        .partial_refund_order(
            id.clone(),
            refund(PROVIDER_SEED, &id, 20_000, "yk-partial-2"),
            1_400,
        )
        .unwrap();
    let err = seller
        .partial_refund_order(
            id.clone(),
            refund(PROVIDER_SEED, &id, 15_000, "yk-partial-3"),
            1_500,
        )
        .err()
        .expect("остаток 9 900 — возврат 15 000 невозможен");
    assert!(
        err.to_string().contains("refund receipt"),
        "отказ называет причину: {err}"
    );
    let summary = seller.refund_summary(&id);
    assert_eq!(
        summary.refunded_kopecks, 20_000,
        "отклонённый возврат не попал в книгу"
    );
    assert_eq!(summary.refundable_kopecks, Some(9_900));
}

/// Чужой возврат принимается в пределах остатка: покупатель видит ту же сумму,
/// что заплатил продавец, а не «всё или ничего».
#[test]
fn buyer_accepts_partial_refund_and_stops_at_paid_sum() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_payment_provider(author(PROVIDER_SEED));
    let mut buyer = app(BUYER_SEED, dir.path());
    buyer.set_payment_provider(author(PROVIDER_SEED));
    let id = paid_order(&mut seller, &mut buyer, 29_900);

    assert!(
        buyer.accept_refund_receipt(refund(PROVIDER_SEED, &id, 10_000, "yk-partial-4")),
        "частичный возврат — не повод отказывать"
    );
    assert_eq!(buyer.refund_summary(&id).refunded_kopecks, 10_000);
    assert!(
        !buyer.accept_refund_receipt(refund(PROVIDER_SEED, &id, 25_000, "yk-partial-5")),
        "25 000 при остатке 19 900 — отказ"
    );
    assert_eq!(buyer.refund_summary(&id).refunded_kopecks, 10_000);
    assert!(
        buyer.accept_refund_receipt(refund(PROVIDER_SEED, &id, 19_900, "yk-partial-6")),
        "остаток можно вернуть целиком"
    );
    assert!(buyer.refund_summary(&id).complete);
    assert!(
        !buyer.accept_refund_receipt(refund(PROVIDER_SEED, &id, 1, "yk-partial-7")),
        "после полного возврата остатка нет"
    );
}

/// Покупка доступа: частичный возврат разрешён (провайдер подписывает
/// фактически возвращённую сумму), но право неделимо — доступ при возврате
/// отзывает слой, который хранит книгу каналов. Здесь проверяем, что запрета
/// больше нет и остаток считается честно.
#[test]
fn partial_refund_on_access_purchase_is_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_payment_provider(author(PROVIDER_SEED));
    let mut buyer = app(BUYER_SEED, dir.path());
    let id = paid_order_with(
        &mut seller,
        &mut buyer,
        29_900,
        vec![OrderItem {
            sku: "channel:chan-1:1".into(),
            quantity: 1,
        }],
    );
    assert!(seller.is_access_purchase(&id), "покупка доступа распознана ядром");

    let left = seller
        .partial_refund_order(
            id.clone(),
            refund(PROVIDER_SEED, &id, 10_000, "yk-channel-1"),
            1_400,
        )
        .expect("частичный возврат по покупке доступа разрешён");
    assert_eq!(left, 19_900);
    assert_eq!(seller.refund_summary(&id).refunded_kopecks, 10_000);
}

/// Полный возврат после частичного возвращает ОСТАТОК, а не «ещё раз всю
/// сумму»: иначе провайдер вернул бы больше, чем человек заплатил.
#[test]
fn full_refund_after_partial_returns_only_the_remainder() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_payment_provider(author(PROVIDER_SEED));
    let mut buyer = app(BUYER_SEED, dir.path());
    let id = paid_order(&mut seller, &mut buyer, 29_900);

    seller
        .partial_refund_order(
            id.clone(),
            refund(PROVIDER_SEED, &id, 10_000, "yk-partial-9"),
            1_400,
        )
        .unwrap();

    // Квитанция на всю сумму — двойной возврат: провайдер подписал больше,
    // чем осталось вернуть.
    let too_much = seller
        .refund_order(
            id.clone(),
            refund(PROVIDER_SEED, &id, 29_900, "yk-full-1"),
            &author(PROVIDER_SEED),
            1_500,
        )
        .err()
        .expect("вся сумма уже частично возвращена");
    assert!(
        too_much.to_string().contains("29900") && too_much.to_string().contains("19900"),
        "отказ называет обе суммы: {too_much}"
    );

    // Квитанция меньше остатка — возврат неполный, а «полный» закрыл бы заказ
    // с недоплатой. Отказ называет остаток.
    let too_little = seller
        .refund_order(
            id.clone(),
            refund(PROVIDER_SEED, &id, 5_000, "yk-full-1b"),
            &author(PROVIDER_SEED),
            1_550,
        )
        .err()
        .expect("возврат меньше остатка не закрывает заказ");
    assert!(
        too_little.to_string().contains("remaining"),
        "отказ объясняет, сколько осталось: {too_little}"
    );

    // Остаток закрывает заказ отменой.
    seller
        .refund_order(
            id.clone(),
            refund(PROVIDER_SEED, &id, 19_900, "yk-full-2"),
            &author(PROVIDER_SEED),
            1_600,
        )
        .expect("возврат остатка закрывает заказ");
    assert_eq!(seller.refund_summary(&id).refunded_kopecks, 29_900);
    assert!(seller.refund_summary(&id).complete);
}

/// Даже если возврат уже лежит в книге (например, приехал в снимке), покупка
/// доступа по такому заказу не признаётся: «оплачено и вернули» — не «куплено».
#[test]
fn refunded_order_is_not_a_channel_purchase() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_payment_provider(author(PROVIDER_SEED));
    let mut buyer = app(BUYER_SEED, dir.path());
    buyer.set_payment_provider(author(PROVIDER_SEED));

    let channel_item = vec![OrderItem {
        sku: "channel:chan-1:1".into(),
        quantity: 1,
    }];
    let order = buyer
        .create_order_to(
            1_000,
            channel_item.clone(),
            None,
            None,
            Some(fp(SELLER_SEED).as_str()),
        )
        .unwrap();
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    let accepted = seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    let invoice = seller
        .invoice_order(id.clone(), 1_200, 29_900, channel_item)
        .unwrap();
    buyer.receive_order_event(accepted).unwrap();
    buyer.receive_order_event(invoice).unwrap();

    // Покупку распознают только по принятой квитанции провайдера, а не по
    // слову покупателя «я оплатил».
    let receipt = social_receipt::PaymentReceiptV1::new(
        id.clone(),
        fp(SELLER_SEED).as_str(),
        "yk-channel-buy",
        29_900,
        social_receipt::DEFAULT_CURRENCY,
        1_300,
        author(PROVIDER_SEED),
    )
    .unwrap()
    .sign(PROVIDER_SEED)
    .unwrap();
    buyer
        .attach_payment_proof(id.clone(), receipt, &author(PROVIDER_SEED), 1_300)
        .unwrap();
    assert!(
        buyer.channel_purchase(&id).is_some(),
        "покупка без возвратов распознаётся"
    );

    // Восстановление из снимка — путь, который не спрашивает провайдера.
    let stored = refund(PROVIDER_SEED, &id, 10_000, "yk-channel-2");
    buyer.restore_refunds(vec![stored]).unwrap();
    assert!(
        buyer.channel_purchase(&id).is_none(),
        "деньги вернули — права по заказу нет"
    );
}

/// Без доверенного провайдера частичный возврат не принимается: чужая подпись
/// не доказательство, даже если сумма правдоподобна.
#[test]
fn partial_refund_requires_a_trusted_provider() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_payment_provider(author(PROVIDER_SEED));
    let mut buyer = app(BUYER_SEED, dir.path());
    let id = paid_order(&mut seller, &mut buyer, 29_900);

    // Тот же заказ, но без настроенного провайдера: доверия нет — приёма нет.
    let mut untrusted = app(SELLER_SEED, dir.path());
    assert!(
        !untrusted.accept_refund_receipt(refund(PROVIDER_SEED, &id, 10_000, "yk-partial-8")),
        "нет доверенного ключа — нет приёма"
    );
    assert_eq!(untrusted.refund_summary(&id).refunded_kopecks, 0);
}
