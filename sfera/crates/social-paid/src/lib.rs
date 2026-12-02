//! Vault Sfera — платный канал: право на доступ и эпохный ключ.
//!
//! Здесь связываются две уже существующие вещи:
//! - `sfera_billing::creator::CreatorEntitlement` — подписанное право
//!   подписчика (кто, на какой канал, до какого срока, к какой эпохе);
//! - `social_audience::AudienceKeys` — эпохные ключи аудитории с ротацией
//!   только при изменении состава.
//!
//! Ключ отдаётся только при АКТИВНОМ праве, совпадении создателя, получателя
//! и `key_id` текущей эпохи, и только действующему подписчику. Ключ не
//! сериализуется и не попадает в `Debug` — его обёртывает `social-delivery`
//! адресно каждому подписчику.
//!
//! Отзыв: окончание подписки удаляет участника и ротирует эпоху. Уже
//! полученные посты остаются читаемыми старым ключом — это честное
//! ограничение E2E, а не недоделка.

use std::collections::BTreeMap;
use std::fmt;
use std::io::Write;
use std::path::Path;

use sfera_billing::creator::{
    check_entitlement, verify_creator_catalog, CreatorCatalog, CreatorCatalogError,
    CreatorEntitlement, EntitlementError, EntitlementKind,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use social_audience::{
    AudienceKeys, AudienceKeysSnapshot, AudienceRestoreError, MembershipChange,
};
use social_delivery::{
    unwrap_audience_key, wrap_audience_key, DeliveryError, RecipientKeyMaterial,
    SenderKeyMaterial, WrappedAudienceKey,
};
use social_model::post as signing;
use social_model::{Author, Fingerprint};
use social_post::SignedPost;
use social_rights::Audience;

/// Идентификатор ключа эпохи: SHA-256 от 32 байт ключа, hex.
/// В праве хранится только он, а не сам ключ.
#[must_use]
pub fn key_id(key: &[u8; 32]) -> String {
    hex::encode(Sha256::digest(key))
}

/// Платный канал: создатель, витрина и эпохные ключи подписчиков.
///
/// Создатель входит в аудиторию с первой эпохи: он должен читать собственные
/// посты. Каждая подписка/отписка меняет состав и ротирует ключ.
pub struct PaidChannel {
    id: String,
    creator: Fingerprint,
    title: String,
    keys: AudienceKeys,
    /// Выданные права: кто, до какого срока и к какой эпохе. Хранятся, чтобы
    /// автор видел своих подписчиков и мог продлить без повторного ввода.
    entitlements: BTreeMap<String, CreatorEntitlement>,
}

impl PaidChannel {
    /// Новый канал. Создатель — первый (и пока единственный) участник.
    pub fn create(id: impl Into<String>, creator: Fingerprint, title: impl Into<String>) -> Self {
        let id = id.into();
        let keys = AudienceKeys::new(format!("paid:{id}"), [creator.clone()]);
        Self {
            id,
            creator,
            title: title.into(),
            keys,
            entitlements: BTreeMap::new(),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn creator(&self) -> &Fingerprint {
        &self.creator
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn epoch(&self) -> u64 {
        self.keys.epoch()
    }

    /// Идентификатор ключа ТЕКУЩЕЙ эпохи. Именно его требует право.
    #[must_use]
    pub fn current_key_id(&self) -> String {
        key_id(self.keys.current_key())
    }

    pub fn is_subscriber(&self, fp: &Fingerprint) -> bool {
        self.keys.is_member(fp)
    }

    pub fn subscriber_count(&self) -> usize {
        self.keys.members().count()
    }

    /// Кто сейчас входит в канал. Создатель тоже участник — он читает свои посты.
    pub fn subscribers(&self) -> impl Iterator<Item = &str> {
        self.keys.members()
    }

    /// Запомнить выданное право. Одно право на подписчика: продление
    /// заменяет прежнее, потому что новый период уже включает старый.
    pub fn record_entitlement(&mut self, token: CreatorEntitlement) -> Option<CreatorEntitlement> {
        self.entitlements
            .insert(token.subject.as_str().to_string(), token)
    }

    pub fn entitlement_for(&self, fp: &Fingerprint) -> Option<&CreatorEntitlement> {
        self.entitlements.get(fp.as_str())
    }

    /// Забыть право: деньги вернули, значит права у этого человека больше нет.
    ///
    /// Возвращаем снятое право, чтобы вызывающий мог записать в аудит, что
    /// именно отозвано, а не «что-то удалили». Идемпотентно: повторный отзыв
    /// даёт `None` и ничего не ломает.
    pub fn forget_entitlement(&mut self, fp: &Fingerprint) -> Option<CreatorEntitlement> {
        self.entitlements.remove(fp.as_str())
    }

    pub fn entitlements(&self) -> impl Iterator<Item = &CreatorEntitlement> {
        self.entitlements.values()
    }

    /// Подписка. Новый участник меняет состав → эпоха и ключ ротируются.
    pub fn subscribe(&mut self, subscriber: &Fingerprint) -> MembershipChange {
        self.keys.add_member(subscriber)
    }

    /// Отписка. Удаление участника ротирует ключ: новых постов он не получит.
    pub fn unsubscribe(&mut self, subscriber: &Fingerprint) -> MembershipChange {
        self.keys.remove_member(subscriber)
    }

    /// Обернуть текущий ключ эпохи для подписчика тем же E2E-примитивом,
    /// что и остальная доставка. Не-подписчику — `NotAMember`.
    pub fn wrap_current_key(
        &self,
        sender: &SenderKeyMaterial,
        recipient: &RecipientKeyMaterial,
    ) -> Result<WrappedAudienceKey, DeliveryError> {
        wrap_audience_key(&self.keys, sender, recipient)
    }

    /// Развернуть обёрнутый ключ подписчиком. Проверка членства — на стороне
    /// отправителя (обёртка), здесь только криптография.
    pub fn unwrap_key(
        &self,
        wrapped: &WrappedAudienceKey,
        recipient_x25519_private_hex: &str,
        sender_x25519_public_hex: &str,
        recipient_pq_seed_hex: &str,
    ) -> Result<[u8; 32], DeliveryError> {
        unwrap_audience_key(
            wrapped,
            recipient_x25519_private_hex,
            sender_x25519_public_hex,
            recipient_pq_seed_hex,
        )
    }

    /// Доступ создателя к своему каналу. Он всегда участник и не нуждается в
    /// отдельном праве; ключ остаётся в Rust и наружу не сериализуется.
    #[must_use]
    pub fn creator_access(&self) -> ChannelAccess {
        ChannelAccess::from_key(
            self.keys.audience_id().to_string(),
            self.keys.epoch(),
            *self.keys.current_key(),
        )
    }

    /// Доступ к конкретной эпохе из истории. Нужен создателю, чтобы читать
    /// собственные посты, опубликованные до ротации состава.
    #[must_use]
    pub fn access_for_epoch(&self, epoch: u64) -> Option<ChannelAccess> {
        self.keys.key_for(epoch).map(|key| {
            ChannelAccess::from_key(
                self.keys.audience_id().to_string(),
                epoch,
                *key,
            )
        })
    }

    /// Проверить право и выдать ключ текущей эпохи.
    ///
    /// Порядок проверок важен: сначала подпись/срок/владелец права, затем
    /// членство, затем свежесть эпохи. Иначе устаревшее право могло бы
    /// получить новый ключ после ротации.
    pub fn access(
        &self,
        token: &CreatorEntitlement,
        issuer: &Author,
        subject: &Fingerprint,
        now: u64,
    ) -> Result<ChannelAccess, AccessError> {
        if token.kind != EntitlementKind::Channel {
            return Err(AccessError::WrongKind);
        }
        check_entitlement(token, issuer, &self.creator, subject, now)
            .map_err(AccessError::Entitlement)?;
        if !self.keys.is_member(subject) {
            return Err(AccessError::NotAMember);
        }
        let key_id = self.current_key_id();
        if token.key_id != key_id {
            return Err(AccessError::StaleKey);
        }
        Ok(ChannelAccess {
            audience_id: self.keys.audience_id().to_string(),
            epoch: self.keys.epoch(),
            key_id,
            key: *self.keys.current_key(),
        })
    }
}

impl fmt::Debug for PaidChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PaidChannel")
            .field("id", &self.id)
            .field("creator", &self.creator)
            .field("title", &self.title)
            .field("epoch", &self.keys.epoch())
            .field("subscribers", &self.keys.members().count())
            .finish_non_exhaustive()
    }
}

/// Выданный доступ: ключ эпохи для расшифровки постов канала.
///
/// `Serialize` намеренно не реализован. `Debug` скрывает ключ. Наружу
/// (в JS/FFI) объект не отдаётся: вызывающий код сразу использует ключ.
#[derive(PartialEq, Eq)]
pub struct ChannelAccess {
    audience_id: String,
    epoch: u64,
    key_id: String,
    key: [u8; 32],
}

impl ChannelAccess {
    pub fn audience_id(&self) -> &str {
        &self.audience_id
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn key_id(&self) -> &str {
        &self.key_id
    }

    /// Ключ эпохи. Только для расшифровки/обёртки в ядре.
    pub fn key(&self) -> &[u8; 32] {
        &self.key
    }

    /// Собрать доступ из уже развёрнутого ключа. Вызывающий обязан до этого
    /// проверить право: `key_id` здесь вычисляется из ключа, а не из токена.
    #[must_use]
    pub fn from_key(audience_id: impl Into<String>, epoch: u64, key: [u8; 32]) -> Self {
        Self {
            audience_id: audience_id.into(),
            epoch,
            key_id: key_id(&key),
            key,
        }
    }
}

/// Домен AEAD отделяет контент канала от любого другого шифротекста.
pub const CHANNEL_PAYLOAD_DOMAIN: &[u8] = b"sfera-channel-payload:v1\0";
const CHANNEL_NONCE_LEN: usize = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelCryptoError {
    Encrypt,
    Decrypt,
    BadWire,
}

impl fmt::Display for ChannelCryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Encrypt => "channel payload encryption failed",
            Self::Decrypt => "channel payload decryption failed",
            Self::BadWire => "channel payload wire is not hex nonce+ciphertext",
        })
    }
}

impl std::error::Error for ChannelCryptoError {}

/// AAD связывает шифротекст с каналом, эпохой и конкретным ключом: перенос
/// байтов в другой канал или эпоху не пройдёт проверку.
fn channel_aad(access: &ChannelAccess) -> Vec<u8> {
    let mut aad = Vec::with_capacity(CHANNEL_PAYLOAD_DOMAIN.len() + access.audience_id.len() + 8 + 64);
    aad.extend_from_slice(CHANNEL_PAYLOAD_DOMAIN);
    aad.extend_from_slice(access.audience_id.as_bytes());
    aad.push(0);
    aad.extend_from_slice(&access.epoch.to_le_bytes());
    aad.extend_from_slice(access.key_id.as_bytes());
    aad
}

/// Зашифровать контент канала ключом эпохи. Формат — hex(nonce‖ciphertext),
/// как у остального Vault: nonce не секрет и едет рядом с шифротекстом.
pub fn seal_channel_payload(
    access: &ChannelAccess,
    plaintext: &[u8],
) -> Result<String, ChannelCryptoError> {
    use chacha20poly1305::aead::{Aead, KeyInit, Payload};
    use chacha20poly1305::{XChaCha20Poly1305, XNonce};

    let cipher = XChaCha20Poly1305::new(access.key().into());
    let nonce_bytes: [u8; CHANNEL_NONCE_LEN] = rand::random();
    let nonce = XNonce::from_slice(&nonce_bytes);
    let aad = channel_aad(access);
    let ciphertext = cipher
        .encrypt(nonce, Payload { msg: plaintext, aad: &aad })
        .map_err(|_| ChannelCryptoError::Encrypt)?;
    let mut wire = Vec::with_capacity(CHANNEL_NONCE_LEN + ciphertext.len());
    wire.extend_from_slice(&nonce_bytes);
    wire.extend_from_slice(&ciphertext);
    Ok(hex::encode(wire))
}

/// Расшифровать контент канала. Чужой ключ, канал или эпоха — `Decrypt`.
pub fn open_channel_payload(
    access: &ChannelAccess,
    wire: &str,
) -> Result<Vec<u8>, ChannelCryptoError> {
    use chacha20poly1305::aead::{Aead, KeyInit, Payload};
    use chacha20poly1305::{XChaCha20Poly1305, XNonce};

    let bytes = hex::decode(wire).map_err(|_| ChannelCryptoError::BadWire)?;
    if bytes.len() <= CHANNEL_NONCE_LEN {
        return Err(ChannelCryptoError::BadWire);
    }
    let (nonce_bytes, ciphertext) = bytes.split_at(CHANNEL_NONCE_LEN);
    let cipher = XChaCha20Poly1305::new(access.key().into());
    let nonce = XNonce::from_slice(nonce_bytes);
    let aad = channel_aad(access);
    cipher
        .decrypt(nonce, Payload { msg: ciphertext, aad: &aad })
        .map_err(|_| ChannelCryptoError::Decrypt)
}

impl fmt::Debug for ChannelAccess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChannelAccess")
            .field("audience_id", &self.audience_id)
            .field("epoch", &self.epoch)
            .field("key_id", &self.key_id)
            .field("key", &"<redacted>")
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessError {
    /// Подпись, срок, создатель или получатель права не совпали.
    Entitlement(EntitlementError),
    /// Право выдано не на канал (например, на чаевые).
    WrongKind,
    /// Право есть, но подписчик не входит в текущий состав канала.
    NotAMember,
    /// Право ссылается на прошлую эпоху: нужен новый ключ/право.
    StaleKey,
}

impl fmt::Display for AccessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Entitlement(e) => write!(f, "entitlement: {e}"),
            Self::WrongKind => f.write_str("entitlement is not for a channel"),
            Self::NotAMember => f.write_str("subject is not a current subscriber"),
            Self::StaleKey => f.write_str("entitlement refers to a stale epoch key"),
        }
    }
}

impl std::error::Error for AccessError {}

// --- Ссылка-приглашение в канал --------------------------------------------
//
// Приглашение — только НАВИГАЦИЯ: «вот канал, вот создатель, вот срок».
// Оно не даёт подписку и не обходит оплату. Подписку выдаёт создатель после
// оплаты/решения; право на ключ проверяется отдельно (`access`).
//
// Подпись создателя обязательна: иначе чужой человек собрал бы ссылку от
// имени автора и увёл подписчиков на свой канал.

pub const CHANNEL_INVITE_DOMAIN: &[u8] = b"sfera-channel-invite:v1\0";
pub const CHANNEL_INVITE_VERSION: u8 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelInvite {
    pub v: u8,
    pub channel_id: String,
    /// Создатель канала: отпечаток и публичный ключ для проверки подписи.
    pub creator: Author,
    pub title: String,
    pub created_at: u64,
    /// `0` — бессрочное; иначе unix-время окончания.
    pub expires_at: u64,
    /// Неугадываемый код: hex SHA-256 от seed, пришедшего извне.
    pub code: String,
    pub sig: String,
}

impl ChannelInvite {
    #[must_use]
    pub fn unsigned(&self) -> Self {
        Self { sig: String::new(), ..self.clone() }
    }

    /// Собрать и подписать приглашение ключом создателя канала.
    ///
    /// `code_seed` приходит извне (как в `social-invite`): ядро не прячет
    /// генерацию случайности, поведение детерминировано и тестируемо.
    pub fn create(
        channel: &PaidChannel,
        creator_seed_hex: &str,
        code_seed: &[u8],
        now: u64,
        expires_at: u64,
    ) -> Result<Self, ChannelInviteError> {
        let pub_key = signing::public_key_hex(creator_seed_hex)
            .map_err(|_| ChannelInviteError::BadSignature)?;
        let creator = Author::from_public_key_hex(&pub_key)
            .map_err(|_| ChannelInviteError::BadSignature)?;
        if !channel.creator.same(&creator.fp) {
            return Err(ChannelInviteError::NotCreator);
        }
        if code_seed.is_empty() {
            return Err(ChannelInviteError::EmptyCodeSeed);
        }
        if expires_at != 0 && expires_at <= now {
            return Err(ChannelInviteError::BadPeriod);
        }
        let mut invite = Self {
            v: CHANNEL_INVITE_VERSION,
            channel_id: channel.id.clone(),
            creator,
            title: channel.title.clone(),
            created_at: now,
            expires_at,
            code: hex::encode(Sha256::digest(code_seed)),
            sig: String::new(),
        };
        invite.sig = signing::sign_with_domain(
            CHANNEL_INVITE_DOMAIN,
            creator_seed_hex,
            &invite.unsigned(),
        )
        .map_err(|_| ChannelInviteError::BadSignature)?;
        Ok(invite)
    }

    /// Проверить форму и подпись. Срок здесь не проверяется — для него
    /// `valid_at`, чтобы «просрочено» отличалось от «подделано».
    pub fn verify(&self) -> Result<(), ChannelInviteError> {
        if self.v != CHANNEL_INVITE_VERSION {
            return Err(ChannelInviteError::UnsupportedVersion);
        }
        if self.channel_id.trim().is_empty() {
            return Err(ChannelInviteError::EmptyChannel);
        }
        if self.code.len() != 64 || !self.code.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ChannelInviteError::BadCode);
        }
        if self.expires_at != 0 && self.expires_at <= self.created_at {
            return Err(ChannelInviteError::BadPeriod);
        }
        let derived = Fingerprint::from_public_key_hex(&self.creator.pub_key)
            .map_err(|_| ChannelInviteError::BadSignature)?;
        if !derived.same(&self.creator.fp) {
            return Err(ChannelInviteError::BadSignature);
        }
        if !signing::verify_with_domain(
            CHANNEL_INVITE_DOMAIN,
            &self.unsigned(),
            &self.creator,
            &self.sig,
        ) {
            return Err(ChannelInviteError::BadSignature);
        }
        Ok(())
    }

    /// Приглашение действительно сейчас: подпись верна и срок не вышел.
    pub fn valid_at(&self, now: u64) -> Result<(), ChannelInviteError> {
        self.verify()?;
        if self.expires_at != 0 && now >= self.expires_at {
            return Err(ChannelInviteError::Expired);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelInviteError {
    UnsupportedVersion,
    EmptyChannel,
    EmptyCodeSeed,
    NotCreator,
    BadPeriod,
    BadCode,
    BadSignature,
    Expired,
}

impl fmt::Display for ChannelInviteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsupportedVersion => "channel invite version is not supported",
            Self::EmptyChannel => "channel invite has no channel id",
            Self::EmptyCodeSeed => "channel invite code seed is empty",
            Self::NotCreator => "invite signer is not the channel creator",
            Self::BadPeriod => "channel invite period is invalid",
            Self::BadCode => "channel invite code is malformed",
            Self::BadSignature => "channel invite signature is invalid",
            Self::Expired => "channel invite has expired",
        })
    }
}

impl std::error::Error for ChannelInviteError {}

// --- Публичный канал: подписанный манифест --------------------------------
//
// Публичный канал — это осознанно публичный контент: манифест и посты
// подписаны, но не зашифрованы. Витрина/релей может отдавать их любому
// читателю; проверка подписи остаётся у клиента.
//
// Манифест не даёт прав на платный контент и не заменяет ChannelInvite:
// это описание канала и привязка постов к создателю.

pub const PUBLIC_CHANNEL_DOMAIN: &[u8] = b"sfera-public-channel:v1\0";
pub const PUBLIC_CHANNEL_VERSION: u8 = 1;

/// Id канала становится именем файла витрины, поэтому он обязан быть
/// безопасным сегментом: без `/`, `\`, пробелов и `..`.
#[must_use]
pub fn is_valid_channel_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id != "."
        && id != ".."
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicChannel {
    pub v: u8,
    pub id: String,
    pub creator: Author,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub created_at: u64,
    pub sig: String,
}

impl PublicChannel {
    #[must_use]
    pub fn unsigned(&self) -> Self {
        Self { sig: String::new(), ..self.clone() }
    }

    /// Создать манифест. Создатель — владелец ключа, которым подписан канал.
    pub fn create(
        id: impl Into<String>,
        creator_seed_hex: &str,
        title: impl Into<String>,
        description: impl Into<String>,
        now: u64,
    ) -> Result<Self, PublicChannelError> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(PublicChannelError::EmptyId);
        }
        if !is_valid_channel_id(&id) {
            return Err(PublicChannelError::BadId);
        }
        let title = title.into();
        if title.trim().is_empty() {
            return Err(PublicChannelError::EmptyTitle);
        }
        let pub_key = signing::public_key_hex(creator_seed_hex)
            .map_err(|_| PublicChannelError::BadSignature)?;
        let creator = Author::from_public_key_hex(&pub_key)
            .map_err(|_| PublicChannelError::BadSignature)?;
        let mut channel = Self {
            v: PUBLIC_CHANNEL_VERSION,
            id,
            creator,
            title,
            description: description.into(),
            created_at: now,
            sig: String::new(),
        };
        channel.sig = signing::sign_with_domain(
            PUBLIC_CHANNEL_DOMAIN,
            creator_seed_hex,
            &channel.unsigned(),
        )
        .map_err(|_| PublicChannelError::BadSignature)?;
        Ok(channel)
    }

    pub fn verify(&self) -> Result<(), PublicChannelError> {
        if self.v != PUBLIC_CHANNEL_VERSION {
            return Err(PublicChannelError::UnsupportedVersion);
        }
        if self.id.trim().is_empty() {
            return Err(PublicChannelError::EmptyId);
        }
        if !is_valid_channel_id(&self.id) {
            return Err(PublicChannelError::BadId);
        }
        if self.title.trim().is_empty() {
            return Err(PublicChannelError::EmptyTitle);
        }
        self.verify_signature()
    }

    /// Переиздать описание тем же устройством, сохранив идентификатор,
    /// создателя и дату создания. Новая подпись заменяет старую атомарно для
    /// всей витрины: принятые посты не меняются и не требуют переподписи.
    pub fn update_profile(
        &self,
        creator_seed_hex: &str,
        title: impl Into<String>,
        description: impl Into<String>,
    ) -> Result<Self, PublicChannelError> {
        let derived = signing::public_key_hex(creator_seed_hex)
            .map_err(|_| PublicChannelError::BadSignature)?;
        if derived != self.creator.pub_key {
            return Err(PublicChannelError::NotCreator);
        }
        Self::create(
            self.id.clone(),
            creator_seed_hex,
            title,
            description,
            self.created_at,
        )
    }

    fn verify_signature(&self) -> Result<(), PublicChannelError> {
        let derived = Fingerprint::from_public_key_hex(&self.creator.pub_key)
            .map_err(|_| PublicChannelError::BadSignature)?;
        if !derived.same(&self.creator.fp) {
            return Err(PublicChannelError::BadSignature);
        }
        if !signing::verify_with_domain(
            PUBLIC_CHANNEL_DOMAIN,
            &self.unsigned(),
            &self.creator,
            &self.sig,
        ) {
            return Err(PublicChannelError::BadSignature);
        }
        Ok(())
    }

    /// Принять публичный пост: подпись автора, аудитория `public`, тот же
    /// канал и тот же создатель. Приватный пост сюда не пройдёт.
    pub fn accept_post(&self, post: &SignedPost) -> Result<(), PublicChannelError> {
        self.verify()?;
        if !social_post::verify_post(post) {
            return Err(PublicChannelError::BadPost);
        }
        if !matches!(post.post.audience.spec, Audience::Public) {
            return Err(PublicChannelError::NotPublic);
        }
        if post.post.audience.id != self.id {
            return Err(PublicChannelError::WrongChannel);
        }
        if !post.post.author.fp.same(&self.creator.fp) {
            return Err(PublicChannelError::NotCreator);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublicChannelError {
    UnsupportedVersion,
    EmptyId,
    BadId,
    EmptyTitle,
    BadSignature,
    BadPost,
    NotPublic,
    WrongChannel,
    NotCreator,
}

impl fmt::Display for PublicChannelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsupportedVersion => "public channel version is not supported",
            Self::EmptyId => "public channel id is empty",
            Self::BadId => "public channel id is not a safe slug",
            Self::EmptyTitle => "public channel title is empty",
            Self::BadSignature => "public channel signature is invalid",
            Self::BadPost => "post signature is invalid",
            Self::NotPublic => "post audience is not public",
            Self::WrongChannel => "post belongs to another channel",
            Self::NotCreator => "post author is not the channel creator",
        })
    }
}

impl std::error::Error for PublicChannelError {}

// --- Витрина публичного канала ---------------------------------------------
//
// Публичная витрина — это файл/ответ релея: манифест канала и его посты.
// Секретов здесь нет, поэтому витрину можно отдавать любому читателю.
// При загрузке витрина проверяется целиком: подпись манифеста, каждый пост,
// аудитория `public`, канал и автор. Подменённый файл не станет лентой.

pub const PUBLIC_FEED_VERSION: u8 = 1;
pub const PUBLIC_FEED_MAX_POSTS: usize = 1000;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicFeed {
    pub v: u8,
    pub channel: PublicChannel,
    /// Витрина тарифов автора. Подписана создателем канала и проверяется при
    /// каждой загрузке: посредник не может подменить цену, не сломав подпись.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog: Option<CreatorCatalog>,
    #[serde(default)]
    pub posts: Vec<SignedPost>,
}

impl PublicFeed {
    pub fn new(channel: PublicChannel) -> Result<Self, PublicChannelError> {
        channel.verify()?;
        Ok(Self {
            v: PUBLIC_FEED_VERSION,
            channel,
            catalog: None,
            posts: Vec::new(),
        })
    }

    /// Заменить витрину тарифов. Подпись и создатель проверяются до записи:
    /// каталог чужого автора не станет частью этой витрины.
    pub fn set_catalog(&mut self, catalog: CreatorCatalog) -> Result<(), PublicFeedError> {
        verify_creator_catalog(&catalog, &self.channel.creator)
            .map_err(PublicFeedError::Catalog)?;
        self.catalog = Some(catalog);
        Ok(())
    }

    /// Снять витрину тарифов: канал снова бесплатный.
    pub fn clear_catalog(&mut self) {
        self.catalog = None;
    }

    /// Добавить пост. Повтор того же поста (та же подпись) — не ошибка и не
    /// дубликат: релей может присылать один и тот же батч повторно.
    pub fn publish(&mut self, post: SignedPost) -> Result<bool, PublicFeedError> {
        self.channel
            .accept_post(&post)
            .map_err(PublicFeedError::Channel)?;
        if self.posts.iter().any(|p| p.sig == post.sig) {
            return Ok(false);
        }
        if self.posts.len() >= PUBLIC_FEED_MAX_POSTS {
            return Err(PublicFeedError::Full);
        }
        self.posts.push(post);
        Ok(true)
    }

    /// Свежие посты первыми. Порядок детерминированный: при равном `ts`
    /// решает подпись, чтобы выдача не зависела от порядка доставки.
    #[must_use]
    pub fn latest(&self, limit: usize) -> Vec<&SignedPost> {
        let mut refs: Vec<&SignedPost> = self.posts.iter().collect();
        refs.sort_by(|a, b| {
            b.post
                .ts
                .cmp(&a.post.ts)
                .then_with(|| a.sig.cmp(&b.sig))
        });
        refs.truncate(limit);
        refs
    }

    pub fn verify(&self) -> Result<(), PublicFeedError> {
        if self.v != PUBLIC_FEED_VERSION {
            return Err(PublicFeedError::UnsupportedVersion);
        }
        self.channel
            .verify()
            .map_err(PublicFeedError::Channel)?;
        if let Some(catalog) = &self.catalog {
            verify_creator_catalog(catalog, &self.channel.creator)
                .map_err(PublicFeedError::Catalog)?;
        }
        for post in &self.posts {
            self.channel
                .accept_post(post)
                .map_err(PublicFeedError::Channel)?;
        }
        Ok(())
    }

    pub fn save_to(&self, path: &Path) -> Result<(), PublicFeedError> {
        let body = serde_json::to_vec(self).map_err(|e| PublicFeedError::Format(e.to_string()))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| PublicFeedError::Io(e.to_string()))?;
        }
        let tmp = path.with_extension("tmp");
        {
            let mut file =
                std::fs::File::create(&tmp).map_err(|e| PublicFeedError::Io(e.to_string()))?;
            file.write_all(&body)
                .and_then(|()| file.sync_all())
                .map_err(|e| PublicFeedError::Io(e.to_string()))?;
        }
        std::fs::rename(&tmp, path).map_err(|e| PublicFeedError::Io(e.to_string()))
    }

    /// Создать новую витрину без затирания существующей. `create_new(true)`
    /// атомарно отвергает уже существующий id даже при двух процессах.
    pub fn create_to(&self, path: &Path) -> Result<(), PublicFeedError> {
        let body = serde_json::to_vec(self).map_err(|e| PublicFeedError::Format(e.to_string()))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| PublicFeedError::Io(e.to_string()))?;
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| PublicFeedError::Io(e.to_string()))?;
        file.write_all(&body)
            .and_then(|()| file.sync_all())
            .map_err(|e| PublicFeedError::Io(e.to_string()))
    }

    /// Нет файла — нет витрины. Битый или подменённый файл — ошибка.
    pub fn load_from(path: &Path) -> Result<Option<Self>, PublicFeedError> {
        if !path.exists() {
            return Ok(None);
        }
        let bytes = std::fs::read(path).map_err(|e| PublicFeedError::Io(e.to_string()))?;
        let feed: Self =
            serde_json::from_slice(&bytes).map_err(|e| PublicFeedError::Format(e.to_string()))?;
        feed.verify()?;
        Ok(Some(feed))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PublicFeedError {
    Channel(PublicChannelError),
    Catalog(CreatorCatalogError),
    Full,
    UnsupportedVersion,
    Io(String),
    Format(String),
}

impl fmt::Display for PublicFeedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Channel(e) => write!(f, "public feed channel: {e}"),
            Self::Catalog(e) => write!(f, "public feed catalog: {e}"),
            Self::Full => f.write_str("public feed is full"),
            Self::UnsupportedVersion => f.write_str("public feed version is not supported"),
            Self::Io(e) => write!(f, "public feed io: {e}"),
            Self::Format(e) => write!(f, "public feed format: {e}"),
        }
    }
}

impl std::error::Error for PublicFeedError {}

// --- Лента платного канала -------------------------------------------------
//
// Тела постов уже зашифрованы ключом эпохи (`seal_channel_payload`), поэтому
// файл можно копировать и раздавать, не раскрывая текст. Проверка подписи и
// адресата канала — при каждой загрузке: подменённый пост не станет частью
// ленты.

pub const PAID_FEED_VERSION: u8 = 1;
pub const PAID_FEED_MAX_POSTS: usize = 500;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaidFeed {
    pub v: u8,
    pub channel_id: String,
    #[serde(default)]
    pub posts: Vec<SignedPost>,
}

impl PaidFeed {
    pub fn new(channel_id: impl Into<String>) -> Self {
        Self {
            v: PAID_FEED_VERSION,
            channel_id: channel_id.into(),
            posts: Vec::new(),
        }
    }

    /// Пост принадлежит этому каналу и подписан, но автор проверяется
    /// вызывающим: у ленты нет ключа создателя.
    fn check_post(&self, post: &SignedPost) -> Result<(), PaidFeedError> {
        if !social_post::verify_post(post) {
            return Err(PaidFeedError::BadPost);
        }
        if post.post.audience.id != self.channel_id {
            return Err(PaidFeedError::WrongChannel);
        }
        if !matches!(
            &post.post.audience.spec,
            Audience::Sphere { id } if id == &self.channel_id
        ) {
            return Err(PaidFeedError::WrongChannel);
        }
        Ok(())
    }

    /// Повтор того же поста (та же подпись) — не ошибка и не дубликат.
    pub fn publish(&mut self, post: SignedPost) -> Result<bool, PaidFeedError> {
        self.check_post(&post)?;
        if self.posts.iter().any(|known| known.sig == post.sig) {
            return Ok(false);
        }
        if self.posts.len() >= PAID_FEED_MAX_POSTS {
            return Err(PaidFeedError::Full);
        }
        self.posts.push(post);
        Ok(true)
    }

    /// Свежие посты первыми; при равном `ts` порядок задаёт подпись.
    #[must_use]
    pub fn latest(&self, limit: usize) -> Vec<&SignedPost> {
        let mut refs: Vec<&SignedPost> = self.posts.iter().collect();
        refs.sort_by(|a, b| {
            b.post
                .ts
                .cmp(&a.post.ts)
                .then_with(|| a.sig.cmp(&b.sig))
        });
        refs.truncate(limit);
        refs
    }

    pub fn verify(&self) -> Result<(), PaidFeedError> {
        if self.v != PAID_FEED_VERSION {
            return Err(PaidFeedError::UnsupportedVersion);
        }
        if !is_valid_channel_id(&self.channel_id) {
            return Err(PaidFeedError::WrongChannel);
        }
        for post in &self.posts {
            self.check_post(post)?;
        }
        Ok(())
    }

    pub fn save_to(&self, path: &Path) -> Result<(), PaidFeedError> {
        let body = serde_json::to_vec(self).map_err(|e| PaidFeedError::Format(e.to_string()))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| PaidFeedError::Io(e.to_string()))?;
        }
        let tmp = path.with_extension("tmp");
        write_private_paid(&tmp, &body)?;
        std::fs::rename(&tmp, path).map_err(|e| PaidFeedError::Io(e.to_string()))
    }

    /// Загрузить ленту канала; нет файла — пустая лента этого канала.
    /// `load_from` без id вернул бы ленту без адресата, и первый же пост
    /// был бы отвергнут как чужой.
    pub fn load_for(
        path: &Path,
        channel_id: impl Into<String>,
    ) -> Result<Self, PaidFeedError> {
        if !path.exists() {
            return Ok(Self::new(channel_id));
        }
        Self::load_from(path)
    }

    /// Битый или подменённый файл — ошибка.
    pub fn load_from(path: &Path) -> Result<Self, PaidFeedError> {
        let bytes = std::fs::read(path).map_err(|e| PaidFeedError::Io(e.to_string()))?;
        let feed: Self =
            serde_json::from_slice(&bytes).map_err(|e| PaidFeedError::Format(e.to_string()))?;
        feed.verify()?;
        Ok(feed)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaidFeedError {
    UnsupportedVersion,
    WrongChannel,
    BadPost,
    Full,
    Io(String),
    Format(String),
}

impl fmt::Display for PaidFeedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion => f.write_str("paid feed version is not supported"),
            Self::WrongChannel => f.write_str("paid post belongs to another channel"),
            Self::BadPost => f.write_str("paid post signature is invalid"),
            Self::Full => f.write_str("paid feed is full"),
            Self::Io(e) => write!(f, "paid feed io: {e}"),
            Self::Format(e) => write!(f, "paid feed format: {e}"),
        }
    }
}

impl std::error::Error for PaidFeedError {}

// --- Пакет доступа и входящие подписчика -----------------------------------
//
// Автор передаёт подписчику право, обёрнутый ключ эпохи и посты этой эпохи
// одним пакетом. Пакет не содержит открытого ключа: ключ разворачивается
// только приватным ключом получателя. Проверки пакета — форма, адресат,
// подпись права и совпадение `key_id` с развёрнутым ключом.

pub const PAID_BUNDLE_VERSION: u8 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaidBundle {
    pub v: u8,
    pub channel_id: String,
    pub title: String,
    pub creator: Author,
    pub token: CreatorEntitlement,
    pub wrapped: WrappedAudienceKey,
    #[serde(default)]
    pub posts: Vec<SignedPost>,
}

impl PaidBundle {
    /// Проверки, не требующие приватного ключа получателя. `key_id` сверяется
    /// при импорте, когда ключ уже развёрнут.
    pub fn verify_shape(&self) -> Result<(), PaidBundleError> {
        if self.v != PAID_BUNDLE_VERSION {
            return Err(PaidBundleError::UnsupportedVersion);
        }
        if !is_valid_channel_id(&self.channel_id) {
            return Err(PaidBundleError::WrongChannel);
        }
        if self.token.kind != EntitlementKind::Channel {
            return Err(PaidBundleError::WrongKind);
        }
        if !self.token.creator.same(&self.creator.fp) {
            return Err(PaidBundleError::WrongCreator);
        }
        let expected_audience = format!("paid:{}", self.channel_id);
        if self.wrapped.audience_id != expected_audience {
            return Err(PaidBundleError::WrongChannel);
        }
        // `CreatorEntitlement` хранит `key_id`, а не номер эпохи: совпадение
        // ключа проверяется при импорте, когда ключ уже развёрнут.
        for post in &self.posts {
            if !social_post::verify_post(post) {
                return Err(PaidBundleError::BadPost);
            }
            if post.post.audience.id != self.channel_id {
                return Err(PaidBundleError::WrongChannel);
            }
            if post.post.audience.epoch != self.wrapped.epoch {
                return Err(PaidBundleError::WrongEpoch);
            }
            if !post.post.author.fp.same(&self.creator.fp) {
                return Err(PaidBundleError::WrongCreator);
            }
            if !matches!(
                &post.post.audience.spec,
                Audience::Sphere { id } if id == &self.channel_id
            ) {
                return Err(PaidBundleError::WrongChannel);
            }
        }
        Ok(())
    }
}

/// Домен payload'а в адресном конверте. Получатель отличает пакет доступа
/// от поста, комментария и профиля по нему, а не по порядку разбора.
pub const PAID_BUNDLE_DOMAIN: &str = "sfera-paid-bundle:v1";

#[derive(Serialize, Deserialize)]
struct PaidBundleWire {
    domain: String,
    bundle: PaidBundle,
}

/// Собрать payload для адресного конверта. Открытых ключей здесь нет: пакет
/// уже содержит только подписанное право и обёрнутый ключ эпохи.
pub fn bundle_wire_json(bundle: &PaidBundle) -> Result<String, serde_json::Error> {
    serde_json::to_string(&PaidBundleWire {
        domain: PAID_BUNDLE_DOMAIN.to_string(),
        bundle: bundle.clone(),
    })
}

/// Разобрать payload. Чужой домен и битая форма — отказ: произвольный JSON
/// нельзя молча принять за пакет доступа.
pub fn parse_bundle_wire_json(plaintext: &str) -> Result<PaidBundle, PaidBundleError> {
    let wire: PaidBundleWire =
        serde_json::from_str(plaintext).map_err(|_| PaidBundleError::ForeignPayload)?;
    if wire.domain != PAID_BUNDLE_DOMAIN {
        return Err(PaidBundleError::ForeignPayload);
    }
    wire.bundle.verify_shape()?;
    Ok(wire.bundle)
}

/// Идемпотентный id доставки: повторная выдача того же пакета не создаёт
/// второй конверт в исходящей очереди.
#[must_use]
pub fn bundle_delivery_id(bundle: &PaidBundle) -> String {
    let mut digest = Sha256::new();
    digest.update(b"paid-bundle-delivery:v1");
    digest.update(bundle.channel_id.as_bytes());
    digest.update(bundle.token.subject.as_str().as_bytes());
    digest.update(bundle.token.key_id.as_bytes());
    digest.update(bundle.token.period_end.to_be_bytes());
    digest.update(bundle.token.sig.as_bytes());
    format!("paid-bundle-{}", hex::encode(&digest.finalize()[..16]))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaidBundleError {
    UnsupportedVersion,
    WrongChannel,
    WrongKind,
    WrongCreator,
    WrongEpoch,
    BadPost,
    ForeignPayload,
}

impl fmt::Display for PaidBundleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion => f.write_str("paid bundle version is not supported"),
            Self::WrongChannel => f.write_str("paid bundle belongs to another channel"),
            Self::WrongKind => f.write_str("paid bundle entitlement is not for a channel"),
            Self::WrongCreator => f.write_str("paid bundle signer is not the channel creator"),
            Self::WrongEpoch => f.write_str("paid bundle post epoch differs from the key epoch"),
            Self::BadPost => f.write_str("paid bundle post signature is invalid"),
            Self::ForeignPayload => f.write_str("payload is not a paid bundle"),
        }
    }
}

impl std::error::Error for PaidBundleError {}

pub const PAID_INBOX_VERSION: u8 = 1;

#[derive(Serialize, Deserialize)]
struct StoredInbox {
    v: u8,
    bundles: Vec<PaidBundle>,
}

/// Входящие подписчика: принятые пакеты по id канала. Права и обёрнутые ключи
/// лежат на диске, открытых ключей здесь нет.
#[derive(Default)]
pub struct PaidInbox {
    bundles: BTreeMap<String, PaidBundle>,
}

impl PaidInbox {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, channel_id: &str) -> Option<&PaidBundle> {
        self.bundles.get(channel_id)
    }

    pub fn upsert(&mut self, bundle: PaidBundle) -> Option<PaidBundle> {
        self.bundles.insert(bundle.channel_id.clone(), bundle)
    }

    pub fn remove(&mut self, channel_id: &str) -> Option<PaidBundle> {
        self.bundles.remove(channel_id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &PaidBundle> {
        self.bundles.values()
    }

    pub fn save_to(&self, path: &Path) -> Result<(), ChannelStoreError> {
        let body = serde_json::to_vec(&StoredInbox {
            v: PAID_INBOX_VERSION,
            bundles: self.bundles.values().cloned().collect(),
        })
        .map_err(|e| ChannelStoreError::Format(e.to_string()))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ChannelStoreError::Io(e.to_string()))?;
        }
        let tmp = path.with_extension("tmp");
        write_private(&tmp, &body)?;
        std::fs::rename(&tmp, path).map_err(|e| ChannelStoreError::Io(e.to_string()))
    }

    pub fn load_from(path: &Path) -> Result<Self, ChannelStoreError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let bytes = std::fs::read(path).map_err(|e| ChannelStoreError::Io(e.to_string()))?;
        let stored: StoredInbox = serde_json::from_slice(&bytes)
            .map_err(|e| ChannelStoreError::Format(e.to_string()))?;
        if stored.v != PAID_INBOX_VERSION {
            return Err(ChannelStoreError::Invalid(
                "unsupported paid inbox version".into(),
            ));
        }
        let mut inbox = Self::default();
        for bundle in stored.bundles {
            bundle
                .verify_shape()
                .map_err(|e| ChannelStoreError::Invalid(format!("paid bundle: {e}")))?;
            inbox.upsert(bundle);
        }
        Ok(inbox)
    }
}

#[cfg(unix)]
fn write_private_paid(path: &Path, body: &[u8]) -> Result<(), PaidFeedError> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| PaidFeedError::Io(e.to_string()))?;
    file.write_all(body)
        .and_then(|()| file.sync_all())
        .map_err(|e| PaidFeedError::Io(e.to_string()))
}

#[cfg(not(unix))]
fn write_private_paid(path: &Path, body: &[u8]) -> Result<(), PaidFeedError> {
    std::fs::write(path, body).map_err(|e| PaidFeedError::Io(e.to_string()))
}

// --- Локальное хранилище каналов -------------------------------------------
//
// Ключи канала — секрет: файл 0600, ключи не уходят в JS и не имеют
// `Serialize` на уровне `AudienceKeys`. Здесь — единственный слой, который
// переводит их в hex для диска и обратно. Шифрование ключей ключом устройства
// (keychain) — следующий слой; до него файл защищён правами 0600.

pub const CHANNEL_BOOK_VERSION: u8 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChannelStoreError {
    Io(String),
    Format(String),
    Invalid(String),
}

impl fmt::Display for ChannelStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(m) => write!(f, "channel store io: {m}"),
            Self::Format(m) => write!(f, "channel store format: {m}"),
            Self::Invalid(m) => write!(f, "channel store invalid: {m}"),
        }
    }
}

impl std::error::Error for ChannelStoreError {}

#[derive(Serialize, Deserialize)]
struct StoredKey {
    epoch: u64,
    key_hex: String,
}

#[derive(Serialize, Deserialize)]
struct StoredChannel {
    id: String,
    creator: String,
    title: String,
    audience_id: String,
    epoch: u64,
    current_key_hex: String,
    members: Vec<String>,
    history: Vec<StoredKey>,
    /// Права появились позже книги: старый файл читается без них.
    #[serde(default)]
    entitlements: Vec<CreatorEntitlement>,
}

#[derive(Serialize, Deserialize)]
struct StoredBook {
    v: u8,
    channels: Vec<StoredChannel>,
}

/// Книга платных каналов. Живёт в Rust; в FFI отдаются только метаданные.
#[derive(Default)]
pub struct ChannelBook {
    channels: BTreeMap<String, PaidChannel>,
}

impl ChannelBook {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.channels.len()
    }

    pub fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }

    pub fn insert(&mut self, channel: PaidChannel) -> Option<PaidChannel> {
        self.channels.insert(channel.id.clone(), channel)
    }

    pub fn get(&self, id: &str) -> Option<&PaidChannel> {
        self.channels.get(id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut PaidChannel> {
        self.channels.get_mut(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &PaidChannel> {
        self.channels.values()
    }

    pub fn remove(&mut self, id: &str) -> Option<PaidChannel> {
        self.channels.remove(id)
    }

    /// Атомарно записать книгу. Каталог создаётся, файл — 0600.
    pub fn save_to(&self, path: &Path) -> Result<(), ChannelStoreError> {
        let channels = self
            .channels
            .values()
            .map(|channel| {
                let snapshot = channel.keys.snapshot_for_storage();
                StoredChannel {
                    id: channel.id.clone(),
                    creator: channel.creator.as_str().to_string(),
                    title: channel.title.clone(),
                    audience_id: snapshot.audience_id,
                    epoch: snapshot.epoch,
                    current_key_hex: hex::encode(snapshot.current),
                    members: snapshot.members,
                    history: snapshot
                        .history
                        .into_iter()
                        .map(|(epoch, key)| StoredKey {
                            epoch,
                            key_hex: hex::encode(key),
                        })
                        .collect(),
                    entitlements: channel.entitlements.values().cloned().collect(),
                }
            })
            .collect();
        let body = serde_json::to_vec(&StoredBook {
            v: CHANNEL_BOOK_VERSION,
            channels,
        })
        .map_err(|e| ChannelStoreError::Format(e.to_string()))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| ChannelStoreError::Io(e.to_string()))?;
        }
        let tmp = path.with_extension("tmp");
        write_private(&tmp, &body)?;
        std::fs::rename(&tmp, path).map_err(|e| ChannelStoreError::Io(e.to_string()))?;
        Ok(())
    }

    /// Прочитать книгу. Отсутствующий файл — пустая книга, а не ошибка.
    /// Повреждённый файл — ошибка: молча терять ключи каналов нельзя.
    pub fn load_from(path: &Path) -> Result<Self, ChannelStoreError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let bytes = std::fs::read(path).map_err(|e| ChannelStoreError::Io(e.to_string()))?;
        let stored: StoredBook = serde_json::from_slice(&bytes)
            .map_err(|e| ChannelStoreError::Format(e.to_string()))?;
        if stored.v != CHANNEL_BOOK_VERSION {
            return Err(ChannelStoreError::Invalid(
                "unsupported channel book version".into(),
            ));
        }
        let mut book = Self::default();
        for stored in stored.channels {
            if stored.id.trim().is_empty() || stored.creator.trim().is_empty() {
                return Err(ChannelStoreError::Invalid(
                    "channel has empty id or creator".into(),
                ));
            }
            let current = decode_key(&stored.current_key_hex)?;
            let mut history = Vec::with_capacity(stored.history.len());
            for key in stored.history {
                history.push((key.epoch, decode_key(&key.key_hex)?));
            }
            let snapshot = AudienceKeysSnapshot {
                audience_id: stored.audience_id,
                epoch: stored.epoch,
                current,
                members: stored.members,
                history,
            };
            let keys = AudienceKeys::restore(snapshot).map_err(|e: AudienceRestoreError| {
                ChannelStoreError::Invalid(format!("channel {}: {e}", stored.id))
            })?;
            let channel = PaidChannel {
                id: stored.id.clone(),
                creator: Fingerprint::from_str(&stored.creator),
                title: stored.title,
                keys,
                entitlements: stored
                    .entitlements
                    .into_iter()
                    .map(|token| (token.subject.as_str().to_string(), token))
                    .collect(),
            };
            if book.channels.insert(stored.id.clone(), channel).is_some() {
                return Err(ChannelStoreError::Invalid(format!(
                    "duplicate channel {}",
                    stored.id
                )));
            }
        }
        Ok(book)
    }
}

fn decode_key(value: &str) -> Result<[u8; 32], ChannelStoreError> {
    let bytes = hex::decode(value.trim())
        .map_err(|_| ChannelStoreError::Invalid("channel key is not hex".into()))?;
    bytes
        .try_into()
        .map_err(|_| ChannelStoreError::Invalid("channel key is not 32 bytes".into()))
}

#[cfg(unix)]
fn write_private(path: &Path, body: &[u8]) -> Result<(), ChannelStoreError> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| ChannelStoreError::Io(e.to_string()))?;
    file.write_all(body)
        .and_then(|()| file.sync_all())
        .map_err(|e| ChannelStoreError::Io(e.to_string()))
}

#[cfg(not(unix))]
fn write_private(path: &Path, body: &[u8]) -> Result<(), ChannelStoreError> {
    let mut file = std::fs::File::create(path)
        .map_err(|e| ChannelStoreError::Io(e.to_string()))?;
    file.write_all(body)
        .and_then(|()| file.sync_all())
        .map_err(|e| ChannelStoreError::Io(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sfera_billing::creator::{
        sign_creator_catalog, CreatorCatalog, CreatorCatalogError, CreatorPlan,
        ENTITLEMENT_DOMAIN,
    };
    use social_model::post as signing;

    const ISSUER_SEED: &str = "0900000000000000000000000000000000000000000000000000000000000009";
    const CREATOR_SEED: &str = "0100000000000000000000000000000000000000000000000000000000000001";
    const SUBJECT_SEED: &str = "0200000000000000000000000000000000000000000000000000000000000002";
    const OTHER_SEED: &str = "0300000000000000000000000000000000000000000000000000000000000003";

    fn fp(seed: &str) -> Fingerprint {
        Fingerprint::from_public_key_hex(&signing::public_key_hex(seed).unwrap()).unwrap()
    }

    fn issuer() -> Author {
        Author::from_public_key_hex(&signing::public_key_hex(ISSUER_SEED).unwrap()).unwrap()
    }

    fn channel() -> PaidChannel {
        PaidChannel::create("chan-1", fp(CREATOR_SEED), "Платный канал")
    }

    fn token(channel: &PaidChannel, kind: EntitlementKind) -> CreatorEntitlement {
        let mut token = CreatorEntitlement {
            v: 1,
            kind,
            creator: fp(CREATOR_SEED),
            subject: fp(SUBJECT_SEED),
            plan: "monthly".into(),
            key_id: channel.current_key_id(),
            period_start: 1_000,
            period_end: 1_000 + 30 * 86_400,
            issued_at: 999,
            payment_id: "pay_1".into(),
            sig: String::new(),
        };
        token.sig = signing::sign_with_domain(ENTITLEMENT_DOMAIN, ISSUER_SEED, &token).unwrap();
        token
    }

    #[test]
    fn subscriber_with_active_entitlement_gets_current_key() {
        let mut channel = channel();
        channel.subscribe(&fp(SUBJECT_SEED));
        let token = token(&channel, EntitlementKind::Channel);
        let access = channel
            .access(&token, &issuer(), &fp(SUBJECT_SEED), 2_000)
            .expect("доступ выдан");
        assert_eq!(access.epoch(), channel.epoch());
        assert_eq!(access.key_id(), channel.current_key_id());
        assert_eq!(access.key(), channel.keys.current_key());
    }

    #[test]
    fn expired_or_foreign_entitlement_is_rejected() {
        let mut channel = channel();
        channel.subscribe(&fp(SUBJECT_SEED));
        let token = token(&channel, EntitlementKind::Channel);

        assert_eq!(
            channel.access(&token, &issuer(), &fp(SUBJECT_SEED), token.period_end),
            Err(AccessError::Entitlement(EntitlementError::Expired))
        );
        assert_eq!(
            channel.access(&token, &issuer(), &fp(OTHER_SEED), 2_000),
            Err(AccessError::Entitlement(EntitlementError::WrongSubject))
        );
    }

    #[test]
    fn entitlement_for_another_kind_is_rejected() {
        let mut channel = channel();
        channel.subscribe(&fp(SUBJECT_SEED));
        let token = token(&channel, EntitlementKind::Tip);
        assert_eq!(
            channel.access(&token, &issuer(), &fp(SUBJECT_SEED), 2_000),
            Err(AccessError::WrongKind)
        );
    }

    #[test]
    fn subscription_rotation_invalidates_old_epoch_key() {
        let mut channel = channel();
        channel.subscribe(&fp(SUBJECT_SEED));
        let old = token(&channel, EntitlementKind::Channel);
        let old_key = channel.current_key_id();

        // Новый подписчик меняет состав → эпоха и ключ ротируются.
        channel.subscribe(&fp(OTHER_SEED));
        assert_ne!(channel.current_key_id(), old_key);
        assert_eq!(
            channel.access(&old, &issuer(), &fp(SUBJECT_SEED), 2_000),
            Err(AccessError::StaleKey)
        );

        // Новое право на текущую эпоху снова открывает доступ.
        let fresh = token(&channel, EntitlementKind::Channel);
        assert!(channel
            .access(&fresh, &issuer(), &fp(SUBJECT_SEED), 2_000)
            .is_ok());
    }

    #[test]
    fn unsubscribed_subject_loses_access_even_with_fresh_entitlement() {
        let mut channel = channel();
        channel.subscribe(&fp(SUBJECT_SEED));
        channel.unsubscribe(&fp(SUBJECT_SEED));
        let fresh = token(&channel, EntitlementKind::Channel);
        assert_eq!(
            channel.access(&fresh, &issuer(), &fp(SUBJECT_SEED), 2_000),
            Err(AccessError::NotAMember)
        );
    }

    #[test]
    fn creator_keeps_access_to_own_channel() {
        let channel = channel();
        let mut token = token(&channel, EntitlementKind::Channel);
        token.subject = fp(CREATOR_SEED);
        token.sig = String::new();
        token.sig = signing::sign_with_domain(ENTITLEMENT_DOMAIN, ISSUER_SEED, &token).unwrap();
        assert!(channel
            .access(&token, &issuer(), &fp(CREATOR_SEED), 2_000)
            .is_ok());
    }

    #[test]
    fn creator_can_sign_entitlement_without_platform_money() {
        // Фаза «самозанятый»: платформа не проводит деньги автора и не берёт
        // комиссию. Автор сам собирает оплату и сам подписывает право.
        let mut channel = channel();
        channel.subscribe(&fp(SUBJECT_SEED));
        let mut token = CreatorEntitlement {
            v: 1,
            kind: EntitlementKind::Channel,
            creator: fp(CREATOR_SEED),
            subject: fp(SUBJECT_SEED),
            plan: "monthly".into(),
            key_id: channel.current_key_id(),
            period_start: 1_000,
            period_end: 1_000 + 30 * 86_400,
            issued_at: 999,
            payment_id: "creator-side-payment".into(),
            sig: String::new(),
        };
        token.sig = signing::sign_with_domain(ENTITLEMENT_DOMAIN, CREATOR_SEED, &token).unwrap();
        let creator_author =
            Author::from_public_key_hex(&signing::public_key_hex(CREATOR_SEED).unwrap()).unwrap();
        assert!(channel
            .access(&token, &creator_author, &fp(SUBJECT_SEED), 2_000)
            .is_ok());
    }

    #[test]
    fn subscriber_can_unwrap_the_epoch_key_and_outsider_cannot() {
        let creator_keys = social_keys::EncryptionIdentity::generate([11; 32]).unwrap();
        let subscriber_keys = social_keys::EncryptionIdentity::generate([22; 32]).unwrap();
        let outsider_keys = social_keys::EncryptionIdentity::generate([33; 32]).unwrap();

        let mut channel = channel();
        channel.subscribe(&fp(SUBJECT_SEED));
        let token = token(&channel, EntitlementKind::Channel);
        let access = channel
            .access(&token, &issuer(), &fp(SUBJECT_SEED), 2_000)
            .unwrap();

        let recipient = RecipientKeyMaterial {
            fp: fp(SUBJECT_SEED),
            x25519_public_hex: subscriber_keys.x25519_public_hex().into(),
            pq_ek_b64: subscriber_keys.pq_ek_b64().into(),
            address: "subscriber@example.test".into(),
        };
        let wrapped = channel
            .wrap_current_key(&creator_keys.sender_material(), &recipient)
            .expect("ключ обёрнут подписчику");
        let unwrapped = channel
            .unwrap_key(
                &wrapped,
                subscriber_keys.x25519_private_hex(),
                creator_keys.x25519_public_hex(),
                subscriber_keys.pq_seed_hex(),
            )
            .expect("подписчик развернул ключ");
        assert_eq!(&unwrapped, access.key());

        let outsider = RecipientKeyMaterial {
            fp: fp(OTHER_SEED),
            x25519_public_hex: outsider_keys.x25519_public_hex().into(),
            pq_ek_b64: outsider_keys.pq_ek_b64().into(),
            address: "outsider@example.test".into(),
        };
        assert_eq!(
            channel
                .wrap_current_key(&creator_keys.sender_material(), &outsider)
                .unwrap_err(),
            DeliveryError::NotAMember
        );
    }

    fn sample_invite() -> ChannelInvite {
        ChannelInvite::create(&channel(), CREATOR_SEED, b"invite-seed", 1_000, 10_000).unwrap()
    }

    #[test]
    fn channel_invite_is_signed_and_expires() {
        let invite = sample_invite();
        assert_eq!(invite.verify(), Ok(()));
        assert!(invite.valid_at(1_000).is_ok());
        assert!(invite.valid_at(9_999).is_ok());
        assert_eq!(invite.valid_at(10_000), Err(ChannelInviteError::Expired));
        assert_eq!(invite.code.len(), 64);
    }

    #[test]
    fn channel_invite_rejects_foreign_creator_and_tampering() {
        let channel = channel();
        assert_eq!(
            ChannelInvite::create(&channel, SUBJECT_SEED, b"x", 1, 0).unwrap_err(),
            ChannelInviteError::NotCreator
        );

        let mut invite = sample_invite();
        invite.title = "другой канал".into();
        assert_eq!(invite.verify().unwrap_err(), ChannelInviteError::BadSignature);

        let mut invite = sample_invite();
        invite.creator.fp = fp(OTHER_SEED);
        assert_eq!(invite.verify().unwrap_err(), ChannelInviteError::BadSignature);
    }

    #[test]
    fn channel_invite_does_not_subscribe_by_itself() {
        let channel = channel();
        let invite = sample_invite();
        assert!(invite.verify().is_ok());
        assert!(!channel.is_subscriber(&fp(SUBJECT_SEED)));
    }

    #[test]
    fn channel_book_roundtrip_keeps_key_and_membership() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("channels.json");
        let mut book = ChannelBook::new();
        let mut channel = channel();
        channel.subscribe(&fp(SUBJECT_SEED));
        let epoch = channel.epoch();
        let key_id = channel.current_key_id();
        channel.record_entitlement(token(&channel, EntitlementKind::Channel));
        book.insert(channel);
        book.save_to(&path).expect("книга записана");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "ключи каналов только для владельца");
        }

        let loaded = ChannelBook::load_from(&path).expect("книга прочитана");
        assert_eq!(loaded.len(), 1);
        let channel = loaded.get("chan-1").expect("канал на месте");
        assert_eq!(channel.epoch(), epoch);
        assert_eq!(channel.current_key_id(), key_id);
        assert!(channel.is_subscriber(&fp(SUBJECT_SEED)));

        let token = token(channel, EntitlementKind::Channel);
        assert!(channel
            .access(&token, &issuer(), &fp(SUBJECT_SEED), 2_000)
            .is_ok());
        let stored = channel
            .entitlement_for(&fp(SUBJECT_SEED))
            .expect("выданное право сохранено");
        assert_eq!(stored.period_end, token.period_end);
        assert_eq!(stored.key_id, key_id);
    }

    #[test]
    fn channel_book_without_entitlements_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("channels.json");
        let mut book = ChannelBook::new();
        let mut channel = channel();
        channel.subscribe(&fp(SUBJECT_SEED));
        book.insert(channel);
        book.save_to(&path).unwrap();

        // Файл прежней версии: поля прав ещё не было.
        let mut value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        value["channels"][0]
            .as_object_mut()
            .unwrap()
            .remove("entitlements");
        std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();

        let loaded = ChannelBook::load_from(&path).expect("старая книга читается");
        let channel = loaded.get("chan-1").unwrap();
        assert!(channel.is_subscriber(&fp(SUBJECT_SEED)));
        assert_eq!(channel.entitlements().count(), 0);
    }

    #[test]
    fn missing_channel_book_is_empty_and_corrupted_one_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("channels.json");
        assert!(ChannelBook::load_from(&path).unwrap().is_empty());

        std::fs::write(&path, b"{not json").unwrap();
        assert!(matches!(
            ChannelBook::load_from(&path),
            Err(ChannelStoreError::Format(_))
        ));
    }

    #[test]
    fn public_channel_profile_update_preserves_identity_and_creator_lock() {
        let channel = PublicChannel::create("pub-1", CREATOR_SEED, "Старое", "Старое описание", 100)
            .unwrap();
        let updated = channel
            .update_profile(CREATOR_SEED, "Новое", "Новое описание")
            .unwrap();
        assert_eq!(updated.id, channel.id);
        assert_eq!(updated.created_at, channel.created_at);
        assert_eq!(updated.creator, channel.creator);
        assert_ne!(updated.sig, channel.sig);
        updated.verify().unwrap();
        assert_eq!(channel.title, "Старое");
        assert!(matches!(
            channel.update_profile(OTHER_SEED, "Чужое", ""),
            Err(PublicChannelError::NotCreator)
        ));
    }

    #[test]
    fn public_channel_manifest_is_signed_and_rejects_tampering() {
        let channel = PublicChannel::create("pub-1", CREATOR_SEED, "Публичный канал", "Описание", 100)
            .unwrap();
        assert!(channel.verify().is_ok());

        let mut tampered = channel.clone();
        tampered.title = "другой канал".into();
        assert_eq!(tampered.verify().unwrap_err(), PublicChannelError::BadSignature);

        let mut foreign = channel.clone();
        foreign.creator.fp = fp(OTHER_SEED);
        assert_eq!(foreign.verify().unwrap_err(), PublicChannelError::BadSignature);

        assert_eq!(
            PublicChannel::create("pub-1", CREATOR_SEED, "  ", "", 100).unwrap_err(),
            PublicChannelError::EmptyTitle
        );
        assert_eq!(
            PublicChannel::create("../evil", CREATOR_SEED, "Публичный", "", 100).unwrap_err(),
            PublicChannelError::BadId
        );
    }

    #[test]
    fn public_channel_accepts_only_public_posts_of_its_creator() {
        let channel = PublicChannel::create("pub-1", CREATOR_SEED, "Публичный", "", 100).unwrap();
        let good = social_post::compose(
            CREATOR_SEED,
            100,
            "пост",
            social_post::PostAudience {
                id: channel.id.clone(),
                epoch: 1,
                spec: Audience::Public,
            },
            vec![],
        )
        .unwrap();
        assert!(channel.accept_post(&good).is_ok());

        let private = social_post::compose(
            CREATOR_SEED,
            100,
            "пост",
            social_post::PostAudience {
                id: channel.id.clone(),
                epoch: 1,
                spec: Audience::AllContacts,
            },
            vec![],
        )
        .unwrap();
        assert_eq!(
            channel.accept_post(&private).unwrap_err(),
            PublicChannelError::NotPublic
        );

        let other_channel = social_post::compose(
            CREATOR_SEED,
            100,
            "пост",
            social_post::PostAudience {
                id: "pub-2".into(),
                epoch: 1,
                spec: Audience::Public,
            },
            vec![],
        )
        .unwrap();
        assert_eq!(
            channel.accept_post(&other_channel).unwrap_err(),
            PublicChannelError::WrongChannel
        );

        let foreign_author = social_post::compose(
            OTHER_SEED,
            100,
            "пост",
            social_post::PostAudience {
                id: channel.id.clone(),
                epoch: 1,
                spec: Audience::Public,
            },
            vec![],
        )
        .unwrap();
        assert_eq!(
            channel.accept_post(&foreign_author).unwrap_err(),
            PublicChannelError::NotCreator
        );
    }

    fn public_post(seed: &str, channel_id: &str, ts: u64, body: &str) -> SignedPost {
        social_post::compose(
            seed,
            ts,
            body,
            social_post::PostAudience {
                id: channel_id.into(),
                epoch: 1,
                spec: Audience::Public,
            },
            vec![],
        )
        .unwrap()
    }

    #[test]
    fn public_feed_orders_and_deduplicates_posts() {
        let channel = PublicChannel::create("pub-1", CREATOR_SEED, "Публичный", "", 100).unwrap();
        let mut feed = PublicFeed::new(channel).unwrap();

        let first = public_post(CREATOR_SEED, "pub-1", 100, "первый");
        assert!(feed.publish(first.clone()).unwrap());
        assert!(!feed.publish(first).unwrap(), "повтор не создаёт дубликат");
        assert_eq!(feed.posts.len(), 1);

        let second = public_post(CREATOR_SEED, "pub-1", 200, "второй");
        assert!(feed.publish(second).unwrap());
        assert_eq!(feed.latest(1)[0].post.body, "второй");
        assert_eq!(feed.latest(10).len(), 2);
    }

    #[test]
    fn public_feed_rejects_private_posts_and_foreign_channels() {
        let channel = PublicChannel::create("pub-1", CREATOR_SEED, "Публичный", "", 100).unwrap();
        let mut feed = PublicFeed::new(channel).unwrap();

        let private = social_post::compose(
            CREATOR_SEED,
            100,
            "приватный",
            social_post::PostAudience {
                id: "pub-1".into(),
                epoch: 1,
                spec: Audience::AllContacts,
            },
            vec![],
        )
        .unwrap();
        assert_eq!(
            feed.publish(private).unwrap_err(),
            PublicFeedError::Channel(PublicChannelError::NotPublic)
        );

        let foreign = public_post(CREATOR_SEED, "pub-2", 100, "чужой канал");
        assert_eq!(
            feed.publish(foreign).unwrap_err(),
            PublicFeedError::Channel(PublicChannelError::WrongChannel)
        );
    }

    #[test]
    fn public_feed_roundtrip_and_rejects_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("public-feed.json");
        let channel = PublicChannel::create("pub-1", CREATOR_SEED, "Публичный", "", 100).unwrap();
        let mut feed = PublicFeed::new(channel).unwrap();
        feed.publish(public_post(CREATOR_SEED, "pub-1", 100, "первый"))
            .unwrap();
        feed.publish(public_post(CREATOR_SEED, "pub-1", 200, "второй"))
            .unwrap();
        feed.save_to(&path).unwrap();

        let loaded = PublicFeed::load_from(&path).unwrap().unwrap();
        assert_eq!(loaded.posts.len(), 2);
        assert_eq!(loaded.latest(1)[0].post.body, "второй");
        assert!(loaded.verify().is_ok());

        let tampered = std::fs::read_to_string(&path)
            .unwrap()
            .replace("второй", "подмена");
        std::fs::write(&path, tampered).unwrap();
        assert!(matches!(
            PublicFeed::load_from(&path),
            Err(PublicFeedError::Channel(PublicChannelError::BadPost))
        ));
    }

    #[test]
    fn missing_public_feed_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(PublicFeed::load_from(&dir.path().join("none.json"))
            .unwrap()
            .is_none());
    }

    fn catalog(creator_seed: &str, kopecks: u64) -> CreatorCatalog {
        CreatorCatalog {
            creator: fp(creator_seed),
            plans: vec![CreatorPlan {
                plan: "monthly".into(),
                title: "Месяц".into(),
                kind: EntitlementKind::Channel,
                months: 1,
                kopecks,
                currency: "RUB".into(),
            }],
            sig: String::new(),
        }
    }

    #[test]
    fn public_feed_accepts_only_creator_signed_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("public-feed.json");
        let channel = PublicChannel::create("pub-1", CREATOR_SEED, "Публичный", "", 100).unwrap();
        let mut feed = PublicFeed::new(channel).unwrap();
        let signed = sign_creator_catalog(&catalog(CREATOR_SEED, 29_900), CREATOR_SEED).unwrap();
        feed.set_catalog(signed.clone()).unwrap();
        feed.save_to(&path).unwrap();

        let loaded = PublicFeed::load_from(&path).unwrap().unwrap();
        assert_eq!(loaded.catalog.as_ref().unwrap().sig, signed.sig);

        // Подмена цены на диске ломает подпись, а не превращается в новый тариф.
        let tampered = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\"kopecks\":29900", "\"kopecks\":100");
        std::fs::write(&path, tampered).unwrap();
        assert!(matches!(
            PublicFeed::load_from(&path),
            Err(PublicFeedError::Catalog(CreatorCatalogError::BadSignature))
        ));
    }

    #[test]
    fn catalog_of_another_creator_is_rejected() {
        let channel = PublicChannel::create("pub-1", CREATOR_SEED, "Публичный", "", 100).unwrap();
        let mut feed = PublicFeed::new(channel).unwrap();
        let foreign = sign_creator_catalog(&catalog(OTHER_SEED, 29_900), OTHER_SEED).unwrap();
        assert_eq!(
            feed.set_catalog(foreign),
            Err(PublicFeedError::Catalog(CreatorCatalogError::WrongCreator))
        );
        assert!(feed.catalog.is_none(), "чужой каталог не сохраняется");
    }

    fn paid_access() -> ChannelAccess {
        let mut channel = channel();
        channel.subscribe(&fp(SUBJECT_SEED));
        let token = token(&channel, EntitlementKind::Channel);
        channel
            .access(&token, &issuer(), &fp(SUBJECT_SEED), 2_000)
            .unwrap()
    }

    #[test]
    fn channel_payload_roundtrip_uses_epoch_key() {
        let access = paid_access();
        let sealed = seal_channel_payload(&access, "Платный пост".as_bytes()).unwrap();
        assert!(!sealed.contains("Платный"));
        assert_eq!(
            open_channel_payload(&access, &sealed).unwrap(),
            "Платный пост".as_bytes()
        );
    }

    #[test]
    fn channel_payload_is_bound_to_channel_epoch_and_key() {
        let access = paid_access();
        let sealed = seal_channel_payload(&access, b"secret").unwrap();

        let other_channel = ChannelAccess::from_key("paid:other", access.epoch(), *access.key());
        assert_eq!(
            open_channel_payload(&other_channel, &sealed),
            Err(ChannelCryptoError::Decrypt)
        );

        let other_epoch = ChannelAccess::from_key(access.audience_id(), access.epoch() + 1, *access.key());
        assert_eq!(
            open_channel_payload(&other_epoch, &sealed),
            Err(ChannelCryptoError::Decrypt)
        );

        let other_key = ChannelAccess::from_key(access.audience_id(), access.epoch(), [7u8; 32]);
        assert_eq!(
            open_channel_payload(&other_key, &sealed),
            Err(ChannelCryptoError::Decrypt)
        );

        let mut bytes = hex::decode(&sealed).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        assert_eq!(
            open_channel_payload(&access, &hex::encode(bytes)),
            Err(ChannelCryptoError::Decrypt)
        );
        assert_eq!(
            open_channel_payload(&access, "not-hex"),
            Err(ChannelCryptoError::BadWire)
        );
    }

    fn signed_post(channel_id: &str, epoch: u64, ts: u64, body: &str) -> SignedPost {
        social_post::compose(
            CREATOR_SEED,
            ts,
            body.to_string(),
            social_post::PostAudience {
                id: channel_id.into(),
                epoch,
                spec: Audience::Sphere {
                    id: channel_id.into(),
                },
            },
            vec![],
        )
        .unwrap()
    }

    #[test]
    fn paid_feed_accepts_only_signed_posts_of_its_channel() {
        let mut feed = PaidFeed::new("chan-1");
        let post = signed_post("chan-1", 1, 1_000, "ciphertext");
        assert!(feed.publish(post.clone()).unwrap());
        assert!(!feed.publish(post).unwrap(), "повтор не дублируется");

        let mut tampered = signed_post("chan-1", 1, 1_001, "ciphertext");
        tampered.post.body = "other".into();
        assert_eq!(feed.publish(tampered), Err(PaidFeedError::BadPost));

        assert_eq!(
            feed.publish(signed_post("chan-2", 1, 1_002, "x")),
            Err(PaidFeedError::WrongChannel)
        );
        feed.verify().unwrap();
    }

    #[test]
    fn paid_feed_roundtrip_is_private_and_tamper_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paid-posts").join("chan-1.json");
        let mut feed = PaidFeed::new("chan-1");
        feed.publish(signed_post("chan-1", 1, 1_000, "ciphertext"))
            .unwrap();
        feed.save_to(&path).unwrap();
        assert_eq!(PaidFeed::load_from(&path).unwrap().posts.len(), 1);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "лента с шифротекстом не читается другими");
        }

        let mut bytes = std::fs::read(&path).unwrap();
        let pos = bytes.windows(4).position(|w| w == b"ciph").unwrap();
        bytes[pos] = b'C';
        std::fs::write(&path, &bytes).unwrap();
        assert!(
            PaidFeed::load_from(&path).is_err(),
            "подмена тела ломает подпись"
        );
    }

    fn bundle_value(
        creator: &Author,
        subject: &Fingerprint,
        channel_id: &str,
        epoch: u64,
        posts: Vec<SignedPost>,
    ) -> serde_json::Value {
        serde_json::json!({
            "v": PAID_BUNDLE_VERSION,
            "channel_id": channel_id,
            "title": "Платный",
            "creator": creator,
            "token": {
                "v": 1,
                "kind": "channel",
                "creator": creator.fp,
                "subject": subject,
                "plan": "monthly",
                "key_id": "key-id",
                "period_start": 1_000,
                "period_end": 2_000,
                "issued_at": 1_000,
                "payment_id": "",
                "sig": ""
            },
            "wrapped": {
                "audience_id": format!("paid:{channel_id}"),
                "epoch": epoch,
                "from_x25519": "aa",
                "wire": "bb",
                "header": {}
            },
            "posts": posts
        })
    }

    #[test]
    fn paid_bundle_shape_checks_channel_epoch_and_author() {
        let creator = Author::from_public_key_hex(&signing::public_key_hex(CREATOR_SEED).unwrap())
            .unwrap();
        let subject = fp(SUBJECT_SEED);
        let value = bundle_value(
            &creator,
            &subject,
            "chan-1",
            2,
            vec![signed_post("chan-1", 2, 1_000, "ciphertext")],
        );
        let bundle: PaidBundle = serde_json::from_value(value.clone()).unwrap();
        bundle.verify_shape().unwrap();

        let mut other_channel = value.clone();
        other_channel["wrapped"]["audience_id"] = serde_json::json!("paid:chan-2");
        let bundle: PaidBundle = serde_json::from_value(other_channel).unwrap();
        assert_eq!(bundle.verify_shape(), Err(PaidBundleError::WrongChannel));

        let mut other_epoch = value.clone();
        other_epoch["posts"] = serde_json::json!([signed_post("chan-1", 1, 1_000, "ciphertext")]);
        let bundle: PaidBundle = serde_json::from_value(other_epoch).unwrap();
        assert_eq!(bundle.verify_shape(), Err(PaidBundleError::WrongEpoch));

        let mut foreign_author = value;
        foreign_author["creator"] = serde_json::json!({
            "fp": fp(OTHER_SEED),
            "pub_key": signing::public_key_hex(OTHER_SEED).unwrap(),
        });
        let bundle: PaidBundle = serde_json::from_value(foreign_author).unwrap();
        assert_eq!(bundle.verify_shape(), Err(PaidBundleError::WrongCreator));
    }

    #[test]
    fn paid_inbox_roundtrip_keeps_bundles_by_channel() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("paid-inbox.json");
        let creator = Author::from_public_key_hex(&signing::public_key_hex(CREATOR_SEED).unwrap())
            .unwrap();
        let subject = fp(SUBJECT_SEED);
        let mut inbox = PaidInbox::new();
        for id in ["chan-1", "chan-2"] {
            let value = bundle_value(
                &creator,
                &subject,
                id,
                1,
                vec![signed_post(id, 1, 1_000, "ciphertext")],
            );
            inbox.upsert(serde_json::from_value(value).unwrap());
        }
        inbox.save_to(&path).unwrap();
        let loaded = PaidInbox::load_from(&path).unwrap();
        assert!(loaded.get("chan-1").is_some());
        assert!(loaded.get("chan-2").is_some());
        assert_eq!(loaded.iter().count(), 2);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "права и обёрнутые ключи не читаются другими");
        }
    }

    fn bundle() -> PaidBundle {
        let creator = Author::from_public_key_hex(&signing::public_key_hex(CREATOR_SEED).unwrap())
            .unwrap();
        serde_json::from_value(bundle_value(
            &creator,
            &fp(SUBJECT_SEED),
            "chan-1",
            1,
            vec![signed_post("chan-1", 1, 1_000, "ciphertext")],
        ))
        .unwrap()
    }

    #[test]
    fn bundle_wire_roundtrip_keeps_the_bundle() {
        let bundle = bundle();
        let wire = bundle_wire_json(&bundle).unwrap();
        assert!(wire.contains(PAID_BUNDLE_DOMAIN));
        let parsed = parse_bundle_wire_json(&wire).unwrap();
        assert_eq!(parsed.channel_id, bundle.channel_id);
        assert_eq!(parsed.token.subject, bundle.token.subject);
        assert_eq!(parsed.posts.len(), 1);
    }

    #[test]
    fn foreign_or_tampered_payload_is_not_a_bundle() {
        assert_eq!(
            parse_bundle_wire_json(r#"{"domain":"something-else","bundle":{}}"#).unwrap_err(),
            PaidBundleError::ForeignPayload
        );
        assert_eq!(
            parse_bundle_wire_json(r#"{"hello":"world"}"#).unwrap_err(),
            PaidBundleError::ForeignPayload
        );
        let mut wire: serde_json::Value =
            serde_json::from_str(&bundle_wire_json(&bundle()).unwrap()).unwrap();
        wire["bundle"]["channel_id"] = serde_json::json!("chan-2");
        assert_eq!(
            parse_bundle_wire_json(&wire.to_string()).unwrap_err(),
            PaidBundleError::WrongChannel,
            "подмена канала внутри payload отклоняется формой пакета"
        );
    }

    #[test]
    fn delivery_id_is_stable_and_changes_with_the_period() {
        let bundle = bundle();
        assert_eq!(bundle_delivery_id(&bundle), bundle_delivery_id(&bundle));
        let mut renewed = bundle.clone();
        renewed.token.period_end += 86_400;
        assert_ne!(bundle_delivery_id(&bundle), bundle_delivery_id(&renewed));
    }
}
