//! Каталог продавца доезжает до покупателя тем же адресным конвертом, что и
//! заказ. Тест идёт путём приложения: карточка → `deliver_business_card` →
//! outbox → расшифровка → разбор конверта → книга карточек покупателя.
//! Никаких прямых вставок в книгу: иначе подпись не проверялась бы.

use std::sync::Arc;

use social_app::{BusinessCardOutcome, DeliveryKind, Identity, SferaApp};
use social_business::{BusinessCardV1, BusinessCategory, BusinessContacts, CatalogItem};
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

fn fingerprint(seed: &str) -> social_model::Fingerprint {
    let pub_key = social_model::post::public_key_hex(seed).unwrap();
    social_model::Fingerprint::from_public_key_hex(&pub_key).unwrap()
}

fn card(app: &SferaApp, ts: u64, price: u64) -> social_business::SignedBusinessCard {
    BusinessCardV1::new(
        app.identity().author().clone(),
        ts,
        BusinessCategory::Cafe,
        vec![],
        BusinessContacts {
            phone: None,
            email: None,
            address: None,
        },
        vec![CatalogItem {
            sku: "coffee-1".into(),
            title: "Капучино".into(),
            price_kopecks: price,
            in_stock: true,
        }],
        vec![],
        None,
    )
    .unwrap()
    .sign(app.identity().signing_seed())
    .unwrap()
}

fn linked(fp: social_model::Fingerprint, pub_key: &str, keys: &social_keys::EncryptionIdentity, address: &str) -> social_link::LinkedContact {
    social_link::LinkedContact {
        fp,
        pub_key: pub_key.to_string(),
        label: "покупатель".into(),
        x25519_pub: keys.x25519_public_hex().to_string(),
        pq_ek: keys.pq_ek_b64().to_string(),
        address: address.into(),
    }
}

fn open_card(
    envelope: &social_delivery::SealedEnvelope,
    keys: &social_keys::EncryptionIdentity,
) -> social_business::SignedBusinessCard {
    let plaintext = social_delivery::open_payload(
        envelope,
        keys.x25519_private_hex(),
        &envelope.from_x25519,
        keys.pq_seed_hex(),
    )
    .unwrap();
    social_business::BusinessCardEnvelope::parse_json(&plaintext)
        .unwrap()
        .card
}

/// Полный путь: продавец отправляет карточку, покупатель видит каталог.
#[test]
fn business_card_reaches_buyer_and_catalog_is_readable() {
    let dir = tempfile::tempdir().unwrap();
    let seller_keys = social_keys::EncryptionIdentity::generate([2u8; 32]).unwrap();
    let buyer_keys = social_keys::EncryptionIdentity::generate([1u8; 32]).unwrap();
    let buyer_fp = fingerprint(BUYER_SEED);
    let buyer_pub = social_model::post::public_key_hex(BUYER_SEED).unwrap();

    let mut seller = app(SELLER_SEED, &dir.path().join("seller"));
    seller.set_encryption_identity(seller_keys.sender_material());
    seller.merge_link_contacts([linked(
        buyer_fp.clone(),
        &buyer_pub,
        &buyer_keys,
        "buyer@example.org",
    )]);
    seller.set_business_card(card(&seller, 1_000, 29_900));

    let report = seller.deliver_business_card(&buyer_fp, 1_050).unwrap();
    assert_eq!(report.kind, DeliveryKind::BusinessCard);
    assert_eq!((report.sealed, report.skipped), (1, 0));
    assert_eq!(seller.outbox().due(1_050).len(), 1, "конверт лёг в очередь");

    let wire = seller
        .outbox()
        .due(1_050)
        .first()
        .and_then(|item| item.envelope.clone())
        .unwrap();
    let envelope: social_delivery::SealedEnvelope = serde_json::from_str(&wire).unwrap();

    let mut buyer = app(BUYER_SEED, &dir.path().join("buyer"));
    let received = open_card(&envelope, &buyer_keys);
    assert_eq!(
        buyer.receive_business_card(received.clone()).unwrap(),
        BusinessCardOutcome::Inserted
    );
    let stored = buyer
        .peer_business_card(&fingerprint(SELLER_SEED))
        .expect("каталог продавца принят");
    assert_eq!(stored.card.catalog[0].sku, "coffee-1");
    assert_eq!(stored.card.catalog[0].price_kopecks, 29_900);

    // Повтор того же письма не меняет книгу.
    assert_eq!(
        buyer.receive_business_card(received).unwrap(),
        BusinessCardOutcome::Duplicate
    );
    assert_eq!(buyer.peer_cards_snapshot().len(), 1);

    // Обновлённый каталог (новее по ts) заменяет прежний.
    let mut fresh = card(&seller, 2_000, 31_000);
    fresh.card.catalog[0].title = "Капучино большой".into();
    // Подпись пересобираем после правки каталога.
    fresh = fresh
        .card
        .sign(seller.identity().signing_seed())
        .unwrap();
    assert_eq!(
        buyer.receive_business_card(fresh).unwrap(),
        BusinessCardOutcome::Updated
    );
    assert_eq!(
        buyer
            .peer_business_card(&fingerprint(SELLER_SEED))
            .unwrap()
            .card
            .catalog[0]
            .price_kopecks,
        31_000
    );

    // Задержавшееся старое письмо не откатывает цены.
    let stale = card(&seller, 1_000, 29_900);
    assert_eq!(
        buyer.receive_business_card(stale).unwrap(),
        BusinessCardOutcome::Duplicate
    );
    assert_eq!(
        buyer
            .peer_business_card(&fingerprint(SELLER_SEED))
            .unwrap()
            .card
            .catalog[0]
            .price_kopecks,
        31_000
    );
}

/// Подделка не попадает в книгу: подпись карточки проверяется до вставки.
#[test]
fn forged_business_card_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let mut buyer = app(BUYER_SEED, dir.path());
    let seller = app(SELLER_SEED, &dir.path().join("seller"));

    let mut forged = card(&seller, 1_000, 29_900);
    forged.card.catalog[0].price_kopecks = 1;
    // Подпись осталась от прежней формы — ни разбор конверта, ни приём
    // не имеют права вернуть такую карточку.
    let json = social_business::BusinessCardEnvelope::new(forged.clone())
        .to_json()
        .unwrap();
    assert!(social_business::BusinessCardEnvelope::parse_json(&json).is_err());
    assert!(buyer.receive_business_card(forged).is_err());
    assert!(buyer.peer_cards_snapshot().is_empty());
}

/// Нет своей карточки или контакт без адресного материала — это явный
/// отказ/отчёт, а не тихо «отправлено».
#[test]
fn delivery_reports_missing_card_and_unreachable_contact() {
    let dir = tempfile::tempdir().unwrap();
    let buyer_fp = fingerprint(BUYER_SEED);
    let buyer_pub = social_model::post::public_key_hex(BUYER_SEED).unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_encryption_identity(
        social_keys::EncryptionIdentity::generate([2u8; 32])
            .unwrap()
            .sender_material(),
    );

    let err = seller
        .deliver_business_card(&buyer_fp, 1_000)
        .unwrap_err()
        .to_string();
    assert!(err.contains("no business card"), "получили: {err}");

    seller.set_business_card(card(&seller, 1_000, 29_900));
    let err = seller
        .deliver_business_card(&buyer_fp, 1_000)
        .unwrap_err()
        .to_string();
    assert!(err.contains("not linked"), "получили: {err}");

    seller.merge_link_contacts([social_link::LinkedContact {
        fp: buyer_fp.clone(),
        pub_key: buyer_pub,
        label: String::new(),
        x25519_pub: String::new(),
        pq_ek: String::new(),
        address: String::new(),
    }]);
    let report = seller.deliver_business_card(&buyer_fp, 1_050).unwrap();
    assert_eq!((report.sealed, report.skipped), (0, 1));
    assert!(report.has_problems());
    assert!(seller.outbox().due(1_050).is_empty(), "слать нечего");
}

/// Новая цена уходит всей книге контактов, а не тем, кого вспомнил продавец.
#[test]
fn catalog_reaches_every_linked_contact() {
    const THIRD_SEED: &str = "0300000000000000000000000000000000000000000000000000000000000000";
    let dir = tempfile::tempdir().unwrap();
    let seller_keys = social_keys::EncryptionIdentity::generate([2u8; 32]).unwrap();
    let buyer_keys = social_keys::EncryptionIdentity::generate([1u8; 32]).unwrap();
    let third_keys = social_keys::EncryptionIdentity::generate([3u8; 32]).unwrap();

    let mut seller = app(SELLER_SEED, &dir.path().join("seller"));
    seller.set_encryption_identity(seller_keys.sender_material());
    seller.merge_link_contacts([
        linked(
            fingerprint(BUYER_SEED),
            &social_model::post::public_key_hex(BUYER_SEED).unwrap(),
            &buyer_keys,
            "buyer@example.org",
        ),
        linked(
            fingerprint(THIRD_SEED),
            &social_model::post::public_key_hex(THIRD_SEED).unwrap(),
            &third_keys,
            "third@example.org",
        ),
    ]);
    seller.set_business_card(card(&seller, 1_000, 29_900));

    let report = seller.deliver_business_card_to_contacts(1_050).unwrap();
    assert_eq!(report.kind, DeliveryKind::BusinessCard);
    assert_eq!((report.sealed, report.skipped, report.failed), (2, 0, 0));
    assert_eq!(
        seller.outbox().due(1_050).len(),
        2,
        "по конверту на каждого адресата"
    );
    assert_eq!(report.recipients.len(), 2);

    // Повторная рассылка той же версии не плодит писем: ключ очереди включает
    // идентификатор карточки и адресата.
    let again = seller.deliver_business_card_to_contacts(1_060).unwrap();
    assert_eq!(again.sealed, 2);
    assert_eq!(
        seller.outbox().due(1_060).len(),
        2,
        "очередь не удвоилась — та же версия карточки уже стоит"
    );

    // Отчёт о доставке сохранён и говорит правду о числе адресатов.
    let stored = seller
        .delivery_reports()
        .into_iter()
        .find(|entry| entry.kind == DeliveryKind::BusinessCard)
        .expect("отчёт о рассылке карточки записан");
    assert_eq!(stored.sealed, 2);
}

/// Рассылать нечего: без своей карточки и без контактов это явная ошибка, а не
/// тихое «отправлено».
#[test]
fn catalog_broadcast_requires_card_and_contacts() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.set_encryption_identity(
        social_keys::EncryptionIdentity::generate([2u8; 32]).unwrap().sender_material(),
    );
    let no_card = seller.deliver_business_card_to_contacts(1_000).unwrap_err();
    assert!(
        no_card.to_string().contains("no business card"),
        "причина названа: {no_card}"
    );

    seller.set_business_card(card(&seller, 1_000, 29_900));
    let no_contacts = seller.deliver_business_card_to_contacts(1_000).unwrap_err();
    assert!(
        no_contacts.to_string().contains("no linked contacts"),
        "причина названа: {no_contacts}"
    );
}

/// Снимок с битой подписью не восстанавливается в доверенный каталог.
#[test]
fn restore_rejects_forged_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let mut buyer = app(BUYER_SEED, dir.path());
    let seller = app(SELLER_SEED, &dir.path().join("seller"));
    let mut forged = card(&seller, 1_000, 29_900);
    forged.sig = "00".repeat(64);
    assert!(buyer.restore_peer_cards(vec![forged]).is_err());
    assert!(buyer.peer_cards_snapshot().is_empty());
}
