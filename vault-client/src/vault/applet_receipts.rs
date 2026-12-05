//! Квитанции на платные апплеты (M3.5): локальное доказательство покупки.
//!
//! Зачем квитанция, а не запись в базе сервера. Покупка не должна исчезать
//! вместе с сервером: если единственное доказательство — строка в чужой базе,
//! то «потеряли базу» означает «потеряли купленное». Поэтому квитанция —
//! подписанный издателем каталога конверт, который лежит на устройстве,
//! проверяется локально вшитым ключом и переносится вместе с ключом устройства.
//!
//! Что именно покупается. Не версия, а пара `(applet_id, major)`: иначе автор
//! выпуском 1.0.1 обнулял бы купленное. Обновления внутри major — бесплатны;
//! смена major — новая покупка, и это сказано в карточке до оплаты.
//!
//! Границы модуля: здесь только разбор и проверка. Оплата, выплаты и хранение
//! файла — в приложении.

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use super::miniapp::{is_valid_applet_id, is_valid_version};

/// Домен подписи квитанции — отдельный от доменов пакета и каталога.
///
/// Разные домены нужны потому, что подпись — это подпись над строкой: без
/// разделителя домена подписанный каталог можно было бы предъявить как
/// квитанцию (или наоборот), и проверка «ключ тот же» это бы пропустила.
pub const RECEIPT_SIG_DOMAIN: &str = "vault-applet-receipt-v1";

/// Максимальная цена платного апплета, копейки (10 000 ₽).
///
/// Один предел на всё ядро: каталог, манифест и квитанция не должны спорить о
/// том, какая цена допустима.
pub const MAX_RECEIPT_PRICE_KOPECKS: u64 = 1_000_000;

/// Максимальная длина идентификатора платежа: платёжные системы дают длинные
/// строки, но 128 символов хватает с запасом, а бесконечность здесь не нужна.
pub const MAX_PAYMENT_ID: usize = 128;

/// Квитанция об оплате апплета.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    /// Обратный домен апплета: `vault.polls`.
    pub applet_id: String,
    /// Мажорная версия, к которой относится покупка: `1` для 1.0.0–1.99.x.
    pub major: u32,
    /// Идентификатор платежа в платёжной системе — он же ключ идемпотентности.
    pub payment_id: String,
    /// Публичный ключ покупателя (64 hex): квитанция бесполезна без него —
    /// иначе один купленный апплет открывался бы у всех.
    pub buyer_pubkey: String,
    /// Подпись издателя каталога, base64.
    pub sig: String,
}

impl Receipt {
    /// Строка, которую подписывает издатель. Порядок полей фиксирован.
    pub fn signing_input(&self) -> String {
        format!(
            "{RECEIPT_SIG_DOMAIN}\n{}\n{}\n{}\n{}",
            self.applet_id, self.major, self.payment_id, self.buyer_pubkey
        )
    }

    /// Проверка полей без подписи: дешёвые отказы до криптографии.
    pub fn validate_fields(&self) -> Result<(), String> {
        if !is_valid_applet_id(&self.applet_id) {
            return Err(format!("квитанция: некорректный id апплета «{}»", self.applet_id));
        }
        if self.major == 0 || self.major > 9999 {
            return Err(format!("квитанция: неправдоподобная мажорная версия {}", self.major));
        }
        let pid = self.payment_id.trim();
        if pid.len() < 6 || pid.len() > MAX_PAYMENT_ID {
            return Err(format!(
                "квитанция: идентификатор платежа длиной {} (нужно 6–{MAX_PAYMENT_ID})",
                pid.len()
            ));
        }
        if !pid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
        {
            return Err("квитанция: в идентификаторе платежа недопустимые символы".to_string());
        }
        if self.buyer_pubkey.len() != 64 || !self.buyer_pubkey.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("квитанция: ключ покупателя — 64 hex-символа".to_string());
        }
        Ok(())
    }
}

/// Мажорная версия из строки `1.2.3`. Нужна, чтобы связать пакет с покупкой.
pub fn major_of(version: &str) -> Result<u32, String> {
    if !is_valid_version(version) {
        return Err(format!("версия «{version}» не в формате 1.2.3"));
    }
    version
        .split('.')
        .next()
        .and_then(|m| m.parse::<u32>().ok())
        .ok_or_else(|| format!("версия «{version}»: не разобрать мажорную часть"))
}

/// Разбирает квитанцию из JSON. Поля проверяются сразу: разбирать «как-нибудь»
/// здесь нельзя, иначе подпись будет проверяться над неполными данными.
pub fn parse_receipt(json: &str) -> Result<Receipt, String> {
    let receipt: Receipt =
        serde_json::from_str(json).map_err(|e| format!("квитанция не читается: {e}"))?;
    receipt.validate_fields()?;
    Ok(receipt)
}

/// Проверяет подпись квитанции ключом издателя (64 hex).
///
/// Возвращает разобранную квитанцию: успешная проверка означает, что все поля
/// покрыты подписью и подделать отдельное поле нельзя.
pub fn verify_receipt(receipt: &Receipt, publisher_pubkey_hex: &str) -> Result<(), String> {
    receipt.validate_fields()?;
    if publisher_pubkey_hex.len() != 64
        || !publisher_pubkey_hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("ключ издателя: ожидаются 64 hex-символа".to_string());
    }
    let pub_bytes =
        hex::decode(publisher_pubkey_hex).map_err(|e| format!("ключ издателя не декодируется: {e}"))?;
    let pub_arr: [u8; 32] = pub_bytes
        .as_slice()
        .try_into()
        .map_err(|_| "ключ издателя неверной длины".to_string())?;
    let verifying = ed25519_dalek::VerifyingKey::from_bytes(&pub_arr)
        .map_err(|e| format!("ключ издателя невалиден: {e}"))?;
    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(receipt.sig.as_bytes())
        .map_err(|e| format!("подпись квитанции не декодируется: {e}"))?;
    let sig_arr: [u8; 64] = sig_bytes
        .as_slice()
        .try_into()
        .map_err(|_| "подпись квитанции неверной длины".to_string())?;
    let signature = ed25519_dalek::Signature::from_bytes(&sig_arr);
    use ed25519_dalek::Verifier;
    verifying
        .verify(receipt.signing_input().as_bytes(), &signature)
        .map_err(|_| "подпись квитанции не совпадает с содержимым".to_string())
}

/// Открывает ли квитанция этот пакет: тот же апплет, тот же major, тот же ключ.
///
/// Проверка нужна отдельно от подписи: подпись подтверждает, что квитанцию
/// выдал издатель, но не что её предъявитель — владелец ключа, на который она
/// выписана.
pub fn receipt_covers(receipt: &Receipt, applet_id: &str, version: &str, buyer_pubkey: &str) -> Result<(), String> {
    if receipt.applet_id != applet_id {
        return Err(format!(
            "квитанция выписана на «{}», а не на «{applet_id}»",
            receipt.applet_id
        ));
    }
    let major = major_of(version)?;
    if receipt.major != major {
        return Err(format!(
            "квитанция на мажорную версию {}, а пакет — {major} (смена major — новая покупка)",
            receipt.major
        ));
    }
    if !receipt.buyer_pubkey.eq_ignore_ascii_case(buyer_pubkey) {
        return Err("квитанция выписана на другой ключ покупателя".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn buyer_hex(tag: u8) -> String {
        let key = SigningKey::from_bytes(&[tag; 32]);
        hex::encode(key.verifying_key().to_bytes())
    }

    fn signed(receipt: &mut Receipt, key: &SigningKey) {
        let sig = key.sign(receipt.signing_input().as_bytes());
        receipt.sig = base64::engine::general_purpose::STANDARD.encode(sig.to_bytes());
    }

    fn sample(publisher: &SigningKey) -> Receipt {
        let mut r = Receipt {
            applet_id: "vault.polls".to_string(),
            major: 1,
            payment_id: "2c9f1a44-0001".to_string(),
            buyer_pubkey: buyer_hex(7),
            sig: String::new(),
        };
        signed(&mut r, publisher);
        r
    }

    #[test]
    fn valid_receipt_verifies() {
        let publisher = SigningKey::from_bytes(&[9u8; 32]);
        let r = sample(&publisher);
        let pub_hex = hex::encode(publisher.verifying_key().to_bytes());
        verify_receipt(&r, &pub_hex).expect("подпись должна сходиться");
    }

    #[test]
    fn tampered_major_breaks_signature() {
        let publisher = SigningKey::from_bytes(&[9u8; 32]);
        let mut r = sample(&publisher);
        r.major = 2;
        let pub_hex = hex::encode(publisher.verifying_key().to_bytes());
        assert!(verify_receipt(&r, &pub_hex).is_err(), "смена major должна ломать подпись");
    }

    #[test]
    fn tampered_buyer_key_breaks_signature() {
        let publisher = SigningKey::from_bytes(&[9u8; 32]);
        let mut r = sample(&publisher);
        r.buyer_pubkey = buyer_hex(8);
        let pub_hex = hex::encode(publisher.verifying_key().to_bytes());
        assert!(verify_receipt(&r, &pub_hex).is_err(), "подмена покупателя должна ломать подпись");
    }

    #[test]
    fn foreign_key_cannot_issue_receipt() {
        let publisher = SigningKey::from_bytes(&[9u8; 32]);
        let attacker = SigningKey::from_bytes(&[11u8; 32]);
        let r = sample(&attacker);
        let pub_hex = hex::encode(publisher.verifying_key().to_bytes());
        assert!(verify_receipt(&r, &pub_hex).is_err(), "чужой ключ не должен выдавать квитанции");
    }

    #[test]
    fn receipt_does_not_open_another_major() {
        let publisher = SigningKey::from_bytes(&[9u8; 32]);
        let r = sample(&publisher);
        let buyer = buyer_hex(7);
        assert!(receipt_covers(&r, "vault.polls", "1.4.2", &buyer).is_ok());
        let err = receipt_covers(&r, "vault.polls", "2.0.0", &buyer).unwrap_err();
        assert!(err.contains("новая покупка"), "{err}");
    }

    #[test]
    fn receipt_does_not_open_another_applet_or_buyer() {
        let publisher = SigningKey::from_bytes(&[9u8; 32]);
        let r = sample(&publisher);
        let buyer = buyer_hex(7);
        assert!(receipt_covers(&r, "vault.other", "1.0.0", &buyer).is_err());
        assert!(receipt_covers(&r, "vault.polls", "1.0.0", &buyer_hex(8)).is_err());
    }

    #[test]
    fn major_of_parses_and_rejects() {
        assert_eq!(major_of("1.2.3").unwrap(), 1);
        assert_eq!(major_of("10.0.1").unwrap(), 10);
        assert!(major_of("1.2").is_err());
        assert!(major_of("v1.2.3").is_err());
    }

    #[test]
    fn parse_rejects_bad_fields() {
        let bad_id = r#"{"applet_id":"Polls","major":1,"payment_id":"abcdef","buyer_pubkey":"0000000000000000000000000000000000000000000000000000000000000000","sig":""}"#;
        assert!(parse_receipt(bad_id).is_err());
        let bad_major = r#"{"applet_id":"vault.polls","major":0,"payment_id":"abcdef","buyer_pubkey":"0000000000000000000000000000000000000000000000000000000000000000","sig":""}"#;
        assert!(parse_receipt(bad_major).is_err());
        let short_payment = r#"{"applet_id":"vault.polls","major":1,"payment_id":"ab","buyer_pubkey":"0000000000000000000000000000000000000000000000000000000000000000","sig":""}"#;
        assert!(parse_receipt(short_payment).is_err());
        let bad_buyer = r#"{"applet_id":"vault.polls","major":1,"payment_id":"abcdef","buyer_pubkey":"zz","sig":""}"#;
        assert!(parse_receipt(bad_buyer).is_err());
    }

    #[test]
    fn signing_input_has_domain_separator() {
        let publisher = SigningKey::from_bytes(&[9u8; 32]);
        let r = sample(&publisher);
        let input = r.signing_input();
        assert!(input.starts_with("vault-applet-receipt-v1\n"));
        assert_eq!(input.lines().count(), 5, "домен и четыре поля: {input}");
    }
}
