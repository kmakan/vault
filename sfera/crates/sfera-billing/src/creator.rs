//! Платный доступ создателя: подписанное право на контент (канал, рассылка,
//! сообщество, коммерческая страница, платное сообщение).
//!
//! Сервер видит только платёж, поэтому право приходит отдельным подписанным
//! токеном и проверяется локально. Цены и сроки в коде не живут: их присылает
//! каталог создателя, здесь — только форма и проверка подписи.
//!
//! Отзыв права — это прекращение выдачи ключей следующих эпох (`key_id`), а не
//! удаление уже доставленного контента. Это ограничение E2E, а не недоделка.

use serde::{Deserialize, Serialize};
use social_model::post as signing;
use social_model::{Author, Fingerprint};

/// Домен подписи отделяет право от поста, профиля и аттестации комментария.
pub const ENTITLEMENT_DOMAIN: &[u8] = b"sfera-creator-entitlement:v1\0";
pub const ENTITLEMENT_VERSION: u8 = 1;
const KEY_ID_HEX_LEN: usize = 64;

/// Что именно оплачено. Один тип токена на все платные потоки, чтобы клиент
/// проверял право одинаково и не заводил вторую систему доступа.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntitlementKind {
    Channel,
    Newsletter,
    Community,
    Business,
    PaidMessage,
    Tip,
}

/// Право подписчика на контент создателя на период.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatorEntitlement {
    pub v: u8,
    pub kind: EntitlementKind,
    /// Кто продаёт доступ.
    pub creator: Fingerprint,
    /// Кому выдан доступ.
    pub subject: Fingerprint,
    pub plan: String,
    /// Идентификатор эпохного ключа контента (32 байта, hex).
    pub key_id: String,
    pub period_start: u64,
    pub period_end: u64,
    pub issued_at: u64,
    /// Идентификатор платежа у провайдера. Не секрет и не карта.
    #[serde(default)]
    pub payment_id: String,
    pub sig: String,
}

impl CreatorEntitlement {
    /// Копия без подписи — ровно то, что подписывается и проверяется.
    #[must_use]
    pub fn unsigned(&self) -> Self {
        Self { sig: String::new(), ..self.clone() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntitlementError {
    UnsupportedVersion,
    EmptyPlan,
    BadKeyId,
    BadPeriod,
    BadSignature,
    WrongCreator,
    WrongSubject,
    NotYetValid,
    Expired,
}

impl std::fmt::Display for EntitlementError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::UnsupportedVersion => "entitlement version is not supported",
            Self::EmptyPlan => "entitlement plan is empty",
            Self::BadKeyId => "entitlement key id is not a 32-byte hex value",
            Self::BadPeriod => "entitlement period is empty or reversed",
            Self::BadSignature => "entitlement signature is invalid",
            Self::WrongCreator => "entitlement belongs to another creator",
            Self::WrongSubject => "entitlement belongs to another subject",
            Self::NotYetValid => "entitlement is not active yet",
            Self::Expired => "entitlement has expired",
        })
    }
}

impl std::error::Error for EntitlementError {}

/// Проверить форму и подпись токена. Издатель — ключ биллинг-сервиса; клиент
/// получает его публичную часть заранее и не доверяет полю внутри токена.
pub fn verify_entitlement(
    token: &CreatorEntitlement,
    issuer: &Author,
) -> Result<(), EntitlementError> {
    if token.v != ENTITLEMENT_VERSION {
        return Err(EntitlementError::UnsupportedVersion);
    }
    if token.plan.trim().is_empty() {
        return Err(EntitlementError::EmptyPlan);
    }
    if token.key_id.len() != KEY_ID_HEX_LEN
        || !token.key_id.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(EntitlementError::BadKeyId);
    }
    if token.period_end <= token.period_start {
        return Err(EntitlementError::BadPeriod);
    }
    if !signing::verify_with_domain(
        ENTITLEMENT_DOMAIN,
        &token.unsigned(),
        issuer,
        &token.sig,
    ) {
        return Err(EntitlementError::BadSignature);
    }
    Ok(())
}

/// Полная проверка права: подпись, владелец, получатель и окно действия.
/// `now` передаёт вызывающий код, а не токен: время — не часть доверия.
pub fn check_entitlement(
    token: &CreatorEntitlement,
    issuer: &Author,
    creator: &Fingerprint,
    subject: &Fingerprint,
    now: u64,
) -> Result<(), EntitlementError> {
    verify_entitlement(token, issuer)?;
    if !token.creator.same(creator) {
        return Err(EntitlementError::WrongCreator);
    }
    if !token.subject.same(subject) {
        return Err(EntitlementError::WrongSubject);
    }
    if now < token.period_start {
        return Err(EntitlementError::NotYetValid);
    }
    if now >= token.period_end {
        return Err(EntitlementError::Expired);
    }
    Ok(())
}

/// Конец нового периода при продлении. Активное право добавляет месяцы к
/// своему концу — оплаченные дни не сгорают и доступ не прерывается;
/// истёкшее или отсутствующее — считает от текущего момента. Решение о сроке
/// принимает ядро, не UI.
#[must_use]
pub fn renewal_end(
    existing: Option<&CreatorEntitlement>,
    now: u64,
    months: u16,
    month_secs: u64,
) -> u64 {
    let base = match existing {
        Some(token) if token.period_end > now => token.period_end,
        _ => now,
    };
    base + u64::from(months) * month_secs
}

/// Подписать право ключом издателя. В фазе «автор собирает сам» издатель —
/// сам создатель; после подключения кассы платформы — ключ биллинг-сервиса.
/// Поле `sig` всегда перезаписывается: подписать уже подписанный токен нельзя.
pub fn sign_entitlement(
    mut token: CreatorEntitlement,
    issuer_seed_hex: &str,
) -> Result<CreatorEntitlement, EntitlementError> {
    token.sig.clear();
    token.sig = signing::sign_with_domain(ENTITLEMENT_DOMAIN, issuer_seed_hex, &token)
        .map_err(|_| EntitlementError::BadSignature)?;
    Ok(token)
}

/// Ответ на вопрос «можно ли отдавать ключ этой эпохи сейчас».
#[must_use]
pub fn entitlement_active(
    token: &CreatorEntitlement,
    issuer: &Author,
    creator: &Fingerprint,
    subject: &Fingerprint,
    now: u64,
) -> bool {
    check_entitlement(token, issuer, creator, subject, now).is_ok()
}

// --- Каталог тарифов создателя ---------------------------------------------

/// Один тариф автора. Цена в копейках, без плавающей точки.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatorPlan {
    pub plan: String,
    pub title: String,
    pub kind: EntitlementKind,
    pub months: u16,
    pub kopecks: u64,
    pub currency: String,
}

/// Витрина автора: кому продаём и какие периоды есть.
///
/// `sig` подписывает сам создатель: цены и сроки идут через релей, и без
/// подписи посредник мог бы подменить сумму, оставив подпись права валидной.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreatorCatalog {
    pub creator: Fingerprint,
    pub plans: Vec<CreatorPlan>,
    #[serde(default)]
    pub sig: String,
}

impl CreatorCatalog {
    /// Копия без подписи — ровно то, что подписывается и проверяется.
    #[must_use]
    pub fn unsigned(&self) -> Self {
        Self { sig: String::new(), ..self.clone() }
    }
}

/// Домен подписи отделяет витрину тарифов от права и от поста.
pub const CATALOG_DOMAIN: &[u8] = b"sfera-creator-catalog:v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreatorCatalogError {
    Empty,
    EmptyPlan,
    DuplicatePlan,
    BadMonths,
    NonPositivePrice,
    EmptyCurrency,
    BadPrice,
    NotCreator,
    WrongCreator,
    BadSignature,
}

impl std::fmt::Display for CreatorCatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Empty => "creator catalog has no plans",
            Self::EmptyPlan => "creator plan id is empty",
            Self::DuplicatePlan => "creator plan is duplicated",
            Self::BadMonths => "creator plan period must be positive",
            Self::NonPositivePrice => "creator plan price must be positive",
            Self::EmptyCurrency => "creator plan currency is empty",
            Self::BadPrice => "creator plan price is not a decimal amount",
            Self::NotCreator => "catalog signer is not the catalog creator",
            Self::WrongCreator => "catalog creator differs from the expected creator",
            Self::BadSignature => "creator catalog signature is invalid",
        })
    }
}

impl std::error::Error for CreatorCatalogError {}

/// Проверить витрину до показа. Кривой каталог не должен превращаться в
/// бесплатную подписку или в тариф с нулевым сроком.
///
/// Подпись не проверяется: для неё есть `verify_catalog`, у которой есть
/// публичный ключ создателя. Здесь — только форма.
pub fn validate_creator_catalog(catalog: &CreatorCatalog) -> Result<(), CreatorCatalogError> {
    if catalog.plans.is_empty() {
        return Err(CreatorCatalogError::Empty);
    }
    let mut seen = std::collections::BTreeSet::new();
    for plan in &catalog.plans {
        if plan.plan.trim().is_empty() {
            return Err(CreatorCatalogError::EmptyPlan);
        }
        if plan.months == 0 {
            return Err(CreatorCatalogError::BadMonths);
        }
        if plan.kopecks == 0 {
            return Err(CreatorCatalogError::NonPositivePrice);
        }
        if plan.currency.trim().is_empty() {
            return Err(CreatorCatalogError::EmptyCurrency);
        }
        if !seen.insert((plan.plan.as_str(), plan.months)) {
            return Err(CreatorCatalogError::DuplicatePlan);
        }
    }
    Ok(())
}

/// Разобрать цену из формы автора в копейки: `299`, `299.50`, `299,50`.
///
/// Перевод денег — правило, поэтому он в Rust, а не в UI. Точка и запятая
/// равнозначны, больше двух знаков после разделителя — ошибка, а не округление:
/// автор должен видеть ровно ту цену, которую подписал.
pub fn parse_price_kopecks(amount: &str) -> Result<u64, CreatorCatalogError> {
    let normalized = amount.trim().replace(',', ".");
    if normalized.is_empty() {
        return Err(CreatorCatalogError::BadPrice);
    }
    let mut parts = normalized.split('.');
    let rubles = parts.next().unwrap_or_default();
    let fraction = parts.next().unwrap_or_default();
    if parts.next().is_some()
        || rubles.is_empty()
        || !rubles.bytes().all(|b| b.is_ascii_digit())
        || fraction.len() > 2
        || !fraction.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(CreatorCatalogError::BadPrice);
    }
    let rubles: u64 = rubles.parse().map_err(|_| CreatorCatalogError::BadPrice)?;
    let fraction: u64 = match fraction.len() {
        0 => 0,
        1 => fraction.parse::<u64>().map_err(|_| CreatorCatalogError::BadPrice)? * 10,
        _ => fraction.parse().map_err(|_| CreatorCatalogError::BadPrice)?,
    };
    let kopecks = rubles
        .checked_mul(100)
        .and_then(|value| value.checked_add(fraction))
        .ok_or(CreatorCatalogError::BadPrice)?;
    if kopecks == 0 {
        return Err(CreatorCatalogError::NonPositivePrice);
    }
    Ok(kopecks)
}

/// Подписать витрину ключом создателя. Проверяется, что ключ действительно
/// принадлежит указанному в каталоге создателю: иначе автор мог бы подписать
/// витрину чужим отпечатком.
pub fn sign_creator_catalog(
    catalog: &CreatorCatalog,
    creator_seed_hex: &str,
) -> Result<CreatorCatalog, CreatorCatalogError> {
    let pub_key =
        signing::public_key_hex(creator_seed_hex).map_err(|_| CreatorCatalogError::BadSignature)?;
    let derived =
        Fingerprint::from_public_key_hex(&pub_key).map_err(|_| CreatorCatalogError::BadSignature)?;
    if !derived.same(&catalog.creator) {
        return Err(CreatorCatalogError::NotCreator);
    }
    let mut signed = catalog.unsigned();
    signed.sig = signing::sign_with_domain(CATALOG_DOMAIN, creator_seed_hex, &signed.unsigned())
        .map_err(|_| CreatorCatalogError::BadSignature)?;
    Ok(signed)
}

/// Проверить подпись витрины публичным ключом создателя.
///
/// Каталог приходит с релея, поэтому клиент обязан проверить подпись ДО
/// показа цены: иначе посредник подменит сумму, а право останется валидным.
pub fn verify_creator_catalog(
    catalog: &CreatorCatalog,
    creator: &Author,
) -> Result<(), CreatorCatalogError> {
    validate_creator_catalog(catalog)?;
    if !creator.fp.same(&catalog.creator) {
        return Err(CreatorCatalogError::WrongCreator);
    }
    if !signing::verify_with_domain(
        CATALOG_DOMAIN,
        &catalog.unsigned(),
        creator,
        &catalog.sig,
    ) {
        return Err(CreatorCatalogError::BadSignature);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ISSUER_SEED: &str = "0900000000000000000000000000000000000000000000000000000000000009";
    const CREATOR_SEED: &str = "0100000000000000000000000000000000000000000000000000000000000001";
    const SUBJECT_SEED: &str = "0200000000000000000000000000000000000000000000000000000000000002";

    fn fp(seed: &str) -> Fingerprint {
        Fingerprint::from_public_key_hex(&signing::public_key_hex(seed).unwrap()).unwrap()
    }

    fn issuer() -> Author {
        Author::from_public_key_hex(&signing::public_key_hex(ISSUER_SEED).unwrap()).unwrap()
    }

    fn token() -> CreatorEntitlement {
        let mut token = CreatorEntitlement {
            v: ENTITLEMENT_VERSION,
            kind: EntitlementKind::Channel,
            creator: fp(CREATOR_SEED),
            subject: fp(SUBJECT_SEED),
            plan: "monthly".into(),
            key_id: "ab".repeat(32),
            period_start: 1_000,
            period_end: 1_000 + 30 * 86_400,
            issued_at: 999,
            payment_id: "pay_123".into(),
            sig: String::new(),
        };
        token.sig =
            signing::sign_with_domain(ENTITLEMENT_DOMAIN, ISSUER_SEED, &token).unwrap();
        token
    }

    #[test]
    fn entitlement_is_signed_by_the_issuer_and_resign_replaces_signature() {
        let unsigned = CreatorEntitlement { sig: String::new(), ..token() };
        let signed = sign_entitlement(unsigned, ISSUER_SEED).unwrap();
        assert_eq!(verify_entitlement(&signed, &issuer()), Ok(()));

        let mut changed = signed.clone();
        changed.period_end += 86_400;
        assert_eq!(
            verify_entitlement(&changed, &issuer()),
            Err(EntitlementError::BadSignature),
            "изменённый срок без новой подписи не действует"
        );
        let resigned = sign_entitlement(changed, ISSUER_SEED).unwrap();
        assert_ne!(resigned.sig, signed.sig);
        assert_eq!(verify_entitlement(&resigned, &issuer()), Ok(()));
    }

    #[test]
    fn valid_entitlement_is_active_inside_its_period() {
        let token = token();
        assert_eq!(verify_entitlement(&token, &issuer()), Ok(()));
        assert!(entitlement_active(
            &token,
            &issuer(),
            &fp(CREATOR_SEED),
            &fp(SUBJECT_SEED),
            2_000,
        ));
    }

    #[test]
    fn expired_and_not_yet_valid_are_distinguished() {
        let token = token();
        assert_eq!(
            check_entitlement(&token, &issuer(), &fp(CREATOR_SEED), &fp(SUBJECT_SEED), 999),
            Err(EntitlementError::NotYetValid)
        );
        assert_eq!(
            check_entitlement(
                &token,
                &issuer(),
                &fp(CREATOR_SEED),
                &fp(SUBJECT_SEED),
                token.period_end,
            ),
            Err(EntitlementError::Expired)
        );
    }

    #[test]
    fn entitlement_cannot_be_reused_for_another_subject_or_creator() {
        let token = token();
        let other = fp("0300000000000000000000000000000000000000000000000000000000000003");
        assert_eq!(
            check_entitlement(&token, &issuer(), &fp(CREATOR_SEED), &other, 2_000),
            Err(EntitlementError::WrongSubject)
        );
        assert_eq!(
            check_entitlement(&token, &issuer(), &other, &fp(SUBJECT_SEED), 2_000),
            Err(EntitlementError::WrongCreator)
        );
    }

    #[test]
    fn any_field_change_breaks_the_signature() {
        let mut token = token();
        token.plan = "annual".into();
        assert_eq!(
            verify_entitlement(&token, &issuer()),
            Err(EntitlementError::BadSignature)
        );
    }

    #[test]
    fn token_signed_for_another_domain_is_rejected() {
        let mut token = token();
        token.sig = signing::sign_with_domain(b"other-domain:v1\0", ISSUER_SEED, &token.unsigned())
            .unwrap();
        assert_eq!(
            verify_entitlement(&token, &issuer()),
            Err(EntitlementError::BadSignature)
        );
    }

    #[test]
    fn malformed_key_id_is_rejected_before_signature_use() {
        let mut token = token();
        token.key_id = "ab".repeat(16);
        assert_eq!(
            verify_entitlement(&token, &issuer()),
            Err(EntitlementError::BadKeyId)
        );
    }

    fn catalog() -> CreatorCatalog {
        CreatorCatalog {
            creator: fp(CREATOR_SEED),
            plans: vec![CreatorPlan {
                plan: "monthly".into(),
                title: "Месяц".into(),
                kind: EntitlementKind::Channel,
                months: 1,
                kopecks: 29_900,
                currency: "RUB".into(),
            }],
            sig: String::new(),
        }
    }

    #[test]
    fn creator_catalog_rejects_zero_price_and_duplicates() {
        assert_eq!(validate_creator_catalog(&catalog()), Ok(()));

        let mut free = catalog();
        free.plans[0].kopecks = 0;
        assert_eq!(
            validate_creator_catalog(&free),
            Err(CreatorCatalogError::NonPositivePrice)
        );

        let mut duplicate = catalog();
        duplicate.plans.push(catalog().plans[0].clone());
        assert_eq!(
            validate_creator_catalog(&duplicate),
            Err(CreatorCatalogError::DuplicatePlan)
        );
    }

    #[test]
    fn creator_catalog_signature_roundtrip_and_tampering() {
        let signed =
            sign_creator_catalog(&catalog(), CREATOR_SEED).expect("каталог подписан");
        assert!(!signed.sig.is_empty());
        let author = Author::from_public_key_hex(&signing::public_key_hex(CREATOR_SEED).unwrap())
            .unwrap();
        assert_eq!(verify_creator_catalog(&signed, &author), Ok(()));

        let mut tampered = signed.clone();
        tampered.plans[0].kopecks += 1;
        assert_eq!(
            verify_creator_catalog(&tampered, &author),
            Err(CreatorCatalogError::BadSignature)
        );

        let mut wrong = signed.clone();
        wrong.creator = fp(SUBJECT_SEED);
        assert_eq!(
            verify_creator_catalog(&wrong, &author),
            Err(CreatorCatalogError::WrongCreator)
        );
    }

    #[test]
    fn creator_catalog_wrong_signer_is_rejected() {
        assert_eq!(
            sign_creator_catalog(&catalog(), SUBJECT_SEED),
            Err(CreatorCatalogError::NotCreator)
        );
    }

    #[test]
    fn price_is_parsed_from_the_authors_form() {
        assert_eq!(parse_price_kopecks("299"), Ok(29_900));
        assert_eq!(parse_price_kopecks("299.5"), Ok(29_950));
        assert_eq!(parse_price_kopecks("299,50"), Ok(29_950));
        assert_eq!(parse_price_kopecks(" 0.01 "), Ok(1));
    }

    #[test]
    fn malformed_or_zero_price_is_rejected_not_rounded() {
        assert_eq!(parse_price_kopecks("0"), Err(CreatorCatalogError::NonPositivePrice));
        assert_eq!(parse_price_kopecks(""), Err(CreatorCatalogError::BadPrice));
        assert_eq!(parse_price_kopecks("299.999"), Err(CreatorCatalogError::BadPrice));
        assert_eq!(parse_price_kopecks("2.9.9"), Err(CreatorCatalogError::BadPrice));
        assert_eq!(parse_price_kopecks("-1"), Err(CreatorCatalogError::BadPrice));
        assert_eq!(parse_price_kopecks("десять"), Err(CreatorCatalogError::BadPrice));
    }

    #[test]
    fn renewal_extends_an_active_period_and_restarts_an_expired_one() {
        let token = token();
        let month = 30 * 86_400;
        let active = renewal_end(Some(&token), token.period_start + 10, 1, month);
        assert_eq!(
            active,
            token.period_end + month,
            "продление добавляет срок, не сжигая оплаченные дни"
        );

        let expired = renewal_end(Some(&token), token.period_end + 1, 1, month);
        assert_eq!(
            expired,
            token.period_end + 1 + month,
            "после истечения срок считается от текущего момента"
        );
        assert_eq!(renewal_end(None, 5_000, 2, month), 5_000 + 2 * month);
    }
}
