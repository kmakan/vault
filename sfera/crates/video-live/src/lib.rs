//! Vault Sfera — эфиры (live streaming): подписанные манифесты, гранты,
//! ключи эпох, контейнер сегмента `VAULTLIVE1` и автомат состояния.
//!
//! План и границы: `docs/design/video-streaming.md` (Phase L1).
//!
//! Крейт **чистый**: без сети, ФС и UI. Он намеренно НЕ зависит от VOD-крейтов
//! (`video-policy`, `video-manifest`, `video-grant`, `video-store`, ...) и от
//! комнат: у эфира свои домены подписи и свои типы. Из общих контрактов
//! используются только `social-model` (подпись/канонизация) и
//! `social-delivery` (PQ-hybrid конверт для адресных грантов) — без правок их
//! логики. Так правка VOD-фичи не ломает эфир, а правка эфира не трогает VOD.

use aead::{Aead, KeyInit, Payload};
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{ChaCha20Poly1305, Nonce as ChaChaNonce, XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use social_delivery::{
    open_payload, seal_payload, RecipientKeyMaterial, SealedEnvelope, SenderKeyMaterial,
};
use social_model::post as signing;
use social_model::Author;

pub const LIVE_VERSION: u8 = 1;
pub const MANIFEST_KIND: &str = "vault_video_live_manifest";
pub const GRANT_KIND: &str = "vault_video_live_grant";

/// Домены подписи/вывода ключей эфира. Отдельные от VOD (`vault-video-*`),
/// чтобы подпись манифеста/гранта эфира нельзя было переиспользовать как
/// подпись VOD-документа и наоборот.
pub const MANIFEST_SIGN_DOMAIN: &[u8] = b"vault-video-live:v1\0";
pub const MANIFEST_ID_DOMAIN: &[u8] = b"vault-video-live-id:v1\0";
pub const GRANT_SIGN_DOMAIN: &[u8] = b"vault-video-live-grant:v1\0";
pub const SEGMENT_AAD_DOMAIN: &[u8] = b"vault-video-live-seg:v1\0";
pub const KEY_INFO: &[u8] = b"vault-video-live-key:v1";
pub const LINK_ID_DOMAIN: &[u8] = b"vault-video-live-link-id:v1\0";
pub const LINK_KEY_INFO: &[u8] = b"vault-video-live-link-key:v1";
pub const LINK_AAD_DOMAIN: &[u8] = b"vault-video-live-link:v1\0";
pub const PASSWORD_AAD_DOMAIN: &[u8] = b"vault-video-live-password:v1\0";

pub const SEGMENT_MAGIC: &[u8; 10] = b"VAULTLIVE1";
pub const SEGMENT_VERSION: u8 = 1;
pub const ROOT_KEY_LEN: usize = 32;
pub const SEGMENT_NONCE_LEN: usize = 12;
pub const PASSWORD_SALT_LEN: usize = 16;
pub const PASSWORD_NONCE_LEN: usize = 24;

pub const DEFAULT_SEGMENT_MS: u32 = 2_000;
pub const DEFAULT_EPOCH_SEGMENTS: u32 = 10;
pub const MIN_SEGMENT_MS: u32 = 500;
pub const MAX_SEGMENT_MS: u32 = 10_000;
pub const MAX_EPOCH_SEGMENTS: u32 = 1_000;
pub const MAX_DVR_SECONDS: u32 = 3_600;
pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_RENDITIONS: usize = 4;
/// Лимит одного шифрованного сегмента (как на релее).
pub const MAX_SEGMENT_BYTES: usize = 8 * 1024 * 1024;
/// Разрешённые имена рендишенов эфира (MVP: источник и 480p).
pub const LIVE_RENDITIONS: [&str; 2] = ["src", "480p"];

/// Лимиты тарифа для эфира (план §7): бесплатный DVR-хвост и квоты релея.
pub const FREE_DVR_SECONDS: u32 = 120;
pub const FREE_RELAY_QUOTA_BYTES: u64 = 256 * 1024 * 1024;
pub const PRO_RELAY_QUOTA_BYTES: u64 = 2 * 1024 * 1024 * 1024;

pub const REPORT_VERSION: u8 = 1;
pub const REPORT_KIND: &str = "vault_video_live_report";
pub const REPORT_SIGN_DOMAIN: &[u8] = b"vault-video-live-report:v1\0";

pub const REPLICA_VERSION: u8 = 1;
pub const REPLICA_KIND: &str = "vault_video_live_replica";
pub const REPLICA_SIGN_DOMAIN: &[u8] = b"vault-video-live-replica:v1\0";
/// Потолок разрешения реплики (2 ГиБ) — больше одного живого эфира не кешируем.
pub const MAX_REPLICA_BYTES: u64 = 2 * 1024 * 1024 * 1024;

// ─────────────────────────── ошибки ───────────────────────────

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveError {
    InvalidVersion(u8),
    InvalidKind(String),
    EmptyTitle,
    TitleTooLong,
    BadSegmentMs(u32),
    BadEpochSegments(u32),
    BadDvrSeconds(u32),
    BadRenditions(String),
    BadCodec(String),
    BadResolution(u32, u32),
    BadBitrate(u32),
    EmptyRelayStore,
    BadPrevHash,
    BadPolicy(String),
    EmptyGrantId,
    EmptyLiveId,
    EmptySubject,
    EmptyIssuedAt,
    ExpiresNotAfterIssued,
    BadAuthor(String),
    Sign(String),
    InvalidKeyHex,
    BadKeyGen,
    Crypto(String),
    WrongRootKey,
    WrongLinkSecret,
    WrongPassword,
    RecipientNotReady,
    SubjectWrapMismatch,
    SegmentTooLarge,
    SegmentTooShort,
    SegmentMagic,
    SegmentVersion(u8),
    SegmentAuth,
    SeqOutOfOrder,
    SeqNotMatching,
    EpochNotMatching,
    BadSessionState,
    BadTime,
}

impl std::fmt::Display for LiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidVersion(v) => write!(f, "unsupported live document version: {v}"),
            Self::InvalidKind(k) => write!(f, "unsupported live document kind: {k}"),
            Self::EmptyTitle => f.write_str("title must not be empty"),
            Self::TitleTooLong => write!(f, "title longer than {MAX_TITLE_CHARS} chars"),
            Self::BadSegmentMs(v) => write!(f, "segment_ms {v} out of range"),
            Self::BadEpochSegments(v) => write!(f, "epoch_segments {v} out of range"),
            Self::BadDvrSeconds(v) => write!(f, "dvr_seconds {v} out of range"),
            Self::BadRenditions(m) => write!(f, "bad renditions: {m}"),
            Self::BadCodec(c) => write!(f, "unsupported codec: {c}"),
            Self::BadResolution(w, h) => write!(f, "bad resolution {w}x{h}"),
            Self::BadBitrate(b) => write!(f, "bad bitrate {b}"),
            Self::EmptyRelayStore => f.write_str("relay_store_id must not be empty"),
            Self::BadPrevHash => f.write_str("prev_manifest_hash must be 64 hex chars"),
            Self::BadPolicy(m) => write!(f, "bad policy: {m}"),
            Self::EmptyGrantId => f.write_str("grant_id must not be empty"),
            Self::EmptyLiveId => f.write_str("live_id must not be empty"),
            Self::EmptySubject => f.write_str("subject must not be empty for this grant kind"),
            Self::EmptyIssuedAt => f.write_str("issued_at must be > 0"),
            Self::ExpiresNotAfterIssued => f.write_str("expires_at must be after issued_at"),
            Self::BadAuthor(m) => write!(f, "bad author key: {m}"),
            Self::Sign(m) => write!(f, "sign failed: {m}"),
            Self::InvalidKeyHex => f.write_str("key must be 32 bytes hex"),
            Self::BadKeyGen => f.write_str("key_gen must be > 0"),
            Self::Crypto(m) => write!(f, "crypto failed: {m}"),
            Self::WrongRootKey => f.write_str("wrapped key is not a 32-byte root key"),
            Self::WrongLinkSecret => f.write_str("wrong link secret or corrupted key wrap"),
            Self::WrongPassword => f.write_str("wrong password or corrupted key wrap"),
            Self::RecipientNotReady => f.write_str("recipient has no X25519/PQ public keys"),
            Self::SubjectWrapMismatch => f.write_str("grant subject kind does not match key wrap"),
            Self::SegmentTooLarge => f.write_str("segment exceeds max size"),
            Self::SegmentTooShort => f.write_str("segment is shorter than header"),
            Self::SegmentMagic => f.write_str("not a VAULTLIVE1 segment"),
            Self::SegmentVersion(v) => write!(f, "unsupported segment version: {v}"),
            Self::SegmentAuth => f.write_str("segment authentication failed"),
            Self::SeqOutOfOrder => f.write_str("segment seq is not monotonic"),
            Self::SeqNotMatching => f.write_str("segment seq does not match expected"),
            Self::EpochNotMatching => f.write_str("segment epoch does not match seq"),
            Self::BadSessionState => f.write_str("operation is not allowed in current live state"),
            Self::BadTime => f.write_str("timestamp is invalid for this transition"),
        }
    }
}

impl std::error::Error for LiveError {}

// ─────────────────────────── права ───────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveVisibility {
    Public,
    UnlistedLink,
    Password,
    Contacts,
    Selected,
    Subscribers,
    Entitlement,
    Private,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveConstraints {
    /// Дополнительный пароль поверх любой видимости.
    #[serde(default)]
    pub password: bool,
    /// Дополнительный платный барьер (entitlement).
    #[serde(default)]
    pub paid: bool,
    /// После этого момента эфир закрыт для всех, кроме владельца.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LivePolicy {
    pub visibility: LiveVisibility,
    #[serde(default)]
    pub constraints: LiveConstraints,
    /// Окно DVR в секундах; 0 — только live edge.
    #[serde(default)]
    pub dvr_seconds: u32,
    /// Для `Selected`: fingerprint'ы выбранных зрителей.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selected: Vec<String>,
    /// Для `Subscribers`: id канала, подписчики которого допущены.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscribers_channel: Option<String>,
}

impl LivePolicy {
    pub fn validate(&self) -> Result<(), LiveError> {
        if self.dvr_seconds > MAX_DVR_SECONDS {
            return Err(LiveError::BadDvrSeconds(self.dvr_seconds));
        }
        if let Some(exp) = self.constraints.expires_at {
            if exp == 0 {
                return Err(LiveError::BadPolicy("expires_at must be > 0".into()));
            }
        }
        match self.visibility {
            LiveVisibility::Password => {
                if !self.constraints.password {
                    return Err(LiveError::BadPolicy(
                        "password visibility requires constraints.password".into(),
                    ));
                }
            }
            LiveVisibility::Entitlement => {
                if !self.constraints.paid {
                    return Err(LiveError::BadPolicy(
                        "entitlement visibility requires constraints.paid".into(),
                    ));
                }
            }
            LiveVisibility::Selected => {
                if self.selected.is_empty() {
                    return Err(LiveError::BadPolicy(
                        "selected visibility requires selected fingerprints".into(),
                    ));
                }
                if self.selected.iter().any(|s| s.trim().is_empty()) {
                    return Err(LiveError::BadPolicy(
                        "selected fingerprints must not be empty".into(),
                    ));
                }
            }
            LiveVisibility::Subscribers => {
                if self
                    .subscribers_channel
                    .as_deref()
                    .map(|c| c.trim().is_empty())
                    .unwrap_or(true)
                {
                    return Err(LiveError::BadPolicy(
                        "subscribers visibility requires subscribers_channel".into(),
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// Контекст зрителя для чистой проверки прав. Флаги вычисляет вызывающая
/// сторона (FFI) по контактам/подпискам/квитанциям; здесь только правило.
#[derive(Clone, Debug, Default)]
pub struct ViewerContext {
    pub viewer_fp: Option<String>,
    pub is_owner: bool,
    pub is_contact: bool,
    pub subscribed_channels: Vec<String>,
    pub has_entitlement: bool,
    pub has_link: bool,
    pub password_ok: bool,
    pub blocked: bool,
    pub now: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveAccess {
    /// Доступно ли окно DVR (перемотка назад в пределах dvr_seconds).
    pub dvr: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveDeny {
    Blocked,
    Expired,
    PaymentRequired,
    LinkRequired,
    PasswordRequired,
    ContactsOnly,
    SelectedOnly,
    SubscribersOnly,
    EntitlementRequired,
    Private,
}

/// Чистое решение о доступе к эфиру (без I/O). Блокировка сильнее любой
/// видимости; владелец видит свой эфир всегда; `expires_at`/платный/пароль
/// барьеры действуют поверх видимости.
pub fn evaluate(policy: &LivePolicy, ctx: &ViewerContext) -> Result<LiveAccess, LiveDeny> {
    if ctx.blocked {
        return Err(LiveDeny::Blocked);
    }
    if ctx.is_owner {
        return Ok(LiveAccess {
            dvr: policy.dvr_seconds > 0,
        });
    }
    if let Some(exp) = policy.constraints.expires_at {
        if ctx.now >= exp {
            return Err(LiveDeny::Expired);
        }
    }
    if policy.constraints.paid && !ctx.has_entitlement {
        return Err(LiveDeny::PaymentRequired);
    }
    if policy.constraints.password && !ctx.password_ok {
        return Err(LiveDeny::PasswordRequired);
    }
    let ok = match policy.visibility {
        LiveVisibility::Public => true,
        LiveVisibility::UnlistedLink => ctx.has_link,
        LiveVisibility::Password => ctx.password_ok,
        LiveVisibility::Contacts => ctx.is_contact,
        LiveVisibility::Selected => ctx
            .viewer_fp
            .as_deref()
            .map(str::trim)
            .filter(|fp| !fp.is_empty())
            .map(|fp| {
                policy
                    .selected
                    .iter()
                    .any(|s| s.trim().eq_ignore_ascii_case(fp))
            })
            .unwrap_or(false),
        LiveVisibility::Subscribers => policy
            .subscribers_channel
            .as_deref()
            .map(str::trim)
            .filter(|ch| !ch.is_empty())
            .map(|ch| ctx.subscribed_channels.iter().any(|c| c.trim() == ch))
            .unwrap_or(false),
        LiveVisibility::Entitlement => ctx.has_entitlement,
        LiveVisibility::Private => false,
    };
    if ok {
        Ok(LiveAccess {
            dvr: policy.dvr_seconds > 0,
        })
    } else {
        Err(match policy.visibility {
            LiveVisibility::Public => LiveDeny::Private,
            LiveVisibility::UnlistedLink => LiveDeny::LinkRequired,
            LiveVisibility::Password => LiveDeny::PasswordRequired,
            LiveVisibility::Contacts => LiveDeny::ContactsOnly,
            LiveVisibility::Selected => LiveDeny::SelectedOnly,
            LiveVisibility::Subscribers => LiveDeny::SubscribersOnly,
            LiveVisibility::Entitlement => LiveDeny::EntitlementRequired,
            LiveVisibility::Private => LiveDeny::Private,
        })
    }
}

// ─────────────────────────── манифест эфира ───────────────────────────

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveRendition {
    /// `src` или `480p` (см. `LIVE_RENDITIONS`).
    pub name: String,
    /// Кодек в форме `avc1.42E01F+mp4a.40.2` (видео+аудио).
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub bitrate_bps: u32,
}

impl LiveRendition {
    pub fn validate(&self) -> Result<(), LiveError> {
        if !LIVE_RENDITIONS.contains(&self.name.as_str()) {
            return Err(LiveError::BadRenditions(format!(
                "rendition name {} is not allowed",
                self.name
            )));
        }
        if self.codec.trim().is_empty() {
            return Err(LiveError::BadCodec(self.codec.clone()));
        }
        let codec_ok = self.codec.starts_with("avc1.")
            || self.codec.starts_with("vp09.")
            || self.codec.starts_with("vp8")
            || self.codec.starts_with("mp4a.");
        if !codec_ok {
            return Err(LiveError::BadCodec(self.codec.clone()));
        }
        if self.width == 0 || self.height == 0 || self.width % 2 != 0 || self.height % 2 != 0 {
            return Err(LiveError::BadResolution(self.width, self.height));
        }
        if self.bitrate_bps == 0 || self.bitrate_bps > 20_000_000 {
            return Err(LiveError::BadBitrate(self.bitrate_bps));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveManifestV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub issuer: Author,
    pub ts: u64,
    pub title: String,
    pub segment_ms: u32,
    pub epoch_segments: u32,
    pub policy: LivePolicy,
    pub renditions: Vec<LiveRendition>,
    /// Вести ли локальную запись для последующей публикации в VOD.
    #[serde(default)]
    pub recording: bool,
    /// Хеш предыдущего манифеста эфира (если меняли заголовок до старта).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_manifest_hash: Option<String>,
    /// Идентификатор хранилища/кеша на релее (`relay`).
    pub relay_store_id: String,
}

impl LiveManifestV1 {
    pub fn validate(&self) -> Result<(), LiveError> {
        if self.v != LIVE_VERSION {
            return Err(LiveError::InvalidVersion(self.v));
        }
        if self.kind != MANIFEST_KIND {
            return Err(LiveError::InvalidKind(self.kind.clone()));
        }
        if self.ts == 0 {
            return Err(LiveError::BadTime);
        }
        if self.title.trim().is_empty() {
            return Err(LiveError::EmptyTitle);
        }
        if self.title.chars().count() > MAX_TITLE_CHARS {
            return Err(LiveError::TitleTooLong);
        }
        if self.segment_ms < MIN_SEGMENT_MS || self.segment_ms > MAX_SEGMENT_MS {
            return Err(LiveError::BadSegmentMs(self.segment_ms));
        }
        if self.epoch_segments == 0 || self.epoch_segments > MAX_EPOCH_SEGMENTS {
            return Err(LiveError::BadEpochSegments(self.epoch_segments));
        }
        self.policy.validate()?;
        if self.renditions.is_empty() || self.renditions.len() > MAX_RENDITIONS {
            return Err(LiveError::BadRenditions("expected 1..=4 renditions".into()));
        }
        let mut seen: Vec<&str> = Vec::new();
        for r in &self.renditions {
            r.validate()?;
            if seen.contains(&r.name.as_str()) {
                return Err(LiveError::BadRenditions(format!(
                    "duplicate rendition {}",
                    r.name
                )));
            }
            seen.push(&r.name);
        }
        if self.relay_store_id.trim().is_empty() {
            return Err(LiveError::EmptyRelayStore);
        }
        if let Some(prev) = &self.prev_manifest_hash {
            if prev.len() != 64 || !prev.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(LiveError::BadPrevHash);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedLiveManifest {
    pub manifest: LiveManifestV1,
    pub sig: String,
}

fn canonical<T: Serialize>(value: &T) -> Result<Vec<u8>, LiveError> {
    social_model::canonical::canonical_bytes(value).map_err(LiveError::Crypto)
}

/// Канонический JSON манифеста эфира (JCS) — то, что подписывается и хешируется.
pub fn canonical_manifest(manifest: &LiveManifestV1) -> Result<Vec<u8>, LiveError> {
    canonical(manifest)
}

/// `live_id` = SHA-256(домен ‖ канонический манифест). Любое поле меняет id.
pub fn live_id(manifest: &LiveManifestV1) -> Result<String, LiveError> {
    let bytes = canonical_manifest(manifest)?;
    let mut h = Sha256::new();
    h.update(MANIFEST_ID_DOMAIN);
    h.update(bytes);
    Ok(hex::encode(h.finalize()))
}

pub fn sign_live_manifest(
    seed_hex: &str,
    manifest: &LiveManifestV1,
) -> Result<SignedLiveManifest, LiveError> {
    manifest.validate()?;
    let sig = signing::sign_with_domain(MANIFEST_SIGN_DOMAIN, seed_hex, manifest)
        .map_err(LiveError::Sign)?;
    Ok(SignedLiveManifest {
        manifest: manifest.clone(),
        sig,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn compose_manifest(
    seed_hex: &str,
    ts: u64,
    title: impl Into<String>,
    segment_ms: u32,
    epoch_segments: u32,
    policy: LivePolicy,
    renditions: Vec<LiveRendition>,
    recording: bool,
    relay_store_id: impl Into<String>,
) -> Result<SignedLiveManifest, LiveError> {
    let pub_key = signing::public_key_hex(seed_hex).map_err(LiveError::BadAuthor)?;
    let issuer = Author::from_public_key_hex(&pub_key).map_err(LiveError::BadAuthor)?;
    let manifest = LiveManifestV1 {
        v: LIVE_VERSION,
        kind: MANIFEST_KIND.to_string(),
        issuer,
        ts,
        title: title.into(),
        segment_ms,
        epoch_segments,
        policy,
        renditions,
        recording,
        prev_manifest_hash: None,
        relay_store_id: relay_store_id.into(),
    };
    sign_live_manifest(seed_hex, &manifest)
}

/// Проверка формы и подписи манифеста. Чужой домен/ключ и правка любого поля
/// ломают подпись.
pub fn verify_manifest(signed: &SignedLiveManifest) -> bool {
    signed.manifest.validate().is_ok()
        && signing::verify_with_domain(
            MANIFEST_SIGN_DOMAIN,
            &signed.manifest,
            &signed.manifest.issuer,
            &signed.sig,
        )
}

// ─────────────────────────── ключи эпох ───────────────────────────

pub fn generate_root_key() -> [u8; ROOT_KEY_LEN] {
    let mut root = [0u8; ROOT_KEY_LEN];
    rand::rngs::OsRng.fill_bytes(&mut root);
    root
}

pub fn generate_root_key_hex() -> String {
    hex::encode(generate_root_key())
}

pub fn decode_root_key(key_hex: &str) -> Result<[u8; ROOT_KEY_LEN], LiveError> {
    let raw = hex::decode(key_hex.trim()).map_err(|_| LiveError::InvalidKeyHex)?;
    raw.try_into().map_err(|_| LiveError::InvalidKeyHex)
}

/// `K_e = HKDF-SHA256(root_key, salt=live_id, info=KEY_INFO ‖ epoch_be32)`.
pub fn derive_epoch_key(root_key: &[u8; ROOT_KEY_LEN], live_id: &str, epoch: u32) -> [u8; 32] {
    let hk = Hkdf::<Sha256>::new(Some(live_id.as_bytes()), root_key);
    let mut info = Vec::with_capacity(KEY_INFO.len() + 4);
    info.extend_from_slice(KEY_INFO);
    info.extend_from_slice(&epoch.to_be_bytes());
    let mut okm = [0u8; 32];
    hk.expand(&info, &mut okm)
        .expect("32 bytes is a valid HKDF-SHA256 output length");
    okm
}

/// Номер эпохи для `seq`: `seq / epoch_segments`. `epoch_segments == 0`
/// отвергается, переполнение `u32` — ошибка, а не тихое обрезание.
pub fn epoch_for_seq(seq: u64, epoch_segments: u32) -> Result<u32, LiveError> {
    if epoch_segments == 0 || epoch_segments > MAX_EPOCH_SEGMENTS {
        return Err(LiveError::BadEpochSegments(epoch_segments));
    }
    let epoch = seq / epoch_segments as u64;
    u32::try_from(epoch).map_err(|_| LiveError::BadEpochSegments(epoch_segments))
}

// ─────────────────────────── контейнер сегмента ───────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentHeader {
    pub epoch: u32,
    pub seq: u64,
    pub flags: u16,
}

const SEGMENT_HEADER_LEN: usize = 10 + 1 + 2 + 4 + 8 + SEGMENT_NONCE_LEN;

fn segment_aad(live_id: &str, epoch: u32, seq: u64) -> Vec<u8> {
    let mut aad = Vec::with_capacity(SEGMENT_AAD_DOMAIN.len() + live_id.len() + 1 + 4 + 8);
    aad.extend_from_slice(SEGMENT_AAD_DOMAIN);
    aad.extend_from_slice(live_id.as_bytes());
    aad.push(0);
    aad.extend_from_slice(&epoch.to_be_bytes());
    aad.extend_from_slice(&seq.to_be_bytes());
    aad
}

/// Зашифровать сегмент `VAULTLIVE1`:
/// `magic[10] ‖ ver u8 ‖ flags u16 ‖ epoch u32 ‖ seq u64 ‖ nonce[12] ‖ ct+tag`.
pub fn seal_segment(
    live_id: &str,
    epoch_key: &[u8; 32],
    epoch: u32,
    seq: u64,
    flags: u16,
    plaintext: &[u8],
    nonce: &[u8; SEGMENT_NONCE_LEN],
) -> Result<Vec<u8>, LiveError> {
    if live_id.trim().is_empty() {
        return Err(LiveError::EmptyLiveId);
    }
    if plaintext.len() > MAX_SEGMENT_BYTES {
        return Err(LiveError::SegmentTooLarge);
    }
    let aad = segment_aad(live_id, epoch, seq);
    let cipher = ChaCha20Poly1305::new_from_slice(epoch_key)
        .map_err(|e| LiveError::Crypto(e.to_string()))?;
    let ct = cipher
        .encrypt(
            ChaChaNonce::from_slice(nonce),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|e| LiveError::Crypto(e.to_string()))?;
    let mut out = Vec::with_capacity(SEGMENT_HEADER_LEN + ct.len());
    out.extend_from_slice(SEGMENT_MAGIC);
    out.push(SEGMENT_VERSION);
    out.extend_from_slice(&flags.to_be_bytes());
    out.extend_from_slice(&epoch.to_be_bytes());
    out.extend_from_slice(&seq.to_be_bytes());
    out.extend_from_slice(nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Свежий случайный nonce сегмента.
pub fn fresh_segment_nonce() -> [u8; SEGMENT_NONCE_LEN] {
    let mut n = [0u8; SEGMENT_NONCE_LEN];
    rand::rngs::OsRng.fill_bytes(&mut n);
    n
}

/// Разобрать заголовок без дешифровки (для проверки seq/epoch до ключа).
pub fn segment_header(container: &[u8]) -> Result<SegmentHeader, LiveError> {
    if container.len() < SEGMENT_HEADER_LEN + 16 {
        return Err(LiveError::SegmentTooShort);
    }
    if container.len() > MAX_SEGMENT_BYTES + SEGMENT_HEADER_LEN + 16 {
        return Err(LiveError::SegmentTooLarge);
    }
    if &container[..10] != SEGMENT_MAGIC {
        return Err(LiveError::SegmentMagic);
    }
    let ver = container[10];
    if ver != SEGMENT_VERSION {
        return Err(LiveError::SegmentVersion(ver));
    }
    let flags = u16::from_be_bytes([container[11], container[12]]);
    let epoch = u32::from_be_bytes([container[13], container[14], container[15], container[16]]);
    let seq = u64::from_be_bytes(container[17..25].try_into().expect("8 bytes"));
    Ok(SegmentHeader { epoch, seq, flags })
}

/// Расшифровать сегмент и проверить AAD (live_id/epoch/seq). Неверный ключ,
/// чужой эфир, подмена заголовка — `SegmentAuth`.
pub fn open_segment(
    live_id: &str,
    epoch_key: &[u8; 32],
    container: &[u8],
) -> Result<(SegmentHeader, Vec<u8>), LiveError> {
    let header = segment_header(container)?;
    let nonce = &container[25..25 + SEGMENT_NONCE_LEN];
    let ct = &container[SEGMENT_HEADER_LEN..];
    let aad = segment_aad(live_id, header.epoch, header.seq);
    let cipher = ChaCha20Poly1305::new_from_slice(epoch_key)
        .map_err(|e| LiveError::Crypto(e.to_string()))?;
    let plain = cipher
        .decrypt(
            ChaChaNonce::from_slice(nonce),
            Payload { msg: ct, aad: &aad },
        )
        .map_err(|_| LiveError::SegmentAuth)?;
    Ok((header, plain))
}

/// Строгий путь зрителя: проверить, что `seq` сегмента совпадает с ожидаемым
/// и его эпоха вычислима из `seq`, затем расшифровать ключом этой эпохи.
pub fn open_segment_at(
    root_key: &[u8; ROOT_KEY_LEN],
    live_id: &str,
    epoch_segments: u32,
    expected_seq: u64,
    container: &[u8],
) -> Result<(SegmentHeader, Vec<u8>), LiveError> {
    let header = segment_header(container)?;
    if header.seq != expected_seq {
        return Err(LiveError::SeqNotMatching);
    }
    let epoch = epoch_for_seq(expected_seq, epoch_segments)?;
    if header.epoch != epoch {
        return Err(LiveError::EpochNotMatching);
    }
    let key = derive_epoch_key(root_key, live_id, epoch);
    open_segment(live_id, &key, container)
}

/// Адрес шифроблоба сегмента: SHA-256 всего контейнера (как `BlobId` VOD).
pub fn segment_blob_id(container: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(container);
    hex::encode(h.finalize())
}

// ─────────────────────────── гранты ───────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "alg", rename_all = "snake_case")]
pub enum KeyWrap {
    /// Публичный эфир: корневой ключ открыт осознанно.
    Public { key_hex: String },
    /// Адресный грант: PQ-hybrid конверт получателя (тот же, что у Vault).
    PqHybrid { envelope: SealedEnvelope },
    /// Пароль: Argon2id(salt) → ключ; корневой ключ зашифрован XChaCha20.
    Password {
        salt_hex: String,
        nonce_hex: String,
        ciphertext_hex: String,
    },
    /// Unlisted-ссылка: HKDF(link secret) → ключ; id ссылки проверяется.
    LinkHkdf {
        link_id: String,
        nonce_hex: String,
        ciphertext_hex: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrantSubjectKind {
    Public,
    Fingerprint,
    Link,
    Password,
    Entitlement,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LiveGrantV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub issuer: Author,
    pub grant_id: String,
    pub live_id: String,
    /// Поколение корневого ключа: ротация — новый key_gen и новый грант.
    pub key_gen: u32,
    pub subject_kind: GrantSubjectKind,
    #[serde(default)]
    pub subject: String,
    pub issued_at: u64,
    #[serde(default)]
    pub expires_at: Option<u64>,
    pub key_wrap: KeyWrap,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignedLiveGrant {
    pub grant: LiveGrantV1,
    pub sig: String,
}

impl LiveGrantV1 {
    pub fn validate(&self) -> Result<(), LiveError> {
        if self.v != LIVE_VERSION {
            return Err(LiveError::InvalidVersion(self.v));
        }
        if self.kind != GRANT_KIND {
            return Err(LiveError::InvalidKind(self.kind.clone()));
        }
        if self.grant_id.trim().is_empty() {
            return Err(LiveError::EmptyGrantId);
        }
        if self.live_id.trim().is_empty() {
            return Err(LiveError::EmptyLiveId);
        }
        if self.key_gen == 0 {
            return Err(LiveError::BadKeyGen);
        }
        if self.issued_at == 0 {
            return Err(LiveError::EmptyIssuedAt);
        }
        if let Some(exp) = self.expires_at {
            if exp <= self.issued_at {
                return Err(LiveError::ExpiresNotAfterIssued);
            }
        }
        if matches!(
            self.subject_kind,
            GrantSubjectKind::Fingerprint | GrantSubjectKind::Link | GrantSubjectKind::Entitlement
        ) && self.subject.trim().is_empty()
        {
            return Err(LiveError::EmptySubject);
        }
        if self.issuer.pub_key.trim().is_empty() {
            return Err(LiveError::BadAuthor("issuer pub_key is empty".into()));
        }
        let wrap_ok = matches!(
            (self.subject_kind, &self.key_wrap),
            (GrantSubjectKind::Public, KeyWrap::Public { .. })
                | (GrantSubjectKind::Fingerprint, KeyWrap::PqHybrid { .. })
                | (GrantSubjectKind::Entitlement, KeyWrap::PqHybrid { .. })
                | (GrantSubjectKind::Link, KeyWrap::LinkHkdf { .. })
                | (GrantSubjectKind::Password, KeyWrap::Password { .. })
        );
        if !wrap_ok {
            return Err(LiveError::SubjectWrapMismatch);
        }
        Ok(())
    }
}

pub fn sign_grant(seed_hex: &str, grant: &LiveGrantV1) -> Result<SignedLiveGrant, LiveError> {
    grant.validate()?;
    let sig =
        signing::sign_with_domain(GRANT_SIGN_DOMAIN, seed_hex, grant).map_err(LiveError::Sign)?;
    Ok(SignedLiveGrant {
        grant: grant.clone(),
        sig,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn compose_grant(
    seed_hex: &str,
    grant_id: impl Into<String>,
    live_id: impl Into<String>,
    key_gen: u32,
    subject_kind: GrantSubjectKind,
    subject: impl Into<String>,
    issued_at: u64,
    expires_at: Option<u64>,
    key_wrap: KeyWrap,
) -> Result<SignedLiveGrant, LiveError> {
    let pub_key = signing::public_key_hex(seed_hex).map_err(LiveError::BadAuthor)?;
    let issuer = Author::from_public_key_hex(&pub_key).map_err(LiveError::BadAuthor)?;
    let grant = LiveGrantV1 {
        v: LIVE_VERSION,
        kind: GRANT_KIND.to_string(),
        issuer,
        grant_id: grant_id.into(),
        live_id: live_id.into(),
        key_gen,
        subject_kind,
        subject: subject.into(),
        issued_at,
        expires_at,
        key_wrap,
    };
    sign_grant(seed_hex, &grant)
}

pub fn verify_grant(signed: &SignedLiveGrant) -> bool {
    signed.grant.validate().is_ok()
        && signing::verify_with_domain(
            GRANT_SIGN_DOMAIN,
            &signed.grant,
            &signed.grant.issuer,
            &signed.sig,
        )
}

/// Проверка применимости гранта к эфиру в момент `now`.
pub fn check_grant(signed: &SignedLiveGrant, live_id: &str, now: u64) -> Result<(), LiveError> {
    if !verify_grant(signed) {
        return Err(LiveError::Sign("invalid grant signature".into()));
    }
    if signed.grant.live_id != live_id {
        return Err(LiveError::Crypto("grant is for another live".into()));
    }
    if let Some(exp) = signed.grant.expires_at {
        if now >= exp {
            return Err(LiveError::Crypto("grant has expired".into()));
        }
    }
    Ok(())
}

pub fn generate_link_secret() -> String {
    let mut s = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut s);
    hex::encode(s)
}

/// ID ссылки: SHA-256(домен ‖ link secret); в грант попадает только id.
pub fn link_id(link_secret_hex: &str) -> Result<String, LiveError> {
    let raw = hex::decode(link_secret_hex.trim()).map_err(|_| LiveError::InvalidKeyHex)?;
    if raw.len() != 32 {
        return Err(LiveError::InvalidKeyHex);
    }
    let mut h = Sha256::new();
    h.update(LINK_ID_DOMAIN);
    h.update(raw);
    Ok(hex::encode(h.finalize()))
}

fn password_kdf(password: &str, salt: &[u8]) -> Result<[u8; 32], LiveError> {
    if password.is_empty() {
        return Err(LiveError::WrongPassword);
    }
    let params =
        Params::new(19 * 1024, 2, 1, Some(32)).map_err(|e| LiveError::Crypto(e.to_string()))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; 32];
    argon
        .hash_password_into(password.as_bytes(), salt, &mut out)
        .map_err(|e| LiveError::Crypto(e.to_string()))?;
    Ok(out)
}

fn wrap_aad(domain: &[u8], live_id: &str, key_gen: u32, extra: &str) -> Vec<u8> {
    let mut aad = Vec::with_capacity(domain.len() + live_id.len() + 4 + extra.len() + 2);
    aad.extend_from_slice(domain);
    aad.extend_from_slice(live_id.as_bytes());
    aad.push(0);
    aad.extend_from_slice(&key_gen.to_be_bytes());
    aad.push(0);
    aad.extend_from_slice(extra.as_bytes());
    aad
}

fn encrypt_key_x(
    key: &[u8; 32],
    wrapping_key: &[u8; 32],
    nonce: &[u8; PASSWORD_NONCE_LEN],
    aad: &[u8],
) -> Result<Vec<u8>, LiveError> {
    let cipher = XChaCha20Poly1305::new_from_slice(wrapping_key)
        .map_err(|e| LiveError::Crypto(e.to_string()))?;
    cipher
        .encrypt(XNonce::from_slice(nonce), Payload { msg: key, aad })
        .map_err(|e| LiveError::Crypto(e.to_string()))
}

fn decrypt_key_x(
    ciphertext: &[u8],
    wrapping_key: &[u8; 32],
    nonce: &[u8; PASSWORD_NONCE_LEN],
    aad: &[u8],
) -> Result<[u8; 32], LiveError> {
    let cipher = XChaCha20Poly1305::new_from_slice(wrapping_key)
        .map_err(|e| LiveError::Crypto(e.to_string()))?;
    let plain = cipher
        .decrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| LiveError::Crypto("authentication failed".into()))?;
    plain.try_into().map_err(|_| LiveError::WrongRootKey)
}

pub fn wrap_key_public(root_key_hex: &str) -> Result<KeyWrap, LiveError> {
    let _ = decode_root_key(root_key_hex)?;
    Ok(KeyWrap::Public {
        key_hex: root_key_hex.trim().to_ascii_lowercase(),
    })
}

/// Обернуть корневой ключ для получателя через PQ-hybrid конверт Vault.
pub fn wrap_key_pq(
    root_key_hex: &str,
    sender: &SenderKeyMaterial,
    recipient: &RecipientKeyMaterial,
) -> Result<KeyWrap, LiveError> {
    let _ = decode_root_key(root_key_hex)?;
    if !recipient.can_seal() {
        return Err(LiveError::RecipientNotReady);
    }
    let payload = serde_json::to_string(&root_key_hex.trim().to_ascii_lowercase())
        .map_err(|e| LiveError::Crypto(e.to_string()))?;
    let envelope =
        seal_payload(&payload, sender, recipient).map_err(|e| LiveError::Crypto(e.to_string()))?;
    Ok(KeyWrap::PqHybrid { envelope })
}

pub fn unwrap_key_pq(
    wrap: &KeyWrap,
    recipient_x25519_private_hex: &str,
    recipient_pq_seed_hex: &str,
) -> Result<[u8; 32], LiveError> {
    let KeyWrap::PqHybrid { envelope } = wrap else {
        return Err(LiveError::SubjectWrapMismatch);
    };
    let plain = open_payload(
        envelope,
        recipient_x25519_private_hex,
        &envelope.from_x25519,
        recipient_pq_seed_hex,
    )
    .map_err(|e| LiveError::Crypto(e.to_string()))?;
    decode_root_key(plain.trim())
}

pub fn wrap_key_password(
    root_key_hex: &str,
    password: &str,
    live_id: &str,
    key_gen: u32,
) -> Result<KeyWrap, LiveError> {
    let key = decode_root_key(root_key_hex)?;
    if live_id.trim().is_empty() {
        return Err(LiveError::EmptyLiveId);
    }
    if key_gen == 0 {
        return Err(LiveError::BadKeyGen);
    }
    let mut salt = [0u8; PASSWORD_SALT_LEN];
    let mut nonce = [0u8; PASSWORD_NONCE_LEN];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let wrapping = password_kdf(password, &salt)?;
    let aad = wrap_aad(PASSWORD_AAD_DOMAIN, live_id, key_gen, "password");
    let ct = encrypt_key_x(&key, &wrapping, &nonce, &aad)?;
    Ok(KeyWrap::Password {
        salt_hex: hex::encode(salt),
        nonce_hex: hex::encode(nonce),
        ciphertext_hex: hex::encode(ct),
    })
}

pub fn unwrap_key_password(
    wrap: &KeyWrap,
    password: &str,
    live_id: &str,
    key_gen: u32,
) -> Result<[u8; 32], LiveError> {
    let KeyWrap::Password {
        salt_hex,
        nonce_hex,
        ciphertext_hex,
    } = wrap
    else {
        return Err(LiveError::SubjectWrapMismatch);
    };
    if password.is_empty() {
        return Err(LiveError::WrongPassword);
    }
    let salt = hex::decode(salt_hex).map_err(|_| LiveError::Crypto("bad salt".into()))?;
    if salt.len() != PASSWORD_SALT_LEN {
        return Err(LiveError::Crypto("bad salt length".into()));
    }
    let nonce_raw = hex::decode(nonce_hex).map_err(|_| LiveError::Crypto("bad nonce".into()))?;
    let nonce: [u8; PASSWORD_NONCE_LEN] = nonce_raw
        .try_into()
        .map_err(|_| LiveError::Crypto("bad nonce length".into()))?;
    let ct = hex::decode(ciphertext_hex).map_err(|_| LiveError::Crypto("bad ciphertext".into()))?;
    let wrapping = password_kdf(password, &salt)?;
    let aad = wrap_aad(PASSWORD_AAD_DOMAIN, live_id, key_gen, "password");
    decrypt_key_x(&ct, &wrapping, &nonce, &aad).map_err(|_| LiveError::WrongPassword)
}

fn link_wrapping_key(
    link_secret_hex: &str,
    live_id: &str,
    key_gen: u32,
) -> Result<[u8; 32], LiveError> {
    let raw = hex::decode(link_secret_hex.trim()).map_err(|_| LiveError::InvalidKeyHex)?;
    if raw.len() != 32 {
        return Err(LiveError::InvalidKeyHex);
    }
    let salt = format!("{live_id}:{key_gen}");
    let hk = Hkdf::<Sha256>::new(Some(salt.as_bytes()), &raw);
    let mut okm = [0u8; 32];
    hk.expand(LINK_KEY_INFO, &mut okm)
        .expect("32 bytes is a valid HKDF-SHA256 output length");
    Ok(okm)
}

pub fn wrap_key_link(
    root_key_hex: &str,
    link_secret_hex: &str,
    live_id: &str,
    key_gen: u32,
) -> Result<KeyWrap, LiveError> {
    let key = decode_root_key(root_key_hex)?;
    if live_id.trim().is_empty() {
        return Err(LiveError::EmptyLiveId);
    }
    if key_gen == 0 {
        return Err(LiveError::BadKeyGen);
    }
    let id = link_id(link_secret_hex)?;
    let wrapping = link_wrapping_key(link_secret_hex, live_id, key_gen)?;
    let mut nonce = [0u8; PASSWORD_NONCE_LEN];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let aad = wrap_aad(LINK_AAD_DOMAIN, live_id, key_gen, &id);
    let ct = encrypt_key_x(&key, &wrapping, &nonce, &aad)?;
    Ok(KeyWrap::LinkHkdf {
        link_id: id,
        nonce_hex: hex::encode(nonce),
        ciphertext_hex: hex::encode(ct),
    })
}

pub fn unwrap_key_link(
    wrap: &KeyWrap,
    link_secret_hex: &str,
    live_id: &str,
    key_gen: u32,
) -> Result<[u8; 32], LiveError> {
    let KeyWrap::LinkHkdf {
        link_id: expected_id,
        nonce_hex,
        ciphertext_hex,
    } = wrap
    else {
        return Err(LiveError::SubjectWrapMismatch);
    };
    let id = link_id(link_secret_hex).map_err(|_| LiveError::WrongLinkSecret)?;
    if &id != expected_id {
        return Err(LiveError::WrongLinkSecret);
    }
    let wrapping = link_wrapping_key(link_secret_hex, live_id, key_gen)
        .map_err(|_| LiveError::WrongLinkSecret)?;
    let nonce_raw = hex::decode(nonce_hex).map_err(|_| LiveError::Crypto("bad nonce".into()))?;
    let nonce: [u8; PASSWORD_NONCE_LEN] = nonce_raw
        .try_into()
        .map_err(|_| LiveError::Crypto("bad nonce length".into()))?;
    let ct = hex::decode(ciphertext_hex).map_err(|_| LiveError::Crypto("bad ciphertext".into()))?;
    let aad = wrap_aad(LINK_AAD_DOMAIN, live_id, key_gen, expected_id);
    decrypt_key_x(&ct, &wrapping, &nonce, &aad).map_err(|_| LiveError::WrongLinkSecret)
}

/// Развернуть корневой ключ из проверенного гранта. Пароль/ссылка/адресный
/// PQ-конверт выбираются по типу обёртки; несовпадение типа — ошибка.
#[allow(clippy::too_many_arguments)]
pub fn unlock_grant_key(
    signed: &SignedLiveGrant,
    live_id: &str,
    now: u64,
    password: Option<&str>,
    link_secret: Option<&str>,
    recipient_x25519_private_hex: Option<&str>,
    recipient_pq_seed_hex: Option<&str>,
) -> Result<[u8; ROOT_KEY_LEN], LiveError> {
    check_grant(signed, live_id, now)?;
    let g = &signed.grant;
    match &g.key_wrap {
        KeyWrap::Public { key_hex } => decode_root_key(key_hex),
        KeyWrap::Password { .. } => {
            let pwd = password.ok_or(LiveError::WrongPassword)?;
            unwrap_key_password(&g.key_wrap, pwd, live_id, g.key_gen)
        }
        KeyWrap::LinkHkdf { .. } => {
            let sec = link_secret.ok_or(LiveError::WrongLinkSecret)?;
            unwrap_key_link(&g.key_wrap, sec, live_id, g.key_gen)
        }
        KeyWrap::PqHybrid { .. } => {
            let priv_hex = recipient_x25519_private_hex.ok_or(LiveError::RecipientNotReady)?;
            let pq = recipient_pq_seed_hex.ok_or(LiveError::RecipientNotReady)?;
            unwrap_key_pq(&g.key_wrap, priv_hex, pq)
        }
    }
}

// ─────────────────────────── автомат состояния ───────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveState {
    Created,
    Live,
    Ended,
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveSession {
    pub state: LiveState,
    pub started_at: Option<u64>,
    pub ended_at: Option<u64>,
    pub last_seq: Option<u64>,
}

impl Default for LiveSession {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveSession {
    pub fn new() -> Self {
        Self {
            state: LiveState::Created,
            started_at: None,
            ended_at: None,
            last_seq: None,
        }
    }

    /// Начать эфир можно ровно один раз из `Created`.
    pub fn start(&mut self, now: u64) -> Result<(), LiveError> {
        if self.state != LiveState::Created {
            return Err(LiveError::BadSessionState);
        }
        if now == 0 {
            return Err(LiveError::BadTime);
        }
        self.state = LiveState::Live;
        self.started_at = Some(now);
        Ok(())
    }

    /// Принять очередной сегмент: только в состоянии `Live`, `seq` строго
    /// растёт (первый может быть любым `>= 0`), время не раньше старта.
    pub fn publish(&mut self, seq: u64, now: u64) -> Result<(), LiveError> {
        if self.state != LiveState::Live {
            return Err(LiveError::BadSessionState);
        }
        if let Some(started) = self.started_at {
            if now < started {
                return Err(LiveError::BadTime);
            }
        } else {
            return Err(LiveError::BadTime);
        }
        if let Some(last) = self.last_seq {
            if seq <= last {
                return Err(LiveError::SeqOutOfOrder);
            }
        }
        self.last_seq = Some(seq);
        Ok(())
    }

    /// Завершить эфир: только из `Live`, время не раньше старта.
    pub fn end(&mut self, now: u64) -> Result<(), LiveError> {
        if self.state != LiveState::Live {
            return Err(LiveError::BadSessionState);
        }
        let started = self.started_at.ok_or(LiveError::BadTime)?;
        if now < started {
            return Err(LiveError::BadTime);
        }
        self.state = LiveState::Ended;
        self.ended_at = Some(now);
        Ok(())
    }

    /// Перевести завершённый эфир в `Expired`, когда истекло DVR-окно.
    /// Возвращает `true`, если состояние изменилось.
    pub fn expire(&mut self, now: u64, dvr_seconds: u32) -> bool {
        if self.state != LiveState::Ended {
            return false;
        }
        let Some(ended) = self.ended_at else {
            return false;
        };
        let window_ms = dvr_seconds as u64 * 1_000;
        if now >= ended.saturating_add(window_ms) {
            self.state = LiveState::Expired;
            true
        } else {
            false
        }
    }

    /// Можно ли ещё смотреть живой эфир/запись (DVR-окно проверяет релей).
    pub fn is_watchable(&self) -> bool {
        matches!(self.state, LiveState::Live | LiveState::Ended)
    }
}

// ─────────────────────────── тарифы и DVR ───────────────────────────

/// Предел DVR-окна по тарифу: бесплатный — `FREE_DVR_SECONDS`, Pro — `MAX_DVR_SECONDS`.
pub fn dvr_limit_seconds(pro: bool) -> u32 {
    if pro {
        MAX_DVR_SECONDS
    } else {
        FREE_DVR_SECONDS
    }
}

/// Запрошенное DVR-окно, урезанное до лимита тарифа; 0 (только live edge) сохраняется.
pub fn clamp_dvr_seconds(requested: u32, pro: bool) -> u32 {
    requested.min(dvr_limit_seconds(pro))
}

/// Квота релея на эфир по тарифу (байты).
pub fn relay_quota_bytes(pro: bool) -> u64 {
    if pro {
        PRO_RELAY_QUOTA_BYTES
    } else {
        FREE_RELAY_QUOTA_BYTES
    }
}

// ─────────────────────────── жалобы на эфир ───────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveReportReason {
    Spam,
    Abuse,
    Illegal,
    Minor,
    Other,
}

/// Подписанная жалоба на эфир (свой домен, не VOD).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveReportV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub live_id: String,
    pub owner_fp: String,
    pub reporter: Author,
    pub reason: LiveReportReason,
    #[serde(default)]
    pub detail: String,
    pub created_at: u64,
    #[serde(default)]
    pub sig: String,
}

impl LiveReportV1 {
    pub fn unsigned(&self) -> Self {
        Self {
            sig: String::new(),
            ..self.clone()
        }
    }
}

pub fn sign_report(
    seed_hex: &str,
    live_id: &str,
    owner_fp: &str,
    reason: LiveReportReason,
    detail: &str,
    created_at: u64,
) -> Result<LiveReportV1, LiveError> {
    let pub_key = signing::public_key_hex(seed_hex).map_err(LiveError::BadAuthor)?;
    let reporter = Author::from_public_key_hex(&pub_key).map_err(LiveError::BadAuthor)?;
    let mut report = LiveReportV1 {
        v: REPORT_VERSION,
        kind: REPORT_KIND.into(),
        live_id: live_id.trim().to_ascii_lowercase(),
        owner_fp: owner_fp.trim().to_string(),
        reporter,
        reason,
        detail: detail.trim().chars().take(1000).collect(),
        created_at,
        sig: String::new(),
    };
    if report.live_id.is_empty() || report.owner_fp.is_empty() {
        return Err(LiveError::BadPolicy("report live/owner is empty".into()));
    }
    report.sig = signing::sign_with_domain(REPORT_SIGN_DOMAIN, seed_hex, &report.unsigned())
        .map_err(LiveError::Sign)?;
    Ok(report)
}

pub fn verify_report(report: &LiveReportV1) -> bool {
    report.v == REPORT_VERSION
        && report.kind == REPORT_KIND
        && !report.live_id.trim().is_empty()
        && !report.owner_fp.trim().is_empty()
        && !report.reporter.pub_key.trim().is_empty()
        && signing::verify_with_domain(
            REPORT_SIGN_DOMAIN,
            &report.unsigned(),
            &report.reporter,
            &report.sig,
        )
}

// ─────────────────────────── реплики сегментов (L6) ───────────────────────────

/// Разрешение владельца эфира конкретному зрителю-хранителю (свой домен).
/// Означает только «этому пиру можно кешировать и отдавать шифротекст»:
/// ключей и прав на расшифровку документ не даёт.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveReplicaPermissionV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub issuer: Author,
    pub live_id: String,
    pub replica: String,
    pub max_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
    pub created_at: u64,
    #[serde(default)]
    pub sig: String,
}

impl LiveReplicaPermissionV1 {
    pub fn unsigned(&self) -> Self {
        Self {
            sig: String::new(),
            ..self.clone()
        }
    }
}

pub fn sign_replica_permission(
    seed_hex: &str,
    live_id: &str,
    replica: &str,
    max_bytes: u64,
    expires_at: Option<u64>,
    created_at: u64,
) -> Result<LiveReplicaPermissionV1, LiveError> {
    let pub_key = signing::public_key_hex(seed_hex).map_err(LiveError::BadAuthor)?;
    let issuer = Author::from_public_key_hex(&pub_key).map_err(LiveError::BadAuthor)?;
    let live = live_id.trim().to_ascii_lowercase();
    let peer = replica.trim().to_string();
    if live.is_empty() || peer.is_empty() {
        return Err(LiveError::BadPolicy(
            "replica permission live/replica is empty".into(),
        ));
    }
    if max_bytes == 0 || max_bytes > MAX_REPLICA_BYTES {
        return Err(LiveError::BadPolicy(format!(
            "replica max_bytes {max_bytes} out of range"
        )));
    }
    let mut permission = LiveReplicaPermissionV1 {
        v: REPLICA_VERSION,
        kind: REPLICA_KIND.into(),
        issuer,
        live_id: live,
        replica: peer,
        max_bytes,
        expires_at,
        created_at,
        sig: String::new(),
    };
    permission.sig =
        signing::sign_with_domain(REPLICA_SIGN_DOMAIN, seed_hex, &permission.unsigned())
            .map_err(LiveError::Sign)?;
    Ok(permission)
}

pub fn verify_replica_permission(permission: &LiveReplicaPermissionV1) -> bool {
    permission.v == REPLICA_VERSION
        && permission.kind == REPLICA_KIND
        && !permission.live_id.trim().is_empty()
        && !permission.replica.trim().is_empty()
        && permission.max_bytes > 0
        && permission.max_bytes <= MAX_REPLICA_BYTES
        && signing::verify_with_domain(
            REPLICA_SIGN_DOMAIN,
            &permission.unsigned(),
            &permission.issuer,
            &permission.sig,
        )
}

/// Проверить разрешение для конкретного эфира, пира и объёма в момент `now`.
pub fn check_replica_permission(
    permission: &LiveReplicaPermissionV1,
    live_id: &str,
    replica_fp: &str,
    bytes_len: u64,
    now: u64,
) -> Result<(), LiveError> {
    if !verify_replica_permission(permission) {
        return Err(LiveError::Sign("invalid replica permission".into()));
    }
    if !permission.live_id.eq_ignore_ascii_case(live_id.trim()) {
        return Err(LiveError::Crypto(
            "replica permission is for another live".into(),
        ));
    }
    if !permission
        .replica
        .trim()
        .eq_ignore_ascii_case(replica_fp.trim())
    {
        return Err(LiveError::Crypto(
            "replica permission is for another peer".into(),
        ));
    }
    if let Some(exp) = permission.expires_at {
        if now >= exp {
            return Err(LiveError::Crypto("replica permission has expired".into()));
        }
    }
    if bytes_len > permission.max_bytes {
        return Err(LiveError::Crypto("replica max_bytes exceeded".into()));
    }
    Ok(())
}

/// Годится ли шифрованный блоб для кеша/реплики: не пуст, не больше лимита
/// сегмента и SHA-256(bytes) совпадает с `blob_id` (без ключей и расшифровки).
pub fn replica_blob_ok(blob_id: &str, bytes: &[u8]) -> bool {
    let id = blob_id.trim();
    !id.is_empty()
        && !bytes.is_empty()
        && bytes.len() <= MAX_SEGMENT_BYTES
        && segment_blob_id(bytes).eq_ignore_ascii_case(id)
}
