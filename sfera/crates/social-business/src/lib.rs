//! Коммерческая карточка организации: каталог, часы, контакты, верификация домена.
//!
//! `BusinessCard` — подписанное расширение профиля (`social-profile`), не
//! отдельный аккаунт. Подпись тем же ключом, домен `sfera-business:v1\0` —
//! отдельный от профиля и поста, чтобы подписи не были взаимозаменяемыми.
//!
//! Верификация домена: TXT `_sfera.<domain>` = отпечаток аккаунта (Ed25519).
//! Проверка через DoH (DNS-over-HTTPS) — сеть здесь не делается, только форма
//! записи и правило совпадения. Чужой TXT не даёт бейдж.
//!
//! Публичная витрина: экспорт в статический JSON для своего домена. Статика
//! открывается без Sfera — это осознанно публичный контент, не E2E.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use social_model::{post as signing, Author, Fingerprint, FORMAT_VERSION};
use social_profile::{ProfileLink, ProfileV1};

/// Тип конверта карточки.
pub const BUSINESS_KIND: &str = "social_business";
/// Домен подписи карточки. Не менять без мажорной версии.
pub const SIGN_DOMAIN: &[u8] = b"sfera-business:v1\0";
/// Префикс DNS TXT записи для верификации.
pub const DNS_TXT_PREFIX: &str = "_sfera.";

/// Категория бизнеса (кафе, мастерская, магазин...).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BusinessCategory {
    Cafe,
    Shop,
    Service,
    Workshop,
    Other(String),
}

/// Часы работы: день недели → интервал.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusinessHours {
    /// День недели: 0=пн..6=вс.
    pub weekday: u8,
    /// Открытие: "09:00".
    pub open: String,
    /// Закрытие: "18:00".
    pub close: String,
}

/// Товар/услуга в каталоге.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogItem {
    /// Артикул.
    pub sku: String,
    /// Название.
    pub title: String,
    /// Цена в копейках (как у sfera-billing: без округления).
    pub price_kopecks: u64,
    /// Наличие.
    pub in_stock: bool,
}

/// Контактные данные карточки.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusinessContacts {
    /// Телефон (строка, не проверяется формат).
    pub phone: Option<String>,
    /// Email.
    pub email: Option<String>,
    /// Адрес (текст).
    pub address: Option<String>,
}

/// Карточка организации версии 1.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusinessCardV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub author: Author,
    pub ts: u64,
    /// Категория.
    pub category: BusinessCategory,
    /// Часы работы.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hours: Vec<BusinessHours>,
    /// Контакты.
    pub contacts: BusinessContacts,
    /// Каталог товаров/услуг.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub catalog: Vec<CatalogItem>,
    /// Ссылки (наследуется из профиля, но может быть расширено).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<ProfileLink>,
    /// Домен для верификации (без `_sfera.`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
}

/// Подписанная карточка.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedBusinessCard {
    pub card: BusinessCardV1,
    pub sig: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BusinessError {
    InvalidVersion(u8),
    InvalidKind(String),
    EmptySku,
    EmptyTitle,
    BadPrice,
    BadWeekday(u8),
    BadTimeFormat(String),
    BadDomain(String),
    BadAuthor(String),
    Sign(String),
    InvalidSignature,
    Canonical(String),
}

impl std::fmt::Display for BusinessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidVersion(v) => write!(f, "unsupported business card version: {v}"),
            Self::InvalidKind(k) => write!(f, "unsupported business card type: {k}"),
            Self::EmptySku => f.write_str("catalog sku must not be empty"),
            Self::EmptyTitle => f.write_str("catalog title must not be empty"),
            Self::BadPrice => f.write_str("price must be > 0"),
            Self::BadWeekday(w) => write!(f, "weekday must be 0..6, got {w}"),
            Self::BadTimeFormat(t) => write!(f, "time must be HH:MM, got {t}"),
            Self::BadDomain(d) => write!(f, "invalid domain: {d}"),
            Self::BadAuthor(m) => write!(f, "bad author key: {m}"),
            Self::Sign(m) => write!(f, "sign failed: {m}"),
            Self::InvalidSignature => f.write_str("business card signature is invalid"),
            Self::Canonical(m) => write!(f, "canonical business card failed: {m}"),
        }
    }
}

impl std::error::Error for BusinessError {}

fn is_time(s: &str) -> bool {
    let parts: Vec<&str> = s.split(':').collect();
    parts.len() == 2
        && parts[0].len() == 2
        && parts[1].len() == 2
        && parts[0].bytes().all(|b| b.is_ascii_digit())
        && parts[1].bytes().all(|b| b.is_ascii_digit())
        && parts[0].parse::<u8>().is_ok_and(|h| h < 24)
        && parts[1].parse::<u8>().is_ok_and(|m| m < 60)
}

fn is_domain(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && !s.starts_with('.')
        && !s.ends_with('.')
        && s.split('.').all(|part| {
            !part.is_empty()
                && part.len() <= 63
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !part.starts_with('-')
                && !part.ends_with('-')
        })
}

impl BusinessCardV1 {
    /// Собрать и провалидировать карточку.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        author: Author,
        ts: u64,
        category: BusinessCategory,
        hours: Vec<BusinessHours>,
        contacts: BusinessContacts,
        catalog: Vec<CatalogItem>,
        links: Vec<ProfileLink>,
        domain: Option<String>,
    ) -> Result<Self, BusinessError> {
        let card = Self {
            v: FORMAT_VERSION,
            kind: BUSINESS_KIND.to_string(),
            author,
            ts,
            category,
            hours,
            contacts,
            catalog,
            links,
            domain,
        };
        card.validate()?;
        Ok(card)
    }

    pub fn validate(&self) -> Result<(), BusinessError> {
        if self.v != FORMAT_VERSION {
            return Err(BusinessError::InvalidVersion(self.v));
        }
        if self.kind != BUSINESS_KIND {
            return Err(BusinessError::InvalidKind(self.kind.clone()));
        }
        if self.author.pub_key.len() != 64 || !self.author.pub_key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(BusinessError::BadAuthor(self.author.pub_key.clone()));
        }
        for h in &self.hours {
            if h.weekday > 6 {
                return Err(BusinessError::BadWeekday(h.weekday));
            }
            if !is_time(&h.open) {
                return Err(BusinessError::BadTimeFormat(h.open.clone()));
            }
            if !is_time(&h.close) {
                return Err(BusinessError::BadTimeFormat(h.close.clone()));
            }
        }
        for item in &self.catalog {
            if item.sku.trim().is_empty() {
                return Err(BusinessError::EmptySku);
            }
            if item.title.trim().is_empty() {
                return Err(BusinessError::EmptyTitle);
            }
            if item.price_kopecks == 0 {
                return Err(BusinessError::BadPrice);
            }
        }
        if let Some(d) = &self.domain {
            if !is_domain(d) {
                return Err(BusinessError::BadDomain(d.clone()));
            }
        }
        Ok(())
    }

    /// Подписать карточку ключом автора.
    pub fn sign(self, seed_hex: &str) -> Result<SignedBusinessCard, BusinessError> {
        let sig = signing::sign_with_domain(SIGN_DOMAIN, seed_hex, &self)
            .map_err(BusinessError::Sign)?;
        Ok(SignedBusinessCard { card: self, sig })
    }

    /// Идентификатор карточки: SHA-256 от канонической формы.
    pub fn card_id(&self) -> String {
        let mut h = Sha256::new();
        h.update(SIGN_DOMAIN);
        h.update(serde_json::to_vec(self).unwrap_or_default());
        hex::encode(h.finalize())
    }
}

impl SignedBusinessCard {
    /// Проверить подпись и форму.
    pub fn verify(&self) -> Result<(), BusinessError> {
        self.card.validate()?;
        let ok = signing::verify_with_domain(
            SIGN_DOMAIN,
            &self.card,
            &self.card.author,
            &self.sig,
        );
        if !ok {
            return Err(BusinessError::InvalidSignature);
        }
        Ok(())
    }

    /// JSON для экспорта в статическую витрину.
    pub fn to_json(&self) -> Result<String, BusinessError> {
        serde_json::to_string_pretty(self).map_err(|e| BusinessError::Canonical(e.to_string()))
    }
}

/// Ожидаемое содержимое TXT записи для верификации домена.
#[must_use]
pub fn expected_txt_record(fp: &Fingerprint) -> String {
    format!("v=sf1; fp={}", fp.as_str())
}

/// Полное имя TXT записи: `_sfera.<domain>`.
#[must_use]
pub fn txt_record_name(domain: &str) -> String {
    format!("{DNS_TXT_PREFIX}{domain}")
}

/// Проверить TXT ответ: совпадает ли с ожидаемым отпечатком.
/// Возвращает `true` только при точном совпадении `v=sf1; fp=<hex>`.
#[must_use]
pub fn verify_txt_response(_domain: &str, fp: &Fingerprint, response: &str) -> bool {
    let expected = expected_txt_record(fp);
    response.trim() == expected.trim()
}

/// Экспорт витрины: профиль + карточка в одном JSON для статического сайта.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Storefront {
    pub profile: ProfileV1,
    pub card: SignedBusinessCard,
    /// Дата экспорта (unix-сек).
    pub exported_at: u64,
}

impl Storefront {
    /// Собрать витрину из профиля и подписанной карточки.
    pub fn new(profile: ProfileV1, card: SignedBusinessCard, exported_at: u64) -> Self {
        Self { profile, card, exported_at }
    }

    /// JSON для статического хостинга.
    pub fn to_json(&self) -> Result<String, BusinessError> {
        serde_json::to_string_pretty(self).map_err(|e| BusinessError::Canonical(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use social_model::post::public_key_hex;

    const SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";

    fn author() -> Author {
        Author::from_public_key_hex(&public_key_hex(SEED).unwrap()).unwrap()
    }

    fn fp() -> Fingerprint {
        Fingerprint::from_public_key_hex(&public_key_hex(SEED).unwrap()).unwrap()
    }

    fn card() -> BusinessCardV1 {
        BusinessCardV1::new(
            author(),
            1_000,
            BusinessCategory::Cafe,
            vec![BusinessHours { weekday: 0, open: "09:00".into(), close: "18:00".into() }],
            BusinessContacts { phone: Some("+7-999-123-45-67".into()), email: None, address: None },
            vec![CatalogItem { sku: "coffee-1".into(), title: "Капучино".into(), price_kopecks: 29_900, in_stock: true }],
            vec![],
            Some("cafe.example.org".into()),
        )
        .unwrap()
    }

    #[test]
    fn card_sign_and_verify() {
        let signed = card().sign(SEED).unwrap();
        signed.verify().unwrap();
    }

    #[test]
    fn card_rejects_bad_weekday() {
        let mut c = card();
        c.hours[0].weekday = 7;
        assert!(c.validate().is_err());
    }

    #[test]
    fn card_rejects_bad_time() {
        let mut c = card();
        c.hours[0].open = "25:00".into();
        assert!(c.validate().is_err());
    }

    #[test]
    fn card_rejects_zero_price() {
        let mut c = card();
        c.catalog[0].price_kopecks = 0;
        assert!(c.validate().is_err());
    }

    #[test]
    fn card_rejects_bad_domain() {
        let mut c = card();
        c.domain = Some("bad..domain".into());
        assert!(c.validate().is_err());
    }

    #[test]
    fn txt_record_matches_expected() {
        let domain = "cafe.example.org";
        let expected = expected_txt_record(&fp());
        assert!(verify_txt_response(domain, &fp(), &expected));
        assert!(!verify_txt_response(domain, &fp(), "v=sf1; fp=wrong"));
    }

    #[test]
    fn txt_record_name_is_prefixed() {
        assert_eq!(txt_record_name("cafe.example.org"), "_sfera.cafe.example.org");
    }

    #[test]
    fn storefront_exports_json() {
        let profile = ProfileV1::new(
            author(),
            1_000,
            "Кафе",
            "Лучший кофе",
            None,
            vec![],
        )
        .unwrap();
        let signed = card().sign(SEED).unwrap();
        let store = Storefront::new(profile, signed, 2_000);
        let json = store.to_json().unwrap();
        assert!(json.contains("social_business"));
        assert!(json.contains("Капучино"));
    }

    #[test]
    fn card_id_is_deterministic() {
        let a = card().card_id();
        let b = card().card_id();
        assert_eq!(a, b);
        assert_eq!(a.len(), 64);
    }
}
