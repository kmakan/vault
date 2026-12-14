//! Каталог апплетов: подписанный список пакетов.
//!
//! Зачем отдельный формат. Пакет подписывает автор, и подпись можно проверить
//! без каталога. Каталог отвечает на другой вопрос: «откуда качать и что там
//! лежит». Поэтому правила здесь жёстче, чем у пакетов:
//!
//!  * каталог БЕЗ подписи не принимается вовсе (у пакета `unsigned` допустим,
//!    у каталога — нет: он раздаёт ссылки, то есть управляет тем, что установят);
//!  * подпись покрывает канонический список записей, отсортированный по
//!    (id, version) — порядок в файле не влияет, а добавление/удаление/правка
//!    записи подпись ломает;
//!  * ссылка только `https://`, отпечаток и размер обязательны и сверяются с
//!    пакетом при установке;
//!  * ключ каталога проверяется по списку доверенных ключей каталога
//!    (отдельный список: доверие автору апплета не означает доверия каталогу).
//!
//! Здесь только правила и разбор. Скачивание и установка — в приложении.

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use super::miniapp::{is_valid_applet_id, is_valid_version};

/// Домен подписи каталога — отдельный от домена подписи пакета.
pub const CATALOG_SIG_DOMAIN: &str = "vault-applet-catalog-v1";

/// Максимальный размер файла каталога: это список, а не архив.
pub const MAX_CATALOG_BYTES: usize = 256 * 1024;

/// Максимальное число записей в каталоге.
pub const MAX_CATALOG_ENTRIES: usize = 500;

/// Одна запись каталога.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    /// Прямая ссылка на ZIP. Только https.
    pub url: String,
    /// SHA-256 архива, hex в нижнем регистре.
    pub sha256: String,
    /// Размер архива в байтах.
    pub size: u64,
    /// Необязательное описание для списка.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Цена в копейках, если апплет платный (M3.5). `None` и `0` — бесплатно.
    ///
    /// Поле под подписью каталога: подмена цены на зеркале иначе стала бы
    /// способом обмануть покупателя. `skip_serializing_if` обязателен — без
    /// него у бесплатных записей появилось бы поле, и подпись уже
    /// опубликованного каталога перестала бы сходиться.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<u64>,
    /// Названия на языках интерфейса (ru/en/zh). Пустая карта НЕ попадает в
    /// канонический JSON — иначе подпись уже опубликованного каталога, где этого
    /// поля нет, перестала бы сходиться.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub names: std::collections::BTreeMap<String, String>,
    /// Описания на языках интерфейса (ru/en/zh) — то, что пользователь читает
    /// в каталоге до установки. Пустая карта, как и у `names`, не попадает в
    /// канонический JSON: иначе подпись уже опубликованного каталога, где поля
    /// нет, перестала бы сходиться.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub descriptions: std::collections::BTreeMap<String, String>,
}

/// Подписанный каталог.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    /// Метка формата.
    pub version: u8,
    /// Когда собран, мс Unix (информационно; подпись покрывает только записи).
    #[serde(default)]
    pub updated_ms: i64,
    pub entries: Vec<CatalogEntry>,
    /// Подпись Ed25519 (base64) над каноническим списком записей.
    pub sig: String,
    /// Открытый ключ издателя каталога, hex.
    #[serde(rename = "pub")]
    pub pub_key: String,
}

/// Каноническая форма списка записей: сортировка по (id, version) и компактный
/// JSON. Любая правка записи или порядка меняет эти байты — подпись перестаёт
/// сходиться.
pub fn canonical_entries(entries: &[CatalogEntry]) -> Result<String, String> {
    let mut sorted: Vec<CatalogEntry> = entries.to_vec();
    sorted.sort_by(|a, b| a.id.cmp(&b.id).then(a.version.cmp(&b.version)));
    serde_json::to_string(&sorted).map_err(|e| format!("не собрать канонический список: {e}"))
}

/// Байты, которые подписываются: домен + перевод строки + канонический список.
pub fn catalog_signing_input(entries: &[CatalogEntry]) -> Result<String, String> {
    let canon = canonical_entries(entries)?;
    if canon.len() > MAX_CATALOG_BYTES {
        return Err("catalog.invalid|too_big".to_string());
    }
    Ok(format!("{CATALOG_SIG_DOMAIN}\n{canon}"))
}

/// Проверка одной записи: без неё подпись каталога означала бы «подписан любой мусор».
/// Языки, которые платформа принимает в названиях (общий список с манифестом
/// пакета: ru/en/zh). Держим рядом с проверкой, а не в UI-слое, чтобы ядро
/// оставалось самостоятельным.
fn is_known_locale(lang: &str) -> bool {
    matches!(lang, "ru" | "en" | "zh")
}

pub fn validate_entry(e: &CatalogEntry) -> Result<(), String> {
    if !is_valid_applet_id(&e.id) {
        return Err(format!("catalog.invalid|id={}", e.id));
    }
    if !is_valid_version(&e.version) {
        return Err(format!("catalog.invalid|version={}", e.version));
    }
    if e.name.trim().is_empty() || e.name.len() > 64 {
        return Err("catalog.invalid|name".to_string());
    }
    // Локализованные названия: только известные языки, непустые и не длиннее
    // 64 символов — иначе в списке появится пустая строка вместо названия.
    for (lang, value) in &e.names {
        if !is_known_locale(lang) {
            return Err(format!("catalog.invalid|names.{lang}"));
        }
        if value.trim().is_empty() || value.len() > 64 {
            return Err(format!("catalog.invalid|names.{lang}"));
        }
    }
    if !e.url.starts_with("https://") {
        return Err(format!("catalog.invalid|url={}", e.url));
    }
    if e.url.len() > 512 {
        return Err("catalog.invalid|url_too_long".to_string());
    }
    if e.sha256.len() != 64 || !e.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("catalog.invalid|sha256".to_string());
    }
    if e.sha256 != e.sha256.to_ascii_lowercase() {
        return Err("catalog.invalid|sha256_case".to_string());
    }
    if e.size == 0 || e.size > super::miniapp::MAX_PACKAGE_BYTES {
        return Err(format!("catalog.invalid|size={}", e.size));
    }
    if let Some(d) = &e.description {
        if d.chars().count() > 200 {
            return Err("catalog.invalid|description_too_long".to_string());
        }
    }
    // Локализованные описания: только известные языки, непустые и не длиннее
    // 200 символов — иначе в каталоге появится либо пустая строка, либо
    // чужой язык, который интерфейс не покажет.
    for (lang, value) in &e.descriptions {
        if !is_known_locale(lang) {
            return Err(format!("catalog.invalid|descriptions.{lang}"));
        }
        if value.trim().is_empty() || value.chars().count() > 200 {
            return Err(format!("catalog.invalid|descriptions.{lang}"));
        }
    }
    // Цена: либо бесплатно, либо в разумных пределах. Тот же предел, что у
    // манифеста, — иначе каталог мог бы обещать сумму, которую пакет не
    // подтверждает.
    if let Some(price) = e.price {
        if price != 0 && price < 100 {
            return Err(format!("catalog.invalid|price={price}"));
        }
        if price > crate::vault::applet_receipts::MAX_RECEIPT_PRICE_KOPECKS {
            return Err(format!(
                "catalog.invalid|цена {price} копеек больше предела {} — проверьте единицы",
                crate::vault::applet_receipts::MAX_RECEIPT_PRICE_KOPECKS
            ));
        }
    }
    Ok(())
}

/// Проверяет подпись каталога указанным ключом.
pub fn verify_catalog_signature(catalog: &Catalog) -> Result<(), String> {
    if catalog.pub_key.len() != 64 || !catalog.pub_key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("catalog.invalid|key".to_string());
    }
    let pub_bytes = hex::decode(&catalog.pub_key).map_err(|e| format!("ключ каталога не декодируется: {e}"))?;
    let arr: [u8; 32] = pub_bytes
        .as_slice()
        .try_into()
        .map_err(|_| "ключ каталога неверной длины".to_string())?;
    let verifying = ed25519_dalek::VerifyingKey::from_bytes(&arr)
        .map_err(|e| format!("ключ каталога невалиден: {e}"))?;
    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(catalog.sig.as_bytes())
        .map_err(|e| format!("подпись каталога не декодируется: {e}"))?;
    let sig_arr: [u8; 64] = sig_bytes
        .as_slice()
        .try_into()
        .map_err(|_| "подпись каталога неверной длины".to_string())?;
    let signature = ed25519_dalek::Signature::from_bytes(&sig_arr);
    let input = catalog_signing_input(&catalog.entries)?;
    use ed25519_dalek::Verifier;
    verifying
        .verify(input.as_bytes(), &signature)
        .map_err(|_| "подпись каталога не совпадает с содержимым".to_string())
}

/// Кому доверяем каталог: только ключам из списка доверенных каталогов.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogTrust {
    Trusted,
    UnknownPublisher,
}

/// Разбирает и проверяет каталог.
///
/// `trusted_catalog_keys` — ключи издателей каталога, которым доверяет человек.
/// Пустой список — это не «принимаем всех», а «принимать нечего»: вернётся
/// `UnknownPublisher`, и приложение обязано отказаться от установки.
pub fn parse_catalog(text: &str, trusted_catalog_keys: &[String]) -> Result<(Catalog, CatalogTrust), String> {
    if text.len() > MAX_CATALOG_BYTES {
        return Err("catalog.invalid|file_too_big".to_string());
    }
    let catalog: Catalog =
        serde_json::from_str(text).map_err(|e| format!("каталог не разбирается: {e}"))?;
    if catalog.version != 1 {
        return Err(format!("catalog.invalid|unknown_version={}", catalog.version));
    }
    if catalog.entries.len() > MAX_CATALOG_ENTRIES {
        return Err(format!(
            "catalog.invalid|записей больше {MAX_CATALOG_ENTRIES} — каталог отклонён"
        ));
    }
    for e in &catalog.entries {
        validate_entry(e)?;
    }
    // Дубли (id, version) — признак склейки двух каталогов или подмены записи.
    let mut seen = std::collections::HashSet::new();
    for e in &catalog.entries {
        if !seen.insert((e.id.clone(), e.version.clone())) {
            return Err(format!("catalog.invalid|duplicate={} {}", e.id, e.version));
        }
    }
    verify_catalog_signature(&catalog)?;
    let trusted = trusted_catalog_keys
        .iter()
        .any(|k| k.eq_ignore_ascii_case(&catalog.pub_key));
    Ok((
        catalog,
        if trusted {
            CatalogTrust::Trusted
        } else {
            CatalogTrust::UnknownPublisher
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn entry(id: &str, version: &str) -> CatalogEntry {
        CatalogEntry {
            id: id.into(),
            name: "Голосовалка".into(),
            version: version.into(),
            url: format!("https://vault-msg.ru/applets/{id}-{version}.zip"),
            sha256: "a".repeat(64),
            size: 3184,
            description: None,
            descriptions: Default::default(),
            price: None,
            names: Default::default(),
        }
    }

    #[test]
    fn price_is_validated_and_stays_under_signature() {
        let key = SigningKey::from_bytes(&[3u8; 32]);
        let mut e = entry("vault.polls", "1.0.0");
        e.price = Some(19_900);
        let catalog = sign(&[e.clone()], &key);
        // Подпись покрывает цену: правка цены ломает проверку.
        let mut tampered = catalog.clone();
        tampered.entries[0].price = Some(100);
        assert!(
            verify_catalog_signature(&tampered).is_err(),
            "подмена цены должна ломать подпись каталога"
        );
    }

    #[test]
    fn price_bounds_are_enforced_in_catalog() {
        let mut e = entry("vault.polls", "1.0.0");
        e.price = Some(50);
        assert!(validate_entry(&e).is_err(), "меньше рубля — ошибка единиц");
        e.price = Some(0);
        assert!(validate_entry(&e).is_ok(), "ноль — бесплатно");
        e.price = Some(1_000_001);
        assert!(validate_entry(&e).is_err(), "свыше предела — ошибка единиц");
        e.price = None;
        assert!(validate_entry(&e).is_ok(), "отсутствие поля — бесплатно");
    }

    fn sign(entries: &[CatalogEntry], key: &SigningKey) -> Catalog {
        let input = catalog_signing_input(entries).unwrap();
        let sig = key.sign(input.as_bytes());
        Catalog {
            version: 1,
            updated_ms: 1,
            entries: entries.to_vec(),
            sig: base64::engine::general_purpose::STANDARD.encode(sig.to_bytes()),
            pub_key: hex::encode(key.verifying_key().to_bytes()),
        }
    }

    fn k() -> SigningKey {
        SigningKey::from_bytes(&[11u8; 32])
    }

    #[test]
    fn valid_catalog_from_trusted_publisher() {
        let cat = sign(&[entry("vault.polls", "1.0.0")], &k());
        let text = serde_json::to_string(&cat).unwrap();
        let (parsed, trust) = parse_catalog(&text, &[cat.pub_key.clone()]).unwrap();
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(trust, CatalogTrust::Trusted);
    }

    #[test]
    fn unknown_publisher_is_flagged_not_trusted() {
        let cat = sign(&[entry("vault.polls", "1.0.0")], &k());
        let text = serde_json::to_string(&cat).unwrap();
        let (_, trust) = parse_catalog(&text, &[]).unwrap();
        assert_eq!(trust, CatalogTrust::UnknownPublisher, "пустой список = нет доверия");
    }

    #[test]
    fn tampered_entry_breaks_signature() {
        let cat = sign(&[entry("vault.polls", "1.0.0")], &k());
        let mut tampered = cat.clone();
        tampered.entries[0].url = "https://evil.example/x.zip".into();
        let text = serde_json::to_string(&tampered).unwrap();
        let err = parse_catalog(&text, &[cat.pub_key.clone()]).unwrap_err();
        assert!(err.contains("catalog.") || err.contains("подпис"), "получили: {err}");
    }

    #[test]
    fn added_entry_breaks_signature() {
        let cat = sign(&[entry("vault.polls", "1.0.0")], &k());
        let mut tampered = cat.clone();
        tampered.entries.push(entry("vault.evil", "1.0.0"));
        let text = serde_json::to_string(&tampered).unwrap();
        assert!(parse_catalog(&text, &[cat.pub_key.clone()]).is_err());
    }

    #[test]
    fn order_in_file_does_not_matter() {
        let entries = vec![entry("vault.b", "1.0.0"), entry("vault.a", "1.0.0")];
        let cat = sign(&entries, &k());
        let mut reordered = cat.clone();
        reordered.entries.reverse();
        let text = serde_json::to_string(&reordered).unwrap();
        assert!(
            parse_catalog(&text, &[cat.pub_key.clone()]).is_ok(),
            "канонический порядок не зависит от порядка в файле"
        );
    }

    #[test]
    fn unsigned_catalog_is_rejected() {
        let cat = sign(&[entry("vault.polls", "1.0.0")], &k());
        let mut no_sig = cat.clone();
        no_sig.sig = String::new();
        let text = serde_json::to_string(&no_sig).unwrap();
        assert!(parse_catalog(&text, &[cat.pub_key.clone()]).is_err(), "каталог без подписи не принимается");
    }

    #[test]
    fn http_and_bad_digest_are_rejected() {
        let mut bad_url = entry("vault.polls", "1.0.0");
        bad_url.url = "http://insecure/x.zip".into();
        assert!(validate_entry(&bad_url).is_err());

        let mut bad_sha = entry("vault.polls", "1.0.0");
        bad_sha.sha256 = "ZZ".repeat(32);
        assert!(validate_entry(&bad_sha).is_err());

        let mut big = entry("vault.polls", "1.0.0");
        big.size = super::super::miniapp::MAX_PACKAGE_BYTES + 1;
        assert!(validate_entry(&big).is_err());
    }

    /// Названия на языках: проверка и — главное — канонический вид.
    ///
    /// Подпись считается по этим байтам, а `names` — карта. Если сериализовать
    /// её в порядке файла (ru, en, zh) вместо алфавитного, подпись, сделанная
    /// скриптом публикации, перестаёт сходиться на устройстве: уже случалось,
    /// панель писала «подпись каталога не совпадает с содержимым».
    #[test]
    fn localized_names_are_validated_and_canonical() {
        let mut e = entry("vault.polls", "1.0.0");
        // hygiene:cjk-begin — тест локализованных имён апплета: китайский здесь ДАННЫЕ теста
        e.names.insert("zh".into(), "投票".into());
        // hygiene:cjk-end
        e.names.insert("en".into(), "Polls".into());
        e.names.insert("ru".into(), "Голосовалка".into());
        assert!(validate_entry(&e).is_ok());

        let canon = canonical_entries(&[e.clone()]).unwrap();
        let en = canon.find("\"en\"").unwrap();
        let ru = canon.find("\"ru\"").unwrap();
        let zh = canon.find("\"zh\"").unwrap();
        assert!(en < ru && ru < zh, "ключи карты должны идти по алфавиту: {canon}");

        let mut bad_lang = e.clone();
        bad_lang.names.insert("klingon".into(), "x".into());
        assert!(validate_entry(&bad_lang).is_err());

        let mut empty = e.clone();
        empty.names.insert("ru".into(), "   ".into());
        assert!(validate_entry(&empty).is_err());
    }

    #[test]
    fn duplicate_entry_is_rejected() {
        let entries = vec![entry("vault.polls", "1.0.0"), entry("vault.polls", "1.0.0")];
        let cat = sign(&entries, &k());
        let text = serde_json::to_string(&cat).unwrap();
        let err = parse_catalog(&text, &[cat.pub_key.clone()]).unwrap_err();
        assert!(err.contains("catalog.invalid|duplicate="), "получили: {err}");
    }
}
