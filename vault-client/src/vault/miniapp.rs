//! M3.2: мини-приложения в переписке — правила ядра.
//!
//! Здесь только правила, без ввода-вывода: как выглядит метаданные пакета в
//! конверте, что считается валидным, какой отпечаток сверять и когда состояние
//! из чата можно применить. Файлы, окна и протокол `applet://` — в
//! `vault-desktop` (`applets.rs`, `applets_host.rs`).
//!
//! Правило ADR-005: решение «принять / отклонить» принимает ядро, а UI лишь
//! показывает результат. Поэтому лимиты и проверки живут здесь.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Тип конверта: апплет приезжает в чат как сообщение этого типа.
pub const MINIAPP_TYPE: &str = "miniapp";
/// Тип конверта: короткое состояние апплета (опрос, счёт и т.п.).
pub const MINIAPP_UPDATE_TYPE: &str = "miniapp_update";

/// Максимальный размер пакета апплета — совпадает с лимитом вложений и валидатора.
pub const MAX_PACKAGE_BYTES: u64 = 2 * 1024 * 1024;
/// Максимальный размер состояния: это сообщение в чате, а не файл.
pub const MAX_STATE_BYTES: usize = 64 * 1024;

/// Метаданные пакета, которые едут в тексте конверта.
///
/// Сам архив передаётся вложением (armored-конверт файла), а здесь — только то,
/// что нужно для проверки и отображения карточки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MiniAppMeta {
    /// Обратный домен, например `vault.polls`.
    pub id: String,
    pub name: String,
    /// Версия в формате `1.2.3`.
    pub version: String,
    /// Точка входа внутри пакета.
    #[serde(default = "default_entry")]
    pub entry: String,
    /// SHA-256 архива, hex в нижнем регистре.
    pub sha256: String,
    /// Размер архива в байтах.
    pub size: u64,
}

fn default_entry() -> String {
    "index.html".to_string()
}

/// Идентификатор апплета: обратный домен строчными буквами.
pub fn is_valid_applet_id(id: &str) -> bool {
    if id.len() < 3 || id.len() > 64 {
        return false;
    }
    if !id.contains('.') {
        return false;
    }
    if id.starts_with('.') || id.ends_with('.') || id.contains("..") {
        return false;
    }
    id.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
}

/// Версия: ровно три числовых части.
pub fn is_valid_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() != 3 {
        return false;
    }
    parts
        .iter()
        .all(|p| !p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Отпечаток архива в том виде, в каком он едет в конверте.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Проверка метаданных перед отправкой и перед приёмом.
///
/// Одна функция на обе стороны — так отправитель не может собрать конверт,
/// который получатель обязан отклонить.
pub fn validate_meta(meta: &MiniAppMeta) -> Result<(), String> {
    if !is_valid_applet_id(&meta.id) {
        return Err(format!(
            "applet.invalid_package|id «{}»: нужен обратный домен строчными буквами",
            meta.id
        ));
    }
    if meta.name.trim().is_empty() || meta.name.len() > 64 {
        return Err("applet.invalid_package|name".to_string());
    }
    if !is_valid_version(&meta.version) {
        return Err(format!("applet.invalid_package|version={}", meta.version));
    }
    if meta.entry.trim().is_empty() || meta.entry.contains("..") || meta.entry.starts_with('/') {
        return Err(format!("applet.invalid_package|entry={}", meta.entry));
    }
    if meta.sha256.len() != 64 || !meta.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("applet.invalid_package|sha256".to_string());
    }
    if meta.sha256 != meta.sha256.to_ascii_lowercase() {
        return Err("applet.invalid_package|sha256_case".to_string());
    }
    if meta.size == 0 || meta.size > MAX_PACKAGE_BYTES {
        return Err(format!(
            "applet.invalid_package|размер пакета {} байт вне допустимого (1…{MAX_PACKAGE_BYTES})",
            meta.size
        ));
    }
    Ok(())
}

/// Собирает текст конверта из метаданных (с проверкой).
pub fn build_meta(meta: &MiniAppMeta) -> Result<String, String> {
    validate_meta(meta)?;
    serde_json::to_string(meta).map_err(|e| format!("не собрать метаданные: {e}"))
}

/// Разбирает текст конверта в метаданные (с проверкой).
pub fn parse_meta(text: &str) -> Result<MiniAppMeta, String> {
    let meta: MiniAppMeta =
        serde_json::from_str(text).map_err(|e| format!("метаданные не разбираются: {e}"))?;
    validate_meta(&meta)?;
    Ok(meta)
}

/// Состояние апплета, которое расходится по чату.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MiniAppState {
    pub applet_id: String,
    /// Номер ревизии, растёт монотонно у автора состояния.
    pub rev: u64,
    /// Произвольное состояние апплета (ограничение по размеру — ниже).
    pub state: serde_json::Value,
}

/// Разбирает состояние из текста конверта.
pub fn parse_state(text: &str) -> Result<MiniAppState, String> {
    if text.len() > MAX_STATE_BYTES {
        return Err(format!(
            "applet.invalid_package|состояние больше {} КиБ",
            MAX_STATE_BYTES / 1024
        ));
    }
    let st: MiniAppState =
        serde_json::from_str(text).map_err(|e| format!("состояние не разбирается: {e}"))?;
    if !is_valid_applet_id(&st.applet_id) {
        return Err(format!("applet.invalid_package|state_id={}", st.applet_id));
    }
    Ok(st)
}

/// Собирает текст конверта состояния (с проверкой размера).
pub fn build_state(st: &MiniAppState) -> Result<String, String> {
    if !is_valid_applet_id(&st.applet_id) {
        return Err(format!("applet.invalid_package|state_id={}", st.applet_id));
    }
    let text = serde_json::to_string(st).map_err(|e| format!("не собрать состояние: {e}"))?;
    if text.len() > MAX_STATE_BYTES {
        return Err(format!(
            "applet.invalid_package|состояние больше {} КиБ",
            MAX_STATE_BYTES / 1024
        ));
    }
    Ok(text)
}

/// Применять ли пришедшее состояние: только если оно новее текущего.
///
/// Ничьи и «равные» ревизии игнорируются — иначе два участника будут
/// перетирать состояние друг друга бесконечно.
pub fn should_apply_state(current_rev: Option<u64>, incoming_rev: u64) -> bool {
    match current_rev {
        Some(cur) => incoming_rev > cur,
        None => true,
    }
}

/// Является ли тип конверта апплетным (пакет или состояние).
pub fn is_applet_message(msg_type: &str) -> bool {
    msg_type == MINIAPP_TYPE || msg_type == MINIAPP_UPDATE_TYPE
}

/// Тип конверта для отправки: пакет или состояние.
pub fn msg_type_for_state() -> &'static str {
    MINIAPP_UPDATE_TYPE
}

/// Проверка «это обновление того же апплета, а не подмена»: id совпадает,
/// версия не ниже уже установленной.
pub fn is_acceptable_update(installed_id: &str, installed_version: &str, meta: &MiniAppMeta) -> bool {
    meta.id == installed_id && !is_older(&meta.version, installed_version)
}

/// Сравнение версий: true, если `a` старше `b`.
fn is_older(a: &str, b: &str) -> bool {
    let parse = |v: &str| -> (u32, u32, u32) {
        let mut it = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
        (
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
        )
    };
    parse(a) < parse(b)
}


// ─────────────────────────────────────────────────────────────────────────────
// Полезная нагрузка пакета в конверте `miniapp`
//
// Архив едет в том же JSON, что и метаданные: отдельного поля для бинарника в
// конверте нет, а разносить метаданные и данные по двум письмам — значит
// получать карточку без архива при любом сбое. Для крупных пакетов работает тот
// же download-on-demand, что у вложений: данные уезжают отдельным data-письмом,
// а здесь остаётся `dod`-идентификатор.
// ─────────────────────────────────────────────────────────────────────────────

/// Максимальный размер base64-хвоста: 2 МиБ данных ≈ 2.8 МиБ base64.
pub const MAX_PAYLOAD_B64: usize = 2_900_000;

/// Тело конверта `miniapp`: метаданные + архив (или ссылка на data-письмо).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackagePayload {
    /// Метка формата: 1. Отличает пакет апплета от обычного вложения.
    pub vault_miniapp: u8,
    pub meta: MiniAppMeta,
    /// Имя файла для получателя.
    pub name: String,
    /// MIME архива.
    pub mime: String,
    /// Размер архива в байтах (дублирует `meta.size` — сверяется при разборе).
    pub size: u64,
    /// Содержимое архива в base64 (нет при download-on-demand).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    /// Message-ID data-письма (только для DoD).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dod: Option<String>,
    /// Подпись Ed25519 над (id, version, sha256), base64.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sig: Option<String>,
    /// Открытый ключ подписи автора, hex. Едет вместе с подписью: без ключа
    /// подпись проверить нечем, а «доверять на слово» — не проверка.
    #[serde(rename = "pub", skip_serializing_if = "Option::is_none")]
    pub pub_key: Option<String>,
}

impl PackagePayload {
    /// Собран ли пакет в режиме download-on-demand (данные приедут отдельно).
    pub fn is_deferred(&self) -> bool {
        self.data.is_none() && self.dod.as_deref().map(|s| !s.is_empty()).unwrap_or(false)
    }
}

/// Собирает тело конверта `miniapp` с проверкой согласованности.
///
/// Проверяется, что заявленный размер совпадает с фактическим, а отпечаток —
/// с содержимым: иначе получатель установит не тот пакет, который отправитель
/// видел у себя.
pub fn build_package(
    meta: &MiniAppMeta,
    name: &str,
    mime: &str,
    data_b64: Option<&str>,
    dod: Option<&str>,
) -> Result<String, String> {
    build_package_signed(meta, name, mime, data_b64, dod, None)
}

/// Собирает тело конверта с подписью автора.
///
/// Подпись и ключ принимаются готовыми: приватный ключ живёт на устройстве
/// (`~/.vault/keys/applet_signing.json`), а ядро остаётся без секретов.
pub fn build_package_signed(
    meta: &MiniAppMeta,
    name: &str,
    mime: &str,
    data_b64: Option<&str>,
    dod: Option<&str>,
    signature: Option<(&str, &str)>,
) -> Result<String, String> {
    validate_meta(meta)?;
    if name.trim().is_empty() || name.len() > 128 {
        return Err("applet.invalid_package|file_name".to_string());
    }
    // Подпись проверяем сразу: отправитель не должен собрать конверт, который
    // получатель обязан отклонить.
    if let Some((pub_hex, sig_b64)) = signature {
        verify_signature(pub_hex, sig_b64, &meta.id, &meta.version, &meta.sha256)?;
    }
    let payload = PackagePayload {
        vault_miniapp: 1,
        meta: meta.clone(),
        name: name.to_string(),
        mime: if mime.trim().is_empty() {
            "application/zip".to_string()
        } else {
            mime.to_string()
        },
        size: meta.size,
        data: data_b64.map(|s| s.to_string()),
        dod: dod.map(|s| s.to_string()),
        sig: signature.map(|(_, s)| s.to_string()),
        pub_key: signature.map(|(p, _)| p.to_string()),
    };
    let text = serde_json::to_string(&payload).map_err(|e| format!("не собрать пакет: {e}"))?;
    if text.len() > MAX_PAYLOAD_B64 {
        return Err(format!(
            "applet.invalid_package|пакет в конверте больше {} байт — используйте download-on-demand",
            MAX_PAYLOAD_B64
        ));
    }
    // Сверяем отпечаток и размер с фактическими данными, если они есть.
    if let Some(b64) = data_b64 {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64.as_bytes())
            .map_err(|e| format!("данные пакета не декодируются: {e}"))?;
        if bytes.len() as u64 != meta.size {
            return Err(format!(
                "applet.invalid_package|size_mismatch: {} != {}",
                meta.size,
                bytes.len()
            ));
        }
        let actual = sha256_hex(&bytes);
        if actual != meta.sha256 {
            return Err("applet.invalid_package|archive_fingerprint".to_string());
        }
    } else if !payload.is_deferred() {
        return Err("applet.invalid_package|no_payload".to_string());
    }
    Ok(text)
}

/// Разбирает тело конверта `miniapp` и проверяет его так же строго.
pub fn parse_package(text: &str) -> Result<PackagePayload, String> {
    if text.len() > MAX_PAYLOAD_B64 {
        return Err("applet.invalid_package|envelope_too_big".to_string());
    }
    let payload: PackagePayload =
        serde_json::from_str(text).map_err(|e| format!("пакет не разбирается: {e}"))?;
    if payload.vault_miniapp != 1 {
        return Err(format!(
            "applet.invalid_package|format_version={}",
            payload.vault_miniapp
        ));
    }
    validate_meta(&payload.meta)?;
    if payload.size != payload.meta.size {
        return Err("applet.invalid_package|size_mismatch".to_string());
    }
    if payload.name.trim().is_empty() || payload.name.contains('/') || payload.name.contains('\\') {
        return Err("applet.invalid_package|file_name".to_string());
    }
    // Подпись: либо её нет, либо она сходится. Одна половина без другой —
    // это повреждённый или подделанный конверт, а не «почти подписано».
    match (&payload.sig, &payload.pub_key) {
        (Some(sig), Some(pub_hex)) => verify_signature(
            pub_hex,
            sig,
            &payload.meta.id,
            &payload.meta.version,
            &payload.meta.sha256,
        )?,
        (None, None) => {}
        (Some(_), None) => return Err("applet.invalid_package|signature_without_key".to_string()),
        (None, Some(_)) => return Err("applet.invalid_package|key_without_signature".to_string()),
    }
    match (&payload.data, &payload.dod) {
        (Some(b64), _) => {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64.as_bytes())
                .map_err(|e| format!("данные пакета не декодируются: {e}"))?;
            if bytes.len() as u64 != payload.meta.size {
                return Err("applet.invalid_package|size_mismatch".to_string());
            }
            if sha256_hex(&bytes) != payload.meta.sha256 {
                return Err("applet.invalid_package|fingerprint_mismatch".to_string());
            }
        }
        (None, Some(mid)) if !mid.is_empty() => {}
        _ => return Err("applet.invalid_package|empty".to_string()),
    }
    Ok(payload)
}


// ─────────────────────────────────────────────────────────────────────────────
// Подпись пакета (Ed25519)
//
// Отпечаток внутри пакета сам себя не подтверждает: он доказывает только, что
// архив не побился в пути. Авторство доказывает подпись. Правило простое:
// если подпись ЕСТЬ, она обязана сойтись — «подпись не сошлась, но поверим» не
// существует. Если подписи нет, пакет помечается как неподписанный, и это
// видно пользователю до установки.
// ─────────────────────────────────────────────────────────────────────────────

/// Домен подписи: отделяет подпись апплета от подписей каналов и сообщений.
pub const SIG_DOMAIN: &str = "vault-applet-v1";

/// Канонический вход подписи. Поля идут в фиксированном порядке через перевод
/// строки — id/version/sha256 ограничены алфавитом без переводов строк, поэтому
/// склейка полей неоднозначной быть не может.
pub fn signing_input(id: &str, version: &str, sha256: &str) -> String {
    format!("{SIG_DOMAIN}\n{id}\n{version}\n{sha256}")
}

/// Кому доверяем: своя подпись, чужая известная, чужая неизвестная или подписи нет.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppletTrust {
    /// Подпись сделана ключом этого устройства.
    SelfSigned,
    /// Подпись сделана ключом, который уже сохранён как доверенный.
    SignedKnown,
    /// Подпись корректна, но ключ незнаком — показываем отпечаток и предупреждаем.
    SignedUnknown,
    /// Подписи нет: целостность подтверждена только отпечатком внутри пакета.
    Unsigned,
}

/// Проверяет подпись пакета. Ошибка — это отказ, а не «продолжим без проверки».
pub fn verify_signature(
    pub_hex: &str,
    sig_b64: &str,
    id: &str,
    version: &str,
    sha256: &str,
) -> Result<(), String> {
    if pub_hex.len() != 64 || !pub_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("applet.invalid_package|signer_key".to_string());
    }
    let pub_bytes = hex::decode(pub_hex).map_err(|e| format!("ключ подписи не декодируется: {e}"))?;
    let arr: [u8; 32] = pub_bytes
        .as_slice()
        .try_into()
        .map_err(|_| "ключ подписи неверной длины".to_string())?;
    let verifying = ed25519_dalek::VerifyingKey::from_bytes(&arr)
        .map_err(|e| format!("ключ подписи невалиден: {e}"))?;

    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(sig_b64.as_bytes())
        .map_err(|e| format!("подпись не декодируется: {e}"))?;
    let sig_arr: [u8; 64] = sig_bytes
        .as_slice()
        .try_into()
        .map_err(|_| "подпись неверной длины".to_string())?;
    let signature = ed25519_dalek::Signature::from_bytes(&sig_arr);

    use ed25519_dalek::Verifier;
    verifying
        .verify(signing_input(id, version, sha256).as_bytes(), &signature)
        .map_err(|_| "applet.invalid_package|package_signature".to_string())
}

/// Классифицирует доверие к пакету.
///
/// `local_pub` — открытый ключ этого устройства (hex), `known` — ключи, которым
/// пользователь уже доверяет. Если подписи нет — это не ошибка, но и не доверие.
pub fn classify_trust(payload: &PackagePayload, local_pub: Option<&str>, known: &[String]) -> AppletTrust {
    match (&payload.pub_key, &payload.sig) {
        (Some(pub_hex), Some(_)) => {
            if local_pub.map(|l| l.eq_ignore_ascii_case(pub_hex)).unwrap_or(false) {
                AppletTrust::SelfSigned
            } else if known.iter().any(|k| k.eq_ignore_ascii_case(pub_hex)) {
                AppletTrust::SignedKnown
            } else {
                AppletTrust::SignedUnknown
            }
        }
        _ => AppletTrust::Unsigned,
    }
}

/// Короткий отпечаток ключа для показа человеку: первые 8 hex — как у ключей каналов.
pub fn key_fingerprint(pub_hex: &str) -> String {
    pub_hex.chars().take(8).collect::<String>().to_lowercase()
}

#[cfg(test)]
mod signature_tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    fn pub_hex(k: &SigningKey) -> String {
        hex::encode(k.verifying_key().to_bytes())
    }

    fn sig_b64(k: &SigningKey, id: &str, version: &str, sha: &str) -> String {
        let sig = k.sign(signing_input(id, version, sha).as_bytes());
        base64::engine::general_purpose::STANDARD.encode(sig.to_bytes())
    }

    #[test]
    fn valid_signature_passes() {
        let k = key(7);
        let sha = "a".repeat(64);
        let sig = sig_b64(&k, "vault.polls", "1.0.0", &sha);
        assert!(verify_signature(&pub_hex(&k), &sig, "vault.polls", "1.0.0", &sha).is_ok());
    }

    #[test]
    fn signature_bound_to_version() {
        let k = key(7);
        let sha = "a".repeat(64);
        let sig = sig_b64(&k, "vault.polls", "1.0.0", &sha);
        let err = verify_signature(&pub_hex(&k), &sig, "vault.polls", "1.0.1", &sha).unwrap_err();
        assert!(err.contains("applet.invalid_package|package_signature"), "получили: {err}");
    }

    #[test]
    fn signature_bound_to_digest() {
        let k = key(7);
        let sig = sig_b64(&k, "vault.polls", "1.0.0", &"a".repeat(64));
        let err = verify_signature(&pub_hex(&k), &sig, "vault.polls", "1.0.0", &"b".repeat(64))
            .unwrap_err();
        assert!(err.contains("applet.invalid_package|package_signature"), "получили: {err}");
    }

    #[test]
    fn foreign_key_is_rejected() {
        let signer = key(7);
        let other = key(9);
        let sha = "c".repeat(64);
        let sig = sig_b64(&signer, "vault.polls", "1.0.0", &sha);
        assert!(verify_signature(&pub_hex(&other), &sig, "vault.polls", "1.0.0", &sha).is_err());
    }

    #[test]
    fn malformed_key_and_signature_are_rejected() {
        let sha = "d".repeat(64);
        assert!(verify_signature("zz", "AAAA", "vault.polls", "1.0.0", &sha).is_err());
        assert!(verify_signature(&"a".repeat(64), "not-base64!!", "vault.polls", "1.0.0", &sha).is_err());
        assert!(verify_signature(&"a".repeat(64), "AAAA", "vault.polls", "1.0.0", &sha).is_err());
    }

    #[test]
    fn trust_classification() {
        let k = key(3);
        let pubk = pub_hex(&k);
        let mut payload = PackagePayload {
            vault_miniapp: 1,
            meta: MiniAppMeta {
                id: "vault.polls".into(),
                name: "Голосовалка".into(),
                version: "1.0.0".into(),
                entry: "index.html".into(),
                sha256: "a".repeat(64),
                size: 10,
            },
            name: "polls.zip".into(),
            mime: "application/zip".into(),
            size: 10,
            data: None,
            dod: Some("<mid@x>".into()),
            sig: Some("sig".into()),
            pub_key: Some(pubk.clone()),
        };
        assert_eq!(classify_trust(&payload, Some(&pubk), &[]), AppletTrust::SelfSigned);
        assert_eq!(classify_trust(&payload, None, &[pubk.clone()]), AppletTrust::SignedKnown);
        assert_eq!(
            classify_trust(&payload, None, &[]),
            AppletTrust::SignedUnknown,
            "незнакомый ключ — это не доверие"
        );
        payload.sig = None;
        assert_eq!(classify_trust(&payload, Some(&pubk), &[]), AppletTrust::Unsigned);
        assert_eq!(key_fingerprint(&pubk).len(), 8);
    }
}

#[cfg(test)]
mod payload_tests {
    use super::*;

    fn fixture() -> (MiniAppMeta, String, String) {
        // Реальные байты архива не нужны: важно, что размер/отпечаток согласованы.
        let data = b"PK test payload";
        let b64 = base64::engine::general_purpose::STANDARD.encode(data);
        let meta = MiniAppMeta {
            id: "vault.polls".into(),
            name: "Голосовалка".into(),
            version: "1.0.0".into(),
            entry: "index.html".into(),
            sha256: sha256_hex(data),
            size: data.len() as u64,
        };
        (meta, b64, "polls.zip".to_string())
    }

    #[test]
    fn package_roundtrip_with_data() {
        let (meta, b64, name) = fixture();
        let text = build_package(&meta, &name, "application/zip", Some(&b64), None)
            .expect("пакет должен собираться");
        let back = parse_package(&text).expect("и разбираться");
        assert_eq!(back.meta, meta);
        assert_eq!(back.size, meta.size);
        assert!(!back.is_deferred());
    }

    #[test]
    fn size_mismatch_is_rejected() {
        let (mut meta, b64, name) = fixture();
        meta.size += 1;
        let err = build_package(&meta, &name, "application/zip", Some(&b64), None).unwrap_err();
        assert!(err.contains("applet.invalid_package|size_mismatch"), "получили: {err}");
    }

    #[test]
    fn sha_mismatch_is_rejected() {
        let (mut meta, b64, name) = fixture();
        meta.sha256 = "b".repeat(64);
        let err = build_package(&meta, &name, "application/zip", Some(&b64), None).unwrap_err();
        assert!(err.contains("applet.invalid_package|archive_fingerprint"), "получили: {err}");
    }

    #[test]
    fn deferred_package_requires_dod_mid() {
        let (meta, _b64, name) = fixture();
        let err = build_package(&meta, &name, "application/zip", None, None).unwrap_err();
        assert!(err.contains("applet.invalid_package|"), "получили: {err}");
        let text = build_package(&meta, &name, "application/zip", None, Some("<dod@x>"))
            .expect("DoD-пакет собирается");
        let back = parse_package(&text).expect("и разбирается");
        assert!(back.is_deferred());
    }

    #[test]
    fn tampered_payload_is_rejected_on_parse() {
        let (meta, b64, name) = fixture();
        let text = build_package(&meta, &name, "application/zip", Some(&b64), None).unwrap();
        // Меняем данные, оставляя отпечаток прежним.
        let tampered = text.replace(&b64, &base64::engine::general_purpose::STANDARD.encode(b"other"));
        assert!(parse_package(&tampered).is_err(), "подмена данных должна ловиться");
    }

    #[test]
    fn signed_package_roundtrip_and_rejection() {
        use ed25519_dalek::{Signer, SigningKey};
        let k = SigningKey::from_bytes(&[5u8; 32]);
        let pub_hex = hex::encode(k.verifying_key().to_bytes());
        let (meta, b64, name) = fixture();
        let sig = base64::engine::general_purpose::STANDARD.encode(
            k.sign(signing_input(&meta.id, &meta.version, &meta.sha256).as_bytes())
                .to_bytes(),
        );

        // Собранный подписанный пакет разбирается и сохраняет подпись.
        let text = build_package_signed(&meta, &name, "application/zip", Some(&b64), None, Some((&pub_hex, &sig)))
            .expect("подписанный пакет должен собираться");
        let back = parse_package(&text).expect("и разбираться");
        assert_eq!(back.pub_key.as_deref(), Some(pub_hex.as_str()));
        assert!(back.sig.is_some());

        // Чужая подпись не проходит: конверт отклоняется, а не «принимается без проверки».
        let other = SigningKey::from_bytes(&[6u8; 32]);
        let other_pub = hex::encode(other.verifying_key().to_bytes());
        let broken = text.replace(&pub_hex, &other_pub);
        assert!(parse_package(&broken).is_err(), "чужая подпись должна отклоняться");

        // Половина подписи — тоже отказ.
        let no_pub = text.replace(&format!(",\"pub\":\"{pub_hex}\"") , "");
        assert!(parse_package(&no_pub).is_err(), "подпись без ключа недопустима");
    }

    #[test]
    fn bad_format_version_is_rejected() {
        let (meta, b64, name) = fixture();
        let text = build_package(&meta, &name, "application/zip", Some(&b64), None).unwrap();
        let broken = text.replace("\"vault_miniapp\":1", "\"vault_miniapp\":2");
        let err = parse_package(&broken).unwrap_err();
        assert!(err.contains("applet.invalid_package|format_version="), "получили: {err}");
    }

    #[test]
    fn path_in_file_name_is_rejected() {
        let (meta, b64, _) = fixture();
        let text = build_package(&meta, "ok.zip", "application/zip", Some(&b64), None).unwrap();
        let broken = text.replace("\"ok.zip\"", "\"../evil.zip\"");
        assert!(parse_package(&broken).is_err(), "путь в имени файла недопустим");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> MiniAppMeta {
        MiniAppMeta {
            id: "vault.polls".into(),
            name: "Голосовалка".into(),
            version: "1.0.0".into(),
            entry: "index.html".into(),
            sha256: "a".repeat(64),
            size: 3184,
        }
    }

    #[test]
    fn valid_meta_roundtrip() {
        let text = build_meta(&meta()).expect("метаданные должны собираться");
        let back = parse_meta(&text).expect("и разбираться");
        assert_eq!(back, meta());
    }

    #[test]
    fn bad_id_rejected() {
        for bad in ["Vault.Polls", "vault", "vault..polls", ".vault", "vault.", "ab"] {
            let mut m = meta();
            m.id = bad.into();
            assert!(validate_meta(&m).is_err(), "id «{bad}» должен быть отклонён");
        }
    }

    #[test]
    fn bad_version_rejected() {
        for bad in ["1.0", "1.0.0.0", "1.0.x", "1..0"] {
            let mut m = meta();
            m.version = bad.into();
            assert!(validate_meta(&m).is_err(), "версия «{bad}» должна быть отклонена");
        }
    }

    #[test]
    fn bad_sha_rejected() {
        let mut m = meta();
        m.sha256 = "ZZ".repeat(32);
        assert!(validate_meta(&m).is_err());
        let mut m2 = meta();
        m2.sha256 = "A".repeat(64);
        assert!(validate_meta(&m2).is_err(), "верхний регистр hex недопустим");
    }

    #[test]
    fn size_limits_enforced() {
        let mut m = meta();
        m.size = 0;
        assert!(validate_meta(&m).is_err());
        let mut m2 = meta();
        m2.size = MAX_PACKAGE_BYTES + 1;
        assert!(validate_meta(&m2).is_err());
        let mut m3 = meta();
        m3.size = MAX_PACKAGE_BYTES;
        assert!(validate_meta(&m3).is_ok());
    }

    #[test]
    fn entry_traversal_rejected() {
        for bad in ["../index.html", "/etc/passwd", ""] {
            let mut m = meta();
            m.entry = bad.into();
            assert!(validate_meta(&m).is_err(), "entry «{bad}» должен быть отклонён");
        }
    }

    #[test]
    fn sha256_matches_known_value() {
        // Значение посчитано независимо: sha256("") = e3b0c442...
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn state_newer_wins_and_ties_ignored() {
        assert!(should_apply_state(None, 1));
        assert!(should_apply_state(Some(1), 2));
        assert!(!should_apply_state(Some(2), 2), "равная ревизия не применяется");
        assert!(!should_apply_state(Some(5), 4), "старая ревизия не применяется");
    }

    #[test]
    fn state_size_limit() {
        let big = MiniAppState {
            applet_id: "vault.polls".into(),
            rev: 1,
            state: serde_json::json!({ "blob": "x".repeat(MAX_STATE_BYTES) }),
        };
        assert!(build_state(&big).is_err(), "состояние больше лимита не собирается");
        let ok = MiniAppState {
            applet_id: "vault.polls".into(),
            rev: 1,
            state: serde_json::json!({ "votes": 3 }),
        };
        let text = build_state(&ok).expect("маленькое состояние собирается");
        let back = parse_state(&text).expect("и разбирается");
        assert_eq!(back.rev, 1);
    }

    #[test]
    fn applet_message_types() {
        assert!(is_applet_message(MINIAPP_TYPE));
        assert!(is_applet_message(MINIAPP_UPDATE_TYPE));
        assert!(!is_applet_message("call_offer"));
        assert!(!is_applet_message(""));
    }

    #[test]
    fn downgrade_is_rejected_but_same_version_allowed() {
        let mut m = meta();
        m.version = "0.9.0".into();
        assert!(!is_acceptable_update("vault.polls", "1.0.0", &m), "даунгрейд недопустим");
        m.version = "1.0.0".into();
        assert!(is_acceptable_update("vault.polls", "1.0.0", &m), "переустановка той же версии — да");
        m.version = "1.1.0".into();
        assert!(is_acceptable_update("vault.polls", "1.0.0", &m), "обновление — да");
        m.id = "vault.other".into();
        assert!(!is_acceptable_update("vault.polls", "1.0.0", &m), "другой апплет — нет");
    }
}
