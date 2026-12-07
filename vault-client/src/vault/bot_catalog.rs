//! B5: каталог ботов — подписанный список для обнаружения.
//!
//! У Telegram бота находят по `@username` в глобальном реестре. У нас реестра
//! нет и не будет: сервера, который знал бы всех ботов, не существует. Поэтому
//! каталог ботов — такой же **статический подписанный JSON**, как каталог
//! апплетов: его можно положить на любой https-хостинг, отдать файлом или
//! зеркалом. Доверие даёт подпись издателя, а не адрес.
//!
//! Отличия от каталога апплетов (осознанные):
//! * запись идентифицирует **аккаунт** (`address`) и его ключ, а не пакет;
//! * нет `sha256`/`size` — скачивать нечего, бот живёт у владельца;
//! * поля `names`/`descriptions` есть с первого дня, поэтому проблемы
//!   совместимости, которая была у каталога апплетов, здесь не возникает:
//!   старых клиентов, знающих этот файл, ещё не существует.
//!
//! Правило ADR-005: решение «принять / отклонить» принимает ядро. Здесь —
//! проверки, каноническая форма и проверка подписи; сеть и кэш — в UI-слое.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Домен подписи: отдельный от каталога апплетов, чтобы подпись одного файла
/// нельзя было предъявить как подпись другого.
pub const BOT_CATALOG_SIG_DOMAIN: &str = "vault-bot-catalog-v1";
/// Предел размера файла каталога (защита от «каталога» на сотни мегабайт).
pub const MAX_BOT_CATALOG_BYTES: usize = 256 * 1024;
/// Предел числа записей: каталог — список для выбора, а не база данных.
pub const MAX_BOT_CATALOG_ENTRIES: usize = 500;
/// Название бота на языке интерфейса.
pub const MAX_BOT_NAME_CHARS: usize = 64;
/// Описание в карточке каталога.
pub const MAX_BOT_DESC_CHARS: usize = 200;

fn is_known_locale(lang: &str) -> bool {
    matches!(lang, "ru" | "en" | "zh")
}

/// Запись каталога: один бот.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotCatalogEntry {
    /// Обратный домен вида `vault.hermes` — стабильный идентификатор в каталоге.
    pub id: String,
    /// Адрес аккаунта бота: по нему его добавляют в контакты.
    pub address: String,
    /// Публичный ключ бота (hex), если издатель его опубликовал. Это то, что
    /// пользователь сверяет глазами: адрес можно подменить, ключ — нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Названия на языках интерфейса.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, String>,
    /// Описания на языках интерфейса.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub descriptions: BTreeMap<String, String>,
    /// Ссылка на документацию автора (https).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs: Option<String>,
    /// Версия протокола бота: 1 — `bot`/`bot_ui`/`bot_commands`/`bot_callback`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api: Option<u8>,
    /// Платное размещение (ADR-012): меньше — выше в каталоге.
    ///
    /// Необязательное поле: каталоги без него подписываются ровно так же, как
    /// раньше, поэтому старые подписи остаются валидными, а сортировку задаёт
    /// только подписанный индекс — сервер выдачи не участвует.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub featured: Option<i32>,
}

impl BotCatalogEntry {
    /// Название на языке интерфейса с откатом на английский и на `id`.
    pub fn name_for(&self, lang: &str) -> String {
        self.names
            .get(lang)
            .or_else(|| self.names.get("en"))
            .filter(|v| !v.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| self.id.clone())
    }

    /// Описание на языке интерфейса (пустая строка, если перевода нет).
    pub fn description_for(&self, lang: &str) -> String {
        self.descriptions
            .get(lang)
            .or_else(|| self.descriptions.get("en"))
            .cloned()
            .unwrap_or_default()
    }
}

/// Подписанный каталог ботов.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotCatalog {
    pub version: u8,
    #[serde(default)]
    pub updated_ms: i64,
    pub entries: Vec<BotCatalogEntry>,
    /// Подпись Ed25519 (base64) над каноническим списком записей.
    pub sig: String,
    /// Открытый ключ издателя каталога, hex.
    #[serde(rename = "pub")]
    pub pub_key: String,
}

/// Кому доверяем каталог: только ключам из списка доверенных издателей.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BotCatalogTrust {
    Trusted,
    UnknownPublisher,
}

fn bad(reason: &str) -> String {
    format!("bot.catalog_invalid|{reason}")
}

fn is_valid_address(addr: &str) -> bool {
    if addr.len() < 6 || addr.len() > 254 || addr.contains(char::is_whitespace) {
        return false;
    }
    let mut parts = addr.split('@');
    let local = parts.next().unwrap_or("");
    let domain = parts.next().unwrap_or("");
    if parts.next().is_some() {
        return false;
    }
    !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
}

fn check_locale_map(map: &BTreeMap<String, String>, max: usize, field: &str) -> Result<(), String> {
    for (lang, value) in map {
        if !is_known_locale(lang) {
            return Err(bad(&format!("{field}.{lang}")));
        }
        if value.trim().is_empty() || value.chars().count() > max {
            return Err(bad(&format!("{field}.{lang}")));
        }
    }
    Ok(())
}

/// Проверка одной записи.
pub fn validate_entry(e: &BotCatalogEntry) -> Result<(), String> {
    if !crate::vault::miniapp::is_valid_applet_id(&e.id) {
        return Err(bad(&format!("id={}", e.id)));
    }
    if !is_valid_address(&e.address) {
        return Err(bad(&format!("address={}", e.address)));
    }
    if let Some(key) = &e.key {
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad("key"));
        }
        if key != &key.to_ascii_lowercase() {
            return Err(bad("key_case"));
        }
    }
    check_locale_map(&e.names, MAX_BOT_NAME_CHARS, "names")?;
    check_locale_map(&e.descriptions, MAX_BOT_DESC_CHARS, "descriptions")?;
    if let Some(docs) = &e.docs {
        if !docs.starts_with("https://") || docs.len() > 512 {
            return Err(bad("docs"));
        }
    }
    if let Some(api) = e.api {
        if api == 0 || api > 16 {
            return Err(bad("api"));
        }
    }
    Ok(())
}

/// Порядок показа записей в интерфейсе (ADR-012).
///
/// Правило в ОДНОМ месте, чтобы любой потребитель (CLI, экран каталога) не
/// изобретал своё: сначала поднятые записи (`featured`), по возрастанию ранга,
/// затем остальные по названию на языке интерфейса. Ранг не влияет на подпись —
/// подписывается канонический порядок по `id`, а показ сортируется отдельно.
pub fn sorted_for_display(entries: &[BotCatalogEntry], lang: &str) -> Vec<BotCatalogEntry> {
    let mut out: Vec<BotCatalogEntry> = entries.to_vec();
    out.sort_by(|a, b| {
        let rank = |e: &BotCatalogEntry| e.featured.unwrap_or(i32::MAX);
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.name_for(lang).cmp(&b.name_for(lang)))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// Каноническая форма: сортировка по `id` и компактный JSON. Порядок записей в
/// файле не важен, но правка любой записи ломает подпись — так и задумано.
pub fn canonical_entries(entries: &[BotCatalogEntry]) -> Result<String, String> {
    let mut sorted: Vec<BotCatalogEntry> = entries.to_vec();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    serde_json::to_string(&sorted).map_err(|e| bad(&format!("canon: {e}")))
}

/// Байты, которые подписываются: домен + перевод строки + канонический список.
pub fn signing_input(entries: &[BotCatalogEntry]) -> Result<String, String> {
    let canon = canonical_entries(entries)?;
    if canon.len() > MAX_BOT_CATALOG_BYTES {
        return Err(bad("too_big"));
    }
    Ok(format!("{BOT_CATALOG_SIG_DOMAIN}\n{canon}"))
}

/// Проверка подписи каталога ключом, указанным в самом файле.
pub fn verify_signature(catalog: &BotCatalog) -> Result<(), String> {
    if catalog.pub_key.len() != 64 || !catalog.pub_key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(bad("pub"));
    }
    let pub_bytes = hex::decode(&catalog.pub_key).map_err(|_| bad("pub_decode"))?;
    let arr: [u8; 32] = pub_bytes
        .as_slice()
        .try_into()
        .map_err(|_| bad("pub_len"))?;
    let verifying =
        ed25519_dalek::VerifyingKey::from_bytes(&arr).map_err(|_| bad("pub_invalid"))?;
    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(catalog.sig.as_bytes())
        .map_err(|_| bad("sig_decode"))?;
    let sig_arr: [u8; 64] = sig_bytes
        .as_slice()
        .try_into()
        .map_err(|_| bad("sig_len"))?;
    let signature = ed25519_dalek::Signature::from_bytes(&sig_arr);
    let input = signing_input(&catalog.entries)?;
    use ed25519_dalek::Verifier;
    verifying
        .verify(input.as_bytes(), &signature)
        .map_err(|_| bad("sig_mismatch"))
}

/// Разбор и проверка каталога ботов.
///
/// `trusted_publishers` — ключи издателей, которым доверяет человек. Пустой
/// список означает «доверенных нет»: вернётся `UnknownPublisher`, и интерфейс
/// обязан показать это до того, как человек начнёт писать боту.
pub fn parse_catalog(
    text: &str,
    trusted_publishers: &[String],
) -> Result<(BotCatalog, BotCatalogTrust), String> {
    if text.len() > MAX_BOT_CATALOG_BYTES {
        return Err(bad("file_too_big"));
    }
    let catalog: BotCatalog = serde_json::from_str(text).map_err(|e| bad(&format!("parse: {e}")))?;
    if catalog.version != 1 {
        return Err(bad(&format!("unknown_version={}", catalog.version)));
    }
    if catalog.entries.len() > MAX_BOT_CATALOG_ENTRIES {
        return Err(bad("too_many_entries"));
    }
    for e in &catalog.entries {
        validate_entry(e)?;
    }
    let mut seen = std::collections::HashSet::new();
    for e in &catalog.entries {
        if !seen.insert(e.id.as_str()) {
            return Err(bad(&format!("duplicate={}", e.id)));
        }
    }
    verify_signature(&catalog)?;
    let trusted = trusted_publishers
        .iter()
        .any(|k| k.trim().eq_ignore_ascii_case(&catalog.pub_key))
        .then_some(BotCatalogTrust::Trusted)
        .unwrap_or(BotCatalogTrust::UnknownPublisher);
    Ok((catalog, trusted))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn entry(id: &str, addr: &str) -> BotCatalogEntry {
        let mut names = BTreeMap::new();
        names.insert("ru".to_string(), "Помощник".to_string());
        names.insert("en".to_string(), "Helper".to_string());
        let mut descriptions = BTreeMap::new();
        descriptions.insert("ru".to_string(), "Отвечает на вопросы".to_string());
        BotCatalogEntry {
            id: id.into(),
            address: addr.into(),
            key: Some("a".repeat(64)),
            names,
            descriptions,
            docs: Some("https://vault-msg.ru/bots.html".into()),
            api: Some(1),
            featured: None,
        }
    }

    /// ADR-012: показ сортируется отдельно от подписи — поднятые записи выше,
    /// внутри группы по названию, остальные по названию.
    #[test]
    fn display_order_puts_featured_first_but_keeps_signature_order() {
        let mut a = entry("vault.aaa", "a@example.org");
        a.names.insert("ru".to_string(), "Альфа".to_string());
        let mut b = entry("vault.bbb", "b@example.org");
        b.names.insert("ru".to_string(), "Бета".to_string());
        let mut paid = entry("vault.zzz", "z@example.org");
        paid.names.insert("ru".to_string(), "Ярик".to_string());
        paid.featured = Some(-5);

        let entries = vec![a.clone(), b.clone(), paid.clone()];
        let shown: Vec<String> = sorted_for_display(&entries, "ru").iter().map(|e| e.id.clone()).collect();
        assert_eq!(shown, vec!["vault.zzz", "vault.aaa", "vault.bbb"], "поднятая — первой");
        let canon = canonical_entries(&entries).expect("canon");
        assert!(canon.starts_with("[{\"id\":\"vault.aaa\""), "подпись по-прежнему по id");
    }

    /// ADR-012: платное размещение — необязательное ПОСЛЕДНЕЕ поле.
    ///
    /// Оно не должно менять подпись каталогов, где его нет, и должно попадать
    /// в canonical-форму ровно в конец (порядок совпадает с scripts/bot_catalog_key.py).
    #[test]
    fn featured_is_optional_last_field_in_canonical_form() {
        let plain = entry("vault.a", "a@example.org");
        let canon_plain = canonical_entries(&[plain.clone()]).expect("canon");
        assert!(!canon_plain.contains("featured"), "без поля подпись прежняя");

        let mut paid = entry("vault.a", "a@example.org");
        paid.featured = Some(-10);
        let canon_paid = canonical_entries(&[paid]).expect("canon");
        assert!(canon_paid.contains("\"featured\":-10"));
        assert!(
            canon_paid.contains("\"api\":1,\"featured\":-10}]"),
            "featured идёт последним в записи: {canon_paid}"
        );
    }

    fn signed(entries: Vec<BotCatalogEntry>) -> BotCatalog {
        let key = SigningKey::from_bytes(&[7u8; 32]);
        let input = signing_input(&entries).unwrap();
        let sig = key.sign(input.as_bytes());
        BotCatalog {
            version: 1,
            updated_ms: 1,
            entries,
            sig: base64::engine::general_purpose::STANDARD.encode(sig.to_bytes()),
            pub_key: hex::encode(key.verifying_key().to_bytes()),
        }
    }

    #[test]
    fn signed_catalog_parses_and_is_trusted() {
        let cat = signed(vec![entry("vault.hermes", "bot@example.org")]);
        let json = serde_json::to_string(&cat).unwrap();
        let (parsed, trust) = parse_catalog(&json, &[cat.pub_key.clone()]).unwrap();
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(trust, BotCatalogTrust::Trusted);
    }

    #[test]
    fn unknown_publisher_is_reported() {
        let cat = signed(vec![entry("vault.hermes", "bot@example.org")]);
        let json = serde_json::to_string(&cat).unwrap();
        let (_, trust) = parse_catalog(&json, &[]).unwrap();
        assert_eq!(trust, BotCatalogTrust::UnknownPublisher);
    }

    #[test]
    fn tampered_entry_breaks_signature() {
        let mut cat = signed(vec![entry("vault.hermes", "bot@example.org")]);
        cat.entries[0].address = "evil@example.org".into();
        let json = serde_json::to_string(&cat).unwrap();
        assert_eq!(parse_catalog(&json, &[]).unwrap_err(), "bot.catalog_invalid|sig_mismatch");
    }

    #[test]
    fn rejects_bad_locale_address_and_duplicates() {
        let mut bad_locale = entry("vault.hermes", "bot@example.org");
        bad_locale.names.insert("klingon".into(), "x".into());
        assert_eq!(validate_entry(&bad_locale).unwrap_err(), "bot.catalog_invalid|names.klingon");

        let bad_addr = entry("vault.hermes", "не-адрес");
        assert!(validate_entry(&bad_addr).is_err());

        let dup = signed(vec![entry("vault.hermes", "a@b.org"), entry("vault.hermes", "c@d.org")]);
        let json = serde_json::to_string(&dup).unwrap();
        assert_eq!(parse_catalog(&json, &[]).unwrap_err(), "bot.catalog_invalid|duplicate=vault.hermes");
    }

    #[test]
    fn validates_key_and_docs() {
        let mut e = entry("vault.hermes", "bot@example.org");
        e.key = Some("A".repeat(64));
        assert_eq!(validate_entry(&e).unwrap_err(), "bot.catalog_invalid|key_case");
        e.key = Some("zz".into());
        assert_eq!(validate_entry(&e).unwrap_err(), "bot.catalog_invalid|key");
        e.key = None;
        e.docs = Some("http://insecure".into());
        assert_eq!(validate_entry(&e).unwrap_err(), "bot.catalog_invalid|docs");
    }

    #[test]
    fn locale_fallback() {
        let mut e = entry("vault.hermes", "bot@example.org");
        e.names.clear();
        e.names.insert("en".into(), "Helper".into());
        assert_eq!(e.name_for("ru"), "Helper");
        e.names.clear();
        assert_eq!(e.name_for("ru"), "vault.hermes", "без карты — показываем id");
        e.descriptions.clear();
        assert_eq!(e.description_for("ru"), "", "без описаний — пустая строка, а не паника");
    }

    /// Контракт с подписывающей стороной: порядок полей и карт в байтах обязан
    /// совпадать с `scripts/bot_catalog_key.py`, иначе подпись «не сходится» на
    /// устройстве при формально валидном файле (так уже было у каталога апплетов).
    #[test]
    fn canonical_bytes_match_signer_contract() {
        assert_eq!(canonical_entries(&[]).unwrap(), "[]");
        assert_eq!(signing_input(&[]).unwrap(), "vault-bot-catalog-v1\n[]");
        let e = entry("vault.hermes", "bot@example.org");
        assert_eq!(
            canonical_entries(&[e]).unwrap(),
            r#"[{"id":"vault.hermes","address":"bot@example.org","key":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","names":{"en":"Helper","ru":"Помощник"},"descriptions":{"ru":"Отвечает на вопросы"},"docs":"https://vault-msg.ru/bots.html","api":1}]"#
        );
    }

    #[test]
    fn empty_catalog_is_valid() {
        let cat = signed(vec![]);
        let json = serde_json::to_string(&cat).unwrap();
        let (parsed, _) = parse_catalog(&json, &[]).unwrap();
        assert!(parsed.entries.is_empty());
    }
}
