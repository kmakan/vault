//! Права сотрудников бизнеса: кто что может в очереди заявок.
//!
//! Правило проверяется на том же пути, которым ходит приложение: через
//! `SferaApp::accept_order` / `invoice_order` / `cancel_order`. Тест не
//! дёргает `StaffBook` напрямую — иначе он мерил бы не то, что работает.

use std::sync::Arc;

use social_app::{Identity, SferaApp};
use social_model::post::public_key_hex;
use social_orders::{OrderItem, OrderStatus};
use social_staff::StaffRole;
use social_sync::{Quota, RetryPolicy};
use storage_local::LocalStore;

const OWNER_SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";
const STAFF_SEED: &str = "0200000000000000000000000000000000000000000000000000000000000000";

fn app(seed: &str, dir: &std::path::Path) -> SferaApp {
    let store = LocalStore::new(dir).unwrap();
    SferaApp::new(
        Identity::from_seed(seed).unwrap(),
        Arc::new(store),
        RetryPolicy::default(),
        Quota::new(60, 10 * 1024 * 1024, 60, 0),
    )
}

fn fp(seed: &str) -> String {
    social_model::Fingerprint::from_public_key_hex(&public_key_hex(seed).unwrap())
        .unwrap()
        .as_str()
        .to_string()
}

fn fingerprint(seed: &str) -> social_model::Fingerprint {
    social_model::Fingerprint::from_public_key_hex(&public_key_hex(seed).unwrap()).unwrap()
}

/// Устройство сотрудника знает публичный ключ владельца так же, как в жизни:
/// из обмена адресами. Без этого ключа грант не проверяется и прав не даёт.
fn link_owner(app: &mut SferaApp, owner_seed: &str) {
    app.merge_link_contacts([social_link::LinkedContact {
        fp: fingerprint(owner_seed),
        pub_key: public_key_hex(owner_seed).unwrap(),
        label: String::new(),
        x25519_pub: String::new(),
        pq_ek: String::new(),
        address: String::new(),
    }]);
}

fn items() -> Vec<OrderItem> {
    vec![OrderItem { sku: "coffee-1".into(), quantity: 1 }]
}

/// Клиент создаёт заявку — это не действие продавца, прав сотрудника не требует.
#[test]
fn customer_creates_order_without_staff_rights() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = app(STAFF_SEED, dir.path());
    let order = client.create_order(1_000, items(), None, None).unwrap();
    assert_eq!(order.event.status, OrderStatus::Requested);
}

/// Без карточки бизнеса и без назначений локальный пользователь — владелец
/// своих заявок: личная продажа в P1 разрешена.
#[test]
fn personal_account_can_accept_own_orders() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(OWNER_SEED, dir.path());
    let order = seller.create_order(1_000, items(), None, None).unwrap();
    let id = order.event.order_id.clone();
    assert!(seller.accept_order(id.clone(), 1_100, vec![], None).is_ok());
    assert!(seller.invoice_order(id.clone(), 1_200, 10_000, items()).is_ok());
    assert!(seller.fulfill_order(id, 1_300).is_err(), "Invoiced → Fulfilled недопустим");
}

/// Сотрудник с ролью Support принимает заявку, но денег не трогает.
#[test]
fn support_can_accept_but_not_invoice_in_app() {
    let dir = tempfile::tempdir().unwrap();
    // Владелец выдаёт роль.
    let mut owner = app(OWNER_SEED, dir.path());
    owner
        .grant_staff(&fp(STAFF_SEED), StaffRole::Support, Some("Аня".into()), 900)
        .unwrap();
    let grants = owner.staff_snapshot();

    // Сотрудник на своём устройстве получает ту же книгу назначений.
    let mut staff = app(STAFF_SEED, dir.path());
    link_owner(&mut staff, OWNER_SEED);
    staff.restore_staff(grants).unwrap();
    assert_eq!(staff.staff_role(), Some(StaffRole::Support));

    // Заявку создаёт клиент — тоже сотрудник? Нет: заявку принимает продавец.
    // Клиента изображаем владельцем (роли для create_order не нужны).
    let order = staff.create_order(1_000, items(), None, None).unwrap();
    let id = order.event.order_id.clone();

    assert!(staff.accept_order(id.clone(), 1_100, vec!["new".into()], None).is_ok());
    let invoice = staff.invoice_order(id.clone(), 1_200, 10_000, items());
    assert!(
        invoice.is_err(),
        "Support не выставляет счёт — иначе роль без денег ничего не значит"
    );
}

/// Наблюдатель не принимает заявки.
#[test]
fn viewer_cannot_accept() {
    let dir = tempfile::tempdir().unwrap();
    let mut owner = app(OWNER_SEED, dir.path());
    owner
        .grant_staff(&fp(STAFF_SEED), StaffRole::Viewer, None, 900)
        .unwrap();
    let grants = owner.staff_snapshot();

    let mut viewer = app(STAFF_SEED, dir.path());
    link_owner(&mut viewer, OWNER_SEED);
    viewer.restore_staff(grants).unwrap();

    let order = viewer.create_order(1_000, items(), None, None).unwrap();
    let id = order.event.order_id.clone();
    assert!(viewer.accept_order(id, 1_100, vec![], None).is_err());
}

/// Отзыв роли немедленно снимает права.
#[test]
fn revoked_staff_loses_rights() {
    let dir = tempfile::tempdir().unwrap();
    let mut owner = app(OWNER_SEED, dir.path());
    owner
        .grant_staff(&fp(STAFF_SEED), StaffRole::Manager, None, 900)
        .unwrap();
    owner.revoke_staff(&fp(STAFF_SEED), 950).unwrap();
    let grants = owner.staff_snapshot();

    let mut staff = app(STAFF_SEED, dir.path());
    link_owner(&mut staff, OWNER_SEED);
    staff.restore_staff(grants).unwrap();
    assert_eq!(staff.staff_role(), None);
    let order = staff.create_order(1_000, items(), None, None).unwrap();
    assert!(staff.accept_order(order.event.order_id.clone(), 1_100, vec![], None).is_err());
}

/// Аудит пишется на каждое действие продавца и подписан его ключом.
#[test]
fn audit_records_seller_actions() {
    let dir = tempfile::tempdir().unwrap();
    let mut seller = app(OWNER_SEED, dir.path());
    let order = seller.create_order(1_000, items(), None, None).unwrap();
    let id = order.event.order_id.clone();
    seller.accept_order(id.clone(), 1_100, vec![], None).unwrap();
    seller.invoice_order(id.clone(), 1_200, 5_000, items()).unwrap();

    let log = seller.audit_log();
    let actions: Vec<&str> = log.iter().map(|e| e.entry.action.as_str()).collect();
    assert!(actions.contains(&"order.accept"), "actions: {actions:?}");
    assert!(actions.contains(&"order.invoice"), "actions: {actions:?}");

    // Каждая запись проверяется ключом того, кто её подписал.
    let seller_author = seller.identity().author().clone();
    for entry in log {
        assert!(
            entry.verify(&seller_author).is_ok(),
            "подпись записи аудита должна проверяться ключом автора"
        );
    }
}

/// Подделанная подпись гранта не проходит восстановление.
///
/// Раньше проверка шла только при наличии карточки бизнеса, поэтому без неё
/// грант с любой подписью попадал в книгу и давал права.
#[test]
fn forged_grant_is_rejected_on_restore() {
    let dir = tempfile::tempdir().unwrap();
    let mut owner = app(OWNER_SEED, dir.path());
    owner
        .grant_staff(&fp(STAFF_SEED), StaffRole::Manager, None, 900)
        .unwrap();
    let mut grants = owner.staff_snapshot();
    grants[0].sig = "00".repeat(64);

    let mut staff = app(STAFF_SEED, dir.path());
    link_owner(&mut staff, OWNER_SEED);
    assert!(
        staff.restore_staff(grants).is_err(),
        "грант с чужой подписью не должен попадать в книгу"
    );
    assert!(
        staff.staff_snapshot().is_empty(),
        "отвергнутый грант не оставляет записи в книге"
    );
}

/// Места в команде ограничены, но повторное назначение место не тратит,
/// а отзыв освобождает.
#[test]
fn staff_seats_are_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let mut owner = app(OWNER_SEED, dir.path());
    for i in 0..social_staff::SEAT_LIMIT {
        let seed = format!("{:02x}", i + 16).repeat(32);
        owner
            .grant_staff(&fp(&seed), StaffRole::Support, None, 900 + i as u64)
            .unwrap_or_else(|e| panic!("seat {i} must be grantable: {e:?}"));
    }
    assert_eq!(owner.staff_active().len(), social_staff::SEAT_LIMIT);

    // Сверх предела — отказ.
    let extra = format!("{:02x}", 200).repeat(32);
    assert!(owner
        .grant_staff(&fp(&extra), StaffRole::Support, None, 2_000)
        .is_err());

    // Повторное назначение уже действующего сотрудника место не тратит.
    let first = format!("{:02x}", 16).repeat(32);
    assert!(owner
        .grant_staff(&fp(&first), StaffRole::Manager, None, 2_100)
        .is_ok());

    // Отзыв освобождает место.
    owner.revoke_staff(&fp(&first), 2_200).unwrap();
    assert!(owner
        .grant_staff(&fp(&extra), StaffRole::Support, None, 2_300)
        .is_ok());
}

/// Чужой не может выдать роль в этом бизнесе: подпись проверяется
/// против владельца, а не против поля `owner_fp` из конверта.
#[test]
fn stranger_cannot_grant_staff() {
    let dir = tempfile::tempdir().unwrap();
    let mut stranger = app(STAFF_SEED, dir.path());
    // В книге нет владельца — значит локальный пользователь считает себя
    // владельцем личного аккаунта, и выдать роль МОЖЕТ. Проверяем обратное:
    // получив книгу с чужим владельцем, он уже не может.
    let mut owner = app(OWNER_SEED, dir.path());
    owner
        .grant_staff(&fp(STAFF_SEED), StaffRole::Manager, None, 900)
        .unwrap();
    let grants = owner.staff_snapshot();

    link_owner(&mut stranger, OWNER_SEED);
    stranger.restore_staff(grants).unwrap();
    // Теперь он Manager, а не владелец — ManageStaff запрещён.
    assert_eq!(stranger.staff_role(), Some(StaffRole::Manager));
    let attempt = stranger.grant_staff(&"ff".repeat(16), StaffRole::Viewer, None, 1_000);
    assert!(attempt.is_err(), "Manager не назначает сотрудников");
}
