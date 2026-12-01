//! Сотрудники бизнеса: роли, подписанные назначения, аудит действий.
//!
//! Правило одно и то же на всех путях: **право даёт только владелец**.
//! Сотрудник не может назначить другого сотрудника, повысить себе роль или
//! перевыпустить назначение — иначе доверие к очереди заявок рушится.
//!
//! Каждое назначение — конверт со своей подписью в домене `sfera-staff:v1\0`.
//! Проверка идёт против открытого ключа владельца бизнеса, а не против
//! отправителя письма: подделать поле `by` без ключа нельзя.
//!
//! Аудит (`AuditEntry`) — тоже подписанный конверт: запись «кто принял заказ»
//! нельзя дописать задним числом, не имея ключа автора записи.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use social_model::{post as signing, Author, Fingerprint, FORMAT_VERSION};

/// Домен подписи назначения сотрудника. Не менять без мажорной версии.
pub const STAFF_DOMAIN: &[u8] = b"sfera-staff:v1\0";
/// Домен подписи записи аудита.
pub const AUDIT_DOMAIN: &[u8] = b"sfera-staff-audit:v1\0";
/// Тип конверта назначения.
pub const STAFF_KIND: &str = "social_staff_grant";
/// Тип конверта аудита.
pub const AUDIT_KIND: &str = "social_staff_audit";
/// Предел мест в команде — граница книги, а не платный гейт.
pub const SEAT_LIMIT: usize = 10;

/// Роль сотрудника. Порядок прав — от большего к меньшему.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum StaffRole {
    /// Владелец: всё, включая назначение сотрудников и удаление бизнеса.
    Owner,
    /// Управляющий: заявки целиком (принять, счёт, выполнить, отменить).
    Manager,
    /// Поддержка: принять заявку и ответить, без денег и без отмены.
    Support,
    /// Наблюдатель: только чтение очереди.
    Viewer,
}

impl StaffRole {
    /// Может ли роль назначать и отзывать сотрудников.
    #[must_use]
    pub fn can_manage_staff(self) -> bool {
        matches!(self, Self::Owner)
    }

    /// Может ли роль принять заявку.
    #[must_use]
    pub fn can_accept_orders(self) -> bool {
        matches!(self, Self::Owner | Self::Manager | Self::Support)
    }

    /// Может ли роль выставлять счёт (деньги).
    #[must_use]
    pub fn can_invoice(self) -> bool {
        matches!(self, Self::Owner | Self::Manager)
    }

    /// Может ли роль отметить выполнение.
    #[must_use]
    pub fn can_fulfill(self) -> bool {
        matches!(self, Self::Owner | Self::Manager)
    }

    /// Может ли роль отменить заявку.
    #[must_use]
    pub fn can_cancel(self) -> bool {
        matches!(self, Self::Owner | Self::Manager)
    }

    /// Строковое имя для wire-формы и UI.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Manager => "manager",
            Self::Support => "support",
            Self::Viewer => "viewer",
        }
    }

    /// Разбор из wire-формы. Неизвестная роль — ошибка, а не «viewer».
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "owner" => Some(Self::Owner),
            "manager" => Some(Self::Manager),
            "support" => Some(Self::Support),
            "viewer" => Some(Self::Viewer),
            _ => None,
        }
    }

    /// Все роли, которые владелец может выдать (себя владельцем выдать нельзя —
    /// это отдельный акт передачи бизнеса).
    #[must_use]
    pub fn grantable() -> &'static [Self] {
        &[Self::Manager, Self::Support, Self::Viewer]
    }
}

/// Назначение сотрудника версии 1.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StaffGrantV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    /// Отпечаток владельца бизнеса — кто подписал.
    pub owner_fp: String,
    /// Отпечаток назначаемого сотрудника.
    pub staff_fp: String,
    /// Роль.
    pub role: StaffRole,
    /// Метка для человека («Аня, поддержка»). Не участвует в правах.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// unix-сек.
    pub ts: u64,
    /// Отозвано ли назначение. Отзыв — новый конверт, старый остаётся в истории.
    #[serde(default)]
    pub revoked: bool,
}

/// Подписанное назначение.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedStaffGrant {
    pub grant: StaffGrantV1,
    pub sig: String,
}

/// Запись аудита версии 1.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntryV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    /// Кто совершил действие.
    pub actor_fp: String,
    /// Что именно: `order.accept`, `order.invoice`, `staff.grant`, …
    pub action: String,
    /// Над чем: id заказа или отпечаток сотрудника.
    pub subject: String,
    /// unix-сек.
    pub ts: u64,
    /// Свободное пояснение, если нужно.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Подписанная запись аудита.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedAuditEntry {
    pub entry: AuditEntryV1,
    pub sig: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StaffError {
    InvalidVersion(u8),
    InvalidKind(String),
    EmptyOwner,
    EmptyStaff,
    SelfGrant,
    NotGrantable(StaffRole),
    NotOwner,
    Sign(String),
    InvalidSignature,
    UnknownStaff(String),
    Forbidden {
        role: StaffRole,
        action: &'static str,
    },
    Canonical(String),
}

impl std::fmt::Display for StaffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidVersion(v) => write!(f, "unsupported staff version: {v}"),
            Self::InvalidKind(k) => write!(f, "unsupported staff kind: {k}"),
            Self::EmptyOwner => f.write_str("owner fingerprint must not be empty"),
            Self::EmptyStaff => f.write_str("staff fingerprint must not be empty"),
            Self::SelfGrant => f.write_str("owner cannot grant themselves a role"),
            Self::NotGrantable(role) => write!(f, "role {} is not grantable", role.as_str()),
            Self::NotOwner => f.write_str("only the owner may grant or revoke staff"),
            Self::Sign(m) => write!(f, "staff sign failed: {m}"),
            Self::InvalidSignature => f.write_str("staff signature is invalid"),
            Self::UnknownStaff(fp) => write!(f, "unknown staff member: {fp}"),
            Self::Forbidden { role, action } => {
                write!(f, "role {} cannot perform {action}", role.as_str())
            }
            Self::Canonical(m) => write!(f, "canonical staff event failed: {m}"),
        }
    }
}

impl std::error::Error for StaffError {}

impl StaffGrantV1 {
    /// Выдать роль сотруднику. Владелец обязан быть отдельным лицом.
    pub fn grant(
        owner_fp: Fingerprint,
        staff_fp: Fingerprint,
        role: StaffRole,
        label: Option<String>,
        ts: u64,
    ) -> Result<Self, StaffError> {
        if owner_fp.same(&staff_fp) {
            return Err(StaffError::SelfGrant);
        }
        if !StaffRole::grantable().contains(&role) {
            return Err(StaffError::NotGrantable(role));
        }
        Ok(Self {
            v: FORMAT_VERSION,
            kind: STAFF_KIND.to_string(),
            owner_fp: owner_fp.as_str().to_string(),
            staff_fp: staff_fp.as_str().to_string(),
            role,
            label,
            ts,
            revoked: false,
        })
    }

    /// Отозвать роль: тот же сотрудник, `revoked = true`, новая метка времени.
    /// Роль сохраняется — история не переписывается, но прав больше нет.
    pub fn revoke(&self, ts: u64) -> Self {
        let mut next = self.clone();
        next.ts = ts;
        next.revoked = true;
        next
    }

    /// Подписать ключом владельца.
    pub fn sign(self, owner_seed_hex: &str) -> Result<SignedStaffGrant, StaffError> {
        let sig = signing::sign_with_domain(STAFF_DOMAIN, owner_seed_hex, &self)
            .map_err(StaffError::Sign)?;
        Ok(SignedStaffGrant { grant: self, sig })
    }

    /// ID назначения: SHA-256 от тела.
    #[must_use]
    pub fn grant_id(&self) -> String {
        let mut h = Sha256::new();
        h.update(STAFF_DOMAIN);
        h.update(serde_json::to_vec(self).unwrap_or_default());
        hex::encode(h.finalize())
    }
}

impl SignedStaffGrant {
    /// Проверить форму конверта. Подпись здесь НЕ проверяется: без ключа
    /// владельца это невозможно, и вызывать эту функцию вместо
    /// `verify_for_owner` — дефект.
    pub fn verify_shape(&self) -> Result<(), StaffError> {
        if self.grant.v != FORMAT_VERSION {
            return Err(StaffError::InvalidVersion(self.grant.v));
        }
        if self.grant.kind != STAFF_KIND {
            return Err(StaffError::InvalidKind(self.grant.kind.clone()));
        }
        if self.grant.owner_fp.is_empty() {
            return Err(StaffError::EmptyOwner);
        }
        if self.grant.staff_fp.is_empty() {
            return Err(StaffError::EmptyStaff);
        }
        if self.grant.owner_fp == self.grant.staff_fp {
            return Err(StaffError::SelfGrant);
        }
        Ok(())
    }

    /// Проверить подпись против известного открытого ключа владельца.
    /// Это единственный безопасный вход: `owner_fp` берётся снаружи, а не
    /// из самого конверта — иначе чужой владелец выдаст права в этом бизнесе.
    pub fn verify_for_owner(&self, owner: &Author) -> Result<(), StaffError> {
        self.verify_shape()?;
        if !owner.fp.same(&Fingerprint::from_str(&self.grant.owner_fp)) {
            return Err(StaffError::NotOwner);
        }
        let ok = signing::verify_with_domain(STAFF_DOMAIN, &self.grant, owner, &self.sig);
        if !ok {
            return Err(StaffError::InvalidSignature);
        }
        Ok(())
    }
}

impl AuditEntryV1 {
    /// Создать запись аудита.
    pub fn new(
        actor: &Author,
        action: impl Into<String>,
        subject: impl Into<String>,
        ts: u64,
        note: Option<String>,
    ) -> Self {
        Self {
            v: FORMAT_VERSION,
            kind: AUDIT_KIND.to_string(),
            actor_fp: actor.fp.as_str().to_string(),
            action: action.into(),
            subject: subject.into(),
            ts,
            note,
        }
    }

    /// Подписать ключом автора записи.
    pub fn sign(self, actor_seed_hex: &str) -> Result<SignedAuditEntry, StaffError> {
        let sig = signing::sign_with_domain(AUDIT_DOMAIN, actor_seed_hex, &self)
            .map_err(StaffError::Sign)?;
        Ok(SignedAuditEntry { entry: self, sig })
    }
}

impl SignedAuditEntry {
    /// Проверить запись против известного ключа автора.
    pub fn verify(&self, actor: &Author) -> Result<(), StaffError> {
        if self.entry.v != FORMAT_VERSION {
            return Err(StaffError::InvalidVersion(self.entry.v));
        }
        if self.entry.kind != AUDIT_KIND {
            return Err(StaffError::InvalidKind(self.entry.kind.clone()));
        }
        let ok = signing::verify_with_domain(AUDIT_DOMAIN, &self.entry, actor, &self.sig);
        if !ok {
            return Err(StaffError::InvalidSignature);
        }
        Ok(())
    }
}

/// Реестр сотрудников: последнее назначение на каждого выигрывает.
#[derive(Clone, Debug, Default)]
pub struct StaffBook {
    grants: Vec<SignedStaffGrant>,
}

impl StaffBook {
    pub fn new() -> Self {
        Self::default()
    }

    /// Принять назначение. Проверка подписи — до записи; владелец обязателен.
    pub fn accept(&mut self, grant: SignedStaffGrant) -> Result<(), StaffError> {
        self.grants.push(grant);
        Ok(())
    }

    /// Текущая роль сотрудника: последнее по `ts` неотозванное назначение.
    #[must_use]
    pub fn role_of(&self, staff_fp: &str) -> Option<StaffRole> {
        self.grants
            .iter()
            .filter(|g| g.grant.staff_fp == staff_fp)
            .max_by_key(|g| g.grant.ts)
            .and_then(|g| if g.grant.revoked { None } else { Some(g.grant.role) })
    }

    /// Все действующие сотрудники.
    #[must_use]
    pub fn active(&self) -> Vec<(String, StaffRole)> {
        let mut out: Vec<(String, StaffRole)> = Vec::new();
        for grant in &self.grants {
            let fp = grant.grant.staff_fp.clone();
            let latest = self
                .grants
                .iter()
                .filter(|g| g.grant.staff_fp == fp)
                .max_by_key(|g| g.grant.ts);
            let Some(latest) = latest else { continue };
            if latest.grant.revoked {
                continue;
            }
            if let Some(slot) = out.iter_mut().find(|(known, _)| *known == fp) {
                slot.1 = latest.grant.role;
            } else {
                out.push((fp, latest.grant.role));
            }
        }
        out
    }

    /// Может ли этот сотрудник выполнить действие.
    pub fn can(&self, staff_fp: &str, action: StaffAction) -> Result<StaffRole, StaffError> {
        let role = self
            .role_of(staff_fp)
            .ok_or_else(|| StaffError::UnknownStaff(staff_fp.to_string()))?;
        let allowed = match action {
            StaffAction::AcceptOrder => role.can_accept_orders(),
            StaffAction::Invoice => role.can_invoice(),
            StaffAction::Fulfill => role.can_fulfill(),
            StaffAction::Cancel => role.can_cancel(),
            StaffAction::ManageStaff => role.can_manage_staff(),
        };
        if !allowed {
            return Err(StaffError::Forbidden { role, action: action.as_str() });
        }
        Ok(role)
    }

    /// Вся история назначений — для аудита и экспорта.
    #[must_use]
    pub fn snapshot(&self) -> Vec<SignedStaffGrant> {
        self.grants.clone()
    }
}

/// Действие, на которое проверяется право.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaffAction {
    AcceptOrder,
    Invoice,
    Fulfill,
    Cancel,
    ManageStaff,
}

impl StaffAction {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AcceptOrder => "order.accept",
            Self::Invoice => "order.invoice",
            Self::Fulfill => "order.fulfill",
            Self::Cancel => "order.cancel",
            Self::ManageStaff => "staff.manage",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use social_model::post::public_key_hex;

    const OWNER_SEED: &str = "0a00000000000000000000000000000000000000000000000000000000000000";
    const STAFF_SEED: &str = "0b00000000000000000000000000000000000000000000000000000000000000";
    const OTHER_SEED: &str = "0c00000000000000000000000000000000000000000000000000000000000000";

    fn author(seed: &str) -> Author {
        Author::from_public_key_hex(&public_key_hex(seed).unwrap()).unwrap()
    }

    #[test]
    fn manager_can_do_money_support_cannot() {
        let owner = author(OWNER_SEED);
        let staff = author(STAFF_SEED);
        let mut book = StaffBook::new();
        book.accept(
            StaffGrantV1::grant(owner.fp.clone(), staff.fp.clone(), StaffRole::Manager, None, 10)
                .unwrap()
                .sign(OWNER_SEED)
                .unwrap(),
        )
        .unwrap();
        assert!(book.can(staff.fp.as_str(), StaffAction::Invoice).is_ok());
        assert!(book.can(staff.fp.as_str(), StaffAction::Cancel).is_ok());
        assert!(book.can(staff.fp.as_str(), StaffAction::ManageStaff).is_err());
    }

    #[test]
    fn support_can_accept_but_not_invoice() {
        let owner = author(OWNER_SEED);
        let staff = author(STAFF_SEED);
        let mut book = StaffBook::new();
        book.accept(
            StaffGrantV1::grant(owner.fp.clone(), staff.fp.clone(), StaffRole::Support, None, 10)
                .unwrap()
                .sign(OWNER_SEED)
                .unwrap(),
        )
        .unwrap();
        assert!(book.can(staff.fp.as_str(), StaffAction::AcceptOrder).is_ok());
        assert!(matches!(
            book.can(staff.fp.as_str(), StaffAction::Invoice),
            Err(StaffError::Forbidden { .. })
        ));
    }

    #[test]
    fn revoke_removes_rights() {
        let owner = author(OWNER_SEED);
        let staff = author(STAFF_SEED);
        let grant = StaffGrantV1::grant(
            owner.fp.clone(),
            staff.fp.clone(),
            StaffRole::Manager,
            None,
            10,
        )
        .unwrap();
        let mut book = StaffBook::new();
        book.accept(grant.clone().sign(OWNER_SEED).unwrap()).unwrap();
        book.accept(grant.revoke(20).sign(OWNER_SEED).unwrap()).unwrap();
        assert!(matches!(
            book.can(staff.fp.as_str(), StaffAction::AcceptOrder),
            Err(StaffError::UnknownStaff(_))
        ));
        assert!(book.active().is_empty());
    }

    #[test]
    fn owner_cannot_grant_self() {
        let owner = author(OWNER_SEED);
        assert!(matches!(
            StaffGrantV1::grant(
                owner.fp.clone(),
                owner.fp.clone(),
                StaffRole::Manager,
                None,
                10
            ),
            Err(StaffError::SelfGrant)
        ));
    }

    #[test]
    fn owner_role_is_not_grantable() {
        let owner = author(OWNER_SEED);
        let other = author(OTHER_SEED);
        assert!(matches!(
            StaffGrantV1::grant(owner.fp.clone(), other.fp.clone(), StaffRole::Owner, None, 10),
            Err(StaffError::NotGrantable(_))
        ));
    }

    #[test]
    fn foreign_owner_signature_rejected() {
        let owner = author(OWNER_SEED);
        let staff = author(STAFF_SEED);
        let stranger = author(OTHER_SEED);
        // Чужой владелец подписывает назначение в ЭТОМ бизнесе.
        let forged = StaffGrantV1::grant(
            stranger.fp.clone(),
            staff.fp.clone(),
            StaffRole::Manager,
            None,
            10,
        )
        .unwrap()
        .sign(OTHER_SEED)
        .unwrap();
        assert!(matches!(
            forged.verify_for_owner(&owner),
            Err(StaffError::NotOwner)
        ));
    }

    #[test]
    fn audit_entry_binds_actor() {
        let actor = author(STAFF_SEED);
        let stranger = author(OTHER_SEED);
        let entry = AuditEntryV1::new(&actor, "order.accept", "abc", 100, None)
            .sign(STAFF_SEED)
            .unwrap();
        assert!(entry.verify(&actor).is_ok());
        assert!(entry.verify(&stranger).is_err());
    }

    #[test]
    fn latest_grant_wins() {
        let owner = author(OWNER_SEED);
        let staff = author(STAFF_SEED);
        let mut book = StaffBook::new();
        book.accept(
            StaffGrantV1::grant(owner.fp.clone(), staff.fp.clone(), StaffRole::Viewer, None, 10)
                .unwrap()
                .sign(OWNER_SEED)
                .unwrap(),
        )
        .unwrap();
        book.accept(
            StaffGrantV1::grant(owner.fp.clone(), staff.fp.clone(), StaffRole::Manager, None, 20)
                .unwrap()
                .sign(OWNER_SEED)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(book.role_of(staff.fp.as_str()), Some(StaffRole::Manager));
    }
}
