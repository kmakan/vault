//! Vault Sfera — контакты: заявка → решение владельца (ADR-006 §4.1).
//!
//! Состояние отношения — `none → requested → contact | declined | blocked`.
//! Одобряет только устройство владельца: сервера, который сделал бы это за
//! него, нет. Здесь — чистые переходы; доставка конвертов живёт в
//! `social-delivery`.

use std::collections::{BTreeMap, BTreeSet};

use social_model::{post as signing, Author, Fingerprint};
use social_rights::{RelationState, Role, RoleOverrides};

/// Заявка в контакты. `fp` заявителя извлекается из подписанного ключа, а не
/// из email (email — лишь подсказка доставки).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ContactRequest {
    pub from: Fingerprint,
    pub to: Fingerprint,
    pub ts: u64,
    /// Nonce для дедупа повторной доставки.
    pub nonce: String,
    pub message: String,
    /// Адрес заявителя — подсказка доставки, не идентичность. Пусто — нет.
    #[serde(default)]
    pub address: String,
}

impl ContactRequest {
    pub fn new(
        from: Fingerprint,
        to: Fingerprint,
        ts: u64,
        nonce: impl Into<String>,
        message: impl Into<String>,
    ) -> Result<Self, ContactError> {
        if from.same(&to) {
            return Err(ContactError::SelfRequest);
        }
        Ok(Self {
            from,
            to,
            ts,
            nonce: nonce.into(),
            message: message.into(),
            address: String::new(),
        })
    }

    /// Приложить адрес доставки (цепочка вызовов, чтобы не ломать `new`).
    pub fn with_address(mut self, address: impl Into<String>) -> Self {
        self.address = address.into();
        self
    }
}

/// Принятый контакт: роль, точечные права, сферы и флаг истории.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ContactRecord {
    pub fp: Fingerprint,
    pub role: Role,
    #[serde(default)]
    pub overrides: RoleOverrides,
    #[serde(default)]
    pub spheres: Vec<String>,
    pub history_granted: bool,
    pub state: RelationState,
    /// Адрес доставки, известный от заявителя. Подсказка, не идентичность:
    /// конверты адресуются отпечатком, а адрес помогает, когда отпечаток
    /// не совпал (алиас, смена ящика).
    #[serde(default)]
    pub address: String,
}

impl ContactRecord {
    pub fn contact(
        fp: Fingerprint,
        role: Role,
        spheres: Vec<String>,
        history_granted: bool,
    ) -> Self {
        Self {
            fp,
            role,
            overrides: RoleOverrides::default(),
            spheres,
            history_granted,
            state: RelationState::Contact,
            address: String::new(),
        }
    }

    pub fn blocked(fp: Fingerprint) -> Self {
        Self {
            fp,
            role: Role::Restricted,
            overrides: RoleOverrides::default(),
            spheres: Vec::new(),
            history_granted: false,
            state: RelationState::Blocked,
            address: String::new(),
        }
    }
}

/// Действие владельца (или заявителя) над отношением.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContactAction {
    /// Новая заявка (повторная идемпотентна; у заблокированного игнорируется).
    Request,
    /// Владелец добавил: роль, сферы, показывать ли историю.
    Approve {
        role: Role,
        spheres: Vec<String>,
        history_granted: bool,
    },
    /// Владелец отклонил заявку.
    Reject,
    /// Владелец заблокировал (из любого состояния, идемпотентно).
    Block,
    /// Снять блокировку.
    Unblock,
    /// Удалить контакт или отменить заявку.
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContactError {
    SelfRequest,
    /// Одобрить/отклонить можно только существующую заявку.
    NoPendingRequest,
    /// Разблокировать можно только заблокированного.
    NotBlocked,
    /// Повторная заявка от уже принятого контакта.
    AlreadyContact,
    /// Менять роль можно только у принятого контакта.
    NotContact,
    /// Версия конверта заявки не та (ADR-008).
    BadVersion(u8),
    /// В заявке нет кода приглашения.
    InviteRequired,
    /// Отпечаток автора не совпал с `from`.
    FpMismatch,
    /// Подпись не прошла проверку.
    BadSignature,
    /// Заявка слишком старая или из будущего.
    StaleRequest,
    /// Приглашение неизвестно, отозвано или истекло.
    InviteRejected(String),
    /// Подпись/ключ не удалось собрать (некорректный seed).
    Sign(String),
}

/// Переход отношения. Чистая функция: то же решение на всех устройствах.
pub fn transition(
    state: RelationState,
    action: &ContactAction,
) -> Result<RelationState, ContactError> {
    use ContactAction::*;
    use RelationState::*;

    match (state, action) {
        // Заявка
        (None, Request) | (Declined, Request) => Ok(Requested),
        (Requested, Request) => Ok(Requested), // повторная доставка не плодит заявки
        (Blocked, Request) => Ok(Blocked),     // заявки заблокированного игнорируются
        (Contact, Request) => Err(ContactError::AlreadyContact),

        // Решение владельца
        (Requested, Approve { .. }) => Ok(Contact),
        (_, Approve { .. }) => Err(ContactError::NoPendingRequest),
        (Requested, Reject) => Ok(Declined),
        (_, Reject) => Err(ContactError::NoPendingRequest),

        // Блокировка и разблокировка
        (_, Block) => Ok(Blocked),
        (Blocked, Unblock) => Ok(None),
        (_, Unblock) => Err(ContactError::NotBlocked),

        // Удаление / отмена заявки
        (Contact, Remove) | (Requested, Remove) | (Declined, Remove) => Ok(None),
        (None, Remove) => Ok(None),
        // Снять блокировку удалением нельзя: сначала явный Unblock.
        (Blocked, Remove) => Err(ContactError::NotBlocked),
    }
}

/// Кто может отправлять заявки — настройка владельца (ADR-006 §4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestPolicy {
    LinkOnly,
    Everyone,
    Nobody,
}

pub fn can_send_request(policy: RequestPolicy, has_valid_invite: bool) -> bool {
    match policy {
        RequestPolicy::Everyone => true,
        RequestPolicy::LinkOnly => has_valid_invite,
        RequestPolicy::Nobody => false,
    }
}

/// Локальная книга контактов, ключ — канонический отпечаток.
#[derive(Clone, Debug, Default)]
pub struct ContactBook {
    records: BTreeMap<String, ContactRecord>,
    /// Уже обработанные nonce заявок и выдач: ключ `from|to|nonce`.
    /// ADR-006 §7.5: повторная доставка не создаёт второй контакт и не выдаёт
    /// ключ дважды. Без этого реестра повтор письма = повторная выдача.
    seen_nonces: BTreeSet<String>,
}

/// Итог приёма заявки. `Duplicate` — тот же `(from, to, nonce)` уже был.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestOutcome {
    Accepted,
    Duplicate,
}

fn nonce_key(from: &Fingerprint, to: &Fingerprint, nonce: &str) -> String {
    format!("{}|{}|{}", from.as_str(), to.as_str(), nonce)
}

impl ContactBook {
    pub fn new() -> Self {
        Self::default()
    }

    /// Принять заявку с дедупом по `(from, to, nonce)`.
    /// Повторная доставка того же письма — `Duplicate`, состояние не меняется.
    pub fn accept_request(
        &mut self,
        req: &ContactRequest,
    ) -> Result<RequestOutcome, ContactError> {
        let key = nonce_key(&req.from, &req.to, &req.nonce);
        if self.seen_nonces.contains(&key) {
            return Ok(RequestOutcome::Duplicate);
        }
        let current = self.state_of(&req.from);
        let next = transition(current, &ContactAction::Request)?;
        if next != current {
            let mut record = self
                .get(&req.from)
                .cloned()
                .unwrap_or_else(|| ContactRecord::contact(req.from.clone(), Role::Acquaintance, Vec::new(), false));
            record.state = next;
            // Адрес из заявки переносим в запись: иначе он теряется, и
            // доставить конверт этому контакту будет некуда.
            if !req.address.is_empty() {
                record.address = req.address.clone();
            }
            self.upsert(record);
        }
        self.seen_nonces.insert(key);
        Ok(RequestOutcome::Accepted)
    }

    /// Отметить nonce как обработанный (для выдач ключей/истории).
    /// `false` — уже был: повторную выдачу делать нельзя.
    pub fn mark_nonce(&mut self, from: &Fingerprint, to: &Fingerprint, nonce: &str) -> bool {
        self.seen_nonces.insert(nonce_key(from, to, nonce))
    }

    pub fn nonce_seen(&self, from: &Fingerprint, to: &Fingerprint, nonce: &str) -> bool {
        self.seen_nonces.contains(&nonce_key(from, to, nonce))
    }

    pub fn upsert(&mut self, record: ContactRecord) {
        self.records
            .insert(record.fp.as_str().to_string(), record);
    }

    /// Сменить роль принятого контакта. Состояние отношения, сферы, история и
    /// точечные `overrides` не трогаются — это отдельные решения владельца.
    pub fn set_role(&mut self, fp: &Fingerprint, role: Role) -> Result<(), ContactError> {
        let record = self
            .records
            .get_mut(fp.as_str())
            .ok_or(ContactError::NotContact)?;
        if record.state != RelationState::Contact {
            return Err(ContactError::NotContact);
        }
        record.role = role;
        Ok(())
    }

    pub fn get(&self, fp: &Fingerprint) -> Option<&ContactRecord> {
        self.records.get(fp.as_str())
    }

    pub fn state_of(&self, fp: &Fingerprint) -> RelationState {
        self.get(fp)
            .map(|r| r.state)
            .unwrap_or(RelationState::None)
    }

    /// Только принятые контакты — вход для `all_contacts` аудитории.
    pub fn contacts(&self) -> impl Iterator<Item = &ContactRecord> {
        self.records
            .values()
            .filter(|r| r.state == RelationState::Contact)
    }

    pub fn remove(&mut self, fp: &Fingerprint) -> Option<ContactRecord> {
        self.records.remove(fp.as_str())
    }
}

// ── Подписанная заявка (ADR-008) ─────────────────────────────────────────────
//
// Заявка в контакты — такой же подписанный конверт, как пост или событие
// заказа: подпись закрывает подмену `from`, а поле `invite` привязывает заявку
// к приглашению, которое принимающая сторона сама выдала (и может отозвать).

/// Домен подписи заявки. Отдельный от постов и заказов: подпись из одного
/// контекста нельзя переиспользовать в другом.
pub const CONTACT_REQUEST_DOMAIN: &[u8] = b"sfera-contact-request:v1\0";

/// Максимальный возраст заявки: старее — отказ. Иначе старое письмо можно
/// принести повторно уже после перевыпуска приглашения.
pub const CONTACT_REQUEST_MAX_AGE: u64 = 30 * 24 * 3600;

/// Допустимый уход времени вперёд (расхождение часов у сторон).
pub const CONTACT_REQUEST_FUTURE_SKEW: u64 = 10 * 60;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SignedContactRequest {
    pub v: u8,
    pub request: ContactRequest,
    /// Код приглашения, по которому отправлена заявка.
    pub invite: String,
    /// Отпечаток и публичный ключ заявителя: `fp` выводится из ключа.
    pub author: Author,
    /// Подпись канонического payload в домене `CONTACT_REQUEST_DOMAIN`.
    pub sig: String,
}

/// То, что реально подписывается. `author` сюда не входит: отпечаток выводится
/// из `pub_key`, и его включение в payload дало бы циклическую зависимость.
#[derive(serde::Serialize)]
struct RequestPayload<'a> {
    v: u8,
    request: &'a ContactRequest,
    invite: &'a str,
}

impl SignedContactRequest {
    pub const VERSION: u8 = 1;

    fn payload(&self) -> RequestPayload<'_> {
        RequestPayload {
            v: self.v,
            request: &self.request,
            invite: &self.invite,
        }
    }

    /// Собрать и подписать заявку. `seed_hex` — ключ заявителя; публичный ключ
    /// и отпечаток выводятся из него, а не принимаются на веру.
    pub fn new(
        request: ContactRequest,
        invite: impl Into<String>,
        seed_hex: &str,
    ) -> Result<Self, ContactError> {
        let invite = invite.into();
        if invite.trim().is_empty() {
            return Err(ContactError::InviteRequired);
        }
        let pub_key = signing::public_key_hex(seed_hex).map_err(ContactError::Sign)?;
        let author = Author::from_public_key_hex(&pub_key).map_err(ContactError::Sign)?;
        if !author.fp.same(&request.from) {
            return Err(ContactError::FpMismatch);
        }
        let unsigned = Self {
            v: Self::VERSION,
            request,
            invite,
            author,
            sig: String::new(),
        };
        let sig = signing::sign_with_domain(CONTACT_REQUEST_DOMAIN, seed_hex, &unsigned.payload())
            .map_err(ContactError::Sign)?;
        Ok(Self { sig, ..unsigned })
    }

    /// Проверить форму, подпись и свежесть. Книга приглашений здесь не нужна —
    /// это отдельный шаг `accept_signed_request`.
    pub fn verify(&self, now: u64) -> Result<(), ContactError> {
        if self.v != Self::VERSION {
            return Err(ContactError::BadVersion(self.v));
        }
        if self.invite.trim().is_empty() {
            return Err(ContactError::InviteRequired);
        }
        // Отпечаток автора обязан совпасть с `from`: чужое имя подписать нельзя.
        if !self.author.is(&self.request.from) {
            return Err(ContactError::FpMismatch);
        }
        if !signing::verify_with_domain(CONTACT_REQUEST_DOMAIN, &self.payload(), &self.author, &self.sig)
        {
            return Err(ContactError::BadSignature);
        }
        if self.request.ts > now.saturating_add(CONTACT_REQUEST_FUTURE_SKEW) {
            return Err(ContactError::StaleRequest);
        }
        if now.saturating_sub(self.request.ts) > CONTACT_REQUEST_MAX_AGE {
            return Err(ContactError::StaleRequest);
        }
        Ok(())
    }
}

impl ContactBook {
    /// Принять подписанную заявку: подпись + свежесть + приглашение + дедуп.
    /// Проверка приглашения приходит замыканием — книга приглашений живёт у
    /// вызывающей стороны, ядро остаётся без файлов и времени.
    pub fn accept_signed_request(
        &mut self,
        signed: &SignedContactRequest,
        now: u64,
        invite_ok: impl Fn(&str) -> Result<(), String>,
    ) -> Result<RequestOutcome, ContactError> {
        signed.verify(now)?;
        invite_ok(&signed.invite).map_err(ContactError::InviteRejected)?;
        self.accept_request(&signed.request)
    }
}

#[cfg(test)]
mod signed_request_tests {
    use super::*;
    use social_model::post::public_key_hex;

    const ME_SEED: &str = "1100000000000000000000000000000000000000000000000000000000000000";
    const PEER_SEED: &str = "2200000000000000000000000000000000000000000000000000000000000000";
    const NOW: u64 = 1_800_000_000;

    fn fp(seed: &str) -> Fingerprint {
        Author::from_public_key_hex(&public_key_hex(seed).unwrap())
            .unwrap()
            .fp
    }

    fn request(nonce: &str) -> ContactRequest {
        ContactRequest::new(fp(PEER_SEED), fp(ME_SEED), NOW, nonce, "привет")
            .unwrap()
            .with_address("peer@example.org")
    }

    fn invite_ok(code: &str) -> Result<(), String> {
        if code == "abc123" {
            Ok(())
        } else {
            Err("неизвестное приглашение".into())
        }
    }

    #[test]
    fn signed_request_roundtrip_accepts_contact() {
        let signed = SignedContactRequest::new(request("n1"), "abc123", PEER_SEED).unwrap();
        signed.verify(NOW).unwrap();
        let mut book = ContactBook::new();
        let outcome = book.accept_signed_request(&signed, NOW, invite_ok).unwrap();
        assert_eq!(outcome, RequestOutcome::Accepted);
        let rec = book.get(&fp(PEER_SEED)).unwrap();
        assert_eq!(rec.address, "peer@example.org");
    }

    #[test]
    fn tampered_request_breaks_signature() {
        let mut signed = SignedContactRequest::new(request("n2"), "abc123", PEER_SEED).unwrap();
        signed.request.message = "подменённый текст".into();
        assert_eq!(signed.verify(NOW), Err(ContactError::BadSignature));
    }

    #[test]
    fn signature_of_other_key_cannot_claim_foreign_fp() {
        // Подписываем СВОИМ ключом заявку, где from — чужой отпечаток.
        let mut forged = request("n3");
        forged.from = fp(ME_SEED);
        forged.to = fp(PEER_SEED);
        let err = SignedContactRequest::new(forged, "abc123", PEER_SEED).unwrap_err();
        assert_eq!(err, ContactError::FpMismatch);
    }

    #[test]
    fn empty_invite_is_rejected_at_creation_and_verification() {
        assert_eq!(
            SignedContactRequest::new(request("n4"), "   ", PEER_SEED).unwrap_err(),
            ContactError::InviteRequired
        );
        let mut signed = SignedContactRequest::new(request("n5"), "abc123", PEER_SEED).unwrap();
        signed.invite = String::new();
        assert_eq!(signed.verify(NOW), Err(ContactError::InviteRequired));
    }

    #[test]
    fn unknown_or_revoked_invite_blocks_acceptance() {
        let signed = SignedContactRequest::new(request("n6"), "revoked", PEER_SEED).unwrap();
        let mut book = ContactBook::new();
        assert!(matches!(
            book.accept_signed_request(&signed, NOW, invite_ok),
            Err(ContactError::InviteRejected(_))
        ));
        assert!(book.get(&fp(PEER_SEED)).is_none(), "контакт не должен появиться");
    }

    #[test]
    fn stale_and_future_requests_are_rejected() {
        let signed = SignedContactRequest::new(request("n7"), "abc123", PEER_SEED).unwrap();
        let too_late = NOW + CONTACT_REQUEST_MAX_AGE + 1;
        assert_eq!(signed.verify(too_late), Err(ContactError::StaleRequest));
        let too_early = NOW - CONTACT_REQUEST_FUTURE_SKEW - 1;
        assert_eq!(signed.verify(too_early), Err(ContactError::StaleRequest));
    }

    #[test]
    fn duplicate_delivery_is_idempotent() {
        let signed = SignedContactRequest::new(request("n8"), "abc123", PEER_SEED).unwrap();
        let mut book = ContactBook::new();
        assert_eq!(
            book.accept_signed_request(&signed, NOW, invite_ok).unwrap(),
            RequestOutcome::Accepted
        );
        assert_eq!(
            book.accept_signed_request(&signed, NOW, invite_ok).unwrap(),
            RequestOutcome::Duplicate
        );
    }

    #[test]
    fn bad_version_is_rejected() {
        let mut signed = SignedContactRequest::new(request("n9"), "abc123", PEER_SEED).unwrap();
        signed.v = 2;
        assert_eq!(signed.verify(NOW), Err(ContactError::BadVersion(2)));
    }
}
