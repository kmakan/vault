//! Vault Sfera — квитанция платёжного провайдера.
//!
//! Зачем отдельный конверт. Событие `payment` в цепочке заказа подписывает
//! КЛИЕНТ: «я заплатил». Для продавца это не доказательство — свою подпись
//! клиент ставит бесплатно. Деньги подтверждает только тот, кто их принял:
//! провайдер. Его квитанция подписана ключом провайдера в своём домене
//! `sfera-payment-receipt:v1\0`, и проверяется ключом, взятым СНАРУЖИ
//! конверта (список известных провайдеров у продавца), а не полем `issuer`.
//!
//! Что проверяет квитанция сверх подписи: заказ, продавца и сумму. Без этого
//! квитанция за чужой заказ, чужому продавцу или на рубль вместо тысячи
//! проходила бы как оплата.
//!
//! Чего здесь нет и не должно быть: номера карты, CVC, полного ответа
//! провайдера. Квитанция несёт ссылку (`provider_ref`) и сумму — не секрет.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use social_model::{post as signing, Author, Fingerprint, FORMAT_VERSION};

/// Домен подписи квитанции. Не менять без мажорной версии.
pub const MAX_PROVIDER_REF_CHARS: usize = 128;
pub const MAX_ID_CHARS: usize = 128;
pub const MAX_FP_CHARS: usize = 128;

pub const RECEIPT_DOMAIN: &[u8] = b"sfera-payment-receipt:v1\0";
/// Тип конверта квитанции.
pub const RECEIPT_KIND: &str = "social_payment_receipt";
/// Возврат — свой домен подписи. Иначе квитанция оплаты предъявлялась бы как
/// подтверждение возврата: заказ, сумма и провайдер у них совпадают.
pub const REFUND_DOMAIN: &[u8] = b"sfera-refund:v1\0";
pub const REFUND_KIND: &str = "social_refund_receipt";
/// Валюта по умолчанию: квитанции в копейках той же валюты, что и счёт.
pub const DEFAULT_CURRENCY: &str = "RUB";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReceiptError {
    InvalidVersion(u8),
    InvalidKind(String),
    EmptyOrderId,
    EmptySeller,
    EmptyProviderRef,
    ZeroAmount,
    BadCurrency(String),
    EmptyIssuer,
    Sign(String),
    NotProvider,
    InvalidSignature,
    /// Квитанция выставлена по другому заказу.
    OrderMismatch,
    /// Квитанция оплачена другому продавцу.
    SellerMismatch,
    /// Сумма квитанции не совпадает со счётом.
    AmountMismatch { invoiced: u64, paid: u64 },
    /// Поле, приходящее от второй стороны, длиннее предела.
    FieldTooLong(&'static str),
}

impl std::fmt::Display for ReceiptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidVersion(v) => write!(f, "unsupported receipt version {v}"),
            Self::InvalidKind(k) => write!(f, "unexpected receipt kind {k}"),
            Self::EmptyOrderId => f.write_str("order id must not be empty"),
            Self::EmptySeller => f.write_str("seller fingerprint must not be empty"),
            Self::EmptyProviderRef => f.write_str("provider reference must not be empty"),
            Self::ZeroAmount => f.write_str("receipt amount must be positive"),
            Self::BadCurrency(c) => write!(f, "unsupported currency {c}"),
            Self::EmptyIssuer => f.write_str("receipt issuer must not be empty"),
            Self::Sign(e) => write!(f, "cannot sign receipt: {e}"),
            Self::FieldTooLong(field) => write!(f, "receipt field is too long: {field}"),
            Self::NotProvider => f.write_str("receipt was not issued by the expected provider"),
            Self::InvalidSignature => f.write_str("receipt signature does not match"),
            Self::OrderMismatch => f.write_str("receipt belongs to another order"),
            Self::SellerMismatch => f.write_str("receipt is paid to another seller"),
            Self::AmountMismatch { invoiced, paid } => {
                write!(f, "receipt amount {paid} != invoiced {invoiced}")
            }
        }
    }
}

impl std::error::Error for ReceiptError {}

/// Квитанция провайдера об оплате заказа.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentReceiptV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    /// Заказ, который оплачен.
    pub order_id: String,
    /// Кому оплачено — отпечаток продавца.
    pub seller_fp: String,
    /// Ссылка в системе провайдера. Не секрет, нужна для сверки и возврата.
    pub provider_ref: String,
    /// Сколько оплачено, в копейках.
    pub amount_kopecks: u64,
    /// Валюта; квитанция в другой валюте не гасит счёт в рублях.
    pub currency: String,
    /// Когда провайдер принял платёж (unix-сек).
    pub paid_at: u64,
    /// Ключ провайдера, подписавшего квитанцию.
    pub issuer: Author,
}

impl PaymentReceiptV1 {
    /// Собрать и проверить форму квитанции.
    pub fn new(
        order_id: impl Into<String>,
        seller_fp: impl Into<String>,
        provider_ref: impl Into<String>,
        amount_kopecks: u64,
        currency: impl Into<String>,
        paid_at: u64,
        issuer: Author,
    ) -> Result<Self, ReceiptError> {
        let receipt = Self {
            v: FORMAT_VERSION,
            kind: RECEIPT_KIND.to_string(),
            order_id: order_id.into(),
            seller_fp: seller_fp.into(),
            provider_ref: provider_ref.into(),
            amount_kopecks,
            currency: currency.into(),
            paid_at,
            issuer,
        };
        receipt.validate()?;
        Ok(receipt)
    }

    pub fn validate(&self) -> Result<(), ReceiptError> {
        if self.v != FORMAT_VERSION {
            return Err(ReceiptError::InvalidVersion(self.v));
        }
        if self.kind != RECEIPT_KIND {
            return Err(ReceiptError::InvalidKind(self.kind.clone()));
        }
        if self.order_id.trim().is_empty() {
            return Err(ReceiptError::EmptyOrderId);
        }
        if self.seller_fp.trim().is_empty() {
            return Err(ReceiptError::EmptySeller);
        }
        if self.provider_ref.trim().is_empty() {
            return Err(ReceiptError::EmptyProviderRef);
        }
        // Квитанцию присылает вторая сторона: без пределов одна строка на
        // мегабайт раздувает снимок и книгу квитанций.
        if self.provider_ref.chars().count() > MAX_PROVIDER_REF_CHARS {
            return Err(ReceiptError::FieldTooLong("provider_ref"));
        }
        if self.order_id.chars().count() > MAX_ID_CHARS {
            return Err(ReceiptError::FieldTooLong("order_id"));
        }
        if self.seller_fp.chars().count() > MAX_FP_CHARS {
            return Err(ReceiptError::FieldTooLong("seller_fp"));
        }
        if self.amount_kopecks == 0 {
            return Err(ReceiptError::ZeroAmount);
        }
        if self.currency != DEFAULT_CURRENCY {
            return Err(ReceiptError::BadCurrency(self.currency.clone()));
        }
        if self.issuer.pub_key.trim().is_empty() {
            return Err(ReceiptError::EmptyIssuer);
        }
        Ok(())
    }

    /// ID квитанции: SHA-256 от тела в домене. Повтор той же квитанции не
    /// должен попадать в книгу дважды.
    #[must_use]
    pub fn receipt_id(&self) -> String {
        let mut h = Sha256::new();
        h.update(RECEIPT_DOMAIN);
        h.update(serde_json::to_vec(self).unwrap_or_default());
        hex::encode(h.finalize())
    }

    /// Совпадает ли квитанция со счётом этого заказа.
    ///
    /// Три проверки, каждая из которых закрывает свой способ обмана:
    /// чужой заказ, чужой продавец, другая сумма.
    pub fn matches_invoice(
        &self,
        order_id: &str,
        seller_fp: &Fingerprint,
        invoiced_kopecks: u64,
    ) -> Result<(), ReceiptError> {
        if self.order_id != order_id {
            return Err(ReceiptError::OrderMismatch);
        }
        let paid_to = Fingerprint::from_str(self.seller_fp.trim());
        if !paid_to.same(seller_fp) {
            return Err(ReceiptError::SellerMismatch);
        }
        if self.amount_kopecks != invoiced_kopecks {
            return Err(ReceiptError::AmountMismatch {
                invoiced: invoiced_kopecks,
                paid: self.amount_kopecks,
            });
        }
        Ok(())
    }

    /// Подписать ключом провайдера.
    pub fn sign(self, provider_seed_hex: &str) -> Result<SignedPaymentReceipt, ReceiptError> {
        let sig = signing::sign_with_domain(RECEIPT_DOMAIN, provider_seed_hex, &self)
            .map_err(ReceiptError::Sign)?;
        Ok(SignedPaymentReceipt { receipt: self, sig })
    }
}

/// Подписанная квитанция.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedPaymentReceipt {
    pub receipt: PaymentReceiptV1,
    pub sig: String,
}

impl SignedPaymentReceipt {
    /// Проверить форму без подписи. Без ключа провайдера это не авторизация,
    /// поэтому вызывать вместо `verify_with` — дефект.
    pub fn verify_shape(&self) -> Result<(), ReceiptError> {
        self.receipt.validate()
    }

    /// Проверить квитанцию ключом провайдера, известным снаружи.
    ///
    /// Ключ берётся из списка доверенных провайдеров у продавца. Поле
    /// `issuer` внутри конверта — только для сверки: подпись, проверенная
    /// ключом из самого конверта, не доказывает ничего.
    pub fn verify_with(&self, provider: &Author) -> Result<(), ReceiptError> {
        self.verify_shape()?;
        if !self.receipt.issuer.fp.same(&provider.fp) {
            return Err(ReceiptError::NotProvider);
        }
        let ok = signing::verify_with_domain(RECEIPT_DOMAIN, &self.receipt, provider, &self.sig);
        if !ok {
            return Err(ReceiptError::InvalidSignature);
        }
        Ok(())
    }

    /// Проверить квитанцию целиком: подпись провайдера и совпадение со счётом.
    pub fn verify_for_invoice(
        &self,
        provider: &Author,
        order_id: &str,
        seller_fp: &Fingerprint,
        invoiced_kopecks: u64,
    ) -> Result<(), ReceiptError> {
        self.verify_with(provider)?;
        self.receipt
            .matches_invoice(order_id, seller_fp, invoiced_kopecks)
    }
}


/// Квитанция возврата: провайдер подтверждает, что платёж ушёл обратно.
///
/// Смысл отдельного типа и домена — не косметика. Возврат без документа
/// означает, что покупатель отдал деньги, а заказ закрыт отменой: доказать
/// нечего. С общим доменом квитанция оплаты подошла бы как «возврат».
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefundReceiptV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    /// Заказ, по которому вернули деньги.
    pub order_id: String,
    /// Кому возвращено — продавец, получивший платёж.
    pub seller_fp: String,
    /// Ссылка возврата в системе провайдера.
    pub provider_ref: String,
    /// Сколько возвращено, в копейках.
    pub amount_kopecks: u64,
    pub currency: String,
    /// Когда провайдер провёл возврат (unix-сек).
    pub refunded_at: u64,
    /// Ключ провайдера, подписавшего квитанцию.
    pub issuer: Author,
}

impl RefundReceiptV1 {
    pub fn new(
        order_id: impl Into<String>,
        seller_fp: impl Into<String>,
        provider_ref: impl Into<String>,
        amount_kopecks: u64,
        currency: impl Into<String>,
        refunded_at: u64,
        issuer: Author,
    ) -> Result<Self, ReceiptError> {
        let receipt = Self {
            v: FORMAT_VERSION,
            kind: REFUND_KIND.to_string(),
            order_id: order_id.into(),
            seller_fp: seller_fp.into(),
            provider_ref: provider_ref.into(),
            amount_kopecks,
            currency: currency.into(),
            refunded_at,
            issuer,
        };
        receipt.validate()?;
        Ok(receipt)
    }

    pub fn validate(&self) -> Result<(), ReceiptError> {
        if self.v != FORMAT_VERSION {
            return Err(ReceiptError::InvalidVersion(self.v));
        }
        if self.kind != REFUND_KIND {
            return Err(ReceiptError::InvalidKind(self.kind.clone()));
        }
        if self.order_id.trim().is_empty() {
            return Err(ReceiptError::EmptyOrderId);
        }
        if self.seller_fp.trim().is_empty() {
            return Err(ReceiptError::EmptySeller);
        }
        if self.provider_ref.trim().is_empty() {
            return Err(ReceiptError::EmptyProviderRef);
        }
        if self.amount_kopecks == 0 {
            return Err(ReceiptError::ZeroAmount);
        }
        if self.currency != DEFAULT_CURRENCY {
            return Err(ReceiptError::BadCurrency(self.currency.clone()));
        }
        if self.issuer.pub_key.trim().is_empty() {
            return Err(ReceiptError::EmptyIssuer);
        }
        if self.provider_ref.chars().count() > MAX_PROVIDER_REF_CHARS {
            return Err(ReceiptError::FieldTooLong("provider_ref"));
        }
        if self.order_id.chars().count() > MAX_ID_CHARS {
            return Err(ReceiptError::FieldTooLong("order_id"));
        }
        if self.seller_fp.chars().count() > MAX_FP_CHARS {
            return Err(ReceiptError::FieldTooLong("seller_fp"));
        }
        Ok(())
    }

    #[must_use]
    pub fn refund_id(&self) -> String {
        let mut h = Sha256::new();
        h.update(REFUND_DOMAIN);
        h.update(serde_json::to_vec(self).unwrap_or_default());
        hex::encode(h.finalize())
    }

    /// Возврат относится к этому заказу, продавцу и сумме платежа.
    pub fn matches_payment(
        &self,
        order_id: &str,
        seller_fp: &Fingerprint,
        paid_kopecks: u64,
    ) -> Result<(), ReceiptError> {
        if self.order_id != order_id {
            return Err(ReceiptError::OrderMismatch);
        }
        let paid_to = Fingerprint::from_str(self.seller_fp.trim());
        if !paid_to.same(seller_fp) {
            return Err(ReceiptError::SellerMismatch);
        }
        if self.amount_kopecks != paid_kopecks {
            return Err(ReceiptError::AmountMismatch {
                invoiced: paid_kopecks,
                paid: self.amount_kopecks,
            });
        }
        Ok(())
    }

    /// Возврат в пределах суммы: частичный возврат тоже законен.
    ///
    /// Провайдер подписывает фактически возвращённую сумму, и требовать от него
    /// «ровно столько же» — значит запретить честный частичный возврат: за
    /// испорченный латте продавец вернёт его цену, а не весь заказ. Верхняя
    /// граница остаётся: вернуть больше, чем заплатили, нельзя.
    pub fn matches_payment_within(
        &self,
        order_id: &str,
        seller_fp: &Fingerprint,
        max_kopecks: u64,
    ) -> Result<(), ReceiptError> {
        if self.order_id != order_id {
            return Err(ReceiptError::OrderMismatch);
        }
        let paid_to = Fingerprint::from_str(self.seller_fp.trim());
        if !paid_to.same(seller_fp) {
            return Err(ReceiptError::SellerMismatch);
        }
        if self.amount_kopecks > max_kopecks {
            return Err(ReceiptError::AmountMismatch {
                invoiced: max_kopecks,
                paid: self.amount_kopecks,
            });
        }
        Ok(())
    }

    pub fn sign(self, provider_seed_hex: &str) -> Result<SignedRefundReceipt, ReceiptError> {
        let sig = signing::sign_with_domain(REFUND_DOMAIN, provider_seed_hex, &self)
            .map_err(ReceiptError::Sign)?;
        Ok(SignedRefundReceipt { receipt: self, sig })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRefundReceipt {
    pub receipt: RefundReceiptV1,
    pub sig: String,
}

impl SignedRefundReceipt {
    pub fn verify_shape(&self) -> Result<(), ReceiptError> {
        self.receipt.validate()
    }

    /// Подпись провайдера. Домен возврата: квитанция оплаты сюда не подойдёт.
    pub fn verify_with(&self, provider: &Author) -> Result<(), ReceiptError> {
        self.verify_shape()?;
        if !provider.fp.same(&self.receipt.issuer.fp) {
            return Err(ReceiptError::NotProvider);
        }
        let ok = signing::verify_with_domain(REFUND_DOMAIN, &self.receipt, provider, &self.sig);
        if !ok {
            return Err(ReceiptError::InvalidSignature);
        }
        Ok(())
    }

    pub fn verify_for_payment(
        &self,
        provider: &Author,
        order_id: &str,
        seller_fp: &Fingerprint,
        paid_kopecks: u64,
    ) -> Result<(), ReceiptError> {
        self.verify_with(provider)?;
        self.receipt
            .matches_payment(order_id, seller_fp, paid_kopecks)
    }

    /// Проверка частичного возврата: подпись провайдера и сумма в пределах
    /// остатка (`max_kopecks`), а не ровно равная оплате.
    pub fn verify_for_partial(
        &self,
        provider: &Author,
        order_id: &str,
        seller_fp: &Fingerprint,
        max_kopecks: u64,
    ) -> Result<(), ReceiptError> {
        self.verify_with(provider)?;
        self.receipt
            .matches_payment_within(order_id, seller_fp, max_kopecks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use social_model::post::public_key_hex;

    const PROVIDER_SEED: &str = "0707070707070707070707070707070707070707070707070707070707070707";
    const OTHER_PROVIDER_SEED: &str = "0808080808080808080808080808080808080808080808080808080808080808";
    const SELLER_SEED: &str = "1111111111111111111111111111111111111111111111111111111111111111";

    fn author(seed: &str) -> Author {
        Author::from_public_key_hex(&public_key_hex(seed).unwrap()).unwrap()
    }

    fn seller_fp() -> Fingerprint {
        author(SELLER_SEED).fp
    }

    fn receipt() -> SignedPaymentReceipt {
        PaymentReceiptV1::new(
            "order-1",
            seller_fp().as_str(),
            "yookassa-42",
            150_000,
            DEFAULT_CURRENCY,
            1_700_000_000,
            author(&PROVIDER_SEED),
        )
        .unwrap()
        .sign(&PROVIDER_SEED)
        .unwrap()
    }

    #[test]
    fn valid_receipt_passes_provider_check() {
        let signed = receipt();
        assert!(signed.verify_with(&author(&PROVIDER_SEED)).is_ok());
        assert!(signed
            .verify_for_invoice(&author(&PROVIDER_SEED), "order-1", &seller_fp(), 150_000)
            .is_ok());
    }

    #[test]
    fn amount_tamper_breaks_signature() {
        let mut signed = receipt();
        signed.receipt.amount_kopecks = 1;
        assert_eq!(
            signed.verify_with(&author(&PROVIDER_SEED)),
            Err(ReceiptError::InvalidSignature)
        );
    }

    #[test]
    fn foreign_provider_cannot_sign() {
        let signed = receipt();
        assert_eq!(
            signed.verify_with(&author(&OTHER_PROVIDER_SEED)),
            Err(ReceiptError::NotProvider)
        );
    }

    #[test]
    fn receipt_for_other_order_is_rejected() {
        let signed = receipt();
        assert_eq!(
            signed.receipt.matches_invoice("order-2", &seller_fp(), 150_000),
            Err(ReceiptError::OrderMismatch)
        );
    }

    #[test]
    fn underpayment_is_rejected() {
        let signed = receipt();
        assert_eq!(
            signed
                .receipt
                .matches_invoice("order-1", &seller_fp(), 200_000),
            Err(ReceiptError::AmountMismatch {
                invoiced: 200_000,
                paid: 150_000
            })
        );
    }

    #[test]
    fn other_seller_is_rejected() {
        let signed = receipt();
        let other = author(&"12".to_string().repeat(32)).fp;
        assert_eq!(
            signed.receipt.matches_invoice("order-1", &other, 150_000),
            Err(ReceiptError::SellerMismatch)
        );
    }

    #[test]
    fn zero_amount_and_empty_ref_do_not_pass_shape() {
        let issuer = author(&PROVIDER_SEED);
        assert_eq!(
            PaymentReceiptV1::new("o", "s", "ref", 0, DEFAULT_CURRENCY, 1, issuer.clone()),
            Err(ReceiptError::ZeroAmount)
        );
        assert_eq!(
            PaymentReceiptV1::new("o", "s", "  ", 10, DEFAULT_CURRENCY, 1, issuer.clone()),
            Err(ReceiptError::EmptyProviderRef)
        );
        assert_eq!(
            PaymentReceiptV1::new("o", "", "ref", 10, DEFAULT_CURRENCY, 1, issuer),
            Err(ReceiptError::EmptySeller)
        );
    }

    #[test]
    fn receipt_id_is_stable_and_distinct() {
        let a = receipt().receipt.receipt_id();
        let b = receipt().receipt.receipt_id();
        assert_eq!(a, b);
        let mut other = receipt();
        other.receipt.provider_ref = "yookassa-43".into();
        assert_ne!(a, other.receipt.receipt_id());
    }

    /// Квитанция приходит от второй стороны: длинные поля отвергаются до
    /// подписи и до попадания в книгу.
    #[test]
    fn oversized_receipt_fields_are_rejected() {
        let long_ref = "y".repeat(MAX_PROVIDER_REF_CHARS + 1);
        let err = PaymentReceiptV1::new(
            "ab".repeat(32),
            seller_fp().as_str(),
            long_ref,
            100,
            DEFAULT_CURRENCY,
            1,
            author(PROVIDER_SEED),
        )
        .unwrap_err();
        assert!(matches!(err, ReceiptError::FieldTooLong("provider_ref")), "{err}");

        let err = PaymentReceiptV1::new(
            "x".repeat(MAX_ID_CHARS + 1),
            seller_fp().as_str(),
            "ref-1",
            100,
            DEFAULT_CURRENCY,
            1,
            author(PROVIDER_SEED),
        )
        .unwrap_err();
        assert!(matches!(err, ReceiptError::FieldTooLong("order_id")), "{err}");
    }

    /// Возврат — отдельный домен: квитанция оплаты не предъявляется как
    /// возврат, хотя заказ, сумма и провайдер совпадают.
    #[test]
    fn payment_receipt_cannot_be_replayed_as_a_refund() {
        let paid = PaymentReceiptV1::new(
            "ab".repeat(32),
            seller_fp().as_str(),
            "yk-1",
            100,
            DEFAULT_CURRENCY,
            1,
            author(PROVIDER_SEED),
        )
        .unwrap()
        .sign(PROVIDER_SEED)
        .unwrap();

        // Подписываем «возврат», но подписью, сделанной в домене оплаты.
        let refund = RefundReceiptV1::new(
            "ab".repeat(32),
            seller_fp().as_str(),
            "yk-1",
            100,
            DEFAULT_CURRENCY,
            2,
            author(PROVIDER_SEED),
        )
        .unwrap();
        let forged = SignedRefundReceipt {
            receipt: refund,
            sig: paid.sig.clone(),
        };
        assert!(
            forged.verify_with(&author(PROVIDER_SEED)).is_err(),
            "подпись из домена оплаты не подтверждает возврат"
        );

        // Настоящий возврат проходит и сверяется с платежом.
        let ok = RefundReceiptV1::new(
            "ab".repeat(32),
            seller_fp().as_str(),
            "yk-1",
            100,
            DEFAULT_CURRENCY,
            2,
            author(PROVIDER_SEED),
        )
        .unwrap()
        .sign(PROVIDER_SEED)
        .unwrap();
        assert!(ok
            .verify_for_payment(&author(PROVIDER_SEED), &"ab".repeat(32), &seller_fp(), 100)
            .is_ok());
        // Другая сумма — не тот возврат.
        assert!(matches!(
            ok.verify_for_payment(&author(PROVIDER_SEED), &"ab".repeat(32), &seller_fp(), 99),
            Err(ReceiptError::AmountMismatch { .. })
        ));
        // Чужой провайдер — отказ.
        assert!(matches!(
            ok.verify_with(&author(OTHER_PROVIDER_SEED)),
            Err(ReceiptError::NotProvider)
        ));
    }
}
