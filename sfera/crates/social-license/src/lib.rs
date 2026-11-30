//! Лицензия проекта для Sfera: запрос к релею по сертификату устройства.
//!
//! Подписка покупается один раз на АККАУНТ (Vault, сайт) и открывает платные
//! возможности в обоих приложениях. Sfera не копирует приватный ключ аккаунта
//! (ADR-006 §8): право говорить за аккаунт доказывает СЕРТИФИКАТ УСТРОЙСТВА,
//! выданный аккаунтом, и подпись ключа устройства.
//!
//! Здесь только решения и формы: что подписывается, как выглядит запрос и как
//! читается ответ. Сеть — дело оболочки (`src-tauri`), поэтому крейт
//! проверяется тестами без HTTP.
//!
//! Форма подписи — канонический JSON (JCS) с доменом, как у поста и профиля.
//! Контракт закреплён фикстурой `docs/design/license-contract.json`: её
//! проверяет и релей, и этот крейт, поэтому форма не может разойтись.

use serde::{Deserialize, Serialize};
use social_device::DeviceCert;
use social_model::post::{sign_with_domain, signing_input_with_domain};

/// Домен подписи запроса лицензии (тот же, что у релея).
pub const LICENSE_DOMAIN: &[u8] = b"sfera-license:v1\0";

/// Версия формы запроса. Неизвестную версию релей отвергает.
pub const LICENSE_VERSION: u8 = 1;

/// Что подписывает клиент. Поля — ровно те, что проверяет релей.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LicensePayload {
    /// Версия формы (сейчас 1).
    pub v: u8,
    /// Публичный ключ аккаунта-владельца лицензии (hex, 32 байта).
    pub account: String,
    /// Когда подписан запрос (unix-сек).
    pub ts: u64,
    /// Одноразовый nonce: релей отвергает повтор.
    pub nonce: String,
    /// fingerprint устройства, которому нужен токен.
    pub device: String,
}

impl LicensePayload {
    /// Собрать payload с нормализованными полями (ключи — нижний регистр).
    #[must_use]
    pub fn new(account: &str, ts: u64, nonce: &str, device: &str) -> Self {
        Self {
            v: LICENSE_VERSION,
            account: account.trim().to_ascii_lowercase(),
            ts,
            nonce: nonce.trim().to_string(),
            device: device.trim().to_ascii_lowercase(),
        }
    }
}

/// Байты, которые подписываются: домен лицензии ‖ канонический JSON payload.
pub fn message(payload: &LicensePayload) -> Result<Vec<u8>, String> {
    signing_input_with_domain(LICENSE_DOMAIN, payload)
}

/// Тело запроса к `POST /relay/license`.
///
/// Имена полей — контракт с релеем (`account_pub`, `fp`, `sig`,
/// `device_cert`), поэтому они фиксированы, а не «как удобно клиенту».
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LicenseRequest {
    pub account_pub: String,
    pub ts: u64,
    pub nonce: String,
    pub fp: String,
    pub sig: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_cert: Option<DeviceCert>,
}

impl LicenseRequest {
    /// Собрать и подписать запрос ключом устройства.
    ///
    /// `device_cert` — сертификат из bundle связывания (аккаунт разрешил это
    /// устройство). `None` — подписывает сам аккаунт (Vault); у Sfera его нет,
    /// поэтому здесь сертификат обязателен по смыслу, но форма допускает оба
    /// варианта — это одно правило с релеем, а не два.
    pub fn build(
        device_seed_hex: &str,
        account_pub: &str,
        device_fp: &str,
        ts: u64,
        nonce: &str,
        device_cert: Option<DeviceCert>,
    ) -> Result<Self, String> {
        let payload = LicensePayload::new(account_pub, ts, nonce, device_fp);
        let sig = sign_with_domain(LICENSE_DOMAIN, device_seed_hex, &payload)?;
        Ok(Self {
            account_pub: payload.account,
            ts: payload.ts,
            nonce: payload.nonce,
            fp: payload.device,
            sig,
            device_cert,
        })
    }

    /// JSON тела запроса.
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| format!("license request json: {e}"))
    }
}

/// Ответ релея: живая лицензия.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LicenseGrant {
    /// Read-токен ЭТОГО устройства (свой адрес очереди).
    pub token: String,
    /// Тариф: "pro" | "business".
    pub plan: String,
    /// unix-сек, до какого оплачено.
    pub paid_until: u64,
    /// Номер подписки — один на всю оплату.
    pub sub: u64,
}

/// Почему лицензии нет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantError {
    /// Ответ не разобрался (не наш конверт).
    BadResponse,
    /// У аккаунта нет живой подписки (релей ответил 402).
    NotPaid,
    /// Сервер отказал в доказательстве (401) — сертификат/ключ не тот.
    Rejected,
    /// Лимит устройств подписки (409).
    DeviceLimit,
    /// Прочее (сеть, 5xx): причина в тексте ответа, а не в этом коде.
    Unavailable,
}

/// Разобрать ответ релея.
///
/// `status` — HTTP-код, `body` — тело. Решение «что это значит» здесь, чтобы
/// оболочка не толковала коды сама (второе мнение о протоколе — дефект).
pub fn parse_grant(status: u16, body: &str) -> Result<LicenseGrant, GrantError> {
    match status {
        200 => {
            let grant: LicenseGrant =
                serde_json::from_str(body).map_err(|_| GrantError::BadResponse)?;
            // Пустой токен или нулевой срок — не лицензия, а битый конверт:
            // иначе экран показал бы «оплачено» без права.
            if grant.token.trim().is_empty() || grant.paid_until == 0 {
                return Err(GrantError::BadResponse);
            }
            Ok(grant)
        }
        401 => Err(GrantError::Rejected),
        402 => Err(GrantError::NotPaid),
        409 => Err(GrantError::DeviceLimit),
        _ => Err(GrantError::Unavailable),
    }
}

/// Жива ли лицензия на момент `now` (по сроку из ответа сервера).
#[must_use]
pub fn is_active(paid_until: u64, now: u64) -> bool {
    paid_until > now
}

#[cfg(test)]
mod tests {
    use super::*;
    use social_model::post::public_key_hex;

    const DEVICE: &str = "0200000000000000000000000000000000000000000000000000000000000000";
    const ACCOUNT: &str = "0100000000000000000000000000000000000000000000000000000000000000";

    fn account_pub() -> String {
        public_key_hex(ACCOUNT).unwrap()
    }

    /// Форма сообщения совпадает с контрактом: та же фикстура, что проверяет
    /// релей. Разошлись байты — разойдётся и подпись, и это ловится здесь,
    /// а не на живом сервере.
    #[test]
    fn message_matches_the_shared_contract_fixture() {
        let raw = std::fs::read_to_string("../../../docs/design/license-contract.json")
            .expect("contract fixture");
        let doc: serde_json::Value = serde_json::from_str(&raw).expect("fixture json");
        let payload: LicensePayload =
            serde_json::from_value(doc["payload"].clone()).expect("fixture payload");
        assert_eq!(
            String::from_utf8(message(&payload).unwrap()).unwrap(),
            doc["message"].as_str().expect("fixture message")
        );
        let seed = doc["seed"].as_str().expect("fixture seed");
        assert_eq!(
            sign_with_domain(LICENSE_DOMAIN, seed, &payload).unwrap(),
            doc["sig"].as_str().expect("fixture sig")
        );
    }

    /// Собранный запрос несёт нормализованные поля и подпись устройства,
    /// которая проверяется ключом из сертификата.
    #[test]
    fn request_is_signed_by_the_device_key() {
        let cert = DeviceCert::issue(ACCOUNT, social_model::Fingerprint::from_public_key_hex(&account_pub()).unwrap(), public_key_hex(DEVICE).unwrap(), 1).unwrap();
        let req = LicenseRequest::build(
            DEVICE,
            &account_pub(),
            "fp-sfera",
            1_000,
            "n-1",
            Some(cert.clone()),
        )
        .unwrap();
        assert_eq!(req.account_pub, account_pub());
        assert_eq!(req.fp, "fp-sfera");
        let payload = LicensePayload::new(&req.account_pub, req.ts, &req.nonce, &req.fp);
        let device_author = social_device::device_author(&cert).unwrap();
        assert!(social_model::post::verify_with_domain(
            LICENSE_DOMAIN,
            &payload,
            &device_author,
            &req.sig
        ));
    }

    /// Регистр ключа и устройства не создаёт второй формы.
    #[test]
    fn payload_normalises_case_and_spaces() {
        assert_eq!(
            LicensePayload::new(" AB ", 1, " n ", " FP "),
            LicensePayload::new("ab", 1, "n", "fp")
        );
    }

    #[test]
    fn request_json_has_the_relay_field_names() {
        let req = LicenseRequest::build(DEVICE, &account_pub(), "fp", 5, "n", None).unwrap();
        let json: serde_json::Value = serde_json::from_str(&req.to_json().unwrap()).unwrap();
        for key in ["account_pub", "ts", "nonce", "fp", "sig"] {
            assert!(json.get(key).is_some(), "нет поля {key}");
        }
        // Без сертификата поле не отправляется вовсе (Vault-путь).
        assert!(json.get("device_cert").is_none());
    }

    #[test]
    fn grant_parses_and_rejects_empty_envelopes() {
        let body = r#"{"token":"t","topic":"h","plan":"pro","paid_until":2000,"sub":7,"status":"active"}"#;
        assert_eq!(
            parse_grant(200, body),
            Ok(LicenseGrant {
                token: "t".into(),
                plan: "pro".into(),
                paid_until: 2_000,
                sub: 7
            })
        );
        assert_eq!(parse_grant(200, r#"{"token":"","paid_until":2000}"#), Err(GrantError::BadResponse));
        assert_eq!(parse_grant(200, r#"{"token":"t","paid_until":0}"#), Err(GrantError::BadResponse));
        assert_eq!(parse_grant(200, "not json"), Err(GrantError::BadResponse));
    }

    #[test]
    fn grant_maps_server_codes() {
        assert_eq!(parse_grant(401, ""), Err(GrantError::Rejected));
        assert_eq!(parse_grant(402, ""), Err(GrantError::NotPaid));
        assert_eq!(parse_grant(409, ""), Err(GrantError::DeviceLimit));
        assert_eq!(parse_grant(503, ""), Err(GrantError::Unavailable));
    }

    #[test]
    fn activity_is_strictly_by_the_server_expiry() {
        assert!(is_active(2_000, 1_999));
        assert!(!is_active(2_000, 2_000));
        assert!(!is_active(0, 1));
    }
}
