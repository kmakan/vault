//! Vault Sfera — подписанные гранты и криптографическая обёртка ключа видео
//! (ADR-013, Phase 2).
//!
//! Грант — это ответ владельца на вопрос «кому и на каких условиях выдан ключ
//! видео». Ключ (32 байта, из `social-media`/будущего `video-transcode`) не
//! покидает Rust в открытом виде: для fingerprint он заворачивается PQ-hybrid
//! конвертом Vault (тот же примитив, что сообщения/профили), для пароля —
//! Argon2id + XChaCha20-Poly1305, для unlisted-ссылки — HKDF(link secret) +
//! XChaCha20-Poly1305. Публичный контент может нести ключ явно — это
//! осознанный выбор владельца.
//!
//! Подпись гранта — отдельный домен `vault-video-grant:v1\0`, чтобы подпись
//! нельзя было переиспользовать как подпись поста/манифеста/профиля.

use aead::{Aead, KeyInit, Payload};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use social_delivery::{
    open_payload, seal_payload, RecipientKeyMaterial, SealedEnvelope, SenderKeyMaterial,
};
use social_model::post as signing;
use social_model::Author;
use video_policy::VideoCapabilities;

pub const GRANT_VERSION: u8 = 1;
pub const GRANT_KIND: &str = "vault_video_grant";
pub const GRANT_SIGN_DOMAIN: &[u8] = b"vault-video-grant:v1\0";
pub const LINK_ID_DOMAIN: &[u8] = b"vault-video-link-id:v1\0";
pub const LINK_KEY_INFO: &[u8] = b"vault-video-link-key:v1";
pub const PASSWORD_AAD_DOMAIN: &[u8] = b"vault-video-password:v1\0";
pub const LINK_AAD_DOMAIN: &[u8] = b"vault-video-link:v1\0";
pub const PASSWORD_SALT_LEN: usize = 16;
pub const PASSWORD_NONCE_LEN: usize = 24;

/// Обёрнутый ключ видео. Варианты различаются способом, которым владелец
/// передал/разделил доступ; `Debug` показывает только метаданные, не ключ.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "alg", rename_all = "snake_case")]
pub enum KeyWrap {
    /// Публичное видео: ключ доступен всем (владелец выбрал public).
    Public { key_hex: String },
    /// Адресный грант: PQ-hybrid конверт получателя (тот же, что у Vault).
    PqHybrid { envelope: SealedEnvelope },
    /// Пароль: Argon2id(salt) → ключ; ключ видео зашифрован XChaCha20-Poly1305.
    Password {
        salt_hex: String,
        nonce_hex: String,
        ciphertext_hex: String,
    },
    /// Unlisted-ссылка: HKDF(link secret) → ключ; ссылка-id проверяется.
    LinkHkdf {
        link_id: String,
        nonce_hex: String,
        ciphertext_hex: String,
    },
}

/// Кому выдан грант. `subject` — fingerprint / link_id / id entitlement;
/// для public/password поле может быть пустым или служебным.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrantSubjectKind {
    Public,
    Fingerprint,
    Link,
    Password,
    Entitlement,
}

/// Тело гранта версии 1.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoGrantV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub issuer: Author,
    pub grant_id: String,
    pub video_id: String,
    pub policy_hash: String,
    pub subject_kind: GrantSubjectKind,
    #[serde(default)]
    pub subject: String,
    pub capabilities: VideoCapabilities,
    pub issued_at: u64,
    #[serde(default)]
    pub expires_at: Option<u64>,
    pub key_wrap: KeyWrap,
}

/// Подписанный грант: тело + подпись рядом.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignedGrant {
    pub grant: VideoGrantV1,
    pub sig: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrantError {
    InvalidVersion(u8),
    InvalidKind(String),
    EmptyGrantId,
    EmptyVideoId,
    EmptyPolicyHash,
    EmptySubject,
    EmptyPublicKey,
    ZeroIssuedAt,
    ExpiresNotAfterIssued,
    BadAuthor(String),
    Sign(String),
    InvalidSignature,
    WrongVideo,
    WrongPolicyHash,
    Expired,
    BadKeyMaterial(&'static str),
    Crypto(String),
    InvalidKeyHex,
    WrongPassword,
    WrongLinkSecret,
    RecipientNotReady,
    BadKey(String),
}

impl std::fmt::Display for GrantError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidVersion(v) => write!(f, "unsupported video grant version: {v}"),
            Self::InvalidKind(k) => write!(f, "unsupported video grant type: {k}"),
            Self::EmptyGrantId => f.write_str("grant_id must not be empty"),
            Self::EmptyVideoId => f.write_str("video_id must not be empty"),
            Self::EmptyPolicyHash => f.write_str("policy_hash must not be empty"),
            Self::EmptySubject => f.write_str("subject must not be empty for this grant kind"),
            Self::EmptyPublicKey => f.write_str("public key must not be empty"),
            Self::ZeroIssuedAt => f.write_str("issued_at must be > 0"),
            Self::ExpiresNotAfterIssued => write!(f, "expires_at must be after issued_at"),
            Self::BadAuthor(m) => write!(f, "bad author key: {m}"),
            Self::Sign(m) => write!(f, "sign failed: {m}"),
            Self::InvalidSignature => f.write_str("grant signature is invalid"),
            Self::WrongVideo => f.write_str("grant is for another video"),
            Self::WrongPolicyHash => f.write_str("grant is for another policy"),
            Self::Expired => f.write_str("grant has expired"),
            Self::BadKeyMaterial(m) => write!(f, "bad key material: {m}"),
            Self::Crypto(m) => write!(f, "crypto failed: {m}"),
            Self::InvalidKeyHex => f.write_str("video key must be 32 bytes hex"),
            Self::WrongPassword => f.write_str("wrong password or corrupted key wrap"),
            Self::WrongLinkSecret => f.write_str("wrong link secret or corrupted key wrap"),
            Self::RecipientNotReady => f.write_str("recipient has no X25519/PQ public keys"),
            Self::BadKey(m) => write!(f, "unlocked payload is not a 32-byte key: {m}"),
        }
    }
}

impl std::error::Error for GrantError {}

fn decode_key_hex(key_hex: &str) -> Result<[u8; 32], GrantError> {
    let raw = hex::decode(key_hex.trim()).map_err(|_| GrantError::InvalidKeyHex)?;
    raw.try_into().map_err(|_| GrantError::InvalidKeyHex)
}

/// ID ссылки: SHA-256(домен ‖ link secret). В политику/грант попадает только
/// ID, сам секрет остаётся в ссылке (`#fragment`) и не уходит в сеть/логи.
pub fn link_id(link_secret_hex: &str) -> Result<String, GrantError> {
    let raw = hex::decode(link_secret_hex.trim()).map_err(|_| GrantError::InvalidKeyHex)?;
    if raw.len() != 32 {
        return Err(GrantError::InvalidKeyHex);
    }
    let mut hasher = Sha256::new();
    hasher.update(LINK_ID_DOMAIN);
    hasher.update(raw);
    Ok(hex::encode(hasher.finalize()))
}

/// Свежий 32-байтный секрет ссылки (hex). Хранится владельцем; в URL — только
/// как fragment, чтобы не попасть в Referer/логи сервера.
pub fn generate_link_secret() -> String {
    let mut secret = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut secret);
    hex::encode(secret)
}

/// Свежий 32-байтный ключ файла/рендишена (hex) — владелец/транскодер.
pub fn generate_file_key_hex() -> String {
    let mut key = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut key);
    hex::encode(key)
}

/// Argon2id(password, salt) → 32-байтный ключ. Параметры фиксированы
/// протоколом (19 MiB, 2 прохода, 1 поток), соль — 16 байт.
fn password_kdf(password: &str, salt: &[u8]) -> Result<[u8; 32], GrantError> {
    if password.is_empty() {
        return Err(GrantError::WrongPassword);
    }
    let params = Params::new(19 * 1024, 2, 1, Some(32))
        .map_err(|e| GrantError::Crypto(e.to_string()))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; 32];
    argon
        .hash_password_into(password.as_bytes(), salt, &mut out)
        .map_err(|e| GrantError::Crypto(e.to_string()))?;
    Ok(out)
}

fn nonce_aad(
    domain: &[u8],
    video_id: &str,
    policy_hash: &str,
    extra: &str,
) -> Vec<u8> {
    let mut aad = Vec::with_capacity(domain.len() + video_id.len() + policy_hash.len() + extra.len() + 2);
    aad.extend_from_slice(domain);
    aad.extend_from_slice(video_id.as_bytes());
    aad.push(0);
    aad.extend_from_slice(policy_hash.as_bytes());
    aad.push(0);
    aad.extend_from_slice(extra.as_bytes());
    aad
}

fn encrypt_key_with(
    key: &[u8; 32],
    wrapping_key: &[u8; 32],
    nonce: &[u8; PASSWORD_NONCE_LEN],
    aad: &[u8],
) -> Result<Vec<u8>, GrantError> {
    let cipher = XChaCha20Poly1305::new_from_slice(wrapping_key)
        .map_err(|e| GrantError::Crypto(e.to_string()))?;
    cipher
        .encrypt(XNonce::from_slice(nonce), Payload { msg: key, aad })
        .map_err(|e| GrantError::Crypto(e.to_string()))
}

fn decrypt_key_with(
    ciphertext: &[u8],
    wrapping_key: &[u8; 32],
    nonce: &[u8; PASSWORD_NONCE_LEN],
    aad: &[u8],
) -> Result<[u8; 32], GrantError> {
    let cipher = XChaCha20Poly1305::new_from_slice(wrapping_key)
        .map_err(|e| GrantError::Crypto(e.to_string()))?;
    let plain = cipher
        .decrypt(XNonce::from_slice(nonce), Payload { msg: ciphertext, aad })
        .map_err(|_| GrantError::Crypto("authentication failed".into()))?;
    plain
        .try_into()
        .map_err(|_| GrantError::Crypto("decrypted key must be 32 bytes".into()))
}

/// Обернуть ключ для получателя через тот же PQ-hybrid конверт, что у Vault.
pub fn wrap_key_pq(
    key_hex: &str,
    sender: &SenderKeyMaterial,
    recipient: &RecipientKeyMaterial,
    video_id: &str,
    policy_hash: &str,
) -> Result<KeyWrap, GrantError> {
    let key = decode_key_hex(key_hex)?;
    if !recipient.can_seal() {
        return Err(GrantError::RecipientNotReady);
    }
    // Ключ заворачивается как hex-строка; AAD конверта не передаём — конверт
    // уже аутентифицирован PQ-hybrid примитивом, а привязка гранта к
    // video_id/policy_hash проверяется подписью самого гранта.
    let _ = (video_id, policy_hash);
    // `seal_payload` — адресный конверт произвольного JSON-совместимого
    // текста; ключ кладём JSON-строкой (hex), чтобы `open_payload` вернул её
    // как строку, а не пытался разобрать hex как число.
    let payload = serde_json::to_string(&hex::encode(key))
        .map_err(|e| GrantError::Crypto(e.to_string()))?;
    let envelope = seal_payload(&payload, sender, recipient)
        .map_err(|e| GrantError::Crypto(e.to_string()))?;
    Ok(KeyWrap::PqHybrid { envelope })
}

/// Развернуть PQ-hybrid грант получателем.
pub fn unwrap_key_pq(
    wrap: &KeyWrap,
    recipient_x25519_private_hex: &str,
    recipient_pq_seed_hex: &str,
) -> Result<[u8; 32], GrantError> {
    let KeyWrap::PqHybrid { envelope } = wrap else {
        return Err(GrantError::BadKeyMaterial("not a PQ-hybrid wrap"));
    };
    let plain = open_payload(
        envelope,
        recipient_x25519_private_hex,
        &envelope.from_x25519,
        recipient_pq_seed_hex,
    )
    .map_err(|e| GrantError::Crypto(e.to_string()))?;
    decode_key_hex(plain.trim()).map_err(|_| GrantError::InvalidKeyHex)
}

/// Обернуть ключ паролем. В грант попадают только соль/нонс/шифротекст;
/// сам пароль и производный ключ не сериализуются.
pub fn wrap_key_password(
    key_hex: &str,
    password: &str,
    video_id: &str,
    policy_hash: &str,
) -> Result<KeyWrap, GrantError> {
    let key = decode_key_hex(key_hex)?;
    let mut salt = [0u8; PASSWORD_SALT_LEN];
    let mut nonce = [0u8; PASSWORD_NONCE_LEN];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let wrapping_key = password_kdf(password, &salt)?;
    let aad = nonce_aad(PASSWORD_AAD_DOMAIN, video_id, policy_hash, "password");
    let ciphertext = encrypt_key_with(&key, &wrapping_key, &nonce, &aad)?;
    Ok(KeyWrap::Password {
        salt_hex: hex::encode(salt),
        nonce_hex: hex::encode(nonce),
        ciphertext_hex: hex::encode(ciphertext),
    })
}

/// Развернуть ключ паролем. Неверный пароль/подмена video_id/policy_hash дают
/// ошибку аутентификации, а не мусорный ключ.
pub fn unwrap_key_password(
    wrap: &KeyWrap,
    password: &str,
    video_id: &str,
    policy_hash: &str,
) -> Result<[u8; 32], GrantError> {
    let KeyWrap::Password {
        salt_hex,
        nonce_hex,
        ciphertext_hex,
    } = wrap
    else {
        return Err(GrantError::BadKeyMaterial("not a password wrap"));
    };
    let salt = hex::decode(salt_hex).map_err(|_| GrantError::WrongPassword)?;
    let nonce_raw = hex::decode(nonce_hex).map_err(|_| GrantError::WrongPassword)?;
    let nonce: [u8; PASSWORD_NONCE_LEN] = nonce_raw
        .try_into()
        .map_err(|_| GrantError::WrongPassword)?;
    let ciphertext = hex::decode(ciphertext_hex).map_err(|_| GrantError::WrongPassword)?;
    let wrapping_key = password_kdf(password, &salt).map_err(|_| GrantError::WrongPassword)?;
    let aad = nonce_aad(PASSWORD_AAD_DOMAIN, video_id, policy_hash, "password");
    decrypt_key_with(&ciphertext, &wrapping_key, &nonce, &aad)
        .map_err(|_| GrantError::WrongPassword)
}

/// HKDF(link secret) → ключ обёртки; INFO связывает с video_id/policy_hash.
fn link_wrapping_key(
    link_secret_hex: &str,
    video_id: &str,
    policy_hash: &str,
) -> Result<[u8; 32], GrantError> {
    let secret = hex::decode(link_secret_hex.trim()).map_err(|_| GrantError::WrongLinkSecret)?;
    if secret.len() != 32 {
        return Err(GrantError::WrongLinkSecret);
    }
    let mut salt_hasher = Sha256::new();
    salt_hasher.update(LINK_ID_DOMAIN);
    salt_hasher.update(video_id.as_bytes());
    salt_hasher.update(b"\0");
    salt_hasher.update(policy_hash.as_bytes());
    let salt = salt_hasher.finalize();
    let hk = Hkdf::<Sha256>::new(Some(&salt), &secret);
    let mut out = [0u8; 32];
    hk.expand(LINK_KEY_INFO, &mut out)
        .map_err(|e| GrantError::Crypto(e.to_string()))?;
    Ok(out)
}

/// Обернуть ключ unlisted-ссылкой. В грант попадает `link_id`, не секрет.
pub fn wrap_key_link(
    key_hex: &str,
    link_secret_hex: &str,
    video_id: &str,
    policy_hash: &str,
) -> Result<KeyWrap, GrantError> {
    let key = decode_key_hex(key_hex)?;
    let id = link_id(link_secret_hex)?;
    let mut nonce = [0u8; PASSWORD_NONCE_LEN];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let wrapping_key = link_wrapping_key(link_secret_hex, video_id, policy_hash)?;
    let aad = nonce_aad(LINK_AAD_DOMAIN, video_id, policy_hash, &id);
    let ciphertext = encrypt_key_with(&key, &wrapping_key, &nonce, &aad)?;
    Ok(KeyWrap::LinkHkdf {
        link_id: id,
        nonce_hex: hex::encode(nonce),
        ciphertext_hex: hex::encode(ciphertext),
    })
}

/// Развернуть ключ unlisted-ссылкой; проверяет, что link secret даёт тот же
/// link_id, и расшифровывает.
pub fn unwrap_key_link(
    wrap: &KeyWrap,
    link_secret_hex: &str,
    video_id: &str,
    policy_hash: &str,
) -> Result<[u8; 32], GrantError> {
    let KeyWrap::LinkHkdf {
        link_id: expected_id,
        nonce_hex,
        ciphertext_hex,
    } = wrap
    else {
        return Err(GrantError::BadKeyMaterial("not a link wrap"));
    };
    let actual_id = link_id(link_secret_hex).map_err(|_| GrantError::WrongLinkSecret)?;
    if &actual_id != expected_id {
        return Err(GrantError::WrongLinkSecret);
    }
    let nonce_raw = hex::decode(nonce_hex).map_err(|_| GrantError::WrongLinkSecret)?;
    let nonce: [u8; PASSWORD_NONCE_LEN] = nonce_raw
        .try_into()
        .map_err(|_| GrantError::WrongLinkSecret)?;
    let ciphertext = hex::decode(ciphertext_hex).map_err(|_| GrantError::WrongLinkSecret)?;
    let wrapping_key = link_wrapping_key(link_secret_hex, video_id, policy_hash)
        .map_err(|_| GrantError::WrongLinkSecret)?;
    let aad = nonce_aad(LINK_AAD_DOMAIN, video_id, policy_hash, &actual_id);
    decrypt_key_with(&ciphertext, &wrapping_key, &nonce, &aad)
        .map_err(|_| GrantError::WrongLinkSecret)
}

/// Публичный ключ в открытом виде (только для политики `public`).
pub fn wrap_key_public(key_hex: &str) -> Result<KeyWrap, GrantError> {
    let key = decode_key_hex(key_hex)?;
    Ok(KeyWrap::Public {
        key_hex: hex::encode(key),
    })
}

/// Развернуть публичный ключ.
pub fn unwrap_key_public(wrap: &KeyWrap) -> Result<[u8; 32], GrantError> {
    let KeyWrap::Public { key_hex } = wrap else {
        return Err(GrantError::BadKeyMaterial("not a public wrap"));
    };
    decode_key_hex(key_hex)
}

impl VideoGrantV1 {
    pub fn validate(&self) -> Result<(), GrantError> {
        if self.v != GRANT_VERSION {
            return Err(GrantError::InvalidVersion(self.v));
        }
        if self.kind != GRANT_KIND {
            return Err(GrantError::InvalidKind(self.kind.clone()));
        }
        if self.grant_id.trim().is_empty() {
            return Err(GrantError::EmptyGrantId);
        }
        if self.video_id.trim().is_empty() {
            return Err(GrantError::EmptyVideoId);
        }
        if self.policy_hash.trim().is_empty() {
            return Err(GrantError::EmptyPolicyHash);
        }
        match self.subject_kind {
            GrantSubjectKind::Fingerprint | GrantSubjectKind::Link | GrantSubjectKind::Entitlement => {
                if self.subject.trim().is_empty() {
                    return Err(GrantError::EmptySubject);
                }
            }
            GrantSubjectKind::Public | GrantSubjectKind::Password => {}
        }
        if self.issuer.pub_key.trim().is_empty() {
            return Err(GrantError::EmptyPublicKey);
        }
        if self.issued_at == 0 {
            return Err(GrantError::ZeroIssuedAt);
        }
        if let Some(expires) = self.expires_at {
            if expires <= self.issued_at {
                return Err(GrantError::ExpiresNotAfterIssued);
            }
        }
        if matches!(self.key_wrap, KeyWrap::Public { .. }) && self.subject_kind != GrantSubjectKind::Public {
            return Err(GrantError::BadKeyMaterial(
                "public key wrap requires public subject kind",
            ));
        }
        Ok(())
    }
}

/// Подписать грант ключом владельца.
pub fn sign_grant(seed_hex: &str, grant: &VideoGrantV1) -> Result<SignedGrant, GrantError> {
    grant.validate()?;
    let sig = signing::sign_with_domain(GRANT_SIGN_DOMAIN, seed_hex, grant)
        .map_err(GrantError::Sign)?;
    Ok(SignedGrant {
        grant: grant.clone(),
        sig,
    })
}

/// Собрать и подписать грант из seed владельца.
#[allow(clippy::too_many_arguments)]
pub fn compose_grant(
    seed_hex: &str,
    grant_id: impl Into<String>,
    video_id: impl Into<String>,
    policy_hash: impl Into<String>,
    subject_kind: GrantSubjectKind,
    subject: impl Into<String>,
    capabilities: VideoCapabilities,
    issued_at: u64,
    expires_at: Option<u64>,
    key_wrap: KeyWrap,
) -> Result<SignedGrant, GrantError> {
    let pub_key = signing::public_key_hex(seed_hex).map_err(GrantError::BadAuthor)?;
    let issuer = Author::from_public_key_hex(&pub_key).map_err(GrantError::BadAuthor)?;
    let grant = VideoGrantV1 {
        v: GRANT_VERSION,
        kind: GRANT_KIND.to_string(),
        issuer,
        grant_id: grant_id.into(),
        video_id: video_id.into(),
        policy_hash: policy_hash.into(),
        subject_kind,
        subject: subject.into(),
        capabilities,
        issued_at,
        expires_at,
        key_wrap,
    };
    sign_grant(seed_hex, &grant)
}

/// Проверка формы и подписи (домен гранта, ключ владельца).
pub fn verify_grant(signed: &SignedGrant) -> bool {
    signed.grant.validate().is_ok()
        && signing::verify_with_domain(
            GRANT_SIGN_DOMAIN,
            &signed.grant,
            &signed.grant.issuer,
            &signed.sig,
        )
}

/// Проверка, что грант относится к этому видео/политике, подписан и не истёк.
/// Это связка `video-manifest`/`video-policy`/`video-grant` без раскрытия ключа.
pub fn check_grant(
    signed: &SignedGrant,
    video_id: &str,
    policy_hash: &str,
    now: u64,
) -> Result<(), GrantError> {
    if !verify_grant(signed) {
        return Err(GrantError::InvalidSignature);
    }
    if signed.grant.video_id != video_id {
        return Err(GrantError::WrongVideo);
    }
    if signed.grant.policy_hash != policy_hash {
        return Err(GrantError::WrongPolicyHash);
    }
    if let Some(expires) = signed.grant.expires_at {
        if now >= expires {
            return Err(GrantError::Expired);
        }
    }
    Ok(())
}

/// Развернуть ключ гранта выбранным способом (по типу `key_wrap`).
pub fn unlock_grant_key(
    signed: &SignedGrant,
    video_id: &str,
    policy_hash: &str,
    now: u64,
    password: Option<&str>,
    link_secret_hex: Option<&str>,
    recipient_x25519_private_hex: Option<&str>,
    recipient_pq_seed_hex: Option<&str>,
) -> Result<[u8; 32], GrantError> {
    check_grant(signed, video_id, policy_hash, now)?;
    match &signed.grant.key_wrap {
        KeyWrap::Public { .. } => unwrap_key_public(&signed.grant.key_wrap),
        KeyWrap::PqHybrid { .. } => {
            let (x, pq) = match (recipient_x25519_private_hex, recipient_pq_seed_hex) {
                (Some(x), Some(pq)) => (x, pq),
                _ => return Err(GrantError::BadKeyMaterial("recipient keys are required")),
            };
            unwrap_key_pq(&signed.grant.key_wrap, x, pq)
        }
        KeyWrap::Password { .. } => {
            let p = password.ok_or(GrantError::WrongPassword)?;
            unwrap_key_password(&signed.grant.key_wrap, p, video_id, policy_hash)
        }
        KeyWrap::LinkHkdf { .. } => {
            let s = link_secret_hex.ok_or(GrantError::WrongLinkSecret)?;
            unwrap_key_link(&signed.grant.key_wrap, s, video_id, policy_hash)
        }
    }
}
