//! Лицензия проекта: одна оплата — один аккаунт, любое число его приложений.
//!
//! ЗАЧЕМ. Подписка покупается один раз (Vault, сайт), а нужна и в Sfera.
//! Привязать её к устройству нельзя: у Sfera свой ключ устройства и свой
//! канал доставки, а у человека — несколько устройств. Поэтому лицензия
//! принадлежит АККАУНТУ (Ed25519-ключ подписи, ADR-009), а устройство
//! доказывает право действовать за аккаунт одним из двух способов:
//!
//! 1. подписью самого ключа аккаунта (Vault: ключ у него есть);
//! 2. сертификатом устройства, выданным аккаунтом (`sfera-device:v1`), и
//!    подписью ключа устройства (Sfera: приватный ключ аккаунта не копируется,
//!    ADR-006 §8).
//!
//! Оба способа проверяются здесь, в одном месте: «кто вправе спросить
//! лицензию» — одно правило, а не два мнения клиентов.
//!
//! Сервер решает и СТАТУС: клиент не может «продлить» лицензию подписью,
//! потому что срок берётся из подписки релея, а не из запроса.

use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

/// Домен подписи запроса лицензии.
///
/// Отдельный от поста (`sfera-post:v1`), профиля, сертификата устройства и
/// bundle связывания: подпись «отдай мою лицензию» нельзя предъявить как
/// подпись поста или сертификата.
pub const LICENSE_DOMAIN: &[u8] = b"sfera-license:v1\0";

/// Домен сертификата устройства — ровно тот же, что в `social_device`
/// (`sfera-device:v1\0`). Дублируется строкой, а не зависимостью: релей
/// собирается отдельно от рабочего пространства Sfera (деплой rsync'ит
/// только `vault-relay/`), и тянуть в него всё ядро соцсети ради одной
/// константы нельзя. Совпадение держит контрактная фикстура в тестах.
pub const DEVICE_DOMAIN: &[u8] = b"sfera-device:v1\0";

/// Насколько метка времени запроса может расходиться с часами сервера.
/// Окно ограничивает срок жизни перехваченной подписи.
pub const CLOCK_SKEW_SECS: u64 = 300;

/// Сколько сервер помнит использованный nonce. Больше окна метки времени:
/// запрос, принятый на границе окна, не должен стать повторимым сразу после
/// того, как его метка устареет.
pub const NONCE_TTL_SECS: u64 = 600;

/// Почему запрос лицензии отклонён. Коды ответов выбирает маршрут, а не
/// этот модуль: решение «что это значит» — здесь, «как ответить» — там.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LicenseError {
    /// Ключ не hex / не 32 байта.
    BadKey,
    /// Подпись не 64 байта или не сходится.
    BadSignature,
    /// Метка времени вне окна (часы или старое перехваченное сообщение).
    StaleRequest,
    /// Этот nonce уже использован — повтор.
    Replayed,
    /// Сертификат устройства отозван.
    RevokedDevice,
    /// Сертификат подписан другим аккаунтом или подменяет ключ устройства.
    ForeignDevice,
    /// Версия формы запроса неизвестна.
    BadVersion,
}

/// Версия формы запроса. Неизвестная версия — отказ, а не «попробуем
/// разобрать как получится»: подпись проверяется по известной форме.
pub const LICENSE_VERSION: u8 = 1;

/// Что подписывает клиент.
///
/// Форма — канонический JSON (JCS, RFC 8785) с доменом, как у поста, профиля
/// и сертификата устройства. Это принципиально: клиент подписывает ТУ ЖЕ форму
/// (`social_model::post::sign_with_domain`), и порядок полей, пробелы и
/// реализация сериализатора не могут разойтись между приложениями.
/// Контракт закреплён фикстурой `docs/design/license-contract.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LicensePayload {
    /// Версия формы (сейчас 1).
    pub v: u8,
    /// Публичный ключ аккаунта-владельца лицензии (hex, 32 байта).
    pub account: String,
    /// Когда подписан запрос (unix-сек).
    pub ts: u64,
    /// Одноразовый nonce.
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
#[must_use]
pub fn message(payload: &LicensePayload) -> Vec<u8> {
    let json = serde_jcs::to_vec(payload).unwrap_or_default();
    let mut buf = Vec::with_capacity(LICENSE_DOMAIN.len() + json.len());
    buf.extend_from_slice(LICENSE_DOMAIN);
    buf.extend_from_slice(&json);
    buf
}

/// 32-байтный ключ из hex.
fn key_bytes(hex_key: &str) -> Result<[u8; 32], LicenseError> {
    let raw = hex::decode(hex_key.trim()).map_err(|_| LicenseError::BadKey)?;
    <[u8; 32]>::try_from(raw.as_slice()).map_err(|_| LicenseError::BadKey)
}

/// Подпись 64 байта из hex.
fn sig_bytes(sig_hex: &str) -> Result<Signature, LicenseError> {
    let raw = hex::decode(sig_hex.trim()).map_err(|_| LicenseError::BadSignature)?;
    Signature::from_slice(&raw).map_err(|_| LicenseError::BadSignature)
}

/// Подпись ключом `pub_hex` по сообщению `message` (verify_strict — как в
/// ядре соцсети: слабые ключи не принимаются).
fn verify_signature(pub_hex: &str, message: &[u8], sig_hex: &str) -> Result<(), LicenseError> {
    let key = key_bytes(pub_hex)?;
    let vk = VerifyingKey::from_bytes(&key).map_err(|_| LicenseError::BadKey)?;
    let sig = sig_bytes(sig_hex)?;
    vk.verify_strict(message, &sig)
        .map_err(|_| LicenseError::BadSignature)
}

/// Метка времени в окне сервера?
#[must_use]
pub fn fresh(ts: u64, now: u64) -> bool {
    ts <= now.saturating_add(CLOCK_SKEW_SECS) && ts.saturating_add(CLOCK_SKEW_SECS) >= now
}

/// Сертификат устройства: ровно та форма, что подписывает Sfera
/// (`social_device::DeviceCert`). `account_fp` — строка отпечатка; она часть
/// подписанного payload, но проверяется подпись, а не её значение: подпись
/// ключом аккаунта уже связывает сертификат с аккаунтом.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCertPayload {
    #[serde(default)]
    pub account_fp: String,
    pub device_pub_key: String,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub revoked: bool,
}

/// Подписанный сертификат устройства.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceCert {
    pub payload: DeviceCertPayload,
    pub sig_hex: String,
}

impl DeviceCert {
    /// Проверить цепочку «аккаунт разрешил это устройство» и вернуть ключ
    /// устройства, которым должна быть подписана сама просьба о лицензии.
    ///
    /// Канонический JSON (JCS) обязателен: подпись в Sfera считается по нему,
    /// и перестановка полей не должна ломать проверку.
    pub fn verify(&self, account_pub: &str) -> Result<String, LicenseError> {
        if self.payload.revoked {
            return Err(LicenseError::RevokedDevice);
        }
        let json = serde_jcs::to_vec(&self.payload).map_err(|_| LicenseError::BadSignature)?;
        let mut input = Vec::with_capacity(DEVICE_DOMAIN.len() + json.len());
        input.extend_from_slice(DEVICE_DOMAIN);
        input.extend_from_slice(&json);
        verify_signature(account_pub, &input, &self.sig_hex)?;
        // Ключ устройства обязан быть валидным: иначе «сертификат» разрешал бы
        // подпись мусором, и ошибка всплыла бы позже, в проверке подписи.
        key_bytes(&self.payload.device_pub_key)?;
        Ok(self.payload.device_pub_key.clone())
    }
}

/// Чем подписан запрос: ключом аккаунта или сертифицированным устройством.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signer {
    Account,
    Device,
}

/// Проверить право говорить за аккаунт и вернуть, кто именно подписал.
///
/// `device_cert` пустой — подпись обязана быть ключом аккаунта (Vault).
/// Сертификат есть — подпись обязана быть ключом УСТРОЙСТВА из сертификата
/// (Sfera): иначе сертификат был бы не нужен вовсе.
pub fn verify_proof(
    payload: &LicensePayload,
    sig_hex: &str,
    device_cert: Option<&DeviceCert>,
) -> Result<Signer, LicenseError> {
    if payload.v != LICENSE_VERSION {
        return Err(LicenseError::BadVersion);
    }
    key_bytes(&payload.account)?;
    let message = message(payload);
    match device_cert {
        None => {
            verify_signature(&payload.account, &message, sig_hex)?;
            Ok(Signer::Account)
        }
        Some(cert) => {
            let device_pub = cert.verify(&payload.account)?;
            if device_pub.trim().eq_ignore_ascii_case(payload.account.trim()) {
                // Сертификат, выданный самому аккаунту, ничего не добавляет и
                // маскирует ошибку клиента: пусть подписывает как аккаунт.
                return Err(LicenseError::ForeignDevice);
            }
            verify_signature(&device_pub, &message, sig_hex)?;
            Ok(Signer::Device)
        }
    }
}

/// Использованные nonce: защита от повтора в пределах окна.
///
/// Живёт в памяти процесса: после рестарта окно метки времени (5 минут) —
/// единственная защита, и это осознанно. Хранить nonce на диске ради
/// пятиминутного окна дороже, чем риск: повтор даёт тот же токен тому же
/// аккаунту, а не чужой.
#[derive(Debug, Default)]
pub struct NonceCache {
    seen: std::collections::BTreeMap<String, u64>,
}

impl NonceCache {
    /// Принять nonce ровно один раз в пределах `NONCE_TTL_SECS`.
    pub fn accept(&mut self, nonce: &str, ts: u64, now: u64) -> bool {
        self.prune(now);
        if nonce.trim().is_empty() || self.seen.contains_key(nonce) {
            return false;
        }
        self.seen.insert(nonce.to_string(), ts);
        true
    }

    /// Выбросить записи старше окна (иначе карта росла бы с числом запросов).
    fn prune(&mut self, now: u64) {
        let horizon = now.saturating_sub(NONCE_TTL_SECS);
        self.seen.retain(|_, ts| *ts >= horizon);
    }

    /// Сколько записей помнится (диагностика/тесты).
    #[must_use]
    pub fn len(&self) -> usize {
        self.seen.len()
    }
}

/// Живая лицензия по записи подписки: срок берётся у сервера.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LicenseStatus {
    pub plan: String,
    pub paid_until: u64,
}

/// Статус подписки на момент `now`. `None` — лицензии нет (отозвана или
/// срок вышел); это не ошибка запроса, а честный ответ «не оплачено».
#[must_use]
pub fn status(plan: &str, paid_until: u64, revoked: bool, now: u64) -> Option<LicenseStatus> {
    if revoked || paid_until <= now {
        return None;
    }
    Some(LicenseStatus {
        plan: plan.to_string(),
        paid_until,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer as _, SigningKey};

    const ACCOUNT: &str = "0100000000000000000000000000000000000000000000000000000000000000";
    const DEVICE: &str = "0200000000000000000000000000000000000000000000000000000000000000";
    const OTHER: &str = "0300000000000000000000000000000000000000000000000000000000000000";

    fn public(seed: &str) -> String {
        let raw = hex::decode(seed).unwrap();
        let sk = SigningKey::from_bytes(&raw.as_slice().try_into().unwrap());
        hex::encode(sk.verifying_key().to_bytes())
    }

    fn sign(seed: &str, message: &[u8]) -> String {
        let raw = hex::decode(seed).unwrap();
        let sk = SigningKey::from_bytes(&raw.as_slice().try_into().unwrap());
        hex::encode(sk.sign(message).to_bytes())
    }

    fn cert(account_seed: &str, device_seed: &str) -> DeviceCert {
        let payload = DeviceCertPayload {
            account_fp: "01:00:00:00:00:00:00:00:****".to_string(),
            device_pub_key: public(device_seed),
            seq: 1,
            revoked: false,
        };
        let json = serde_jcs::to_vec(&payload).unwrap();
        let mut input = DEVICE_DOMAIN.to_vec();
        input.extend_from_slice(&json);
        DeviceCert { payload, sig_hex: sign(account_seed, &input) }
    }

    fn payload(ts: u64, nonce: &str, device: &str) -> LicensePayload {
        LicensePayload::new(&public(ACCOUNT), ts, nonce, device)
    }

    #[test]
    fn message_binds_account_clock_nonce_and_device() {
        let base = message(&payload(1_000, "abc", "fp-1"));
        assert_ne!(base, message(&LicensePayload::new(&public(OTHER), 1_000, "abc", "fp-1")));
        assert_ne!(base, message(&payload(1_001, "abc", "fp-1")));
        assert_ne!(base, message(&payload(1_000, "abd", "fp-1")));
        assert_ne!(base, message(&payload(1_000, "abc", "fp-2")));
        assert!(base.starts_with(LICENSE_DOMAIN));
        // Регистр ключа и устройства не создаёт второй формы: клиент может
        // прислать hex в верхнем регистре, подпись обязана сойтись.
        assert_eq!(
            base,
            message(&LicensePayload::new(
                &public(ACCOUNT).to_uppercase(),
                1_000,
                " abc ",
                "FP-1"
            ))
        );
    }

    /// Форма сообщения — канонический JSON, а не склейка строк: подпись,
    /// посчитанная ядром Sfera (`social_model::post`), обязана сходиться.
    /// Фикстура — общий контракт обоих приложений.
    #[test]
    fn message_matches_the_shared_contract_fixture() {
        let raw = std::fs::read_to_string("../docs/design/license-contract.json")
            .expect("contract fixture");
        let doc: serde_json::Value = serde_json::from_str(&raw).expect("fixture json");
        let p: LicensePayload =
            serde_json::from_value(doc["payload"].clone()).expect("fixture payload");
        assert_eq!(
            String::from_utf8(message(&p)).unwrap(),
            doc["message"].as_str().expect("fixture message")
        );
        let seed = doc["seed"].as_str().expect("fixture seed");
        let sig = doc["sig"].as_str().expect("fixture sig");
        assert_eq!(sign(seed, &message(&p)), sig, "подпись фикстуры");
        assert_eq!(verify_proof(&p, sig, None), Ok(Signer::Account));
    }

    #[test]
    fn account_signature_is_accepted() {
        let p = payload(1_000, "nonce-1", "fp-1");
        let sig = sign(ACCOUNT, &message(&p));
        assert_eq!(verify_proof(&p, &sig, None), Ok(Signer::Account));
    }

    #[test]
    fn unknown_version_is_rejected() {
        let mut p = payload(1_000, "nonce-1", "fp-1");
        p.v = 2;
        let sig = sign(ACCOUNT, &message(&p));
        assert_eq!(verify_proof(&p, &sig, None), Err(LicenseError::BadVersion));
    }

    #[test]
    fn foreign_key_cannot_sign_for_the_account() {
        let p = payload(1_000, "nonce-1", "fp-1");
        let sig = sign(OTHER, &message(&p));
        assert_eq!(
            verify_proof(&p, &sig, None),
            Err(LicenseError::BadSignature)
        );
    }

    #[test]
    fn device_certificate_authorises_the_device_key_only() {
        let p = payload(1_000, "nonce-1", "fp-1");
        let cert = cert(ACCOUNT, DEVICE);
        let by_device = sign(DEVICE, &message(&p));
        assert_eq!(verify_proof(&p, &by_device, Some(&cert)), Ok(Signer::Device));
        // Подпись ключом аккаунта при предъявленном сертификате не проходит:
        // сертификат затем и нужен, чтобы подписывало устройство.
        let by_account = sign(ACCOUNT, &message(&p));
        assert_eq!(
            verify_proof(&p, &by_account, Some(&cert)),
            Err(LicenseError::BadSignature)
        );
        // Другой ключ устройства — тоже нет.
        let by_other = sign(OTHER, &message(&p));
        assert_eq!(
            verify_proof(&p, &by_other, Some(&cert)),
            Err(LicenseError::BadSignature)
        );
    }

    #[test]
    fn certificate_of_another_account_is_rejected() {
        let p = payload(1_000, "nonce-1", "fp-1");
        let cert = cert(OTHER, DEVICE);
        let sig = sign(DEVICE, &message(&p));
        assert_eq!(
            verify_proof(&p, &sig, Some(&cert)),
            Err(LicenseError::BadSignature)
        );
    }

    #[test]
    fn revoked_certificate_is_rejected() {
        let p = payload(1_000, "nonce-1", "fp-1");
        let mut cert = cert(ACCOUNT, DEVICE);
        cert.payload.revoked = true;
        let json = serde_jcs::to_vec(&cert.payload).unwrap();
        let mut input = DEVICE_DOMAIN.to_vec();
        input.extend_from_slice(&json);
        cert.sig_hex = sign(ACCOUNT, &input);
        let sig = sign(DEVICE, &message(&p));
        assert_eq!(
            verify_proof(&p, &sig, Some(&cert)),
            Err(LicenseError::RevokedDevice)
        );
    }

    #[test]
    fn certificate_for_the_account_itself_is_not_a_device_proof() {
        let p = payload(1_000, "nonce-1", "fp-1");
        let cert = cert(ACCOUNT, ACCOUNT);
        let sig = sign(ACCOUNT, &message(&p));
        assert_eq!(
            verify_proof(&p, &sig, Some(&cert)),
            Err(LicenseError::ForeignDevice)
        );
    }

    #[test]
    fn signature_is_bound_to_device_fp() {
        let p = payload(1_000, "nonce-1", "fp-1");
        let sig = sign(ACCOUNT, &message(&p));
        let other_device = payload(1_000, "nonce-1", "fp-2");
        assert_eq!(
            verify_proof(&other_device, &sig, None),
            Err(LicenseError::BadSignature)
        );
    }

    #[test]
    fn clock_window_is_two_sided() {
        assert!(fresh(1_000, 1_000));
        assert!(fresh(1_000, 1_000 + CLOCK_SKEW_SECS));
        assert!(!fresh(1_000, 1_000 + CLOCK_SKEW_SECS + 1));
        assert!(fresh(1_000, 1_000 - CLOCK_SKEW_SECS));
        // Старое сообщение отвергается при ЛЮБОМ отставании часов сервера,
        // а не только на одну секунду: перехваченная подпись не должна жить.
        assert!(!fresh(1_000, 1_000 - CLOCK_SKEW_SECS - 1));
        assert!(!fresh(1_000, 1_000_000));
    }

    #[test]
    fn nonce_is_accepted_once_and_expires() {
        let mut cache = NonceCache::default();
        assert!(cache.accept("n1", 1_000, 1_000));
        assert!(!cache.accept("n1", 1_000, 1_000));
        // Запись живёт ВСЁ окно: на последней секунде повтор ещё отказ.
        assert!(!cache.accept("n1", 1_000, 1_000 + NONCE_TTL_SECS - 1));
        // А после окна — снова принимается (запись выброшена).
        assert!(cache.accept("n1", 1_601, 1_601));
        assert_eq!(cache.len(), 1);
        assert!(!cache.accept("  ", 1_000, 1_000));
    }

    #[test]
    fn status_needs_an_unexpired_unrevoked_subscription() {
        assert_eq!(
            status("pro", 2_000, false, 1_000),
            Some(LicenseStatus { plan: "pro".into(), paid_until: 2_000 })
        );
        assert_eq!(status("pro", 1_000, false, 1_000), None);
        assert_eq!(status("pro", 2_000, true, 1_000), None);
    }
}


