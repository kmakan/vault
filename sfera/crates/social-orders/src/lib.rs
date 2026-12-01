//! Заявки, заказы, брони и CRM-lite: подписанные конверты, не чат.
//!
//! Каждое событие — конверт со своей подписью в домене `sfera-order:v1\0`:
//! `OrderRequest` → `OrderAccepted` → `Invoice` → `PaymentProof` →
//! `Fulfilled`/`Cancelled`. Подпись каждой стороны: клиент подписывает
//! request и payment, продавец — accepted/invoice/fulfilled.
//!
//! Статус заказа нельзя подменить без ключа: `verify_transition` проверяет
//! подпись автора перехода против известного открытого ключа стороны.
//!
//! Брони: `slot_start`/`slot_end` (unix-сек), проверка пересечения интервалов
//! — `slots_overlap`.
//!
//! CRM-lite: очередь заявок с метками (`labels`), автоответ (`auto_reply`),
//! аудит блоков репозитория — сам репозиторий `social-repo` не дублируется,
//! здесь только ссылка `block_id` на последнее событие заказа.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use social_model::{post as signing, Author, FORMAT_VERSION};

/// Домен подписи события заказа. Не менять без мажорной версии.
pub const ORDER_DOMAIN: &[u8] = b"sfera-order:v1\0";
/// Тип конверта заказа.
pub const ORDER_KIND: &str = "social_order";

/// Статус заказа в жизненном цикле.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrderStatus {
    Requested,
    Accepted,
    Invoiced,
    Paid,
    Fulfilled,
    Cancelled,
}

/// Элемент заказа: ссылка на SKU из каталога.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderItem {
    pub sku: String,
    pub quantity: u32,
}

/// Интервал брони.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeSlot {
    pub start: u64,
    pub end: u64,
}

impl TimeSlot {
    /// Пересекаются ли два интервала.
    #[must_use]
    pub fn overlaps(&self, other: &TimeSlot) -> bool {
        self.start < other.end && other.start < self.end
    }

    /// Длительность в секундах.
    #[must_use]
    pub fn duration(&self) -> u64 {
        self.end.saturating_sub(self.start)
    }
}

/// Событие заказа версии 1.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderEventV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    /// ID заказа: SHA-256 от первого события `OrderRequest`.
    pub order_id: String,
    /// Автор события (клиент или продавец).
    pub author: Author,
    /// unix-сек.
    pub ts: u64,
    /// Новый статус.
    pub status: OrderStatus,
    /// Элементы заказа (только в Request/Accepted/Invoice).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<OrderItem>,
    /// Сумма в копейках (только в Invoice/PaymentProof).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount_kopecks: Option<u64>,
    /// Бронь (только в Request).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<TimeSlot>,
    /// Текстовый комментарий (опционально).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Метки CRM (только в Accepted).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// Автоответ (только в Accepted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_reply: Option<String>,
    /// Ссылка на предыдущее событие в цепочке (hash предыдущего конверта).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_event_id: Option<String>,
    /// Кому адресована заявка. Есть только у `OrderRequest`: остальные события
    /// цепочки адресованы автору предыдущего, и выдумывать поле в них незачем.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<social_model::Fingerprint>,
}

/// Подписанное событие заказа.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedOrderEvent {
    pub event: OrderEventV1,
    pub sig: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OrderError {
    InvalidVersion(u8),
    InvalidKind(String),
    EmptyOrderId,
    EmptyItems,
    ZeroAmount,
    BadSlot,
    BadAuthor(String),
    Sign(String),
    InvalidSignature,
    InvalidTransition {
        from: OrderStatus,
        to: OrderStatus,
    },
    /// Событие ссылается на предшественника, которого у получателя нет:
    /// лечится догрузкой истории, а не повторной отправкой.
    TooManyItems(usize),
    NoteTooLong(usize),
    TooManyLabels(usize),
    LabelTooLong(usize),
    /// Событие-предшественник из другого заказа: конверт склеен из чужого.
    WrongChainOrder,
    /// Хвост длиннее предела: один конверт не должен требовать тысяч проверок.
    ChainTooLong(usize),
    MissingPredecessor { expected: String },
    /// Две разные ветки от одного предшественника: цепочка разошлась,
    /// и выбор «правильной» — не дело получателя.
    Fork { prev: String },
    Canonical(String),
}

impl std::fmt::Display for OrderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidVersion(v) => write!(f, "unsupported order event version: {v}"),
            Self::InvalidKind(k) => write!(f, "unsupported order event type: {k}"),
            Self::EmptyOrderId => f.write_str("order_id must not be empty"),
            Self::EmptyItems => f.write_str("order items must not be empty"),
            Self::ZeroAmount => f.write_str("amount must be > 0"),
            Self::BadSlot => f.write_str("slot start must be before end"),
            Self::BadAuthor(m) => write!(f, "bad author key: {m}"),
            Self::Sign(m) => write!(f, "sign failed: {m}"),
            Self::InvalidSignature => f.write_str("order event signature is invalid"),
            Self::TooManyItems(n) => write!(f, "order has {n} items, limit {MAX_ITEMS}"),
            Self::NoteTooLong(n) => write!(f, "order note is {n} chars, limit {MAX_NOTE_CHARS}"),
            Self::TooManyLabels(n) => write!(f, "order has {n} labels, limit {MAX_LABELS}"),
            Self::LabelTooLong(n) => write!(f, "order label is {n} chars, limit {MAX_LABEL_CHARS}"),
            Self::WrongChainOrder => f.write_str("order chain: event from another order"),
            Self::ChainTooLong(n) => write!(f, "order chain has {n} events, limit {MAX_CHAIN_EVENTS}"),
            Self::MissingPredecessor { expected } => {
                write!(f, "order chain: unknown predecessor {expected}")
            }
            Self::Fork { prev } => write!(f, "order chain: fork after {prev}"),
            Self::InvalidTransition { from, to } => {
                write!(f, "invalid order transition: {from:?} → {to:?}")
            }
            Self::Canonical(m) => write!(f, "canonical order event failed: {m}"),
        }
    }
}

impl std::error::Error for OrderError {}

impl OrderEventV1 {
    /// Создать `OrderRequest` — первое событие заказа.
    pub fn request(
        author: Author,
        to: Option<social_model::Fingerprint>,
        ts: u64,
        items: Vec<OrderItem>,
        slot: Option<TimeSlot>,
        note: Option<String>,
    ) -> Result<Self, OrderError> {
        if items.is_empty() {
            return Err(OrderError::EmptyItems);
        }
        if let Some(s) = slot {
            if s.start >= s.end {
                return Err(OrderError::BadSlot);
            }
        }
        let order_id = Self::compute_order_id(&author, ts, &items);
        Ok(Self {
            v: FORMAT_VERSION,
            kind: ORDER_KIND.to_string(),
            order_id,
            author,
            ts,
            status: OrderStatus::Requested,
            items,
            amount_kopecks: None,
            slot,
            note,
            labels: Vec::new(),
            auto_reply: None,
            prev_event_id: None,
            to,
        })
    }

    /// Создать `OrderAccepted` — продавец подтверждает.
    pub fn accept(
        author: Author,
        order_id: String,
        ts: u64,
        labels: Vec<String>,
        auto_reply: Option<String>,
        prev_event_id: String,
    ) -> Result<Self, OrderError> {
        if order_id.is_empty() {
            return Err(OrderError::EmptyOrderId);
        }
        Ok(Self {
            v: FORMAT_VERSION,
            kind: ORDER_KIND.to_string(),
            order_id,
            author,
            ts,
            status: OrderStatus::Accepted,
            items: Vec::new(),
            amount_kopecks: None,
            slot: None,
            note: None,
            labels,
            auto_reply,
            prev_event_id: Some(prev_event_id),
            to: None,
        })
    }

    /// Создать `Invoice` — продавец выставляет счёт.
    pub fn invoice(
        author: Author,
        order_id: String,
        ts: u64,
        amount_kopecks: u64,
        items: Vec<OrderItem>,
        prev_event_id: String,
    ) -> Result<Self, OrderError> {
        if amount_kopecks == 0 {
            return Err(OrderError::ZeroAmount);
        }
        Ok(Self {
            v: FORMAT_VERSION,
            kind: ORDER_KIND.to_string(),
            order_id,
            author,
            ts,
            status: OrderStatus::Invoiced,
            items,
            amount_kopecks: Some(amount_kopecks),
            slot: None,
            note: None,
            labels: Vec::new(),
            auto_reply: None,
            prev_event_id: Some(prev_event_id),
            to: None,
        })
    }

    /// Создать `PaymentProof` — клиент оплатил.
    pub fn payment(
        author: Author,
        order_id: String,
        ts: u64,
        amount_kopecks: u64,
        prev_event_id: String,
    ) -> Result<Self, OrderError> {
        if amount_kopecks == 0 {
            return Err(OrderError::ZeroAmount);
        }
        Ok(Self {
            v: FORMAT_VERSION,
            kind: ORDER_KIND.to_string(),
            order_id,
            author,
            ts,
            status: OrderStatus::Paid,
            items: Vec::new(),
            amount_kopecks: Some(amount_kopecks),
            slot: None,
            note: None,
            labels: Vec::new(),
            auto_reply: None,
            prev_event_id: Some(prev_event_id),
            to: None,
        })
    }

    /// Создать `Fulfilled` — продавец выполнил.
    pub fn fulfilled(
        author: Author,
        order_id: String,
        ts: u64,
        prev_event_id: String,
    ) -> Result<Self, OrderError> {
        Ok(Self {
            v: FORMAT_VERSION,
            kind: ORDER_KIND.to_string(),
            order_id,
            author,
            ts,
            status: OrderStatus::Fulfilled,
            items: Vec::new(),
            amount_kopecks: None,
            slot: None,
            note: None,
            labels: Vec::new(),
            auto_reply: None,
            prev_event_id: Some(prev_event_id),
            to: None,
        })
    }

    /// Создать `Cancelled` — любая сторона отменила.
    pub fn cancelled(
        author: Author,
        order_id: String,
        ts: u64,
        note: Option<String>,
        prev_event_id: String,
    ) -> Result<Self, OrderError> {
        Ok(Self {
            v: FORMAT_VERSION,
            kind: ORDER_KIND.to_string(),
            order_id,
            author,
            ts,
            status: OrderStatus::Cancelled,
            items: Vec::new(),
            amount_kopecks: None,
            slot: None,
            note,
            labels: Vec::new(),
            auto_reply: None,
            prev_event_id: Some(prev_event_id),
            to: None,
        })
    }

    /// ID заказа: SHA-256 от автора, времени и элементов.
    fn compute_order_id(author: &Author, ts: u64, items: &[OrderItem]) -> String {
        let mut h = Sha256::new();
        h.update(ORDER_DOMAIN);
        h.update(author.pub_key.as_bytes());
        h.update(ts.to_le_bytes());
        for item in items {
            h.update(item.sku.as_bytes());
            h.update(item.quantity.to_le_bytes());
        }
        hex::encode(h.finalize())
    }

    /// Подписать событие ключом автора.
    pub fn sign(self, seed_hex: &str) -> Result<SignedOrderEvent, OrderError> {
        let sig = signing::sign_with_domain(ORDER_DOMAIN, seed_hex, &self)
            .map_err(OrderError::Sign)?;
        Ok(SignedOrderEvent { event: self, sig })
    }

    /// ID события: SHA-256 от канонической формы.
    pub fn event_id(&self) -> String {
        let mut h = Sha256::new();
        h.update(ORDER_DOMAIN);
        h.update(serde_json::to_vec(self).unwrap_or_default());
        hex::encode(h.finalize())
    }
}

impl SignedOrderEvent {
    /// Проверить подпись и форму.
    pub fn verify(&self) -> Result<(), OrderError> {
        if self.event.v != FORMAT_VERSION {
            return Err(OrderError::InvalidVersion(self.event.v));
        }
        if self.event.kind != ORDER_KIND {
            return Err(OrderError::InvalidKind(self.event.kind.clone()));
        }
        if self.event.order_id.is_empty() {
            return Err(OrderError::EmptyOrderId);
        }
        if self.event.author.pub_key.len() != 64
            || !self.event.author.pub_key.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(OrderError::BadAuthor(self.event.author.pub_key.clone()));
        }
        // Пределы проверяем ДО подписи: дешёвая проверка отсекает раздутые
        // события, не тратя время на верификацию.
        if self.event.items.len() > MAX_ITEMS {
            return Err(OrderError::TooManyItems(self.event.items.len()));
        }
        if let Some(note) = self.event.note.as_deref() {
            if note.chars().count() > MAX_NOTE_CHARS {
                return Err(OrderError::NoteTooLong(note.chars().count()));
            }
        }
        if self.event.labels.len() > MAX_LABELS {
            return Err(OrderError::TooManyLabels(self.event.labels.len()));
        }
        for label in &self.event.labels {
            if label.chars().count() > MAX_LABEL_CHARS {
                return Err(OrderError::LabelTooLong(label.chars().count()));
            }
        }
        let ok = signing::verify_with_domain(ORDER_DOMAIN, &self.event, &self.event.author, &self.sig);
        if !ok {
            return Err(OrderError::InvalidSignature);
        }
        Ok(())
    }

    /// ID этого события.
    pub fn id(&self) -> String {
        self.event.event_id()
    }
}

/// Сколько событий хвоста кладём в конверт. Получатель, пропустивший
/// несколько событий (был офлайн), иначе упрётся в `unknown predecessor` и
/// заказ для него замрёт, хотя всё уже отправлено.
pub const CHAIN_TAIL_LIMIT: usize = 8;

/// Пределы содержимого события. Они существуют не для красоты: событие
/// приходит от второй стороны, и без пределов один конверт раздувает снимок,
/// очередь и память принимающего устройства.
pub const MAX_ITEMS: usize = 100;
pub const MAX_NOTE_CHARS: usize = 2_000;
pub const MAX_LABELS: usize = 20;
pub const MAX_LABEL_CHARS: usize = 64;
/// Сколько событий одного заказа держим в памяти.
pub const MAX_HISTORY_PER_ORDER: usize = 64;
/// Версия формата конверта: неизвестную не угадываем, а отвергаем.
pub const ENVELOPE_VERSION: u8 = 1;
/// Сколько событий согласны принять в хвосте. Подписывать и проверять
/// тысячу событий из одного письма — работа по чужой указке.
pub const MAX_CHAIN_EVENTS: usize = 32;

/// Конверт заказа: само событие плюс хвост цепочки, чтобы получатель мог
/// дошить пропущенное, не запрашивая историю отдельным каналом.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrderEnvelope {
    pub v: u8,
    pub event: SignedOrderEvent,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chain: Vec<SignedOrderEvent>,
    /// Квитанция провайдера к событию `Paid`. Без неё покупатель просил
    /// продавца поверить на слово: в событии была только строка provider_ref.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<social_receipt::SignedPaymentReceipt>,
    /// Квитанция возврата к событию отмены оплаченного заказа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refund: Option<social_receipt::SignedRefundReceipt>,
    /// Грант сотрудника, если статус двигает не сам продавец, а его команда.
    /// Без гранта вторая сторона видела бы событие от незнакомого ключа и не
    /// могла бы отличить сотрудника от подделки.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_grant: Option<social_staff::SignedStaffGrant>,
}

impl OrderEnvelope {
    /// Конверт с одним событием: остальное добавляется по мере надобности.
    #[must_use]
    pub fn new(event: SignedOrderEvent) -> Self {
        Self {
            v: ENVELOPE_VERSION,
            event,
            chain: Vec::new(),
            receipt: None,
            refund: None,
            actor_grant: None,
        }
    }

    /// Хвост цепочки (последние `limit` предшественников).
    #[must_use]
    pub fn with_chain(mut self, chain: &[SignedOrderEvent], limit: usize) -> Self {
        let start = chain.len().saturating_sub(limit);
        self.chain = chain[start..].to_vec();
        self
    }

    #[must_use]
    pub fn with_receipt(mut self, receipt: Option<social_receipt::SignedPaymentReceipt>) -> Self {
        self.receipt = receipt;
        self
    }

    #[must_use]
    pub fn with_refund(mut self, refund: Option<social_receipt::SignedRefundReceipt>) -> Self {
        self.refund = refund;
        self
    }

    #[must_use]
    pub fn with_grant(mut self, grant: Option<social_staff::SignedStaffGrant>) -> Self {
        self.actor_grant = grant;
        self
    }

    pub fn to_json(&self) -> Result<String, OrderError> {
        serde_json::to_string(self).map_err(|e| OrderError::Canonical(e.to_string()))
    }
}

/// Разобранный конверт: всё, что пришло, в одном значении.
#[derive(Clone, Debug)]
pub struct ParsedOrderWire {
    pub chain: Vec<SignedOrderEvent>,
    pub event: SignedOrderEvent,
    pub receipt: Option<social_receipt::SignedPaymentReceipt>,
    pub refund: Option<social_receipt::SignedRefundReceipt>,
    pub actor_grant: Option<social_staff::SignedStaffGrant>,
}

/// Разобрать конверт в любом из двух видов: с хвостом цепочки и старый
/// (голое событие). Обе формы проверяются по подписи до возврата.
pub fn parse_wire_json(plaintext: &str) -> Result<ParsedOrderWire, OrderError> {
    if let Ok(envelope) = serde_json::from_str::<OrderEnvelope>(plaintext) {
        if envelope.v != ENVELOPE_VERSION {
            return Err(OrderError::InvalidVersion(envelope.v));
        }
        if envelope.chain.len() > MAX_CHAIN_EVENTS {
            return Err(OrderError::ChainTooLong(envelope.chain.len()));
        }
        for event in &envelope.chain {
            event.verify()?;
            // Конверт не имеет права «подарить» события другого заказа.
            if event.event.order_id != envelope.event.event.order_id {
                return Err(OrderError::WrongChainOrder);
            }
        }
        envelope.event.verify()?;
        // Подпись провайдера и грант здесь не проверяются: доверенные ключи
        // знает приложение, а не формат конверта.
        return Ok(ParsedOrderWire {
            chain: envelope.chain,
            event: envelope.event,
            receipt: envelope.receipt,
            refund: envelope.refund,
            actor_grant: envelope.actor_grant,
        });
    }
    let event = parse_envelope_json(plaintext)?;
    Ok(ParsedOrderWire {
        chain: Vec::new(),
        event,
        receipt: None,
        refund: None,
        actor_grant: None,
    })
}

/// Разобрать конверт заказа и проверить его до доменного приёма.
///
/// Нужен общему inbox: без него событие заказа пытались бы принять как
/// профиль и теряли бы с понятной ошибкой «это не профиль».
pub fn parse_envelope_json(plaintext: &str) -> Result<SignedOrderEvent, OrderError> {
    let signed: SignedOrderEvent =
        serde_json::from_str(plaintext).map_err(|e| OrderError::Canonical(e.to_string()))?;
    signed.verify()?;
    Ok(signed)
}

/// Проверить допустимость перехода статуса.
#[must_use]
pub fn valid_transition(from: OrderStatus, to: OrderStatus) -> bool {
    matches!(
        (from, to),
        (OrderStatus::Requested, OrderStatus::Accepted)
            | (OrderStatus::Requested, OrderStatus::Cancelled)
            | (OrderStatus::Accepted, OrderStatus::Invoiced)
            | (OrderStatus::Accepted, OrderStatus::Cancelled)
            | (OrderStatus::Invoiced, OrderStatus::Paid)
            | (OrderStatus::Invoiced, OrderStatus::Cancelled)
            | (OrderStatus::Paid, OrderStatus::Fulfilled)
            | (OrderStatus::Paid, OrderStatus::Cancelled)
    )
}

/// Проверить переход: подпись + допустимость.
pub fn verify_transition(
    prev: &SignedOrderEvent,
    next: &SignedOrderEvent,
) -> Result<(), OrderError> {
    prev.verify()?;
    next.verify()?;
    if !valid_transition(prev.event.status, next.event.status) {
        return Err(OrderError::InvalidTransition {
            from: prev.event.status,
            to: next.event.status,
        });
    }
    if next.event.prev_event_id.as_deref() != Some(prev.id().as_str()) {
        return Err(OrderError::Canonical("prev_event_id does not match previous event".into()));
    }
    Ok(())
}

/// Очередь заявок CRM: фильтр по меткам и статусу.
#[derive(Clone, Debug, Default)]
pub struct OrderQueue {
    events: Vec<SignedOrderEvent>,
}

impl OrderQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Добавить событие в очередь.
    pub fn push(&mut self, event: SignedOrderEvent) {
        self.events.push(event);
    }

    /// События одного заказа в порядке принятия.
    #[must_use]
    pub fn chain(&self, order_id: &str) -> Vec<&SignedOrderEvent> {
        self.events
            .iter()
            .filter(|event| event.event.order_id == order_id)
            .collect()
    }

    /// Есть ли такое событие в очереди (по id).
    #[must_use]
    pub fn knows(&self, event_id: &str) -> bool {
        self.events.iter().any(|event| event.id() == event_id)
    }

    /// Есть ли уже событие этого заказа, ссылающееся на `prev`.
    #[must_use]
    pub fn has_child_of(&self, order_id: &str, prev: &str) -> bool {
        self.events.iter().any(|event| {
            event.event.order_id == order_id
                && event.event.prev_event_id.as_deref() == Some(prev)
        })
    }

    /// Заявки по метке.
    pub fn by_label(&self, label: &str) -> Vec<&SignedOrderEvent> {
        self.events
            .iter()
            .filter(|e| e.event.labels.iter().any(|l| l == label))
            .collect()
    }

    /// Заявки по статусу.
    pub fn by_status(&self, status: OrderStatus) -> Vec<&SignedOrderEvent> {
        self.events.iter().filter(|e| e.event.status == status).collect()
    }

    /// Последнее событие заказа.
    pub fn latest(&self, order_id: &str) -> Option<&SignedOrderEvent> {
        self.events
            .iter()
            .rev()
            .find(|e| e.event.order_id == order_id)
    }

    /// Все события заказа в хронологическом порядке.
    pub fn history(&self, order_id: &str) -> Vec<&SignedOrderEvent> {
        self.events.iter().filter(|e| e.event.order_id == order_id).collect()
    }

    /// Все события для snapshot.
    pub fn snapshot(&self) -> Vec<SignedOrderEvent> {
        self.events.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use social_model::post::public_key_hex;

    const CLIENT_SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";
    const SELLER_SEED: &str = "0200000000000000000000000000000000000000000000000000000000000000";

    fn author(seed: &str) -> Author {
        Author::from_public_key_hex(&public_key_hex(seed).unwrap()).unwrap()
    }

    fn items() -> Vec<OrderItem> {
        vec![OrderItem { sku: "coffee-1".into(), quantity: 2 }]
    }

    fn fp(seed: &str) -> social_model::Fingerprint {
        social_model::Fingerprint::from_public_key_hex(&public_key_hex(seed).unwrap()).unwrap()
    }

    /// Адресат заявки — часть подписанного тела. Иначе релей или получатель
    /// могли бы перенаправить заказ другому, оставив подпись валидной.
    #[test]
    fn request_addressee_is_signed() {
        let signed = OrderEventV1::request(
            author(CLIENT_SEED),
            Some(fp(SELLER_SEED)),
            1_000,
            items(),
            None,
            None,
        )
        .unwrap()
        .sign(CLIENT_SEED)
        .unwrap();
        signed.verify().unwrap();

        let mut retargeted = signed.clone();
        retargeted.event.to = Some(fp(SELLER_SEED));
        assert!(retargeted.verify().is_ok(), "тот же адресат — подпись цела");

        let mut swapped = signed;
        swapped.event.to = None;
        assert!(
            swapped.verify().is_err(),
            "убрать адресата без ключа нельзя — он входит в подпись"
        );
    }

    #[test]
    fn order_lifecycle() {
        let request = OrderEventV1::request(author(CLIENT_SEED), None, 1_000, items(), None, None)
            .unwrap()
            .sign(CLIENT_SEED)
            .unwrap();
        let accepted = OrderEventV1::accept(
            author(SELLER_SEED),
            request.event.order_id.clone(),
            1_100,
            vec!["new".into()],
            Some("Спасибо!".into()),
            request.id(),
        )
        .unwrap()
        .sign(SELLER_SEED)
        .unwrap();
        let invoice = OrderEventV1::invoice(
            author(SELLER_SEED),
            request.event.order_id.clone(),
            1_200,
            59_800,
            items(),
            accepted.id(),
        )
        .unwrap()
        .sign(SELLER_SEED)
        .unwrap();
        let payment = OrderEventV1::payment(
            author(CLIENT_SEED),
            request.event.order_id.clone(),
            1_300,
            59_800,
            invoice.id(),
        )
        .unwrap()
        .sign(CLIENT_SEED)
        .unwrap();
        let fulfilled = OrderEventV1::fulfilled(
            author(SELLER_SEED),
            request.event.order_id.clone(),
            1_400,
            payment.id(),
        )
        .unwrap()
        .sign(SELLER_SEED)
        .unwrap();

        verify_transition(&request, &accepted).unwrap();
        verify_transition(&accepted, &invoice).unwrap();
        verify_transition(&invoice, &payment).unwrap();
        verify_transition(&payment, &fulfilled).unwrap();
    }

    #[test]
    fn invalid_transition_rejected() {
        let request = OrderEventV1::request(author(CLIENT_SEED), None, 1_000, items(), None, None)
            .unwrap()
            .sign(CLIENT_SEED)
            .unwrap();
        let payment = OrderEventV1::payment(
            author(CLIENT_SEED),
            request.event.order_id.clone(),
            1_100,
            59_800,
            request.id(),
        )
        .unwrap()
        .sign(CLIENT_SEED)
        .unwrap();
        assert!(verify_transition(&request, &payment).is_err());
    }

    #[test]
    fn slots_overlap_detection() {
        let a = TimeSlot { start: 1_000, end: 2_000 };
        let b = TimeSlot { start: 1_500, end: 2_500 };
        let c = TimeSlot { start: 2_000, end: 3_000 };
        assert!(a.overlaps(&b));
        assert!(!a.overlaps(&c));
    }

    #[test]
    fn queue_filters_by_label_and_status() {
        let mut queue = OrderQueue::new();
        let request = OrderEventV1::request(author(CLIENT_SEED), None, 1_000, items(), None, None)
            .unwrap()
            .sign(CLIENT_SEED)
            .unwrap();
        let accepted = OrderEventV1::accept(
            author(SELLER_SEED),
            request.event.order_id.clone(),
            1_100,
            vec!["vip".into()],
            None,
            request.id(),
        )
        .unwrap()
        .sign(SELLER_SEED)
        .unwrap();
        queue.push(request);
        queue.push(accepted);
        assert_eq!(queue.by_label("vip").len(), 1);
        assert_eq!(queue.by_status(OrderStatus::Accepted).len(), 1);
        assert_eq!(queue.by_status(OrderStatus::Requested).len(), 1);
    }

    #[test]
    fn cancelled_is_terminal() {
        let request = OrderEventV1::request(author(CLIENT_SEED), None, 1_000, items(), None, None)
            .unwrap()
            .sign(CLIENT_SEED)
            .unwrap();
        let cancelled = OrderEventV1::cancelled(
            author(CLIENT_SEED),
            request.event.order_id.clone(),
            1_100,
            Some("передумал".into()),
            request.id(),
        )
        .unwrap()
        .sign(CLIENT_SEED)
        .unwrap();
        verify_transition(&request, &cancelled).unwrap();
        let accepted = OrderEventV1::accept(
            author(SELLER_SEED),
            request.event.order_id.clone(),
            1_200,
            vec![],
            None,
            cancelled.id(),
        )
        .unwrap()
        .sign(SELLER_SEED)
        .unwrap();
        assert!(verify_transition(&cancelled, &accepted).is_err());
    }

    #[test]
    fn wire_accepts_old_and_new_shape_and_rejects_tampered_tail() {
        let seed = "0100000000000000000000000000000000000000000000000000000000000000";
        let author = Author::from_public_key_hex(
            &social_model::post::public_key_hex(seed).unwrap(),
        )
        .unwrap();
        let request = OrderEventV1::request(
            author,
            None,
            1_000,
            vec![OrderItem { sku: "coffee-1".into(), quantity: 1 }],
            None,
            None,
        )
        .unwrap()
        .sign(seed)
        .unwrap();
        let chain = vec![request.clone()];

        // Новая форма: событие + хвост.
        let wire = OrderEnvelope::new(request.clone())
            .with_chain(&chain, CHAIN_TAIL_LIMIT)
            .to_json()
            .unwrap();
        let parsed = parse_wire_json(&wire).unwrap();
        assert!(parsed.receipt.is_none());
        assert!(parsed.actor_grant.is_none());
        assert_eq!(parsed.chain.len(), 1);
        assert_eq!(parsed.event.id(), request.id());

        // Старая форма (голое событие) остаётся совместимой.
        let bare = serde_json::to_string(&request).unwrap();
        let parsed = parse_wire_json(&bare).unwrap();
        assert!(parsed.chain.is_empty());
        assert_eq!(parsed.event.id(), request.id());

        // Подмена в хвосте ломает подпись — конверт целиком не проходит.
        let mut tampered = chain.clone();
        tampered[0].event.note = Some("подмена".into());
        let wire = OrderEnvelope::new(request.clone())
            .with_chain(&tampered, CHAIN_TAIL_LIMIT)
            .to_json()
            .unwrap();
        assert!(parse_wire_json(&wire).is_err());
    }

    /// Пределы содержимого: событие приходит от второй стороны, и без них
    /// один конверт раздувает снимок и очередь.
    #[test]
    fn oversized_events_are_rejected_before_signature_work() {
        let seed = "0100000000000000000000000000000000000000000000000000000000000000";
        let author = Author::from_public_key_hex(
            &social_model::post::public_key_hex(seed).unwrap(),
        )
        .unwrap();

        let many = vec![OrderItem { sku: "x".into(), quantity: 1 }; MAX_ITEMS + 1];
        let err = OrderEventV1::request(author.clone(), None, 1_000, many, None, None)
            .unwrap()
            .sign(seed)
            .unwrap()
            .verify()
            .unwrap_err();
        assert!(matches!(err, OrderError::TooManyItems(_)), "{err}");

        let long_note = "я".repeat(MAX_NOTE_CHARS + 1);
        let event = OrderEventV1::request(
            author.clone(),
            None,
            1_000,
            vec![OrderItem { sku: "x".into(), quantity: 1 }],
            None,
            Some(long_note),
        )
        .unwrap()
        .sign(seed)
        .unwrap();
        assert!(matches!(event.verify(), Err(OrderError::NoteTooLong(_))));

        let labels = vec!["a".repeat(MAX_LABEL_CHARS + 1)];
        let order_id = "ab".repeat(32);
        let event = OrderEventV1::accept(author.clone(), order_id, 1_000, labels, None, "cd".repeat(32))
            .unwrap()
            .sign(seed)
            .unwrap();
        assert!(matches!(event.verify(), Err(OrderError::LabelTooLong(_))));
    }

    /// Конверт неизвестной версии не угадываем, а отвергаем; хвост из чужого
    /// заказа не дарит события этому заказу.
    #[test]
    fn envelope_version_and_chain_owner_are_enforced() {
        let seed = "0100000000000000000000000000000000000000000000000000000000000000";
        let author = Author::from_public_key_hex(
            &social_model::post::public_key_hex(seed).unwrap(),
        )
        .unwrap();
        let first = OrderEventV1::request(
            author.clone(),
            None,
            1_000,
            vec![OrderItem { sku: "a".into(), quantity: 1 }],
            None,
            None,
        )
        .unwrap()
        .sign(seed)
        .unwrap();
        let other = OrderEventV1::request(
            author,
            None,
            2_000,
            vec![OrderItem { sku: "b".into(), quantity: 1 }],
            None,
            None,
        )
        .unwrap()
        .sign(seed)
        .unwrap();

        let mut envelope: OrderEnvelope =
            serde_json::from_str(&OrderEnvelope::new(first.clone()).to_json().unwrap()).unwrap();
        envelope.v = 2;
        let json = serde_json::to_string(&envelope).unwrap();
        assert!(matches!(parse_wire_json(&json), Err(OrderError::InvalidVersion(2))));

        let json = OrderEnvelope::new(first.clone())
            .with_chain(&[other], CHAIN_TAIL_LIMIT)
            .to_json()
            .unwrap();
        assert!(matches!(parse_wire_json(&json), Err(OrderError::WrongChainOrder)));

        // Хвост длиннее предела отвергается до верификации: иначе один
        // конверт заставит проверять тысячи подписей.
        let long_chain = vec![first.clone(); MAX_CHAIN_EVENTS + 1];
        let json = OrderEnvelope::new(first.clone())
            .with_chain(&long_chain, MAX_CHAIN_EVENTS + 1)
            .to_json()
            .unwrap();
        assert!(matches!(parse_wire_json(&json), Err(OrderError::ChainTooLong(_))));
    }
}
