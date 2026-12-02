//! Счёт сверяется с каталогом продавца.
//!
//! Заявка несёт только SKU и количество, а сумму продавец пишет в счёте сам.
//! Раньше покупатель видел «к оплате 5 000 ₽» и не мог понять, та ли это цена,
//! что была в присланной карточке. Тесты держат три вещи: сумма считается по
//! каталогу (с количеством и без выдумок про отсутствующие SKU), расхождение
//! счёта видно и попадает в аудит, а отсутствие каталога не превращается в
//! «всё совпало».

use std::sync::Arc;

use social_app::{Identity, SferaApp};
use social_business::{BusinessCardV1, BusinessCategory, BusinessContacts, CatalogItem};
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

fn item(sku: &str, quantity: u32) -> OrderItem {
    OrderItem {
        sku: sku.into(),
        quantity,
    }
}

fn catalog() -> Vec<CatalogItem> {
    vec![
        CatalogItem {
            sku: "coffee-1".into(),
            title: "Капучино".into(),
            price_kopecks: 29_900,
            in_stock: true,
        },
        CatalogItem {
            sku: "latte-1".into(),
            title: "Латте".into(),
            price_kopecks: 31_050,
            in_stock: false,
        },
    ]
}

/// Карточка продавца, подписанная им же: покупатель принимает её так же, как
/// письмо из inbox — через проверку подписи, а не прямой вставкой в книгу.
fn signed_card(seller: &SferaApp, ts: u64) -> social_business::SignedBusinessCard {
    BusinessCardV1::new(
        seller.identity().author().clone(),
        ts,
        BusinessCategory::Cafe,
        vec![],
        BusinessContacts {
            phone: None,
            email: None,
            address: None,
        },
        catalog(),
        vec![],
        None,
    )
    .unwrap()
    .sign(seller.identity().signing_seed())
    .unwrap()
}

fn mismatches(app: &SferaApp) -> Vec<String> {
    app.audit_log()
        .iter()
        .filter(|entry| entry.entry.action == "order.invoice.mismatch")
        .map(|entry| entry.entry.note.clone().unwrap_or_default())
        .collect()
}

/// Сумма по каталогу: количество умножается, отсутствующий SKU не становится
/// нулём, «нет в наличии» помечается отдельно и цену не обнуляет.
#[test]
fn quote_multiplies_quantity_and_separates_unknown_and_out_of_stock() {
    let dir = tempfile::tempdir().unwrap();
    let seller = app(SELLER_SEED, dir.path());
    let mut buyer = app(BUYER_SEED, dir.path());
    let card = signed_card(&seller, 1_000);
    buyer.receive_business_card(card).unwrap();

    let order = buyer
        .create_order_to(
            1_100,
            vec![item("coffee-1", 2), item("latte-1", 1), item("tea-9", 3)],
            None,
            None,
            Some(fp(SELLER_SEED).as_str()),
        )
        .unwrap();
    let id = order.event.order_id.clone();

    let quote = buyer.quote_order(&id).expect("каталог продавца принят");
    assert_eq!(quote.seller, fp(SELLER_SEED).as_str());
    assert_eq!(quote.lines.len(), 2, "две позиции нашлись в каталоге");
    let coffee = quote
        .lines
        .iter()
        .find(|line| line.sku == "coffee-1")
        .unwrap();
    assert_eq!(coffee.quantity, 2);
    assert_eq!(coffee.sum_kopecks, 59_800, "29 900 × 2");
    assert_eq!(
        quote.total_kopecks, 90_850,
        "латте в каталоге есть и считается, даже если его нет в наличии"
    );
    assert_eq!(quote.unknown, vec!["tea-9".to_string()]);
    assert_eq!(quote.out_of_stock, vec!["latte-1".to_string()]);
    assert!(
        !quote.complete,
        "позиция вне каталога — сумма неполная, верить ей целиком нельзя"
    );
}

/// Счёт дороже каталога: покупатель видит разницу и запись в аудите, а не
/// только сумму к оплате.
#[test]
fn invoice_above_catalog_is_visible_and_audited() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let mut buyer = app(BUYER_SEED, dir.path());
    let card = signed_card(&seller, 1_000);
    buyer.receive_business_card(card).unwrap();

    let order = buyer
        .create_order_to(
            1_100,
            vec![item("coffee-1", 2)],
            None,
            None,
            Some(fp(SELLER_SEED).as_str()),
        )
        .unwrap();
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    let accepted = seller.accept_order(id.clone(), 1_200, vec![], None).unwrap();
    let invoice = seller
        .invoice_order(id.clone(), 1_300, 90_000, vec![item("coffee-1", 2)])
        .unwrap();
    // Цепочка доезжает целиком: счёт без принятой заявки — «unknown
    // predecessor», и покупатель не увидел бы счёт вовсе.
    buyer.receive_order_event(accepted).unwrap();
    buyer.receive_order_event(invoice).unwrap();

    let check = buyer.invoice_check(&id).expect("сверка есть");
    assert_eq!(check.invoiced_kopecks, Some(90_000));
    assert_eq!(check.quote.total_kopecks, 59_800);
    assert_eq!(check.difference_kopecks, 30_200, "счёт минус каталог");
    assert!(!check.matches);
    let notes = mismatches(&buyer);
    assert_eq!(notes.len(), 1, "расхождение попало в аудит один раз");
    assert!(
        notes[0].contains("invoiced=90000") && notes[0].contains("catalog=59800"),
        "в аудите обе суммы, иначе запись бесполезна: {}",
        notes[0]
    );
}

/// Счёт совпал с каталогом — аудит молчит: молчание здесь норма, а не пропуск.
#[test]
fn matching_invoice_writes_no_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let mut buyer = app(BUYER_SEED, dir.path());
    let card = signed_card(&seller, 1_000);
    seller.set_business_card(card.clone());
    buyer.receive_business_card(card).unwrap();

    let order = buyer
        .create_order_to(
            1_100,
            vec![item("coffee-1", 3)],
            None,
            None,
            Some(fp(SELLER_SEED).as_str()),
        )
        .unwrap();
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    let accepted = seller.accept_order(id.clone(), 1_200, vec![], None).unwrap();
    let invoice = seller
        .invoice_order(id.clone(), 1_300, 89_700, vec![item("coffee-1", 3)])
        .unwrap();
    buyer.receive_order_event(accepted).unwrap();
    buyer.receive_order_event(invoice).unwrap();

    let check = buyer.invoice_check(&id).unwrap();
    assert_eq!(check.quote.total_kopecks, 89_700, "29 900 × 3");
    assert_eq!(check.difference_kopecks, 0);
    assert!(check.matches);
    assert!(mismatches(&buyer).is_empty(), "совпавший счёт не шумит");
    assert!(
        mismatches(&seller).is_empty(),
        "свой счёт по каталогу — тоже не повод для аудита"
    );
}

/// Каталога нет — сверять нечем. Это `None`, а не «совпало»: зелёная галочка
/// на несверенном счёте была бы ложью.
#[test]
fn without_seller_card_there_is_nothing_to_compare() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let mut buyer = app(BUYER_SEED, dir.path());

    let order = buyer
        .create_order_to(
            1_100,
            vec![item("coffee-1", 1)],
            None,
            None,
            Some(fp(SELLER_SEED).as_str()),
        )
        .unwrap();
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    let accepted = seller.accept_order(id.clone(), 1_200, vec![], None).unwrap();
    let invoice = seller
        .invoice_order(id.clone(), 1_300, 29_900, vec![item("coffee-1", 1)])
        .unwrap();
    buyer.receive_order_event(accepted).unwrap();
    buyer.receive_order_event(invoice).unwrap();

    assert!(buyer.quote_order(&id).is_none());
    assert!(buyer.invoice_check(&id).is_none());
    assert!(
        mismatches(&buyer).is_empty(),
        "без каталога аудит молчит: ругаться не на что"
    );
}

/// Продавец выставил счёт на ДРУГОЙ состав: сумма может сойтись с каталогом,
/// а заказ — нет. Факт замены виден и попадает в аудит.
#[test]
fn invoice_with_other_items_is_visible_and_audited() {
    let dir = tempfile::tempdir().unwrap();
    let seller = app(SELLER_SEED, dir.path());
    let mut buyer = app(BUYER_SEED, dir.path());
    let card = signed_card(&seller, 1_000);
    buyer.receive_business_card(card).unwrap();

    let order = buyer
        .create_order_to(
            1_100,
            vec![item("coffee-1", 2)],
            None,
            None,
            Some(fp(SELLER_SEED).as_str()),
        )
        .unwrap();
    let id = order.event.order_id.clone();
    let mut seller = app(SELLER_SEED, dir.path());
    seller.receive_order_event(order).unwrap();
    let accepted = seller.accept_order(id.clone(), 1_200, vec![], None).unwrap();
    // Вместо двух капучино продавец выставил латте — тот же каталог, другая вещь.
    let invoice = seller
        .invoice_order(id.clone(), 1_300, 31_050, vec![item("latte-1", 1)])
        .unwrap();
    buyer.receive_order_event(accepted).unwrap();
    buyer.receive_order_event(invoice).unwrap();

    let change = buyer
        .invoice_items_change(&id)
        .expect("состав счёта отличается от заявки");
    assert_eq!(change.requested, vec![item("coffee-1", 2)]);
    assert_eq!(change.invoiced, vec![item("latte-1", 1)]);

    let audits: Vec<String> = buyer
        .audit_log()
        .iter()
        .filter(|entry| entry.entry.action == "order.invoice.items_changed")
        .map(|entry| entry.entry.note.clone().unwrap_or_default())
        .collect();
    assert_eq!(audits.len(), 1, "замена состава записана один раз");
    assert!(
        audits[0].contains("coffee-1x2") && audits[0].contains("latte-1x1"),
        "в аудите оба состава, иначе запись бесполезна: {}",
        audits[0]
    );
}

/// Тот же состав в другом порядке — не замена: сравниваем содержимое, а не
/// порядок строк в JSON.
#[test]
fn same_items_in_other_order_are_not_a_change() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let mut buyer = app(BUYER_SEED, dir.path());

    let order = buyer
        .create_order_to(
            1_100,
            vec![item("coffee-1", 1), item("latte-1", 2)],
            None,
            None,
            Some(fp(SELLER_SEED).as_str()),
        )
        .unwrap();
    let id = order.event.order_id.clone();
    seller.receive_order_event(order).unwrap();
    let accepted = seller.accept_order(id.clone(), 1_200, vec![], None).unwrap();
    let invoice = seller
        .invoice_order(
            id.clone(),
            1_300,
            91_100,
            vec![item("latte-1", 2), item("coffee-1", 1)],
        )
        .unwrap();
    buyer.receive_order_event(accepted).unwrap();
    buyer.receive_order_event(invoice).unwrap();

    assert!(
        buyer.invoice_items_change(&id).is_none(),
        "порядок позиций — не повод для тревоги"
    );
    assert!(
        !buyer
            .audit_log()
            .iter()
            .any(|entry| entry.entry.action == "order.invoice.items_changed"),
        "совпавший состав аудит не пишет"
    );
}

/// Счёт без позиций: продавец состав не подтверждал, значит и «изменил» — не
/// факт. Иначе пустой счёт выглядел бы заменой всего заказа.
#[test]
fn invoice_without_items_is_not_a_change() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let order = seller
        .create_order_to(1_100, vec![item("coffee-1", 1)], None, None, None)
        .unwrap();
    let id = order.event.order_id.clone();
    seller.accept_order(id.clone(), 1_200, vec![], None).unwrap();
    seller.invoice_order(id.clone(), 1_300, 29_900, vec![]).unwrap();
    assert!(seller.invoice_items_change(&id).is_none());
}

/// Личная продажа одним ключом: адресата в заявке нет, каталог — своя карточка.
#[test]
fn personal_sale_quotes_own_card() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());
    let card = signed_card(&seller, 1_000);
    seller.set_business_card(card);

    let order = seller
        .create_order_to(1_100, vec![item("coffee-1", 1)], None, None, None)
        .unwrap();
    let id = order.event.order_id.clone();
    let quote = seller.quote_order(&id).expect("своя карточка — свой каталог");
    assert_eq!(quote.total_kopecks, 29_900);
    assert!(quote.complete);
    assert_eq!(quote.seller, fp(SELLER_SEED).as_str());
}
