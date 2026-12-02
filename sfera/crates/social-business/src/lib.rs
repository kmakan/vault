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
use social_profile::ProfileLink;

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
    /// Подпись профиля не сходится с владельцем карточки.
    ProfileSignature,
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
            Self::ProfileSignature => f.write_str("profile signature is invalid"),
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

/// Версия транспортного конверта карточки.
pub const ENVELOPE_VERSION: u8 = 1;

/// Адресный конверт с подписанной карточкой организации.
///
/// Карточка подписана автором и сама по себе самодостаточна, но inbox не
/// может угадать, что именно пришло в письме: без отдельной формы конверта
/// её пытались бы принять как профиль или пост. `v` фиксирует формат, а
/// проверка подписи остаётся обязательной и здесь — разбор без неё не
/// возвращает карточку.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusinessCardEnvelope {
    pub v: u8,
    pub card: SignedBusinessCard,
}

impl BusinessCardEnvelope {
    #[must_use]
    pub fn new(card: SignedBusinessCard) -> Self {
        Self {
            v: ENVELOPE_VERSION,
            card,
        }
    }

    pub fn to_json(&self) -> Result<String, BusinessError> {
        serde_json::to_string(self).map_err(|e| BusinessError::Canonical(e.to_string()))
    }

    /// Разобрать конверт: версия, форма карточки и подпись автора.
    /// Подменённая карточка или чужой payload карточкой не становятся.
    pub fn parse_json(text: &str) -> Result<Self, BusinessError> {
        let envelope: Self =
            serde_json::from_str(text).map_err(|e| BusinessError::Canonical(e.to_string()))?;
        if envelope.v != ENVELOPE_VERSION {
            return Err(BusinessError::InvalidVersion(envelope.v));
        }
        envelope.card.verify()?;
        Ok(envelope)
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
    /// Именно подписанный профиль: третий участник должен уметь проверить
    /// обе подписи, а не верить хостеру страницы на слово.
    pub profile: social_profile::SignedProfile,
    pub card: SignedBusinessCard,
    /// Дата экспорта (unix-сек).
    pub exported_at: u64,
}

impl Storefront {
    /// Собрать витрину из профиля и подписанной карточки.
    pub fn new(
        profile: social_profile::SignedProfile,
        card: SignedBusinessCard,
        exported_at: u64,
    ) -> Self {
        Self { profile, card, exported_at }
    }

    /// JSON для статического хостинга.
    pub fn to_json(&self) -> Result<String, BusinessError> {
        serde_json::to_string_pretty(self).map_err(|e| BusinessError::Canonical(e.to_string()))
    }

    /// Одна самодостаточная HTML-страница витрины.
    ///
    /// Правила, которые держит этот экспорт (и которые легко нарушить шаблоном):
    /// 1. всё динамическое экранируется — имя, адрес каталога и ссылки приходят
    ///    от пользователя;
    /// 2. страница не тянет внешних ресурсов (ни шрифтов, ни скриптов);
    /// 3. ссылкой становится только `https://`; `javascript:` и прочее
    ///    остаётся текстом;
    /// 4. про домен страница говорит ровно то, что знает: он указан в карточке.
    ///    Проверка DNS живёт отдельно, и экспорт не имеет права писать
    ///    «домен подтверждён».
    pub fn to_html(&self) -> Result<String, BusinessError> {
        self.to_html_with_avatar(None)
    }

    /// Та же страница с аватаром внутри (data URI).
    ///
    /// Ограничения осознанные: только известные image-типы и не больше
    /// `AVATAR_EMBED_LIMIT` байт. Иначе экспорт «одного файла» превращается в
    /// страницу на десять мегабайт, а SVG/HTML в data URI — в вектор атаки.
    pub fn to_html_with_avatar(
        &self,
        avatar: Option<(&str, &[u8])>,
    ) -> Result<String, BusinessError> {
        // Экспорт не имеет права выпустить страницу, которая утверждает
        // «подпись можно проверить», но сама подпись не проходит.
        if !social_profile::verify_profile(&self.profile) {
            return Err(BusinessError::ProfileSignature);
        }
        self.card.verify()?;
        let profile = &self.profile.profile;
        let mut out = String::with_capacity(4096);
        let title = if profile.display_name.trim().is_empty() {
            "Витрина".to_string()
        } else {
            esc(&profile.display_name)
        };
        out.push_str("<!DOCTYPE html>\n<html lang=\"ru\"><head><meta charset=\"utf-8\">");
        out.push_str(
            "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">",
        );
        let avatar = avatar.filter(|(mime, bytes)| {
            is_image_mime(mime) && !bytes.is_empty() && bytes.len() <= AVATAR_EMBED_LIMIT
        });
        let csp = if avatar.is_some() {
            "default-src 'none'; style-src 'unsafe-inline'; img-src data:"
        } else {
            "default-src 'none'; style-src 'unsafe-inline'"
        };
        out.push_str("<meta http-equiv=\"Content-Security-Policy\" content=\"");
        out.push_str(csp);
        out.push_str("\">");
        out.push_str("<title>");
        out.push_str(&title);
        out.push_str("</title><style>");
        out.push_str(
            "body{font:16px/1.5 system-ui,sans-serif;margin:0;padding:2rem;max-width:46rem;\
             color:#111}h1{font-size:1.6rem;margin:0 0 .25rem}h2{font-size:1.1rem;margin:2rem 0 .5rem}\
             .muted{color:#555}table{border-collapse:collapse}td{padding:.15rem 1rem .15rem 0}\
             .sig{font-family:ui-monospace,monospace;font-size:.75rem;color:#555;word-break:break-all}",
        );
        out.push_str("</style></head><body>");
        if let Some((mime, bytes)) = avatar {
            const ENGINE: base64::engine::general_purpose::GeneralPurpose =
                base64::engine::general_purpose::STANDARD;
            out.push_str("<img alt=\"\" width=\"96\" height=\"96\" style=\"border-radius:8px;object-fit:cover\" src=\"data:");
            out.push_str(&esc(mime));
            out.push_str(";base64,");
            out.push_str(&base64::Engine::encode(&ENGINE, bytes));
            out.push_str("\">");
        }
        out.push_str("<h1>");
        out.push_str(&title);
        out.push_str("</h1>");
        if !profile.bio.trim().is_empty() {
            out.push_str("<p>");
            out.push_str(&esc(&profile.bio));
            out.push_str("</p>");
        }

        let card = &self.card.card;
        if let Some(domain) = card.domain.as_deref().filter(|d| !d.trim().is_empty()) {
            out.push_str(
                "<p class=\"muted\">Домен из карточки: ",
            );
            out.push_str(&esc(domain));
            out.push_str("; подтверждение домена проверяется отдельно.</p>");
        }

        if !card.catalog.is_empty() {
            out.push_str("<h2>Каталог</h2><table><thead><tr><th>Товар</th><th>Цена</th><th></th></tr></thead><tbody>");
            for item in &card.catalog {
                out.push_str("<tr><td>");
                out.push_str(&esc(&item.title));
                out.push_str("</td><td>");
                out.push_str(&price(item.price_kopecks));
                out.push_str("</td><td class=\"muted\">");
                out.push_str(if item.in_stock { "в наличии" } else { "нет" });
                out.push_str("</td></tr>");
            }
            out.push_str("</tbody></table>");
        }

        if !card.hours.is_empty() {
            out.push_str("<h2>Часы работы</h2><table>");
            for hours in &card.hours {
                out.push_str("<tr><td>");
                out.push_str(weekday(hours.weekday));
                out.push_str("</td><td>");
                out.push_str(&esc(&hours.open));
                out.push_str("–");
                out.push_str(&esc(&hours.close));
                out.push_str("</td></tr>");
            }
            out.push_str("</table>");
        }

        let contacts = &card.contacts;
        if contacts.phone.is_some() || contacts.email.is_some() || contacts.address.is_some() {
            out.push_str("<h2>Контакты</h2><table>");
            for (label, value) in [
                ("Телефон", contacts.phone.as_deref()),
                ("Почта", contacts.email.as_deref()),
                ("Адрес", contacts.address.as_deref()),
            ] {
                if let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) {
                    out.push_str("<tr><td class=\"muted\">");
                    out.push_str(label);
                    out.push_str("</td><td>");
                    out.push_str(&esc(value));
                    out.push_str("</td></tr>");
                }
            }
            out.push_str("</table>");
        }

        if !card.links.is_empty() {
            out.push_str("<h2>Ссылки</h2><ul>");
            for link in &card.links {
                out.push_str("<li>");
                out.push_str(&esc(if link.label.trim().is_empty() {
                    &link.url
                } else {
                    &link.label
                }));
                // Ссылкой становится только https: остальные схемы
                // (javascript:, data:) остаются текстом.
                if link.url.trim().starts_with("https://") {
                    out.push_str(" — <a rel=\"noopener noreferrer nofollow\" href=\"");
                    out.push_str(&esc(link.url.trim()));
                    out.push_str("\">");
                    out.push_str(&esc(link.url.trim()));
                    out.push_str("</a>");
                }
                out.push_str("</li>");
            }
            out.push_str("</ul>");
        }

        out.push_str("<h2>Как проверить</h2><p class=\"muted\">Страница собрана из подписанных профиля и карточки. \
                      Подпись проверяется публичным ключом владельца — он указан ниже; \
                      приложение Sfera делает это само.</p>");
        out.push_str("<p class=\"sig\">");
        out.push_str(&esc(profile.author.fp.as_str()));
        out.push_str("<br>");
        out.push_str(&esc(&self.profile.sig));
        out.push_str("<br>");
        out.push_str(&esc(&self.card.sig));
        out.push_str("</p></body></html>\n");
        Ok(out)
    }
}

/// Сколько байт аватара готовы встроить в страницу.
pub const AVATAR_EMBED_LIMIT: usize = 64 * 1024;

/// Типы, которые браузер покажет как картинку и не исполнит как документ.
fn is_image_mime(mime: &str) -> bool {
    matches!(
        mime.trim().to_ascii_lowercase().as_str(),
        "image/png" | "image/jpeg" | "image/webp" | "image/gif" | "image/avif"
    )
}

/// Экранировать текст для HTML. Одна функция на всю страницу, чтобы не
/// появилось «в этом месте забыли».
fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Копейки → рубли без float: «299», «299,50».
fn price(kopecks: u64) -> String {
    let rubles = kopecks / 100;
    let cents = kopecks % 100;
    if cents == 0 {
        format!("{rubles} ₽")
    } else {
        format!("{rubles},{cents:02} ₽")
    }
}

fn weekday(day: u8) -> &'static str {
    match day {
        0 => "Пн",
        1 => "Вт",
        2 => "Ср",
        3 => "Чт",
        4 => "Пт",
        5 => "Сб",
        6 => "Вс",
        _ => "?",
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
        let profile = social_profile::compose(SEED, 1_000, "Кафе", "Лучший кофе", None, vec![])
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

    /// Конверт — не просто упаковка: разбор обязан проверить подпись, иначе
    /// подменённый каталог доедет до покупателя как «каталог продавца».
    #[test]
    fn envelope_round_trip_verifies_signature() {
        let signed = card().sign(SEED).unwrap();
        let json = BusinessCardEnvelope::new(signed.clone()).to_json().unwrap();
        let parsed = BusinessCardEnvelope::parse_json(&json).unwrap();
        assert_eq!(parsed.v, ENVELOPE_VERSION);
        assert_eq!(parsed.card, signed);
    }

    #[test]
    fn envelope_rejects_tampered_card_unknown_version_and_foreign_payload() {
        let mut tampered = card().sign(SEED).unwrap();
        tampered.card.catalog[0].price_kopecks = 1;
        let json = BusinessCardEnvelope::new(tampered).to_json().unwrap();
        assert!(BusinessCardEnvelope::parse_json(&json).is_err());

        let mut envelope = BusinessCardEnvelope::new(card().sign(SEED).unwrap());
        envelope.v = ENVELOPE_VERSION + 1;
        assert!(BusinessCardEnvelope::parse_json(&envelope.to_json().unwrap()).is_err());

        // Профиль и пост не должны разбираться как карточка: у конверта
        // обязано быть поле card с подписанной формой.
        assert!(BusinessCardEnvelope::parse_json(r#"{"v":1,"profile":{}}"#).is_err());
        assert!(BusinessCardEnvelope::parse_json(r#"{"v":1}"#).is_err());
    }
}

#[cfg(test)]
mod html_tests {
    use super::*;
    use social_model::post::public_key_hex;

    const SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";

    fn author() -> Author {
        Author::from_public_key_hex(&public_key_hex(SEED).unwrap()).unwrap()
    }

    fn storefront(profile: social_profile::SignedProfile, card: BusinessCardV1) -> Storefront {
        Storefront::new(profile, card.sign(SEED).unwrap(), 2_000)
    }

    fn profile(name: &str, bio: &str, links: Vec<ProfileLink>) -> social_profile::SignedProfile {
        social_profile::compose(SEED, 1_000, name, bio, None, links).unwrap()
    }

    fn card(links: Vec<ProfileLink>) -> BusinessCardV1 {
        BusinessCardV1::new(
            author(),
            1_000,
            BusinessCategory::Cafe,
            vec![BusinessHours { weekday: 0, open: "09:00".into(), close: "18:00".into() }],
            BusinessContacts {
                phone: Some("+7-999-123-45-67".into()),
                email: None,
                address: None,
            },
            vec![
                CatalogItem { sku: "coffee-1".into(), title: "Капучино".into(), price_kopecks: 29_900, in_stock: true },
                CatalogItem { sku: "coffee-2".into(), title: "Латте".into(), price_kopecks: 31_050, in_stock: false },
            ],
            links,
            Some("cafe.example.org".into()),
        )
        .unwrap()
    }

    #[test]
    fn user_text_is_escaped_everywhere() {
        let html = storefront(
            profile("<script>alert(1)</script>", "био & <b>жирно</b>", vec![]),
            card(vec![]),
        )
        .to_html()
        .unwrap();
        assert!(!html.contains("<script"), "скрипт не должен попасть в разметку");
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(html.contains("био &amp; &lt;b&gt;жирно&lt;/b&gt;"));
    }

    #[test]
    fn page_is_self_contained() {
        let html = storefront(profile("Кафе", "", vec![]), card(vec![])).to_html().unwrap();
        assert!(html.contains("Content-Security-Policy"));
        assert!(html.contains("default-src 'none'"));
        assert!(!html.contains("<script"));
        assert!(!html.contains("<link"), "внешние стили не тянутся");
        assert!(!html.contains("src="));
    }

    #[test]
    fn only_https_links_become_anchors() {
        let html = storefront(
            profile("Кафе", "", vec![]),
            card(vec![
                ProfileLink { label: "сайт".into(), url: "https://cafe.example.org/menu".into() },
                ProfileLink { label: "плохая".into(), url: "javascript:alert(1)".into() },
            ]),
        )
        .to_html()
        .unwrap();
        assert!(html.contains("href=\"https://cafe.example.org/menu\""));
        assert!(
            !html.contains("href=\"javascript:"),
            "javascript: не должно становиться ссылкой"
        );
        assert!(html.contains("rel=\"noopener noreferrer nofollow\""));
    }

    #[test]
    fn prices_are_rendered_from_kopecks_without_floats() {
        let html = storefront(profile("Кафе", "", vec![]), card(vec![])).to_html().unwrap();
        assert!(html.contains("299 ₽"), "29 900 копеек");
        assert!(html.contains("310,50 ₽"), "31 050 копеек");
        assert!(html.contains("нет</td></tr>"), "нет в наличии");
    }

    /// Аватар встраивается только как известный image-тип и только в разумном
    /// размере: иначе «один файл» станет тяжёлым, а data: со SVG/HTML — дырой.
    #[test]
    fn avatar_is_embedded_only_when_safe() {
        let store = storefront(profile("Кафе", "", vec![]), card(vec![]));
        let png = [0x89u8, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3];

        let html = store.to_html_with_avatar(Some(("image/png", &png))).unwrap();
        assert!(html.contains("img-src data:"), "CSP должен разрешать data: только с картинкой");
        let encoded = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, png);
        assert!(html.contains(&format!("src=\"data:image/png;base64,{encoded}\"")));

        // Без аватара — и в CSP нет img-src.
        let plain = store.to_html().unwrap();
        assert!(!plain.contains("img-src"));
        assert!(!plain.contains("data:image"));

        // SVG — документ, а не картинка: не встраиваем.
        let svg = b"<svg onload=alert(1)>";
        let html = store
            .to_html_with_avatar(Some(("image/svg+xml", svg)))
            .unwrap();
        assert!(!html.contains("data:image"), "svg в data: не встраивается");

        // Слишком большой файл — не встраиваем, страница остаётся лёгкой.
        let big = vec![0u8; AVATAR_EMBED_LIMIT + 1];
        let html = store.to_html_with_avatar(Some(("image/png", &big))).unwrap();
        assert!(!html.contains("data:image"));
        assert!(html.len() < AVATAR_EMBED_LIMIT, "страница не потянула лишнее");
    }

    /// Страница утверждает «подпись можно проверить» — значит экспорт обязан
    /// сам её проверить. Подменённый профиль и подменённая карточка отбиваются.
    #[test]
    fn export_refuses_broken_signatures() {
        let signed_profile = profile("Кафе", "", vec![]);
        let mut tampered_profile = signed_profile.clone();
        tampered_profile.profile.bio = "другое био".into();
        let err = Storefront::new(
            tampered_profile,
            card(vec![]).sign(SEED).unwrap(),
            2_000,
        )
        .to_html()
        .unwrap_err();
        assert!(format!("{err}").contains("profile signature"));

        let mut tampered_card = card(vec![]).sign(SEED).unwrap();
        tampered_card.card.contacts.phone = Some("+7-000".into());
        let err = Storefront::new(signed_profile, tampered_card, 2_000)
            .to_html()
            .unwrap_err();
        assert!(format!("{err}").contains("business card signature"));
    }

    /// JSON-экспорт обязан нести обе подписи: иначе получатель не сможет
    /// проверить ничего, кроме собственных слов хостера.
    #[test]
    fn json_export_carries_both_signatures() {
        let store = storefront(profile("Кафе", "", vec![]), card(vec![]));
        let json = store.to_json().unwrap();
        assert!(json.contains("\"sig\""), "подписи в JSON");
        assert_eq!(json.matches("\"sig\"").count(), 2, "профиль и карточка");
    }

    /// Экспорт не имеет права утверждать проверку домена: DNS-проверка живёт
    /// отдельно от карточки, и «подтверждён» здесь было бы ложью.
    #[test]
    fn domain_is_stated_as_claimed_not_verified() {
        let html = storefront(profile("Кафе", "", vec![]), card(vec![])).to_html().unwrap();
        assert!(html.contains("cafe.example.org"));
        assert!(html.contains("проверяется отдельно"));
        assert!(!html.to_lowercase().contains("домен подтверждён"));
        assert!(!html.to_lowercase().contains("verified"));
    }
}
