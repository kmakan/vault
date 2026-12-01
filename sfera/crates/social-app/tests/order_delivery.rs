//! Заказ должен доезжать до второй стороны, а не оставаться локальным журналом.
//!
//! Тест идёт тем же путём, что приложение: `create_order_to` → `deliver_order`
//! (адресный конверт в outbox) → `receive_order_envelope` на устройстве
//! продавца. Никаких прямых вставок в `OrderQueue`.

use std::sync::Arc;

use social_app::{DeliveryKind, Identity, SferaApp};
use social_orders::{OrderItem, OrderStatus};
use social_sync::{Quota, RetryPolicy};
use storage_local::LocalStore;

const CLIENT_SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";
const SELLER_SEED: &str = "0200000000000000000000000000000000000000000000000000000000000000";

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

fn items() -> Vec<OrderItem> {
    vec![OrderItem {
        sku: "coffee-1".into(),
        quantity: 1,
    }]
}

/// Сценарий целиком: клиент отправляет заявку, продавец её принимает.
#[test]
fn order_request_reaches_the_seller() {
    let dir = tempfile::tempdir().unwrap();
    let seller_keys = social_keys::EncryptionIdentity::generate([2u8; 32]).unwrap();
    let seller_fp = fingerprint(SELLER_SEED);

    let mut client = app(CLIENT_SEED, dir.path());
    let client_keys = social_keys::EncryptionIdentity::generate([1u8; 32]).unwrap();
    client.set_encryption_identity(client_keys.sender_material());
    client.merge_link_contacts([social_link::LinkedContact {
        fp: seller_fp.clone(),
        pub_key: social_model::post::public_key_hex(SELLER_SEED).unwrap(),
        label: "кофейня".into(),
        x25519_pub: seller_keys.x25519_public_hex().to_string(),
        pq_ek: seller_keys.pq_ek_b64().to_string(),
        address: "seller@example.org".into(),
    }]);

    let request = client
        .create_order_to(1_000, items(), None, Some("без сахара".into()), Some(seller_fp.as_str()))
        .unwrap();
    let order_id = request.event.order_id.clone();
    assert_eq!(
        client.order_counterparty(&order_id).map(|fp| fp.as_str().to_string()),
        Some(seller_fp.as_str().to_string()),
        "адресат заявки — продавец"
    );

    let report = client.deliver_order(&order_id, 1_050).unwrap();
    assert_eq!(report.kind, DeliveryKind::Order);
    assert_eq!((report.sealed, report.skipped), (1, 0));
    assert_eq!(client.outbox().due(1_050).len(), 1, "конверт лёг в очередь");

    // Продавец открывает тот же конверт своими ключами.
    let wire = client
        .outbox()
        .due(1_050)
        .first()
        .and_then(|item| item.envelope.clone())
        .expect("у записи очереди есть конверт");
    let envelope: social_delivery::SealedEnvelope = serde_json::from_str(&wire).unwrap();

    let mut seller = app(SELLER_SEED, dir.path().join("seller").as_path());
    let status = seller
        .receive_order_envelope(
            &envelope,
            seller_keys.x25519_private_hex(),
            seller_keys.pq_seed_hex(),
        )
        .unwrap();
    assert_eq!(status, OrderStatus::Requested);
    assert_eq!(
        seller.order_counterparty(&order_id).map(|fp| fp.as_str().to_string()),
        Some(fingerprint(CLIENT_SEED).as_str().to_string()),
        "для продавца вторая сторона — клиент"
    );

    // Повторный приём того же конверта — не новая запись и не смена статуса.
    let again = seller
        .receive_order_envelope(
            &envelope,
            seller_keys.x25519_private_hex(),
            seller_keys.pq_seed_hex(),
        )
        .unwrap();
    assert_eq!(again, OrderStatus::Requested);
    assert_eq!(seller.order_history(&order_id).len(), 1, "дубль не дублируется");
}

/// Контакт без адресного материала: заказ не ушёл, и это видно в отчёте.
#[test]
fn order_to_unreachable_contact_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let seller_fp = fingerprint(SELLER_SEED);
    let mut client = app(CLIENT_SEED, dir.path());
    client.set_encryption_identity(
        social_keys::EncryptionIdentity::generate([1u8; 32])
            .unwrap()
            .sender_material(),
    );
    client.merge_link_contacts([social_link::LinkedContact {
        fp: seller_fp.clone(),
        pub_key: social_model::post::public_key_hex(SELLER_SEED).unwrap(),
        label: String::new(),
        x25519_pub: String::new(),
        pq_ek: String::new(),
        address: String::new(),
    }]);

    let request = client
        .create_order_to(1_000, items(), None, None, Some(seller_fp.as_str()))
        .unwrap();
    let report = client
        .deliver_order(&request.event.order_id, 1_050)
        .unwrap();
    assert_eq!((report.sealed, report.skipped), (0, 1));
    assert!(report.has_problems());
    assert!(client.outbox().due(1_050).is_empty(), "слать нечего");
}

/// Подпись проверяется до вставки: подделанное событие не попадает в заказы.
#[test]
fn forged_order_is_rejected_on_receive() {
    let dir = tempfile::tempdir().unwrap();
    let seller_keys = social_keys::EncryptionIdentity::generate([2u8; 32]).unwrap();
    let client_keys = social_keys::EncryptionIdentity::generate([1u8; 32]).unwrap();

    let mut forged = social_orders::OrderEventV1::request(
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
    forged.sig = "00".repeat(64);

    let payload = serde_json::to_string(&forged).unwrap();
    let batch = social_bridge::seal_for_contacts(
        &payload,
        &client_keys.sender_material(),
        &[social_link::LinkedContact {
            fp: fingerprint(SELLER_SEED),
            pub_key: social_model::post::public_key_hex(SELLER_SEED).unwrap(),
            label: String::new(),
            x25519_pub: seller_keys.x25519_public_hex().to_string(),
            pq_ek: seller_keys.pq_ek_b64().to_string(),
            address: "seller@example.org".into(),
        }],
    );
    let envelope = batch.sealed.first().expect("конверт собран").envelope.clone();

    let mut seller = app(SELLER_SEED, dir.path());
    let err = seller
        .receive_order_envelope(
            &envelope,
            seller_keys.x25519_private_hex(),
            seller_keys.pq_seed_hex(),
        )
        .unwrap_err();
    assert!(
        format!("{err}").contains("signature"),
        "ожидали отказ по подписи, получили: {err}"
    );
    assert!(
        seller
            .order_history(&forged.event.order_id)
            .is_empty(),
        "подделка не попала в очередь"
    );
}

/// Очередь не начинается с середины цепочки: событие, у которого нет
/// предшественника в истории, — не «первое», а подделка или потерянная
/// история. Иначе подписанный «оплачено» без заявки выглядел бы заказом.
#[test]
fn headless_event_cannot_seed_an_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());

    let accepted = social_orders::OrderEventV1::accept(
        Identity::from_seed(SELLER_SEED).unwrap().author().clone(),
        "ab".repeat(32),
        1_000,
        vec!["торт".into()],
        None,
        "00".repeat(32),
    )
    .unwrap()
    .sign(SELLER_SEED)
    .unwrap();
    let err = seller.receive_order_event(accepted).unwrap_err();
    assert!(
        format!("{err}").contains("unknown predecessor"),
        "ожидали отказ по предшественнику, получили: {err}"
    );

    // Заявка с указанным предшественником — тоже не начало цепочки.
    let request = social_orders::OrderEventV1::request(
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
    let mut with_prev = request.clone();
    with_prev.event.prev_event_id = Some("00".repeat(32));
    // Подпись становится неверной — событие обязано отвалиться на разборе.
    let parsed = social_orders::parse_envelope_json(&serde_json::to_string(&with_prev).unwrap());
    assert!(parsed.is_err(), "подмена prev_event_id ломает подпись");

    // А чистая заявка без предшественника — законное начало.
    let (status, outcome) = seller.receive_order_event(request).unwrap();
    assert_eq!(status, social_orders::OrderStatus::Requested);
    assert_eq!(outcome, social_discussion::EventOutcome::Inserted);
}

fn signed_accept(order_id: &str, prev: &str, ts: u64) -> social_orders::SignedOrderEvent {
    social_orders::OrderEventV1::accept(
        Identity::from_seed(SELLER_SEED).unwrap().author().clone(),
        order_id.to_string(),
        ts,
        vec![],
        None,
        prev.to_string(),
    )
    .unwrap()
    .sign(SELLER_SEED)
    .unwrap()
}

fn signed_request_from_client(ts: u64) -> social_orders::SignedOrderEvent {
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

/// «История не доехала» и «цепочка разошлась» — разные диагнозы: первое
/// лечится догрузкой истории, второе отказом. Оба должны отличаться от
/// «повтор уже принятого».
#[test]
fn missing_predecessor_and_fork_are_distinguished() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());

    let request = signed_request_from_client(1_000);
    let order_id = request.event.order_id.clone();
    let request_id = request.id();
    seller.receive_order_event(request).unwrap();

    // Ссылка на событие, которого получатель никогда не видел.
    let orphan = signed_accept(&order_id, &"00".repeat(32), 1_050);
    let err = seller.receive_order_event(orphan).unwrap_err().to_string();
    assert!(
        err.contains("unknown predecessor"),
        "ожидали догрузку истории, получили: {err}"
    );

    // Первая ветка принимается.
    let first = signed_accept(&order_id, &request_id, 1_100);
    seller.receive_order_event(first.clone()).unwrap();

    // Вторая ветка от того же предшественника — расхождение цепочки.
    let second = signed_accept(&order_id, &request_id, 1_200);
    let err = seller.receive_order_event(second).unwrap_err().to_string();
    assert!(err.contains("fork"), "ожидали fork, получили: {err}");

    // Повтор уже принятого события — не ошибка.
    let (status, outcome) = seller.receive_order_event(first).unwrap();
    assert_eq!(status, social_orders::OrderStatus::Accepted);
    assert_eq!(outcome, social_discussion::EventOutcome::Duplicate);
    assert_eq!(seller.order_history(&order_id).len(), 2, "ветка не разрослась");
}

/// Пропущенное офлайн событие дошивается хвостом цепочки, а не требует
/// отдельного канала истории: иначе заказ замирает на «unknown predecessor».
#[test]
fn envelope_carries_chain_tail_so_gaps_are_stitched() {
    let dir = tempfile::tempdir().unwrap();
    let client_keys = social_keys::EncryptionIdentity::generate([1u8; 32]).unwrap();
    let seller_keys = social_keys::EncryptionIdentity::generate([2u8; 32]).unwrap();
    let client_fp = fingerprint(CLIENT_SEED);
    let seller_pub = social_model::post::public_key_hex(SELLER_SEED).unwrap();
    let seller_fp = social_model::Fingerprint::from_public_key_hex(&seller_pub).unwrap();

    // Стороны связаны друг с другом адресным материалом.
    let mut client = app(CLIENT_SEED, &dir.path().join("client"));
    client.set_encryption_identity(client_keys.sender_material());
    client.merge_link_contacts([social_link::LinkedContact {
        fp: seller_fp.clone(),
        pub_key: seller_pub.clone(),
        label: String::new(),
        x25519_pub: seller_keys.x25519_public_hex().to_string(),
        pq_ek: seller_keys.pq_ek_b64().to_string(),
        address: "seller@example.org".into(),
    }]);
    let mut seller = app(SELLER_SEED, &dir.path().join("seller"));
    seller.set_encryption_identity(seller_keys.sender_material());
    seller.merge_link_contacts([social_link::LinkedContact {
        fp: client_fp.clone(),
        pub_key: social_model::post::public_key_hex(CLIENT_SEED).unwrap(),
        label: String::new(),
        x25519_pub: client_keys.x25519_public_hex().to_string(),
        pq_ek: client_keys.pq_ek_b64().to_string(),
        address: "client@example.org".into(),
    }]);

    // Клиент оформил заявку и продавец её получил.
    let request = client
        .create_order_to(1_000, items(), None, None, Some(seller_fp.as_str()))
        .unwrap();
    let order_id = request.event.order_id.clone();
    client.deliver_order(&order_id, 1_050).unwrap();
    let wire = client
        .outbox()
        .due(1_050)
        .first()
        .and_then(|item| item.envelope.clone())
        .unwrap();
    let envelope: social_delivery::SealedEnvelope = serde_json::from_str(&wire).unwrap();
    seller
        .receive_order_envelope(&envelope, seller_keys.x25519_private_hex(), seller_keys.pq_seed_hex())
        .unwrap();

    // Продавец принял и выставил счёт, а клиент тем временем был офлайн.
    seller.accept_order(order_id.clone(), 1_100, vec![], None).unwrap();
    seller
        .invoice_order(order_id.clone(), 1_200, 29_900, items())
        .unwrap();
    seller.deliver_order(&order_id, 1_250).unwrap();
    let invoices = seller.outbox().due(1_250).len();
    assert_eq!(invoices, 1, "один адресат — один конверт");
    let wire = seller
        .outbox()
        .due(1_250)
        .last()
        .and_then(|item| item.envelope.clone())
        .unwrap();
    let envelope: social_delivery::SealedEnvelope = serde_json::from_str(&wire).unwrap();

    // Клиент получает ТОЛЬКО счёт: принятия он не видел, но хвост цепочки
    // пришёл вместе с конвертом.
    let status = client
        .receive_order_envelope(&envelope, client_keys.x25519_private_hex(), client_keys.pq_seed_hex())
        .unwrap();
    assert_eq!(status, social_orders::OrderStatus::Invoiced);
    assert_eq!(
        client.order_history(&order_id).len(),
        3,
        "заявка, принятие и счёт — пропуск дошит"
    );
}

const PROVIDER_SEED: &str = "0700000000000000000000000000000000000000000000000000000000000000";

fn provider_author() -> social_app::Author {
    social_app::Author::from_public_key_hex(&social_model::post::public_key_hex(PROVIDER_SEED).unwrap())
        .unwrap()
}

/// Оплата: квитанция едет вместе с событием, и продавец её проверяет, а не
/// верит строке provider_ref в note. Без доверенного ключа — не принимает.
#[test]
fn payment_receipt_travels_with_the_paid_event() {
    let dir = tempfile::tempdir().unwrap();
    let client_keys = social_keys::EncryptionIdentity::generate([1u8; 32]).unwrap();
    let seller_keys = social_keys::EncryptionIdentity::generate([2u8; 32]).unwrap();
    let client_fp = fingerprint(CLIENT_SEED);
    let seller_pub = social_model::post::public_key_hex(SELLER_SEED).unwrap();
    let seller_fp = social_model::Fingerprint::from_public_key_hex(&seller_pub).unwrap();

    let mut client = app(CLIENT_SEED, &dir.path().join("client"));
    client.set_encryption_identity(client_keys.sender_material());
    client.merge_link_contacts([social_link::LinkedContact {
        fp: seller_fp.clone(),
        pub_key: seller_pub.clone(),
        label: String::new(),
        x25519_pub: seller_keys.x25519_public_hex().to_string(),
        pq_ek: seller_keys.pq_ek_b64().to_string(),
        address: "seller@example.org".into(),
    }]);
    let mut seller = app(SELLER_SEED, &dir.path().join("seller"));
    seller.set_encryption_identity(seller_keys.sender_material());
    seller.merge_link_contacts([social_link::LinkedContact {
        fp: client_fp.clone(),
        pub_key: social_model::post::public_key_hex(CLIENT_SEED).unwrap(),
        label: String::new(),
        x25519_pub: client_keys.x25519_public_hex().to_string(),
        pq_ek: client_keys.pq_ek_b64().to_string(),
        address: "client@example.org".into(),
    }]);
    seller.set_payment_provider(provider_author());

    let request = client
        .create_order_to(1_000, items(), None, None, Some(seller_fp.as_str()))
        .unwrap();
    let order_id = request.event.order_id.clone();
    client.deliver_order(&order_id, 1_050).unwrap();
    let wire = client.outbox().due(1_050).first().and_then(|i| i.envelope.clone()).unwrap();
    let envelope: social_delivery::SealedEnvelope = serde_json::from_str(&wire).unwrap();
    seller
        .receive_order_envelope(&envelope, seller_keys.x25519_private_hex(), seller_keys.pq_seed_hex())
        .unwrap();

    seller.accept_order(order_id.clone(), 1_100, vec![], None).unwrap();
    seller
        .invoice_order(order_id.clone(), 1_200, 29_900, items())
        .unwrap();
    seller.deliver_order(&order_id, 1_250).unwrap();
    let wire = seller.outbox().due(1_250).last().and_then(|i| i.envelope.clone()).unwrap();
    let envelope: social_delivery::SealedEnvelope = serde_json::from_str(&wire).unwrap();
    client
        .receive_order_envelope(&envelope, client_keys.x25519_private_hex(), client_keys.pq_seed_hex())
        .unwrap();

    // Клиент платит: квитанция провайдера подписана его ключом.
    let receipt = social_receipt::PaymentReceiptV1::new(
        order_id.clone(),
        seller_fp.as_str(),
        "yk-42",
        29_900,
        "RUB",
        1_300,
        provider_author(),
    )
    .unwrap()
    .sign(PROVIDER_SEED)
    .unwrap();
    client
        .attach_payment_proof(order_id.clone(), receipt.clone(), &provider_author(), 1_310)
        .unwrap();
    client.deliver_order(&order_id, 1_320).unwrap();
    let wire = client.outbox().due(1_320).last().and_then(|i| i.envelope.clone()).unwrap();
    let envelope: social_delivery::SealedEnvelope = serde_json::from_str(&wire).unwrap();

    let status = seller
        .receive_order_envelope(&envelope, seller_keys.x25519_private_hex(), seller_keys.pq_seed_hex())
        .unwrap();
    assert_eq!(status, social_orders::OrderStatus::Paid);
    let stored = seller.receipt_for(&order_id).expect("квитанция принята");
    assert_eq!(stored.receipt.provider_ref, "yk-42");
    assert_eq!(
        seller.require_receipt_enabled(),
        false,
        "приём квитанции не включает требование"
    );
}

/// Тот же конверт без доверенного ключа провайдера: событие принимается,
/// квитанция — нет. Иначе любой мог бы прислать «оплачено» сам себе.
#[test]
fn receipt_is_dropped_without_a_trusted_provider() {
    let dir = tempfile::tempdir().unwrap();
    let client_keys = social_keys::EncryptionIdentity::generate([1u8; 32]).unwrap();
    let seller_keys = social_keys::EncryptionIdentity::generate([2u8; 32]).unwrap();
    let client_fp = fingerprint(CLIENT_SEED);
    let seller_pub = social_model::post::public_key_hex(SELLER_SEED).unwrap();
    let seller_fp = social_model::Fingerprint::from_public_key_hex(&seller_pub).unwrap();

    let mut client = app(CLIENT_SEED, &dir.path().join("client"));
    client.set_encryption_identity(client_keys.sender_material());
    client.merge_link_contacts([social_link::LinkedContact {
        fp: seller_fp.clone(),
        pub_key: seller_pub.clone(),
        label: String::new(),
        x25519_pub: seller_keys.x25519_public_hex().to_string(),
        pq_ek: seller_keys.pq_ek_b64().to_string(),
        address: "seller@example.org".into(),
    }]);
    let mut seller = app(SELLER_SEED, &dir.path().join("seller"));
    seller.set_encryption_identity(seller_keys.sender_material());
    seller.merge_link_contacts([social_link::LinkedContact {
        fp: client_fp.clone(),
        pub_key: social_model::post::public_key_hex(CLIENT_SEED).unwrap(),
        label: String::new(),
        x25519_pub: client_keys.x25519_public_hex().to_string(),
        pq_ek: client_keys.pq_ek_b64().to_string(),
        address: "client@example.org".into(),
    }]);
    // seller НЕ знает провайдера.

    let request = client
        .create_order_to(1_000, items(), None, None, Some(seller_fp.as_str()))
        .unwrap();
    let order_id = request.event.order_id.clone();
    client.deliver_order(&order_id, 1_050).unwrap();
    let envelope = client
        .outbox()
        .due(1_050)
        .first()
        .and_then(|i| i.envelope.clone())
        .map(|w| serde_json::from_str::<social_delivery::SealedEnvelope>(&w).unwrap())
        .unwrap();
    seller
        .receive_order_envelope(&envelope, seller_keys.x25519_private_hex(), seller_keys.pq_seed_hex())
        .unwrap();
    seller.accept_order(order_id.clone(), 1_100, vec![], None).unwrap();
    seller
        .invoice_order(order_id.clone(), 1_200, 29_900, items())
        .unwrap();
    seller.deliver_order(&order_id, 1_250).unwrap();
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

    let receipt = social_receipt::PaymentReceiptV1::new(
        order_id.clone(),
        seller_fp.as_str(),
        "yk-43",
        29_900,
        "RUB",
        1_300,
        provider_author(),
    )
    .unwrap()
    .sign(PROVIDER_SEED)
    .unwrap();
    client
        .attach_payment_proof(order_id.clone(), receipt, &provider_author(), 1_310)
        .unwrap();
    client.deliver_order(&order_id, 1_320).unwrap();
    let envelope = client
        .outbox()
        .due(1_320)
        .last()
        .and_then(|i| i.envelope.clone())
        .map(|w| serde_json::from_str::<social_delivery::SealedEnvelope>(&w).unwrap())
        .unwrap();

    let status = seller
        .receive_order_envelope(&envelope, seller_keys.x25519_private_hex(), seller_keys.pq_seed_hex())
        .unwrap();
    assert_eq!(status, social_orders::OrderStatus::Paid, "событие оплаты принято");
    assert!(seller.receipt_for(&order_id).is_none(), "квитанцию без доверия не храним");
}

fn client_author() -> social_app::Author {
    Identity::from_seed(CLIENT_SEED).unwrap().author().clone()
}

/// Статус двигает та сторона, за которой этот шаг. Покупатель не может
/// объявить заказ выполненным, а оплаченный — отменить: деньги получил
/// продавец, и возврат — его действие.
#[test]
fn only_the_right_side_moves_the_status() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(SELLER_SEED, dir.path());

    let request = signed_request_from_client(1_000);
    let order_id = request.event.order_id.clone();
    seller.receive_order_event(request.clone()).unwrap();
    let accepted = seller.accept_order(order_id.clone(), 1_100, vec![], None).unwrap();
    let invoiced = seller
        .invoice_order(order_id.clone(), 1_200, 29_900, items())
        .unwrap();
    assert_eq!(accepted.event.status, social_orders::OrderStatus::Accepted);

    // Покупатель отмечает оплату — это его шаг, принимается.
    let paid = social_orders::OrderEventV1::payment(
        client_author(),
        order_id.clone(),
        1_300,
        29_900,
        invoiced.id(),
    )
    .unwrap()
    .sign(CLIENT_SEED)
    .unwrap();
    seller.receive_order_event(paid.clone()).unwrap();

    // «Выполнено» от покупателя — отказ: это шаг продавца.
    let buyer_fulfilled = social_orders::OrderEventV1::fulfilled(
        client_author(),
        order_id.clone(),
        1_400,
        paid.id(),
    )
    .unwrap()
    .sign(CLIENT_SEED)
    .unwrap();
    let err = seller
        .receive_order_event(buyer_fulfilled)
        .unwrap_err()
        .to_string();
    assert!(err.contains("must be signed"), "получили: {err}");

    // Отмена оплаченного покупателем — тоже отказ.
    let buyer_cancel = social_orders::OrderEventV1::cancelled(
        client_author(),
        order_id.clone(),
        1_410,
        None,
        paid.id(),
    )
    .unwrap()
    .sign(CLIENT_SEED)
    .unwrap();
    let err = seller
        .receive_order_event(buyer_cancel)
        .unwrap_err()
        .to_string();
    assert!(err.contains("must be signed"), "получили: {err}");

    // Продавец тоже не закрывает оплаченный заказ простой отменой: нужен
    // документ возврата (`refund_order`, отдельный тест).
    let seller_cancel = seller
        .cancel_order(order_id.clone(), 1_420, Some("возврат по карте".into()))
        .unwrap_err()
        .to_string();
    assert!(
        seller_cancel.contains("refund receipt"),
        "получили: {seller_cancel}"
    );
}
