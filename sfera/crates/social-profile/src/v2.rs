//! Профиль версии 2 — широкий профиль Sfera (14 полей вместо 4), плюс
//! политика видимости (`visibility`) и место хранения контента (`storage`).
//!
//! Модуль отдельный от `ProfileV1`: правка широкого профиля не трогает ни
//! форму v1, ни её подпись, ни книгу профилей. Формат v2 — сознательно новая
//! версия: старый клиент, не знающий новых полей, не должен считать подпись
//! v2 «поддельной» (он скажет «версия не поддерживается» — это разные вещи).
//!
//! Подпись — в своём домене `sfera-profile:v2\0`, поэтому подпись v1 нельзя
//! предъявить как подпись v2 и наоборот. Канонизация та же, что у v1: JCS
//! через `social_model::canonical::canonical_bytes`.
//!
//! Правило сериализации: все необязательные поля пропускаются, когда пусты
//! (`skip_serializing_if`), иначе пустое поле меняло бы байты подписи и
//! «одинаковый» профиль с разными пустыми полями давал бы разную подпись.

use std::fmt;

use social_model::{post as signing, Author, FORMAT_VERSION};
use storage_api::BlobId;

use crate::{AvatarRef, ProfileLink, MAX_NAME_CHARS};

/// Тип конверта тот же, что у v1: это по-прежнему профиль.
use crate::PROFILE_KIND;

/// Версия формата широкого профиля.
pub const FORMAT_VERSION_V2: u8 = 2;
/// Домен подписи профиля v2 — отдельный от v1.
pub const SIGN_DOMAIN_V2: &[u8] = b"sfera-profile:v2\0";

pub const MAX_BIO_V2_CHARS: usize = 300;
pub const MAX_STATUS_CHARS: usize = 70;
pub const MAX_LOCATION_CHARS: usize = 64;
pub const MAX_OCCUPATION_CHARS: usize = 120;
pub const MAX_PRIVONOUNS_CHARS: usize = 32;
pub const MAX_INTERESTS: usize = 10;
pub const MAX_INTEREST_CHARS: usize = 32;
pub const MAX_LANGUAGES: usize = 8;
pub const USERNAME_MIN: usize = 3;
pub const USERNAME_MAX: usize = 30;

/// Кто видит профиль и ленту.
///
/// `Contacts` — по умолчанию (как v1: только контакты/разрешённые).
/// `Public` — открыт всем желающим посмотреть, без знакомства (бизнес,
/// публичные люди, медиа). Личные сообщения публичность не открывает.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    Contacts,
    Public,
}

impl Default for Visibility {
    fn default() -> Self {
        Visibility::Contacts
    }
}

/// Где лежит контент аккаунта (посты/медиа).
///
/// `Device` — только на устройстве владельца: доступно, пока оно в сети.
/// `Cloud` — копия в облачном хранилище (платное Sfera Storage): доступно
/// всегда в пределах прав.
/// `Mixed` — часть в облаке, часть на устройстве.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Storage {
    Device,
    Cloud,
    Mixed,
}

impl Default for Storage {
    fn default() -> Self {
        Storage::Device
    }
}

fn is_default_visibility(v: &Visibility) -> bool {
    *v == Visibility::default()
}
fn is_default_storage(s: &Storage) -> bool {
    *s == Storage::default()
}

/// Профиль версии 2: широкая анкета. Подписывается целиком.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProfileV2 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub author: Author,
    pub ts: u64,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bio: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<AvatarRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<ProfileLink>,
    /// Уникальный ник (см. §3 дизайна): `@username` или `@username@relay`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Короткий статус «что делаю сейчас» (как в Telegram).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Обложка/баннер профиля.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<AvatarRef>,
    /// Город/страна, свободный текст.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// Дата рождения `YYYY-MM-DD` (никогда не обязательна).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub birth_date: Option<String>,
    /// Кто по жизни / должность.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occupation: Option<String>,
    /// Интересы-теги.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interests: Vec<String>,
    /// Местоимения (он/она/они).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pronouns: Option<String>,
    /// Языки профиля (коды из общего списка ru/en/zh).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// Видимость профиля и ленты.
    #[serde(default, skip_serializing_if = "is_default_visibility")]
    pub visibility: Visibility,
    /// Где лежит контент аккаунта.
    #[serde(default, skip_serializing_if = "is_default_storage")]
    pub storage: Storage,
}

/// Ошибки формы широкого профиля — отдельный тип, чтобы добавление полей v2
/// не меняло `ProfileError` и не ломало чужие `match` по нему.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileV2Error {
    ReusesV1(ProfileErrorLike),
    InvalidVersion(u8),
    InvalidKind(String),
    EmptyName,
    NameTooLong { max: usize },
    BioTooLong { max: usize },
    TooManyLinks { max: usize },
    EmptyLinkLabel,
    LabelTooLong { max: usize },
    BadUrl(String),
    EmptyAvatarMime,
    EmptyAvatar,
    EmptyCoverMime,
    EmptyCover,
    BadUsername,
    FieldTooLong { field: &'static str, max: usize },
    TooManyInterests { max: usize },
    BadInterest,
    TooManyLanguages { max: usize },
    BadLanguage(String),
    BadBirthDate(String),
    BadAuthor(String),
    Sign(String),
    InvalidSignature,
    Canonical(String),
}

/// Мини-зеркало ошибок v1 для случая «передали v1-ошибку» — чтобы не тащить
/// сюда зависимость на все варианты `ProfileError` в публичном виде.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileErrorLike(pub String);

impl fmt::Display for ProfileV2Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReusesV1(m) => write!(f, "profile v1 validation failed: {}", m.0),
            Self::InvalidVersion(v) => write!(f, "unsupported profile v2 version: {v}"),
            Self::InvalidKind(k) => write!(f, "unsupported profile type: {k}"),
            Self::EmptyName => f.write_str("display_name must not be empty"),
            Self::NameTooLong { max } => write!(f, "display_name exceeds {max} chars"),
            Self::BioTooLong { max } => write!(f, "bio exceeds {max} chars"),
            Self::TooManyLinks { max } => write!(f, "too many links (max {max})"),
            Self::EmptyLinkLabel => f.write_str("link label must not be empty"),
            Self::LabelTooLong { max } => write!(f, "link label exceeds {max} chars"),
            Self::BadUrl(u) => write!(f, "invalid link url: {u}"),
            Self::EmptyAvatarMime => f.write_str("avatar mime must not be empty"),
            Self::EmptyAvatar => f.write_str("avatar size must be > 0"),
            Self::EmptyCoverMime => f.write_str("cover mime must not be empty"),
            Self::EmptyCover => f.write_str("cover size must be > 0"),
            Self::BadUsername => f.write_str("username must be 3-30 chars of [a-z0-9_]"),
            Self::FieldTooLong { field, max } => write!(f, "{field} exceeds {max} chars"),
            Self::TooManyInterests { max } => write!(f, "too many interests (max {max})"),
            Self::BadInterest => f.write_str("interest must be 1-32 chars without control chars"),
            Self::TooManyLanguages { max } => write!(f, "too many languages (max {max})"),
            Self::BadLanguage(l) => write!(f, "unknown language code: {l}"),
            Self::BadBirthDate(d) => write!(f, "invalid birth_date: {d}"),
            Self::BadAuthor(m) => write!(f, "bad author key: {m}"),
            Self::Sign(m) => write!(f, "sign failed: {m}"),
            Self::InvalidSignature => f.write_str("profile v2 signature is invalid"),
            Self::Canonical(m) => write!(f, "canonical profile failed: {m}"),
        }
    }
}

impl std::error::Error for ProfileV2Error {}

impl From<crate::ProfileError> for ProfileV2Error {
    fn from(e: crate::ProfileError) -> Self {
        use crate::ProfileError as E;
        match e {
            E::InvalidVersion(v) => Self::InvalidVersion(v),
            E::InvalidKind(k) => Self::InvalidKind(k),
            E::EmptyName => Self::EmptyName,
            E::NameTooLong { max } => Self::NameTooLong { max },
            E::BioTooLong { max } => Self::BioTooLong { max },
            E::TooManyLinks { max } => Self::TooManyLinks { max },
            E::EmptyLinkLabel => Self::EmptyLinkLabel,
            E::LabelTooLong { max } => Self::LabelTooLong { max },
            E::BadUrl(u) => Self::BadUrl(u),
            E::EmptyAvatarMime => Self::EmptyAvatarMime,
            E::EmptyAvatar => Self::EmptyAvatar,
            E::BadAuthor(m) => Self::BadAuthor(m),
            E::Sign(m) => Self::Sign(m),
            E::InvalidSignature => Self::InvalidSignature,
            E::Canonical(m) => Self::Canonical(m),
        }
    }
}

/// Поля широкого профиля, приходящие из UI/bridge (все необязательные).
/// Отдельная структура, чтобы сигнатуры не обрастали позиционными аргументами.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileV2Fields {
    pub username: Option<String>,
    pub status: Option<String>,
    pub location: Option<String>,
    pub birth_date: Option<String>,
    pub occupation: Option<String>,
    pub interests: Vec<String>,
    pub pronouns: Option<String>,
    pub languages: Vec<String>,
    pub visibility: Option<String>,
    pub storage: Option<String>,
}

/// Подписанный широкий профиль.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SignedProfileV2 {
    pub profile: ProfileV2,
    pub sig: String,
}

fn valid_username(u: &str) -> bool {
    let n = u.chars().count();
    if !(USERNAME_MIN..=USERNAME_MAX).contains(&n) {
        return false;
    }
    let mut chars = u.chars();
    let first = chars.next().unwrap_or('_');
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return false;
    }
    u.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn valid_birth_date(d: &str) -> bool {
    let b = d.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let all_digits = |s: &[u8]| s.iter().all(|c| c.is_ascii_digit());
    if !all_digits(&b[0..4]) || !all_digits(&b[5..7]) || !all_digits(&b[8..10]) {
        return false;
    }
    let year: u32 = d[0..4].parse().unwrap_or(0);
    let month: u32 = d[5..7].parse().unwrap_or(0);
    let day: u32 = d[8..10].parse().unwrap_or(0);
    let now_year = 2026u32; // форма: необязательно «не в будущем» по часам — только разумный диапазон
    if year < 1900 || year > now_year || month == 0 || month > 12 || day == 0 {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    if day > max_day {
        return false;
    }
    true
}

impl ProfileV2 {
    /// Проверка формы. Правила v1 переиспользуются через временный v1-вид,
    /// чтобы правила ссылок/имени/аватара не разъезжались между версиями.
    pub fn validate(&self) -> Result<(), ProfileV2Error> {
        if self.v != FORMAT_VERSION_V2 {
            return Err(ProfileV2Error::InvalidVersion(self.v));
        }
        if self.kind != PROFILE_KIND {
            return Err(ProfileV2Error::InvalidKind(self.kind.clone()));
        }
        // Общая часть v1 (имя, ссылки, аватар, био ≤ 500 как верхний предел).
        let v1_like = crate::ProfileV1 {
            v: FORMAT_VERSION,
            kind: PROFILE_KIND.to_string(),
            author: self.author.clone(),
            ts: self.ts,
            display_name: self.display_name.clone(),
            bio: self.bio.clone(),
            avatar: self.avatar.clone(),
            links: self.links.clone(),
        };
        v1_like.validate()?;
        if self.bio.chars().count() > MAX_BIO_V2_CHARS {
            return Err(ProfileV2Error::BioTooLong { max: MAX_BIO_V2_CHARS });
        }
        if self.display_name.trim().chars().count() > MAX_NAME_CHARS {
            return Err(ProfileV2Error::NameTooLong { max: MAX_NAME_CHARS });
        }
        if let Some(u) = &self.username {
            if !valid_username(u) {
                return Err(ProfileV2Error::BadUsername);
            }
        }
        if let Some(s) = &self.status {
            if s.chars().count() > MAX_STATUS_CHARS {
                return Err(ProfileV2Error::FieldTooLong { field: "status", max: MAX_STATUS_CHARS });
            }
        }
        if let Some(l) = &self.location {
            if l.chars().count() > MAX_LOCATION_CHARS {
                return Err(ProfileV2Error::FieldTooLong { field: "location", max: MAX_LOCATION_CHARS });
            }
        }
        if let Some(o) = &self.occupation {
            if o.chars().count() > MAX_OCCUPATION_CHARS {
                return Err(ProfileV2Error::FieldTooLong { field: "occupation", max: MAX_OCCUPATION_CHARS });
            }
        }
        if let Some(p) = &self.pronouns {
            if p.chars().count() > MAX_PRIVONOUNS_CHARS {
                return Err(ProfileV2Error::FieldTooLong { field: "pronouns", max: MAX_PRIVONOUNS_CHARS });
            }
        }
        if let Some(c) = &self.cover {
            if c.mime.trim().is_empty() {
                return Err(ProfileV2Error::EmptyCoverMime);
            }
            if c.size == 0 {
                return Err(ProfileV2Error::EmptyCover);
            }
        }
        if self.interests.len() > MAX_INTERESTS {
            return Err(ProfileV2Error::TooManyInterests { max: MAX_INTERESTS });
        }
        for tag in &self.interests {
            let t = tag.trim();
            if t.is_empty()
                || t.chars().count() > MAX_INTEREST_CHARS
                || t.chars().any(|c| c.is_control())
            {
                return Err(ProfileV2Error::BadInterest);
            }
        }
        if self.languages.len() > MAX_LANGUAGES {
            return Err(ProfileV2Error::TooManyLanguages { max: MAX_LANGUAGES });
        }
        for l in &self.languages {
            if !matches!(l.as_str(), "ru" | "en" | "zh") {
                return Err(ProfileV2Error::BadLanguage(l.clone()));
            }
        }
        if let Some(d) = &self.birth_date {
            if !valid_birth_date(d) {
                return Err(ProfileV2Error::BadBirthDate(d.clone()));
            }
        }
        Ok(())
    }

    /// `public` — открытый аккаунт: профиль и лента доступны всем желающим
    /// посмотреть (личные сообщения — нет).
    pub fn is_public(&self) -> bool {
        self.visibility == Visibility::Public
    }

    /// Контент жить только на устройстве → недоступен, когда владелец офлайн.
    pub fn content_is_device_only(&self) -> bool {
        matches!(self.storage, Storage::Device | Storage::Mixed)
    }
}

/// Канонический JCS широкого профиля — то, что подписывается (без домена).
pub fn canonical_profile_v2(profile: &ProfileV2) -> Result<Vec<u8>, String> {
    social_model::canonical::canonical_bytes(profile)
}

/// Подписать широкий профиль ключом автора.
pub fn sign_profile_v2(seed_hex: &str, profile: &ProfileV2) -> Result<SignedProfileV2, ProfileV2Error> {
    profile.validate()?;
    let sig = signing::sign_with_domain(SIGN_DOMAIN_V2, seed_hex, profile)
        .map_err(ProfileV2Error::Sign)?;
    Ok(SignedProfileV2 { profile: profile.clone(), sig })
}

/// Собрать и подписать минимальный широкий профиль из ключа автора (имя,
/// остальные поля — пустые/по умолчанию). Дальше вызывающий дополняет поля и
/// подписывает `sign_profile_v2`. Нужна для провода `social-app`: там нет
/// доступа к конструктору `Author`, кроме как через public_key_hex.
pub fn compose_v2(
    seed_hex: &str,
    ts: u64,
    display_name: impl Into<String>,
) -> Result<SignedProfileV2, ProfileV2Error> {
    let pub_key = signing::public_key_hex(seed_hex).map_err(ProfileV2Error::BadAuthor)?;
    let author = Author::from_public_key_hex(&pub_key).map_err(ProfileV2Error::BadAuthor)?;
    let profile = ProfileV2 {
        v: FORMAT_VERSION_V2,
        kind: PROFILE_KIND.to_string(),
        author,
        ts,
        display_name: display_name.into(),
        bio: String::new(),
        avatar: None,
        links: vec![],
        username: None,
        status: None,
        cover: None,
        location: None,
        birth_date: None,
        occupation: None,
        interests: vec![],
        pronouns: None,
        languages: vec![],
        visibility: Visibility::Contacts,
        storage: Storage::Device,
    };
    sign_profile_v2(seed_hex, &profile)
}

/// Проверка подписи и формы v2. Подпись v1 здесь не пройдёт: домен другой.
pub fn verify_profile_v2(signed: &SignedProfileV2) -> bool {
    signed.profile.validate().is_ok()
        && signing::verify_with_domain(
            SIGN_DOMAIN_V2,
            &signed.profile,
            &signed.profile.author,
            &signed.sig,
        )
}

/// Публичное представление аккаунта для витрины «все желающие посмотреть».
/// `None` — аккаунт закрытый (`visibility: contacts`) или подпись неверна:
/// закрытый профиль наружу не отдаётся никогда.
pub fn public_account_view(signed: &SignedProfileV2) -> Option<serde_json::Value> {
    if !verify_profile_v2(signed) || !signed.profile.is_public() {
        return None;
    }
    let p = &signed.profile;
    Some(serde_json::json!({
        "fp": p.author.fp.as_str(),
        "display_name": p.display_name,
        "username": p.username,
        "bio": p.bio,
        "avatar": p.avatar,
        "cover": p.cover,
        "links": p.links,
        "location": p.location,
        "occupation": p.occupation,
        "interests": p.interests,
        "languages": p.languages,
        "visibility": p.visibility,
        "storage": p.storage,
        "ts": p.ts,
    }))
}

/// Профиль любой поддерживаемой версии — то, что возвращает разбор входящего
/// профиля. Старый клиент на `V2` должен сказать «версия не поддерживается»,
/// а не «подпись поддельная».
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnySignedProfile {
    V1(crate::SignedProfile),
    V2(SignedProfileV2),
}

/// Разбор JSON вида `{"profile": {...}, "sig": "..."}`: версия определяется по
/// полю `profile.v`, форма проверяется по своей версии.
pub fn parse_any_signed(json: &str) -> Result<AnySignedProfile, ProfileV2Error> {
    let val: serde_json::Value = serde_json::from_str(json)
        .map_err(|e| ProfileV2Error::Canonical(format!("json: {e}")))?;
    let v = val
        .get("profile")
        .and_then(|p| p.get("v"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u8;
    match v {
        1 => serde_json::from_str::<crate::SignedProfile>(json)
            .map(AnySignedProfile::V1)
            .map_err(|e| ProfileV2Error::Canonical(format!("profile v1: {e}"))),
        2 => serde_json::from_str::<SignedProfileV2>(json)
            .map(AnySignedProfile::V2)
            .map_err(|e| ProfileV2Error::Canonical(format!("profile v2: {e}"))),
        other => Err(ProfileV2Error::InvalidVersion(other)),
    }
}

/// Блоб-ссылка-заглушка для тестов и примеров — не для продакшена.
#[doc(hidden)]
pub fn test_blob(byte: u8, size: u64, mime: &str) -> AvatarRef {
    AvatarRef {
        blob_id: BlobId::from_bytes([byte; 32]),
        mime: mime.to_string(),
        size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProfileV1, SignedProfile};

    fn author_and_seed() -> (String, Author) {
        let seed = "11".repeat(32);
        let pub_hex = signing::public_key_hex(&seed).unwrap();
        (seed, Author::from_public_key_hex(&pub_hex).unwrap())
    }

    fn base(seed_hex: &str) -> ProfileV2 {
        let (_, author) = author_and_seed();
        ProfileV2 {
            v: 2,
            kind: PROFILE_KIND.to_string(),
            author,
            ts: 1_700_000_000_000,
            display_name: "Анна".into(),
            bio: "люблю распределённые сети".into(),
            avatar: None,
            links: vec![],
            username: None,
            status: None,
            cover: None,
            location: None,
            birth_date: None,
            occupation: None,
            interests: vec![],
            pronouns: None,
            languages: vec![],
            visibility: Visibility::Contacts,
            storage: Storage::Device,
        }
    }

    #[test]
    fn full_wide_profile_validates_and_verifies() {
        let (seed, _) = author_and_seed();
        let mut p = base(&seed);
        p.username = Some("anna_dev".into());
        p.status = Some("работаю над Sfera".into());
        p.location = Some("Казань".into());
        p.birth_date = Some("1990-02-29".into()); // 1990 не високосный → отказ
        assert!(matches!(p.validate(), Err(ProfileV2Error::BadBirthDate(_))));

        p.birth_date = Some("1992-02-29".into()); // 1992 високосный → ок
        p.occupation = Some("инженер".into());
        p.interests = vec!["rust".into(), "sfera".into()];
        p.pronouns = Some("она/её".into());
        p.languages = vec!["ru".into(), "en".into()];
        p.cover = Some(test_blob(2, 1024, "image/jpeg"));
        p.visibility = Visibility::Public;
        p.storage = Storage::Mixed;

        let signed = sign_profile_v2(&seed, &p).unwrap();
        assert!(verify_profile_v2(&signed));
        assert!(signed.profile.is_public());
        assert!(signed.profile.content_is_device_only());
    }

    #[test]
    fn empty_optional_fields_are_skipped_in_signature_bytes() {
        let (seed, _) = author_and_seed();
        let p = base(&seed);
        let canon = String::from_utf8(canonical_profile_v2(&p).unwrap()).unwrap();
        for absent in ["username", "status", "cover", "location", "birth_date", "occupation", "interests", "pronouns", "languages", "visibility", "storage"] {
            assert!(!canon.contains(&format!("\"{absent}\"")), "{absent} попал в канон: {canon}");
        }
    }

    #[test]
    fn tampering_with_any_field_breaks_signature() {
        // Подпись покрывает все поля, включая новые: правка любого поля
        // (включая visibility и storage) обязана ломать проверку.
        let (seed, _) = author_and_seed();
        let mut p = base(&seed);
        p.username = Some("anna_dev".into());
        p.visibility = Visibility::Public;
        p.storage = Storage::Cloud;
        let signed = sign_profile_v2(&seed, &p).unwrap();
        assert!(verify_profile_v2(&signed));

        let mut s = signed.clone();
        s.profile.display_name = "Другая".into();
        assert!(!verify_profile_v2(&s), "имя подменили — подпись не должна сойтись");

        let mut s = signed.clone();
        s.profile.username = Some("other_nick".into());
        assert!(!verify_profile_v2(&s), "ник подменили");

        let mut s = signed.clone();
        s.profile.visibility = Visibility::Contacts;
        assert!(!verify_profile_v2(&s), "видимость подменили (public → contacts)");

        let mut s = signed.clone();
        s.profile.storage = Storage::Device;
        assert!(!verify_profile_v2(&s), "место хранения подменили (cloud → device)");

        let mut s = signed.clone();
        s.sig = "A".repeat(s.sig.len());
        assert!(!verify_profile_v2(&s), "саму подпись подменили");
    }

    #[test]
    fn username_rules() {
        let (seed, _) = author_and_seed();
        for good in ["abc", "anna_dev", "user123", "a_1"] {
            let mut p = base(&seed);
            p.username = Some(good.into());
            assert!(p.validate().is_ok(), "{good}");
        }
        for bad in ["ab", "Anna", "_anna", "anka-dev", "a b", &"a".repeat(31), "анна"] {
            let mut p = base(&seed);
            p.username = Some(bad.into());
            assert!(matches!(p.validate(), Err(ProfileV2Error::BadUsername)), "{bad}");
        }
    }

    #[test]
    fn limits_of_new_fields_are_enforced() {
        let (seed, _) = author_and_seed();
        let mut p = base(&seed);
        p.status = Some("x".repeat(MAX_STATUS_CHARS + 1));
        assert!(matches!(p.validate(), Err(ProfileV2Error::FieldTooLong { field: "status", .. })));

        let mut p = base(&seed);
        p.interests = (0..=MAX_INTERESTS).map(|i| format!("t{i}")).collect();
        assert!(matches!(p.validate(), Err(ProfileV2Error::TooManyInterests { .. })));

        let mut p = base(&seed);
        p.languages = vec!["fr".into()];
        assert!(matches!(p.validate(), Err(ProfileV2Error::BadLanguage(_))));

        let mut p = base(&seed);
        p.bio = "я".repeat(MAX_BIO_V2_CHARS + 1);
        assert!(matches!(p.validate(), Err(ProfileV2Error::BioTooLong { .. })));
    }

    #[test]
    fn cross_version_signature_does_not_pass() {
        let (seed, author) = author_and_seed();
        // v1-подпись положена в v2-конверт — домен другой, проверка обязана отказать.
        let v1 = crate::compose(&seed, 1, "Анна", "", None, vec![]).unwrap();
        let mut p2 = base(&seed);
        p2.ts = 1;
        p2.bio = String::new();
        p2.author = author;
        let fake = SignedProfileV2 { profile: p2, sig: v1.sig };
        assert!(!verify_profile_v2(&fake));
    }

    #[test]
    fn parse_any_signed_distinguishes_versions_and_rejects_broken() {
        let (seed, _) = author_and_seed();
        let v1 = crate::compose(&seed, 1, "Анна", "", None, vec![]).unwrap();
        let json1 = serde_json::to_string(&SignedProfile {
            profile: v1.profile.clone(),
            sig: v1.sig.clone(),
        })
        .unwrap();
        assert!(matches!(parse_any_signed(&json1).unwrap(), AnySignedProfile::V1(_)));

        let v2 = sign_profile_v2(&seed, &base(&seed)).unwrap();
        let json2 = serde_json::to_string(&v2).unwrap();
        assert!(matches!(parse_any_signed(&json2).unwrap(), AnySignedProfile::V2(_)));

        let v9 = json2.replace("\"v\":2", "\"v\":9");
        assert!(matches!(parse_any_signed(&v9), Err(ProfileV2Error::InvalidVersion(9))));
    }

    #[test]
    fn compose_v2_builds_minimal_signed_profile() {
        let (seed, _) = author_and_seed();
        let s = compose_v2(&seed, 77, "Анна").unwrap();
        assert!(verify_profile_v2(&s));
        assert_eq!(s.profile.v, 2);
        assert_eq!(s.profile.display_name, "Анна");
        assert!(!s.profile.is_public());
        assert!(s.profile.content_is_device_only());
    }

    #[test]
    fn public_account_view_only_for_open_accounts() {
        let (seed, _) = author_and_seed();
        // Закрытый (contacts) — наружу ничего.
        let closed = sign_profile_v2(&seed, &base(&seed)).unwrap();
        assert!(public_account_view(&closed).is_none());

        // Открытый — отдаётся; подпись подменённая — ничего.
        let mut p = base(&seed);
        p.visibility = Visibility::Public;
        p.username = Some("anna_dev".into());
        let open = sign_profile_v2(&seed, &p).unwrap();
        let v = public_account_view(&open).expect("открытый аккаунт должен отдаваться");
        assert_eq!(v["display_name"], "Анна");
        assert_eq!(v["username"], "anna_dev");
        assert_eq!(v["visibility"], "public");
        assert_eq!(v["storage"], "device");

        let mut tampered = open.clone();
        tampered.profile.bio = "подмена".into();
        assert!(public_account_view(&tampered).is_none());
    }

    #[test]
    fn v1_profile_stays_untouched() {
        // Регресс: заведённый рядом v2 не меняет ни форму, ни подпись v1.
        let (seed, _) = author_and_seed();
        let s = crate::compose(&seed, 42, "Анна", "био", None, vec![]).unwrap();
        assert!(crate::verify_profile(&s));
        let p = ProfileV1::new(
            s.profile.author.clone(),
            42,
            "Анна",
            "био",
            None,
            vec![],
        )
        .unwrap();
        assert!(p.validate().is_ok());
    }
}
