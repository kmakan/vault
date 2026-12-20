//! Vault Sfera — композиционный корень (ADR-006 §9).
//!
//! Единственное место, где фичи видят друг друга. Здесь НЕТ правил: форма,
//! подпись, права, ротация ключей и ретраи живут в своих крейтах. Корень только
//! держит состояние каждой фичи и связывает его с портами (хранилище,
//! отправитель). Стрелки: `social-app → все фичи`, `фича ↛ фича`.
//!
//! Бюджет — 300 строк (ratchet ADR-006 §9.5). Время приходит аргументом `now`:
//! корень не читает системные часы, поэтому сценарии детерминированы.

use std::collections::BTreeMap;
use std::sync::Arc;

use social_audience::AudienceKeys;
use social_contacts::ContactBook;
use social_delivery::SenderKeyMaterial;
use social_feed::Feed;
use social_post::PostError;
use social_profile::{ProfileBook, ProfileError};
mod profile_publish;
mod profile_receive;
pub use profile_receive::ReceivedEnvelope;
mod presence_publish;
mod story_publish;
mod room_publish;
mod discussion;
mod post_delivery;
mod delivery_report;
mod order_crm;
mod order_quote;
mod order_amounts;
mod order_refunds;
mod business_transport;
use social_sync::{ingest, DrainReport, Outbox, Quota, QuotaError, RetryPolicy};
use storage_api::BlobStore;

// Типы домена реэкспортируются корнем: social-ffi → social-app, не в обход.
pub use social_account::Identity;
pub use social_audience::MembershipChange;
pub use social_contacts::ContactRecord;
pub use social_feed::PostId;
pub use social_model::{Author, Fingerprint};
pub use social_post::{MediaRef, PostAudience, SignedPost};
pub use social_profile::{AvatarRef, ProfileLink, SignedProfile};
pub use social_profile::UpsertOutcome as ProfileUpsertOutcome;
pub use social_rights::{Access, Audience, Role};
pub use delivery_report::{DeliveryBook, DeliveryKind, DeliveryReport, RecipientOutcome, RecipientStatus};
pub use order_crm::{AutoReplyRule, OrderCrm};
pub use order_quote::{InvoiceCheck, ItemsChange, OrderQuote, QuoteLine, MAX_QUOTE_LINES};
pub use order_amounts::OrderAmounts;
pub use order_refunds::RefundSummary;
pub use business_transport::{BusinessCardOutcome, MAX_PEER_CARDS};
pub use social_sync::{OutboxItem, SyncReport};
pub use storage_api::{StoreCaps, StoreKind};

/// Итог публикации: книга обновлена, а рассылка видна по числам.
#[derive(Clone, Debug)]
pub struct ProfilePublication {
    pub outcome: ProfileUpsertOutcome,
    pub sealed: usize,
    pub skipped: usize,
}

#[derive(Debug)]
pub enum AppError {
    Post(PostError),
    Profile(ProfileError),
    Discussion(social_discussion::DiscussionError),
    Quota(QuotaError),
    Canonical(String),
    UnknownAudience(String),
    Feed(String),
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Post(e) => write!(f, "post: {e}"),
            Self::Profile(e) => write!(f, "profile: {e}"),
            Self::Discussion(e) => write!(f, "discussion: {e}"),
            Self::Quota(e) => write!(f, "quota: {e}"),
            Self::Canonical(m) => write!(f, "canonical form failed: {m}"),
            Self::UnknownAudience(id) => write!(f, "unknown audience: {id}"),
            Self::Feed(e) => write!(f, "feed: {e}"),
        }
    }
}

impl std::error::Error for AppError {}

impl From<PostError> for AppError { fn from(e: PostError) -> Self { Self::Post(e) } }
impl From<ProfileError> for AppError { fn from(e: ProfileError) -> Self { Self::Profile(e) } }
impl From<social_discussion::DiscussionError> for AppError { fn from(e: social_discussion::DiscussionError) -> Self { Self::Discussion(e) } }
impl From<QuotaError> for AppError { fn from(e: QuotaError) -> Self { Self::Quota(e) } }
impl From<social_feed::FeedError> for AppError { fn from(e: social_feed::FeedError) -> Self { Self::Feed(e.to_string()) } }

/// Покупка подписки на платный канал, выведенная из оплаченного заказа.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelPurchase {
    /// Кто заплатил — ему и выдаётся право.
    pub buyer: Fingerprint,
    pub channel_id: String,
    /// Срок подписки из позиции заказа.
    pub months: u16,
    pub paid_kopecks: u64,
}

/// Покупка доступа к видео по SKU `video:<video_id>:<days>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoPurchase {
    pub buyer: Fingerprint,
    pub video_id: String,
    /// Срок доступа в днях из позиции заказа; 0 — навсегда.
    pub days: u32,
    pub paid_kopecks: u64,
}

/// `video:<64 hex>:<days>` — позиция заказа для платного видео.
#[must_use]
pub fn parse_video_sku(sku: &str) -> Option<(String, u32)> {
    let rest = sku.strip_prefix("video:")?;
    let (id, days) = rest.rsplit_once(':')?;
    if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let days: u32 = days.trim().parse().ok()?;
    if days > 3650 {
        return None;
    }
    Some((id.to_ascii_lowercase(), days))
}

/// `channel:<id>:<months>` — договорённость о позиции заказа для подписки./// `channel:<id>:<months>` — договорённость о позиции заказа для подписки.
///
/// Чужая позиция не ошибка приёма заказа, а просто не покупка канала: заказ
/// может быть про что угодно, право выдаётся только по этой форме.
#[must_use]
pub fn parse_channel_sku(sku: &str) -> Option<(String, u16)> {
    let rest = sku.strip_prefix("channel:")?;
    let (id, months) = rest.rsplit_once(':')?;
    if id.trim().is_empty() || id.contains(':') {
        return None;
    }
    let months: u16 = months.trim().parse().ok()?;
    if !(1..=36).contains(&months) {
        return None;
    }
    Some((id.to_string(), months))
}

/// Результат шифрования события обсуждения: что поставить в очередь и что
/// записать в отчёт о доставке. Одно значение, чтобы вызывающий не мог взять
/// конверты и забыть про недоступных получателей.
#[derive(Debug, Default)]
struct SealedDiscussion {
    entries: Vec<(String, String, String)>,
    sealed: usize,
    skipped: usize,
    recipients: Vec<RecipientStatus>,
}

/// Сборка приложения. Ничего не шифрует и не решает — только держит порты.
/// Сколько квитанций держим в книге.
pub const MAX_RECEIPTS: usize = 200;

/// Сколько заказов держим в очереди. Заявку создаёт вторая сторона, поэтому
/// без предела один контакт заполняет память устройства своими заказами.
pub const MAX_ORDERS: usize = 1_000;

/// Сколько квитанций возврата держим — по той же причине, что и квитанции.
pub const MAX_REFUNDS: usize = 200;

pub struct SferaApp {
    identity: Identity,
    feed: Feed,
    profiles: ProfileBook,
    /// Широкие профили v2 — отдельная книга; книга v1 не меняется.
    profiles_v2: social_profile::v2_book::ProfileBookV2,
    /// Последние подписанные presence (heartbeat) авторов по fp.
    presences: BTreeMap<String, social_model::presence::SignedPresence>,
    /// Вид собственного аккаунта (Person | Organization) — правило P3.
    account_kind: social_account::AccountKind,
    /// Истории 24 ч (подписанные, с истечением): все, свои и чужие.
    stories: Vec<social_model::story::SignedStory>,
    /// Голосовые комнаты (подписанные анонсы): свои и чужие.
    rooms: Vec<social_model::room::SignedRoom>,
    /// Стикер-паки (подписанные товары): свои и чужие.
    sticker_packs: Vec<social_model::sticker::SignedStickerPack>,
    /// Права доступа к платным стикер-пакам, выданные мне продавцом.
    entitlements: Vec<social_model::sticker::SignedEntitlement>,
    discussion: social_discussion::DiscussionBook,
    contacts: ContactBook,
    outbox: Outbox,
    audiences: BTreeMap<String, AudienceKeys>,
    store: Arc<dyn BlobStore>,
    peers: Vec<social_link::LinkedContact>,
    encryption: Option<SenderKeyMaterial>,
    own_encryption_public: Option<(String, String)>,
    own_delivery_address: String,
    license: Option<social_license::LicenseGrant>,
    link_device_cert: Option<social_device::DeviceCert>,
    business_card: Option<social_business::SignedBusinessCard>,
    /// Подписанные карточки контактов: каталог продавца после приёма почты.
    peer_cards: BTreeMap<String, social_business::SignedBusinessCard>,
    orders: social_orders::OrderQueue,
    crm: OrderCrm,
    staff: social_staff::StaffBook,
    audit: Vec<social_staff::SignedAuditEntry>,
    receipts: Vec<social_receipt::SignedPaymentReceipt>,
    payment_provider: Option<Author>,
    refunds: Vec<social_receipt::SignedRefundReceipt>,
    /// Отчёт о доставке собственных постов: только знание отправителя.
    delivery: DeliveryBook,
    /// Требовать квитанцию провайдера для выполнения заказа.
    ///
    /// По умолчанию выключено: личная продажа «наличными» закрывается
    /// словом продавца. Включается там, где продавец не хочет верить
    /// подписи клиента «я оплатил».
    require_receipt: bool,
}

impl std::fmt::Debug for SferaApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SferaApp")
            .field("identity", &self.identity)
            .field("feed", &self.feed.len())
            .field("profiles", &self.profiles.len())
            .field("outbox", &self.outbox.len())
            .field("audiences", &self.audiences.keys())
            .finish_non_exhaustive()
    }
}

impl SferaApp {
    /// Собрать приложение из идентичности, порта хранилища и политик.
    pub fn new(
        identity: Identity,
        store: Arc<dyn BlobStore>,
        retry: RetryPolicy,
        quota: Quota,
    ) -> Self {
        Self {
            identity,
            feed: Feed::new(),
            profiles: ProfileBook::new(),
            profiles_v2: social_profile::v2_book::ProfileBookV2::new(),
            presences: BTreeMap::new(),
            account_kind: social_account::AccountKind::Person,
            stories: Vec::new(),
            rooms: Vec::new(),
            sticker_packs: Vec::new(),
            entitlements: Vec::new(),
            discussion: social_discussion::DiscussionBook::new(),
            contacts: ContactBook::new(),
            outbox: Outbox::new(retry, quota),
            audiences: BTreeMap::new(),
            store,
            peers: Vec::new(),
            encryption: None,
            own_encryption_public: None,
            own_delivery_address: String::new(),
            license: None,
            link_device_cert: None,
            business_card: None,
            peer_cards: BTreeMap::new(),
            orders: social_orders::OrderQueue::new(),
            crm: OrderCrm::new(),
            staff: social_staff::StaffBook::new(),
            audit: Vec::new(),
            receipts: Vec::new(),
            payment_provider: None,
            refunds: Vec::new(),
            delivery: DeliveryBook::new(),
            require_receipt: false,
        }
    }

    pub(crate) fn restore_feed_snapshot(
        &mut self,
        entries: Vec<social_feed::FeedEntry>,
    ) -> Result<(), AppError> {
        self.feed = Feed::restore(entries)?;
        Ok(())
    }

    pub(crate) fn previous_outbox(&self) -> &Outbox {
        &self.outbox
    }

    pub(crate) fn replace_outbox(&mut self, outbox: Outbox) {
        self.outbox = outbox;
    }

    /// Материал собственного E2E-отправителя только для композиции внутри ядра.
    pub(crate) fn encryption_material(&self) -> Option<&SenderKeyMaterial> {
        self.encryption.as_ref()
    }

    /// Адресные ключи уже проверенных контактов; только чтение для композиции.
    pub(crate) fn peers(&self) -> &[social_link::LinkedContact] {
        &self.peers
    }

    /// Публичные ключи получателей из проверенного bundle связывания.
    pub fn set_link_contacts(&mut self, peers: Vec<social_link::LinkedContact>) {
        self.peers = peers;
    }

    /// Сертификат устройства из проверенного bundle связывания (ADR-006 §8).
    /// Хранится отдельно от контактов: лицензия подписывается этим устройством.
    pub fn set_link_device_cert(&mut self, cert: social_device::DeviceCert) {
        self.link_device_cert = Some(cert);
    }

    /// Сертификат устройства, если аккаунт связал это устройство.
    pub fn link_device_cert(&self) -> Option<&social_device::DeviceCert> {
        self.link_device_cert.as_ref()
    }

    /// Объединить проверенные адресные ключи без потери уже известных.
    pub fn merge_link_contacts(&mut self, peers: impl IntoIterator<Item = social_link::LinkedContact>) {
        for peer in peers {
            if let Some(index) = self.peers.iter().position(|known| known.fp.same(&peer.fp)) {
                self.peers[index] = peer;
            } else {
                self.peers.push(peer);
            }
        }
        self.peers.sort_by(|a, b| a.fp.as_str().cmp(b.fp.as_str()));
        self.peers.dedup_by(|a, b| a.fp.same(&b.fp));
    }

    /// Публичная подпись собственного транспортного адреса для делегирования
    /// участникам обсуждения. Приватные ключи сюда не попадают.
    pub fn set_own_delivery(&mut self, address: String) {
        self.own_delivery_address = address;
    }

    pub fn own_delivery_material(&self) -> Result<social_delivery::RecipientKeyMaterial, AppError> {
        let sender = self.own_encryption_public.as_ref().ok_or_else(|| {
            social_discussion::DiscussionError::DeliveryUnavailable("owner encryption is unavailable".into())
        })?;
        if self.own_delivery_address.trim().is_empty() {
            return Err(social_discussion::DiscussionError::DeliveryUnavailable(
                "owner transport address is unavailable".into(),
            ).into());
        }
        Ok(social_delivery::RecipientKeyMaterial {
            fp: self.identity.fingerprint().clone(),
            x25519_public_hex: sender.0.clone(),
            pq_ek_b64: sender.1.clone(),
            address: self.own_delivery_address.clone(),
        })
    }

    /// Только публичная адресная часть книги; приватный ключ не выдаётся.
    pub fn link_contacts(&self) -> &[social_link::LinkedContact] {
        &self.peers
    }

    /// Свой ключ шифрования Sfera. Приватный ключ мессенджера сюда не копируется.
    pub fn set_encryption_identity(&mut self, sender: SenderKeyMaterial) {
        self.encryption = Some(sender);
    }

    /// Публичная часть того же ключа, отдельно от приватного sender material.
    pub fn set_own_encryption_public(&mut self, x25519_public_hex: String, pq_ek_b64: String) {
        self.own_encryption_public = Some((x25519_public_hex, pq_ek_b64));
    }

    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    pub fn feed(&self) -> &Feed {
        &self.feed
    }

    pub fn profiles(&self) -> &ProfileBook {
        &self.profiles
    }

    pub fn profiles_v2(&self) -> &social_profile::v2_book::ProfileBookV2 {
        &self.profiles_v2
    }

    pub fn discussion(&self) -> &social_discussion::DiscussionBook {
        &self.discussion
    }

    /// Комментарий к чужому посту сначала идёт его владельцу. Локальная
    /// книга комментатора не используется для «выдачи» полной аудитории.
    pub fn comment_on_post(
        &mut self,
        id: &PostId,
        parent_id: Option<String>,
        ts: u64,
        body: &str,
        media: Vec<social_post::MediaRef>,
        now: u64,
    ) -> Result<social_discussion::SignedComment, AppError> {
        let post = self.feed.get(id).ok_or(social_discussion::DiscussionError::UnknownPost)?.post.clone();
        discussion::local_participant_access(&post, &self.contacts, self.identity.fingerprint())?;
        let target = discussion::target(&post)?;
        let comment_id = social_discussion::new_comment_id()?;
        let signed = social_discussion::compose_comment(
            self.identity.signing_seed(), &comment_id, target,
            parent_id, ts, body, media,
        )?;
        let own_post = post.post.author.fp.same(self.identity.fingerprint());
        let payload = if own_post {
            social_discussion::DiscussionPayload::SocialComment(signed.clone())
        } else {
            social_discussion::DiscussionPayload::CommentSubmission { comment: signed.clone(), post: post.clone() }
        };
        let sealed = self.seal_discussion(&post, &payload)?;
        self.discussion.insert_comment(signed.clone())?;
        self.enqueue_discussion(sealed.entries, now)?;
        // Комментарий не должен исчезать молча у части аудитории: тот же
        // отчёт, что и у поста, иначе «аналитика доставки» врёт про посты
        // и молчит про ответы.
        self.record_delivery(DeliveryReport {
            id: format!("comment:{comment_id}"),
            kind: DeliveryKind::Comment,
            ts: now,
            sealed: sealed.sealed,
            skipped: sealed.skipped,
            failed: 0,
            recipients: sealed.recipients,
        });
        Ok(signed)
    }

    pub fn react_to_post(
        &mut self,
        id: &PostId,
        emoji: &str,
        removed: bool,
        now: u64,
    ) -> Result<social_discussion::SignedReaction, AppError> {
        let post = self.feed.get(id).ok_or(social_discussion::DiscussionError::UnknownPost)?.post.clone();
        discussion::local_participant_access(&post, &self.contacts, self.identity.fingerprint())?;
        let target = discussion::target(&post)?;
        let version = self.discussion.next_reaction_version(&target, self.identity.fingerprint(), emoji);
        let signed = social_discussion::compose_reaction(
            self.identity.signing_seed(), target, emoji, version, removed,
        )?;
        let own_post = post.post.author.fp.same(self.identity.fingerprint());
        let payload = if own_post {
            social_discussion::DiscussionPayload::SocialReaction(signed.clone())
        } else {
            social_discussion::DiscussionPayload::ReactionSubmission { reaction: signed.clone(), post: post.clone() }
        };
        let sealed = self.seal_discussion(&post, &payload)?;
        self.discussion.insert_reaction(signed.clone())?;
        self.enqueue_discussion(sealed.entries, now)?;
        // Один отчёт на пост, а не на каждое нажатие: иначе реакции вытесняют
        // из книги отчёты о постах (REPORT_LIMIT).
        self.record_delivery(DeliveryReport {
            id: format!("reaction:{}", id.to_hex()),
            kind: DeliveryKind::Reaction,
            ts: now,
            sealed: sealed.sealed,
            skipped: sealed.skipped,
            failed: 0,
            recipients: sealed.recipients,
        });
        Ok(signed)
    }

    fn seal_discussion(
        &self, post: &SignedPost, payload: &social_discussion::DiscussionPayload,
    ) -> Result<SealedDiscussion, AppError> {
        let own_post = post.post.author.fp.same(self.identity.fingerprint());
        let Some(sender) = self.encryption.as_ref() else {
            if own_post { return Ok(SealedDiscussion::default()); }
            return Err(social_discussion::DiscussionError::DeliveryUnavailable(
                "sender encryption identity is unavailable".into()).into());
        };
        // Список адресатов нужен ДО шифрования: из `SealReport` видно только
        // тех, кому конверт не построен, а имя поставленного в очередь
        // получателя берётся отсюда. Адрес и содержимое в отчёт не попадают.
        let targets: Vec<social_link::LinkedContact> = if own_post {
            discussion::recipients(post, &self.contacts, &self.peers)
        } else {
            self.peers
                .iter()
                .find(|peer| peer.fp.same(&post.post.author.fp))
                .cloned()
                .into_iter()
                .collect()
        };
        let report = if own_post {
            discussion::seal_to(&targets, sender, payload)?
        } else {
            discussion::seal_submission_to_author(post, &self.peers, sender, payload)?
        };
        // Недоступность получателей больше не уходит в stderr: её читает
        // отчёт о доставке, тем же путём, что и для постов.
        let outcomes = targets
            .iter()
            .map(|peer| RecipientStatus {
                fp: peer.fp.as_str().to_string(),
                outcome: if report
                    .skipped
                    .iter()
                    .any(|skipped| skipped == peer.fp.as_str())
                {
                    RecipientOutcome::SkippedNoMaterial
                } else {
                    RecipientOutcome::Sealed
                },
            })
            .collect();
        Ok(SealedDiscussion {
            sealed: report.entries.len(),
            skipped: report.skipped.len(),
            recipients: outcomes,
            entries: report
                .entries
                .into_iter()
                .filter(|(_, address, _)| !address.trim().is_empty())
                .collect(),
        })
    }

    fn enqueue_discussion(&mut self, entries: Vec<(String, String, String)>, now: u64) -> Result<(), AppError> {
        for (id, address, wire) in entries {
            self.outbox.enqueue_envelope(id, address, wire, false, now)?;
        }
        Ok(())
    }

    fn receive_submission(
        &mut self, post: SignedPost, actor: &social_model::Fingerprint, ts: u64,
        comment: Option<social_discussion::SignedComment>,
        reaction: Option<social_discussion::SignedReaction>,
    ) -> Result<social_discussion::EventOutcome, AppError> {
        if !post.post.author.fp.same(self.identity.fingerprint()) {
            return Err(social_discussion::DiscussionError::NotPostAuthor.into());
        }
        let id = PostId::from_post(&post.post)?;
        let known = self.feed.get(&id).ok_or(social_discussion::DiscussionError::UnknownPost)?;
        if known.post != post { return Err(social_discussion::DiscussionError::AttestationMismatch.into()); }
        discussion::participant_access(&post, &self.contacts, actor)?;
        let (outcome, payload) = if let Some(signed) = comment {
            let outcome = self.discussion.insert_comment(signed.clone())?;
            let attested = social_discussion::attest_comment(self.identity.signing_seed(), signed, post, ts)?;
            (outcome, social_discussion::DiscussionPayload::CommentAttestation(attested))
        } else if let Some(signed) = reaction {
            let outcome = self.discussion.insert_reaction(signed.clone())?;
            let attested = social_discussion::attest_reaction(self.identity.signing_seed(), signed, post, ts)?;
            (outcome, social_discussion::DiscussionPayload::ReactionAttestation(attested))
        } else {
            return Err(social_discussion::DiscussionError::BadId("empty discussion submission".into()).into());
        };
        if outcome != social_discussion::EventOutcome::Duplicate {
            let post = self.feed.get(&id).expect("checked post").post.clone();
            let recipients = discussion::recipients(&post, &self.contacts, &self.peers);
            let entries = self.seal_discussion(&post, &payload)?;
            self.enqueue_discussion(entries.entries, ts)?;
            if let Some(link) = self.peers.iter().find(|peer| peer.fp.same(actor)).cloned() {
                let owner = self.own_delivery_material()?;
                let author = social_model::Author::from_public_key_hex(&link.pub_key)
                    .map_err(social_discussion::DiscussionError::BadAuthor)?;
                let material = social_delivery::RecipientKeyMaterial::from_linked(&link);
                let delegated = social_discussion::delegate_peer(
                    self.identity.signing_seed(), post.clone(), author, material, ts, owner,
                )?;
                let payload = social_discussion::DiscussionPayload::PeerDelegate(delegated);
                let entries = discussion::seal_to(
                    &recipients,
                    self.encryption.as_ref().ok_or_else(|| social_discussion::DiscussionError::DeliveryUnavailable(
                        "owner encryption is unavailable".into(),
                    ))?,
                    &payload,
                )?;
                self.enqueue_discussion(entries.entries, ts)?;
            }
        }
        Ok(outcome)
    }

    fn receive_attested_comment(
        &mut self, attested: social_discussion::CommentAttestation,
    ) -> Result<social_discussion::EventOutcome, AppError> {
        let id = PostId::from_post(&attested.post.post)?;
        let post = self.feed.get(&id).ok_or(social_discussion::DiscussionError::UnknownPost)?;
        if post.post != attested.post { return Err(social_discussion::DiscussionError::AttestationMismatch.into()); }
        // Подпись владельца поста уже проверена parse_envelope_json. Права
        // специально не переоцениваются неполной книгой этого получателя.
        Ok(self.discussion.insert_comment(attested.comment)?)
    }

    fn receive_attested_reaction(
        &mut self, attested: social_discussion::ReactionAttestation,
    ) -> Result<social_discussion::EventOutcome, AppError> {
        let id = PostId::from_post(&attested.post.post)?;
        let post = self.feed.get(&id).ok_or(social_discussion::DiscussionError::UnknownPost)?;
        if post.post != attested.post { return Err(social_discussion::DiscussionError::AttestationMismatch.into()); }
        Ok(self.discussion.insert_reaction(attested.reaction)?)
    }

    fn receive_peer_delegate(
        &mut self, delegated: social_discussion::PeerDelegate,
    ) -> Result<social_discussion::EventOutcome, AppError> {
        let id = PostId::from_post(&delegated.post.post)?;
        let known = self.feed.get(&id).ok_or(social_discussion::DiscussionError::UnknownPost)?;
        if known.post != delegated.post {
            return Err(social_discussion::DiscussionError::AttestationMismatch.into());
        }
        let record = social_contacts::ContactRecord::contact(
            delegated.actor.fp.clone(), Role::Friend, vec![], true,
        );
        self.contacts_mut().upsert(record);
        self.merge_link_contacts([
            social_link::LinkedContact {
                fp: delegated.owner.fp.clone(),
                pub_key: delegated.post.post.author.pub_key.clone(),
                label: String::new(),
                x25519_pub: delegated.owner.x25519_public_hex,
                pq_ek: delegated.owner.pq_ek_b64,
                address: delegated.owner.address,
            },
            social_link::LinkedContact {
                fp: delegated.actor.fp,
                pub_key: delegated.actor.pub_key,
                label: String::new(),
                x25519_pub: delegated.encryption.x25519_public_hex,
                pq_ek: delegated.encryption.pq_ek_b64,
                address: delegated.encryption.address,
            },
        ]);
        Ok(social_discussion::EventOutcome::Updated)
    }

    pub fn receive_discussion_payload(
        &mut self, payload: social_discussion::DiscussionPayload, now: u64,
    ) -> Result<social_discussion::EventOutcome, AppError> {
        use social_discussion::DiscussionPayload as Payload;
        match payload {
            Payload::SocialComment(signed) => {
                let id = signed.comment.target.post_id.to_hex().parse()
                    .map_err(|_| social_discussion::DiscussionError::UnknownPost)?;
                self.receive_comment(&id, signed)
            }
            Payload::SocialReaction(signed) => {
                let id = signed.reaction.target.post_id.to_hex().parse()
                    .map_err(|_| social_discussion::DiscussionError::UnknownPost)?;
                self.receive_reaction(&id, signed)
            }
            Payload::CommentSubmission { comment, post } => {
                let actor = comment.comment.author.fp.clone();
                self.receive_submission(post, &actor, now, Some(comment), None)
            }
            Payload::ReactionSubmission { reaction, post } => {
                let actor = reaction.reaction.author.fp.clone();
                self.receive_submission(post, &actor, now, None, Some(reaction))
            }
            Payload::CommentAttestation(attested) => self.receive_attested_comment(attested),
            Payload::ReactionAttestation(attested) => self.receive_attested_reaction(attested),
            Payload::PeerDelegate(delegated) => self.receive_peer_delegate(delegated),
        }
    }

    pub fn receive_discussion_envelope(
        &mut self,
        envelope: &social_delivery::SealedEnvelope,
        x25519_private: &str,
        pq_seed: &str,
    ) -> Result<social_discussion::EventOutcome, AppError> {
        let plaintext = social_delivery::open_payload(envelope, x25519_private, &envelope.from_x25519, pq_seed)
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        let payload = social_discussion::parse_envelope_json(&plaintext)?;
        self.receive_discussion_payload(payload, 0)
    }

    pub fn receive_comment(
        &mut self,
        post_id: &PostId,
        signed: social_discussion::SignedComment,
    ) -> Result<social_discussion::EventOutcome, AppError> {
        let post = self.feed.get(post_id).map(|e| &e.post);
        Ok(discussion::receive_comment(&mut self.discussion, post, &self.contacts, signed)?)
    }

    pub fn receive_reaction(
        &mut self,
        post_id: &PostId,
        signed: social_discussion::SignedReaction,
    ) -> Result<social_discussion::EventOutcome, AppError> {
        let post = self.feed.get(post_id).map(|e| &e.post);
        Ok(discussion::receive_reaction(&mut self.discussion, post, &self.contacts, signed)?)
    }

    pub(crate) fn profiles_mut(&mut self) -> &mut ProfileBook {
        &mut self.profiles
    }

    pub(crate) fn outbox_mut(&mut self) -> &mut Outbox {
        &mut self.outbox
    }

    pub fn feed_snapshot(&self) -> Vec<SignedPost> {
        self.feed.snapshot().into_iter().map(|entry| entry.post).collect()
    }

    pub fn restore_feed(&mut self, posts: Vec<SignedPost>, now: u64) -> Result<(), AppError> {
        let report = self.receive_posts(posts, now);
        if report.rejected > 0 {
            return Err(AppError::Canonical("stored post is invalid".into()));
        }
        Ok(())
    }

    /// Восстановить заказы после повторной проверки подписей.
    pub fn restore_orders(&mut self, orders: Vec<social_orders::SignedOrderEvent>) -> Result<(), AppError> {
        for order in orders {
            order.verify().map_err(|e| AppError::Canonical(format!("stored order: {e}")))?;
            self.orders.push(order);
        }
        Ok(())
    }

    /// Восстановить лицензию из snapshot.
    pub fn restore_license(&mut self, license: Option<social_license::LicenseGrant>) {
        self.license = license;
    }

    /// Восстановить карточку бизнеса из snapshot.
    pub fn restore_business_card(&mut self, card: Option<social_business::SignedBusinessCard>) {
        self.business_card = card;
    }

    /// Snapshot заказов для персистентности.
    pub fn orders_snapshot(&self) -> Vec<social_orders::SignedOrderEvent> {
        self.orders.snapshot()
    }

    /// Восстановить локальную книгу после повторной проверки каждой подписи.
    /// Права и привязку к известному посту проверяет тот же путь, что и сеть.
    pub fn restore_discussion(
        &mut self,
        comments: Vec<social_discussion::SignedComment>,
        reactions: Vec<social_discussion::SignedReaction>,
    ) -> Result<(), AppError> {
        // Своё событие проверяется локальным правилом участия (записи о себе в
        // книге контактов нет), чужое — строгой проверкой аудитории. Иначе
        // собственный комментарий к чужому посту не переживал бы рестарт.
        let own = self.identity.fingerprint().clone();
        for signed in comments {
            let id: PostId = signed.comment.target.post_id.to_hex().parse()
                .map_err(|_| social_discussion::DiscussionError::UnknownPost)?;
            let local = signed.comment.author.fp.same(&own);
            let post = self.feed.get(&id).map(|entry| &entry.post);
            discussion::receive_comment_for(&mut self.discussion, post, &self.contacts, signed, local)?;
        }
        for signed in reactions {
            let id: PostId = signed.reaction.target.post_id.to_hex().parse()
                .map_err(|_| social_discussion::DiscussionError::UnknownPost)?;
            let local = signed.reaction.author.fp.same(&own);
            let post = self.feed.get(&id).map(|entry| &entry.post);
            discussion::receive_reaction_for(&mut self.discussion, post, &self.contacts, signed, local)?;
        }
        Ok(())
    }

    pub fn contacts(&self) -> &ContactBook {
        &self.contacts
    }

    /// Изменение книги контактов — только через корень: правило состояния
    /// заявки живёт в social-contacts, корень не принимает решений.
    pub fn contacts_mut(&mut self) -> &mut ContactBook {
        &mut self.contacts
    }

    pub fn outbox(&self) -> &Outbox {
        &self.outbox
    }

    /// Положить готовый адресный конверт в исходящую очередь. Что за payload
    /// и кому — решает вызывающий слой; корень только хранит и отправляет.
    pub fn enqueue_envelope(
        &mut self,
        id: impl Into<String>,
        address: impl Into<String>,
        wire: impl Into<String>,
        now: u64,
    ) -> Result<(), AppError> {
        self.outbox.enqueue_envelope(id, address, wire, false, now)?;
        Ok(())
    }

    pub fn store(&self) -> &Arc<dyn BlobStore> {
        &self.store
    }

    pub fn audience(&self, id: &str) -> Option<&AudienceKeys> {
        self.audiences.get(id)
    }

    /// Все аудитории автора. Только чтение: состав и эпохи решает
    /// `social-audience`, корень их не пересчитывает.
    pub fn audiences(&self) -> impl Iterator<Item = &AudienceKeys> {
        self.audiences.values()
    }

    /// Зарегистрировать ключи аудитории (состояние фичи `social-audience`).
    pub fn put_audience(&mut self, keys: AudienceKeys) {
        self.audiences.insert(keys.audience_id().to_string(), keys);
    }

    /// Создать аудиторию с заданным составом: конструктор живёт в
    /// `social-audience`, корень только вызывает его.
    pub fn create_audience<I>(&mut self, id: impl Into<String>, members: I)
    where
        I: IntoIterator<Item = Fingerprint>,
    {
        self.put_audience(AudienceKeys::new(id, members));
    }

    /// Применить состав аудитории; ротацию решает `social-audience`.
    pub fn set_audience_members<I>(
        &mut self,
        id: &str,
        members: I,
    ) -> Result<MembershipChange, AppError>
    where
        I: IntoIterator<Item = Fingerprint>,
    {
        let keys = self
            .audiences
            .get_mut(id)
            .ok_or_else(|| AppError::UnknownAudience(id.to_string()))?;
        Ok(keys.apply_membership(members))
    }

    /// Принять контакт; переходы решают `social-contacts`.
    pub fn put_contact(&mut self, record: ContactRecord) {
        self.contacts.upsert(record);
    }

    /// Сменить роль принятого контакта; проверку состояния делает
    /// `social-contacts`, корень только передаёт вызов.
    pub fn set_contact_role(
        &mut self,
        fp: &Fingerprint,
        role: Role,
    ) -> Result<(), social_contacts::ContactError> {
        self.contacts.set_role(fp, role)
    }

    /// Опубликовать пост локально и поставить адресные E2E-конверты
    /// разрешённой аудитории в outbox. Транспорт вызывается отдельно.
    pub fn publish_post(
        &mut self,
        ts: u64,
        body: impl Into<String>,
        audience: PostAudience,
        media: Vec<social_post::MediaRef>,
        now: u64,
    ) -> Result<SignedPost, AppError> {
        post_delivery::publish(self, ts, body, audience, media, now)
    }

    pub fn receive_post_payload(
        &mut self,
        post: SignedPost,
        now: u64,
    ) -> Result<social_discussion::EventOutcome, AppError> {
        post_delivery::receive(self, post, now)
    }

    /// Принять входящие посты: проверка подписи и дедуп в `social-feed`.
    pub fn receive_posts(
        &mut self,
        posts: impl IntoIterator<Item = SignedPost>,
        received_at: u64,
    ) -> SyncReport {
        ingest(&mut self.feed, posts, received_at)
    }

    /// Отметить прочитанным — локальное состояние ленты.
    pub fn mark_read(&mut self, id: &PostId) -> bool {
        self.feed.mark_read(id)
    }

    /// Опубликовать свой профиль: подпись в `social-profile`, обновление книги.
    /// Адресная рассылка и манифест — композиция в `social-bridge`.
    pub fn set_my_profile(
        &mut self,
        ts: u64,
        display_name: impl Into<String>,
        bio: impl Into<String>,
        avatar: Option<AvatarRef>,
        links: Vec<ProfileLink>,
        now: u64,
        avatar_manifest: Option<serde_json::Value>,
    ) -> Result<ProfilePublication, AppError> {
        let sender = self.encryption.clone();
        let peers = self.peers.clone();
        profile_publish::set_my_profile(
            self, ts, display_name, bio, avatar, links, now,
            avatar_manifest, &peers, sender.as_ref(),
        )
    }

    /// Принять чужой профиль; «новее побеждает» решает `social-profile`.
    pub fn receive_profile(&mut self, signed: SignedProfile) -> Result<ProfileUpsertOutcome, AppError> {
        Ok(self.profiles.upsert(signed)?)
    }

    /// Опубликовать свою историю на 24 часа (текст; медиа-блоб — отдельным
    /// путём). Подпись — в домене истории, срок жёстко 24 ч.
    pub fn publish_my_story(
        &mut self,
        now_ms: u64,
        text: &str,
    ) -> Result<social_model::story::SignedStory, AppError> {
        let seed = self.identity().signing_seed();
        let signed = social_model::story::compose_story(seed, now_ms, text, None)
            .map_err(AppError::Canonical)?;
        self.stories.push(signed.clone());
        Ok(signed)
    }

    /// Принять чужую историю: подпись проверяется, дубль (тот же автор и ts)
    /// не плодится. Просроченную не храним вовсе.
    pub fn receive_story(
        &mut self,
        signed: social_model::story::SignedStory,
        now_ms: u64,
    ) -> Result<bool, AppError> {
        if !social_model::story::verify_story(&signed) {
            return Err(AppError::Canonical("story signature invalid".into()));
        }
        if !social_model::story::is_story_alive(&signed, now_ms) {
            return Ok(false);
        }
        let fp = signed.story.author.fp.as_str();
        if self
            .stories
            .iter()
            .any(|s| s.story.author.fp.as_str() == fp && s.story.ts == signed.story.ts)
        {
            return Ok(false);
        }
        self.stories.push(signed);
        Ok(true)
    }

    /// Живые истории автора на момент now_ms (просроченные отсекаются).
    pub fn stories_of(
        &self,
        fp: &Fingerprint,
        now_ms: u64,
    ) -> Vec<social_model::story::SignedStory> {
        self.stories
            .iter()
            .filter(|s| s.story.author.fp.as_str() == fp.as_str())
            .filter(|s| social_model::story::is_story_alive(s, now_ms))
            .cloned()
            .collect()
    }

    /// Опубликовать свою голосовую комнату (правила mesh/sfu — в модели).
    pub fn publish_my_room(
        &mut self,
        ts: u64,
        room_id: &str,
        title: &str,
        mode: social_model::room::RoomMode,
        max_peers: u16,
    ) -> Result<social_model::room::SignedRoom, AppError> {
        let seed = self.identity().signing_seed();
        let signed = social_model::room::compose_room(seed, ts, room_id, title, mode, max_peers)
            .map_err(AppError::Canonical)?;
        self.rooms.push(signed.clone());
        Ok(signed)
    }

    /// Принять чужой анонс комнаты: подпись, открытость на now_ms, дедуп по
    /// (комната, автор, ts).
    pub fn receive_room(
        &mut self,
        signed: social_model::room::SignedRoom,
        now_ms: u64,
    ) -> Result<bool, AppError> {
        if !social_model::room::verify_room(&signed) {
            return Err(AppError::Canonical("room signature invalid".into()));
        }
        if !social_model::room::is_room_open(&signed, now_ms) {
            return Ok(false);
        }
        let r = &signed.room;
        if self.rooms.iter().any(|x| {
            x.room.room_id == r.room_id
                && x.room.author.fp.as_str() == r.author.fp.as_str()
                && x.room.ts == r.ts
        }) {
            return Ok(false);
        }
        self.rooms.push(signed);
        Ok(true)
    }

    /// Открытые комнаты (свои и чужие) на момент now_ms.
    pub fn open_rooms(&self, now_ms: u64) -> Vec<social_model::room::SignedRoom> {
        self.rooms
            .iter()
            .filter(|r| social_model::room::is_room_open(r, now_ms))
            .cloned()
            .collect()
    }

    /// Опубликовать свой стикер-пак (цена в копейках, 0 = бесплатно).
    pub fn publish_my_sticker_pack(
        &mut self,
        ts: u64,
        pack_id: &str,
        title: &str,
        price_kopecks: u64,
        stickers: &[&str],
    ) -> Result<social_model::sticker::SignedStickerPack, AppError> {
        let seed = self.identity().signing_seed();
        let signed =
            social_model::sticker::compose_pack(seed, ts, pack_id, title, price_kopecks, stickers)
                .map_err(AppError::Canonical)?;
        self.sticker_packs.push(signed.clone());
        Ok(signed)
    }

    /// Принять чужой пак: подпись и форма обязательны, дубль (автор+pack_id+ts)
    /// не плодится.
    pub fn receive_sticker_pack(
        &mut self,
        signed: social_model::sticker::SignedStickerPack,
    ) -> Result<bool, AppError> {
        if !social_model::sticker::verify_pack(&signed) {
            return Err(AppError::Canonical("sticker pack signature invalid".into()));
        }
        let x = &signed.pack;
        if self.sticker_packs.iter().any(|p| {
            p.pack.pack_id == x.pack_id
                && p.pack.author.fp.as_str() == x.author.fp.as_str()
                && p.pack.ts == x.ts
        }) {
            return Ok(false);
        }
        self.sticker_packs.push(signed);
        Ok(true)
    }

    /// Выдать право доступа к своему платному паку покупателю с ключом
    /// `buyer_pub_hex` (подпись — ключом продавца; цену фиксируем в праве).
    pub fn issue_my_sticker_entitlement(
        &mut self,
        pack_id: &str,
        buyer_pub_hex: &str,
        ts: u64,
        price_kopecks: u64,
    ) -> Result<social_model::sticker::SignedEntitlement, AppError> {
        let seed = self.identity().signing_seed();
        social_model::sticker::issue_entitlement(seed, pack_id, buyer_pub_hex, ts, price_kopecks)
            .map_err(AppError::Canonical)
    }

    /// Принять право доступа: оно обязано быть выдано именно мне на этот пак.
    pub fn receive_sticker_entitlement(
        &mut self,
        signed: social_model::sticker::SignedEntitlement,
        pack_id: &str,
    ) -> Result<bool, AppError> {
        let me = self.identity().fingerprint().as_str().to_string();
        if !social_model::sticker::entitlement_valid(&signed, pack_id, &me) {
            return Err(AppError::Canonical("entitlement invalid for this account/pack".into()));
        }
        if self.entitlements.iter().any(|e| {
            e.entitlement.pack_id == signed.entitlement.pack_id
                && e.entitlement.seller.fp.as_str() == signed.entitlement.seller.fp.as_str()
                && e.entitlement.ts == signed.entitlement.ts
        }) {
            return Ok(false);
        }
        self.entitlements.push(signed);
        Ok(true)
    }

    /// Есть ли у меня право на пак продавца `seller_fp` (подпись перепроверяется).
    pub fn has_sticker_entitlement(&self, pack_id: &str, seller_fp: &str) -> bool {
        let me = self.identity().fingerprint().as_str();
        self.entitlements.iter().any(|e| {
            e.entitlement.seller.fp.as_str() == seller_fp
                && social_model::sticker::entitlement_valid(e, pack_id, me)
        })
    }

    /// Все подписанные стикер-паки (каталог).
    pub fn sticker_packs(&self) -> &[social_model::sticker::SignedStickerPack] {
        &self.sticker_packs
    }

    /// Все живые истории (свои и чужие) на момент now_ms — для ленты.
    pub fn all_stories(&self, now_ms: u64) -> Vec<social_model::story::SignedStory> {
        self.stories
            .iter()
            .filter(|s| social_model::story::is_story_alive(s, now_ms))
            .cloned()
            .collect()
    }

    /// Убрать истёкшие истории (чистка памяти).
    pub fn prune_stories(&mut self, now_ms: u64) {
        self.stories.retain(|s| social_model::story::is_story_alive(s, now_ms));
    }

    /// Вид собственного аккаунта (Person | Organization).
    pub fn account_kind(&self) -> social_account::AccountKind {
        self.account_kind
    }

    /// Разрешена ли облачная копия контента (платная опция Sfera Storage):
    /// нужна действующая лицензия тарифа pro или business.
    pub fn storage_cloud_allowed(&self, now: u64) -> bool {
        self.license
            .as_ref()
            .map(|l| l.paid_until > now && matches!(l.plan.as_str(), "pro" | "business"))
            .unwrap_or(false)
    }

    /// Имя вида аккаунта для FFI/UI: person | organization.
    pub fn account_kind_name(&self) -> &'static str {
        match self.account_kind {
            social_account::AccountKind::Person => "person",
            social_account::AccountKind::Organization => "organization",
        }
    }

    /// Сменить вид по имени строкой (person | organization).
    pub fn set_account_kind_name(&mut self, name: &str) -> Result<(), String> {
        self.account_kind = match name {
            "person" => social_account::AccountKind::Person,
            "organization" => social_account::AccountKind::Organization,
            other => return Err(format!("unknown account kind: {other}")),
        };
        Ok(())
    }

    /// Сменить вид собственного аккаунта (решение человека, не автора пакета).
    pub fn set_account_kind(&mut self, kind: social_account::AccountKind) {
        self.account_kind = kind;
    }

    /// Анонсировать комнату контактам с ключами (конверт как у профиля).
    pub fn publish_room_to_contacts(
        &mut self,
        ts: u64,
        room_id: &str,
        title: &str,
        mode: social_model::room::RoomMode,
        max_peers: u16,
        now: u64,
    ) -> Result<(social_model::room::SignedRoom, usize), AppError> {
        let sender = self.encryption.clone();
        let peers = self.peers.clone();
        room_publish::publish_room(self, ts, room_id, title, mode, max_peers, now, &peers, sender.as_ref())
    }

    /// Опубликовать историю и разослать её контактам с ключами (конверт как
    /// у профиля/presence). Возвращает подписанную историю и число ушедших.
    pub fn publish_story_to_contacts(
        &mut self,
        now_ms: u64,
        text: &str,
        now: u64,
    ) -> Result<(social_model::story::SignedStory, usize), AppError> {
        let sender = self.encryption.clone();
        let peers = self.peers.clone();
        story_publish::publish_story(self, now_ms, text, now, &peers, sender.as_ref())
    }

    /// Принять любой адресный конверт: профиль или presence.
    pub fn receive_any_envelope(
        &mut self,
        envelope: &social_delivery::SealedEnvelope,
        recipient_x25519_private_hex: &str,
        recipient_pq_seed_hex: &str,
        now_ms: u64,
    ) -> Result<ReceivedEnvelope, AppError> {
        profile_receive::receive_any_envelope(
            self,
            envelope,
            recipient_x25519_private_hex,
            recipient_pq_seed_hex,
            now_ms,
        )
    }

    /// Принять адресный конверт своими приватными ключами Sfera.
    pub fn receive_profile_envelope(
        &mut self,
        envelope: &social_delivery::SealedEnvelope,
        recipient_x25519_private_hex: &str,
        recipient_pq_seed_hex: &str,
    ) -> Result<profile_receive::ReceivedProfile, AppError> {
        profile_receive::receive_profile_envelope(
            self, envelope, recipient_x25519_private_hex, recipient_pq_seed_hex,
        )
    }

    /// Профиль по отпечатку (для показа контактам).
    pub fn profile_of(&self, fp: &Fingerprint) -> Option<&SignedProfile> {
        self.profiles.get(fp)
    }

    /// Подписать и запомнить собственный presence («я в сети»). storage берётся
    /// из своего профиля v2 (по умолчанию device).
    pub fn publish_my_presence(
        &mut self,
        ts: u64,
        ttl_ms: u64,
    ) -> Result<social_model::presence::SignedPresence, AppError> {
        let seed = self.identity().signing_seed();
        let storage = self
            .profile_v2_of(self.identity().fingerprint())
            .map(|p| match p.profile.storage {
                social_profile::v2::Storage::Device => "device",
                social_profile::v2::Storage::Cloud => "cloud",
                social_profile::v2::Storage::Mixed => "mixed",
            })
            .unwrap_or("device");
        let signed = social_model::presence::compose_presence(seed, ts, ttl_ms, storage)
            .map_err(AppError::Canonical)?;
        let fp = signed.presence.author.fp.as_str().to_string();
        self.presences.insert(fp, signed.clone());
        Ok(signed)
    }

    /// Разослать свой presence контактам с ключами (та же упаковка конверта,
    /// что у профиля). Возвращает подписанный presence и число ушедших.
    pub fn publish_presence_to_contacts(
        &mut self,
        ts: u64,
        ttl_ms: u64,
        now: u64,
    ) -> Result<(social_model::presence::SignedPresence, usize), AppError> {
        let sender = self.encryption.clone();
        let peers = self.peers.clone();
        presence_publish::publish_presence(self, ts, ttl_ms, now, &peers, sender.as_ref())
    }

    /// Принять чужой presence: подпись проверяется; прежний более новый не
    /// перетирается профилем со старым ts.
    pub fn receive_presence(
        &mut self,
        signed: social_model::presence::SignedPresence,
    ) -> Result<bool, AppError> {
        if !social_model::presence::verify_presence(&signed) {
            return Err(AppError::Canonical("presence signature invalid".into()));
        }
        let fp = signed.presence.author.fp.as_str().to_string();
        match self.presences.get(&fp) {
            Some(old) if signed.presence.ts <= old.presence.ts => Ok(false),
            _ => {
                self.presences.insert(fp, signed);
                Ok(true)
            }
        }
    }

    pub fn presence_of(&self, fp: &Fingerprint) -> Option<&social_model::presence::SignedPresence> {
        self.presences.get(fp.as_str())
    }

    /// В сети ли узел в момент now_ms по последнему принятому presence.
    pub fn is_peer_online(&self, fp: &Fingerprint, now_ms: u64) -> bool {
        self.presence_of(fp)
            .map(|s| social_model::presence::is_online(s, now_ms))
            .unwrap_or(false)
    }

    /// Широкий профиль v2 по отпечатку (если он есть в книге v2).
    pub fn profile_v2_of(&self, fp: &Fingerprint) -> Option<&social_profile::v2::SignedProfileV2> {
        self.profiles_v2.get(fp)
    }

    /// Опубликовать минимальный широкий профиль v2: подпись в домене v2 и
    /// запись в книгу v2. Книга v1 и рассылка контактам не затрагиваются —
    /// dual-publish делает вызывающий слой (см. план P2a).
    #[allow(clippy::too_many_arguments)]
    pub fn set_my_profile_v2(
        &mut self,
        ts: u64,
        display_name: impl Into<String>,
        bio: impl Into<String>,
        avatar: Option<AvatarRef>,
        links: Vec<ProfileLink>,
        v2: social_profile::v2::ProfileV2Fields,
        now: u64,
    ) -> Result<social_profile::v2_book::UpsertOutcomeV2, AppError> {
        let seed = self.identity().signing_seed();
        let mut signed = social_profile::v2::compose_v2(seed, ts, display_name)
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        signed.profile.bio = bio.into();
        signed.profile.avatar = avatar;
        signed.profile.links = links;
        signed.profile.username = v2.username;
        signed.profile.status = v2.status;
        signed.profile.location = v2.location;
        signed.profile.birth_date = v2.birth_date;
        signed.profile.occupation = v2.occupation;
        signed.profile.interests = v2.interests;
        signed.profile.pronouns = v2.pronouns;
        signed.profile.languages = v2.languages;
        if let Some(v) = v2.visibility.as_deref() {
            signed.profile.visibility = match v {
                "contacts" => social_profile::v2::Visibility::Contacts,
                "public" => social_profile::v2::Visibility::Public,
                other => return Err(AppError::Canonical(format!("unknown visibility: {other}"))),
            };
        }
        if let Some(s) = v2.storage.as_deref() {
            signed.profile.storage = match s {
                "device" => social_profile::v2::Storage::Device,
                "cloud" => social_profile::v2::Storage::Cloud,
                "mixed" => social_profile::v2::Storage::Mixed,
                other => return Err(AppError::Canonical(format!("unknown storage: {other}"))),
            };
        }
        // Монетизация: облачная копия контента (storage cloud|mixed) — платная
        // опция Sfera Storage; нужна активная лицензия pro/business.
        if matches!(
            signed.profile.storage,
            social_profile::v2::Storage::Cloud | social_profile::v2::Storage::Mixed
        ) && !self.storage_cloud_allowed(now)
        {
            return Err(AppError::Canonical(
                "storage.cloud requires an active pro/business plan".to_string(),
            ));
        }
        // Правило P3: организация — только открытый аккаунт и только с бизнес-карточкой.
        social_account::validate_business_visibility(
            self.account_kind == social_account::AccountKind::Organization,
            signed.profile.visibility == social_profile::v2::Visibility::Public,
            self.business_card.is_some(),
        )
        .map_err(AppError::Canonical)?;
        // Пересобираем подпись: поля дополнили профиль после compose_v2.
        let signed = social_profile::v2::sign_profile_v2(seed, &signed.profile)
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        let out = self
            .profiles_v2
            .upsert(signed)
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        Ok(out)
    }

    /// Решение о доступе: состояние отношения из `social-contacts`, вердикт
    /// считает `social-rights`. Корень только соединяет их.
    pub fn access(
        &self,
        viewer: &Fingerprint,
        audience: &Audience,
        viewer_spheres: &[String],
    ) -> Option<Access> {
        let record = self.contacts.get(viewer)?;
        Some(social_rights::evaluate(
            viewer,
            record.state,
            record.role,
            &record.overrides,
            audience,
            viewer_spheres,
        ))
    }

    /// Прогнать очередь. `send` — тонкий адаптер email/relay; корень не знает,
    /// чем именно отправляется конверт.
    pub fn sync_outbox(&mut self, now: u64, send: impl FnMut(&OutboxItem) -> bool) -> DrainReport {
        self.outbox.drain_due(now, send)
    }

    /// Текущая лицензия проекта (Pro/Business), если релей выдал.
    pub fn license(&self) -> Option<&social_license::LicenseGrant> {
        self.license.as_ref()
    }

    /// Сохранить лицензию после успешного ответа релея.
    pub fn set_license(&mut self, grant: social_license::LicenseGrant) {
        self.license = Some(grant);
    }

    /// Жива ли лицензия на момент `now` (по серверному сроку).
    pub fn license_active(&self, now: u64) -> bool {
        self.license
            .as_ref()
            .is_some_and(|grant| social_license::is_active(grant.paid_until, now))
    }

    /// Коммерческая карточка организации, если задана.
    pub fn business_card(&self) -> Option<&social_business::SignedBusinessCard> {
        self.business_card.as_ref()
    }

    /// Сохранить подписанную карточку после проверки.
    pub fn set_business_card(&mut self, card: social_business::SignedBusinessCard) {
        self.business_card = Some(card);
    }

    /// Ожидаемая TXT-запись для верификации домена этой карточки.
    pub fn expected_domain_txt(&self) -> Option<String> {
        self.business_card
            .as_ref()
            .map(|_| social_business::expected_txt_record(self.identity.fingerprint()))
    }

    /// Проверить TXT-ответ DNS: совпадает ли с ожидаемым отпечатком.
    pub fn verify_domain(&self, response: &str) -> bool {
        let Some(card) = self.business_card.as_ref() else {
            return false;
        };
        let Some(domain) = card.card.domain.as_deref() else {
            return false;
        };
        social_business::verify_txt_response(domain, self.identity.fingerprint(), response)
    }

    /// Собрать витрину: профиль + карточка в статический JSON.
    pub fn storefront_json(&self, exported_at: u64) -> Result<String, AppError> {
        let Some(card) = self.business_card.clone() else {
            return Err(AppError::Canonical("no business card".into()));
        };
        let Some(profile) = self.profiles.get(self.identity.fingerprint()).cloned() else {
            return Err(AppError::Canonical("no own profile".into()));
        };
        let store = social_business::Storefront::new(profile, card, exported_at);
        store.to_json().map_err(|e| AppError::Canonical(e.to_string()))
    }

    /// Та же витрина одной самодостаточной HTML-страницей для статического
    /// хостинга. Экранирование и запрет не-https ссылок — в social-business,
    /// чтобы шаблон не мог «забыть» про них.
    pub fn storefront_html(&self, exported_at: u64) -> Result<String, AppError> {
        self.storefront_html_with_avatar(exported_at, None)
    }

    /// Та же витрина, но с аватаром внутри страницы: байты даёт вызывающий
    /// (ядро не ходит в blob-хранилище синхронно), а безопасность встраивания
    /// решает `social-business` — тип и размер проверяются там.
    pub fn storefront_html_with_avatar(
        &self,
        exported_at: u64,
        avatar: Option<(&str, &[u8])>,
    ) -> Result<String, AppError> {
        let Some(card) = self.business_card.clone() else {
            return Err(AppError::Canonical("no business card".into()));
        };
        let Some(profile) = self.profiles.get(self.identity.fingerprint()).cloned() else {
            return Err(AppError::Canonical("no own profile".into()));
        };
        social_business::Storefront::new(profile, card, exported_at)
            .to_html_with_avatar(avatar)
            .map_err(|e| AppError::Canonical(e.to_string()))
    }

    /// Проверить, что переход из текущего статуса заказа в новый допустим.
    ///
    /// Без этой проверки `fulfill` проходил прямо из `Invoiced`: цепочка
    /// событий оставалась подписанной, но продавец мог закрыть заказ, не
    /// дождавшись оплаты.
    fn require_transition(
        &self,
        order_id: &str,
        next: social_orders::OrderStatus,
    ) -> Result<(), AppError> {
        let prev = self
            .orders
            .latest(order_id)
            .ok_or_else(|| AppError::Canonical("unknown order".into()))?;
        if !social_orders::valid_transition(prev.event.status, next) {
            return Err(AppError::Canonical(format!(
                "invalid order transition: {:?} → {:?}",
                prev.event.status, next
            )));
        }
        Ok(())
    }

    /// Создать заявку (OrderRequest) клиентом.
    pub fn create_order(
        &mut self,
        ts: u64,
        items: Vec<social_orders::OrderItem>,
        slot: Option<social_orders::TimeSlot>,
        note: Option<String>,
    ) -> Result<social_orders::SignedOrderEvent, AppError> {
        let event = social_orders::OrderEventV1::request(
            self.identity.author().clone(),
            None,
            ts,
            items,
            slot,
            note,
        )
        .map_err(|e| AppError::Canonical(e.to_string()))?;
        let signed = event
            .sign(self.identity.signing_seed())
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        self.orders.push(signed.clone());
        Ok(signed)
    }

    /// Заявка конкретному продавцу. Адресат входит в подписанное тело: подменить
    /// его по дороге нельзя, иначе заказ уехал бы другому с валидной подписью.
    pub fn create_order_to(
        &mut self,
        ts: u64,
        items: Vec<social_orders::OrderItem>,
        slot: Option<social_orders::TimeSlot>,
        note: Option<String>,
        to: Option<&str>,
    ) -> Result<social_orders::SignedOrderEvent, AppError> {
        let to = to.map(social_model::Fingerprint::from_str);
        let event = social_orders::OrderEventV1::request(
            self.identity.author().clone(),
            to,
            ts,
            items,
            slot,
            note,
        )
        .map_err(|e| AppError::Canonical(e.to_string()))?;
        let signed = event
            .sign(self.identity.signing_seed())
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        self.orders.push(signed.clone());
        Ok(signed)
    }

    /// С кем идёт этот заказ. Берём первого участника цепочки, который не я:
    /// для продавца это клиент, для клиента — адресат заявки.
    #[must_use]
    pub fn order_counterparty(&self, order_id: &str) -> Option<social_model::Fingerprint> {
        let history = self.orders.history(order_id);
        let me = self.identity.fingerprint();
        history
            .iter()
            .find(|event| !event.event.author.fp.same(me))
            .map(|event| event.event.author.fp.clone())
            .or_else(|| history.first().and_then(|event| event.event.to.clone()))
    }

    /// Свой действующий грант сотрудника (если я не владелец): он поедет в
    /// конверте, чтобы вторая сторона проверила мою роль ключом владельца.
    #[must_use]
    pub fn own_staff_grant(&self) -> Option<social_staff::SignedStaffGrant> {
        let me = self.identity.fingerprint();
        self.staff
            .snapshot()
            .into_iter()
            .find(|grant| {
                grant.grant.staff_fp == me.as_str() && !grant.grant.revoked
            })
    }

    /// Автор события — не продавец и не покупатель, то есть сотрудник.
    fn order_actor_is_staff(&self, signed: &social_orders::SignedOrderEvent) -> bool {
        let Some((client, Some(seller))) = self.order_roles(&signed.event.order_id) else {
            return false;
        };
        let author = &signed.event.author.fp;
        !author.same(&client) && !author.same(&seller)
    }

    /// Единая проверка автора: сотрудник без гранта — подделка.
    pub fn verify_order_actor(
        &self,
        signed: &social_orders::SignedOrderEvent,
        grant: &social_staff::SignedStaffGrant,
    ) -> Result<(), AppError> {
        if self.order_actor_is_staff(signed) {
            self.verify_order_actor_grant(signed, grant)?;
        }
        Ok(())
    }

    /// Грант сотрудника: подпись владельца, тот же сотрудник, роль даёт право
    /// именно на этот шаг. Ключ владельца берём из адресной книги, а не из
    /// конверта — иначе сотрудник подписал бы сам себя.
    fn verify_order_actor_grant(
        &self,
        signed: &social_orders::SignedOrderEvent,
        grant: &social_staff::SignedStaffGrant,
    ) -> Result<(), AppError> {
        let Some((_, Some(seller_fp))) = self.order_roles(&signed.event.order_id) else {
            return Err(AppError::Canonical("order chain: no seller".into()));
        };
        let owner = self
            .peers
            .iter()
            .find(|peer| peer.fp.same(&seller_fp) && !peer.pub_key.trim().is_empty())
            .and_then(|peer| Author::from_public_key_hex(&peer.pub_key).ok())
            .ok_or_else(|| {
                AppError::Canonical(format!(
                    "order actor: seller {seller_fp} is not linked with a public key"
                ))
            })?;
        grant
            .verify_for_owner(&owner)
            .map_err(|e| AppError::Canonical(format!("order actor grant: {e}")))?;
        if grant.grant.revoked {
            return Err(AppError::Canonical("order actor grant: revoked".into()));
        }
        if grant.grant.staff_fp != signed.event.author.fp.as_str() {
            return Err(AppError::Canonical(
                "order actor grant: belongs to another person".into(),
            ));
        }
        let allowed = match signed.event.status {
            social_orders::OrderStatus::Accepted => grant.grant.role.can_accept_orders(),
            social_orders::OrderStatus::Invoiced => grant.grant.role.can_invoice(),
            social_orders::OrderStatus::Fulfilled => grant.grant.role.can_fulfill(),
            social_orders::OrderStatus::Cancelled => grant.grant.role.can_cancel(),
            social_orders::OrderStatus::Requested | social_orders::OrderStatus::Paid => false,
        };
        if !allowed {
            return Err(AppError::Canonical(format!(
                "order actor grant: role cannot {:?}",
                signed.event.status
            )));
        }
        Ok(())
    }

    /// Тот же автор-контроль для СВОИХ действий: правило приёма не должно
    /// отличаться от правила создания, иначе покупатель запишет «выполнено»
    /// у себя и удивится отказу второй стороны.
    fn require_status_seller(&self, order_id: &str, action: &str) -> Result<(), AppError> {
        let me = self.identity.fingerprint();
        let roles = self
            .order_roles(order_id)
            .ok_or_else(|| AppError::Canonical("order chain: no request".into()))?;
        // Шаг продавца делает не клиент: владелец или его сотрудник, чьи права
        // уже проверил `require_order_right` книгой владельца.
        let allowed = match roles.1 {
            Some(_) => !roles.0.same(me),
            None => true,
        };
        if allowed {
            Ok(())
        } else {
            Err(AppError::Canonical(format!(
                "{action} is the other side's step"
            )))
        }
    }

    /// Кто в этом заказе клиент и кто продавец.
    ///
    /// Заявку создаёт клиент; продавец — тот, кому она адресована (поле `to`
    /// подписано), а если адресата не было — второй участник цепочки. Без
    /// этой пары «принято/выполнено» не отличить от «мне так удобно»: статус
    /// двигает только та сторона, за которой этот шаг по смыслу.
    #[must_use]
    pub fn order_roles(
        &self,
        order_id: &str,
    ) -> Option<(Fingerprint, Option<Fingerprint>)> {
        let history = self.orders.history(order_id);
        let request = history
            .iter()
            .find(|event| event.event.status == social_orders::OrderStatus::Requested)?;
        let client = request.event.author.fp.clone();
        let seller = request.event.to.clone().or_else(|| {
            history
                .iter()
                .map(|event| event.event.author.fp.clone())
                .find(|fp| !fp.same(&client))
        });
        Some((client, seller))
    }

    /// Какие шаги по заказу доступны этому устройству. Интерфейс строит
    /// кнопки по этому списку: правило перехода и «чья сторона» живут здесь,
    /// а не в JS — иначе экран сам решал бы, что можно нажать.
    #[must_use]
    pub fn order_actions(&self, order_id: &str) -> Vec<&'static str> {
        use social_orders::{valid_transition, OrderStatus};
        let Some(latest) = self.orders.latest(order_id) else {
            return Vec::new();
        };
        let status = latest.event.status;
        let right = |action: social_staff::StaffAction| self.require_order_right(action).is_ok();
        let seller_step = |action: &str| self.require_status_seller(order_id, action).is_ok();
        let mut out = Vec::new();
        if status == OrderStatus::Requested
            && seller_step("accept")
            && right(social_staff::StaffAction::AcceptOrder)
        {
            out.push("accept");
        }
        if status == OrderStatus::Accepted
            && seller_step("invoice")
            && right(social_staff::StaffAction::Invoice)
        {
            out.push("invoice");
        }
        if valid_transition(status, OrderStatus::Paid) {
            out.push("pay");
        }
        // Квитанцию прикладывает та сторона, у которой она есть; без
        // доверенного ключа провайдера принимать её нечем.
        if status == OrderStatus::Invoiced && self.payment_provider.is_some() {
            out.push("attach_receipt");
        }
        if status == OrderStatus::Paid
            && seller_step("fulfill")
            && right(social_staff::StaffAction::Fulfill)
        {
            out.push("fulfill");
        }
        // Оплаченный заказ закрывается только документом возврата, поэтому
        // «отмена» доступна лишь до оплаты.
        if status != OrderStatus::Paid
            && valid_transition(status, OrderStatus::Cancelled)
            && right(social_staff::StaffAction::Cancel)
        {
            out.push("cancel");
        }
        if status == OrderStatus::Paid
            && seller_step("refund")
            && right(social_staff::StaffAction::Cancel)
            && self.payment_provider.is_some()
        {
            out.push("refund");
        }
        out.push("deliver");
        out.push("history");
        out
    }

    /// Отправить последнее событие заказа второй стороне и записать отчёт.
    ///
    /// Без этого блока заказы — локальный журнал: клиент «оформил», продавец
    /// ничего не получил. Отчёт нужен по той же причине, что и у постов:
    /// контакт без адресного материала означает, что заказ не ушёл.
    pub fn deliver_order(
        &mut self,
        order_id: &str,
        now: u64,
    ) -> Result<DeliveryReport, AppError> {
        let event = self
            .orders
            .latest(order_id)
            .cloned()
            .ok_or_else(|| AppError::Canonical("unknown order".into()))?;
        let peer_fp = self
            .order_counterparty(order_id)
            .ok_or_else(|| AppError::Canonical("order has no counterparty".into()))?;
        let peer = self
            .peers
            .iter()
            .find(|link| link.fp.same(&peer_fp))
            .cloned()
            .ok_or_else(|| {
                AppError::Canonical(format!("order counterparty {peer_fp} is not linked"))
            })?;
        let sender = self.encryption.as_ref().ok_or_else(|| {
            social_discussion::DiscussionError::DeliveryUnavailable(
                "sender encryption identity is unavailable".into(),
            )
        })?;
        // В конверт кладём хвост цепочки: получатель, пропустивший пару
        // событий офлайн, дошьёт их сам, а не упрётся в unknown predecessor.
        // Хвост — только предшественники самого события: если положить в него
        // само событие, получатель увидит его дважды и посчитает доставку
        // повтором.
        let chain: Vec<social_orders::SignedOrderEvent> = self
            .orders
            .chain(order_id)
            .into_iter()
            .filter(|known| known.id() != event.id())
            .cloned()
            .collect();
        // Для оплаты квитанция едет вместе с событием: иначе продавец видел
        // только строку provider_ref в note и должен был верить на слово.
        let receipt = if event.event.status == social_orders::OrderStatus::Paid {
            self.receipt_for(order_id).cloned()
        } else {
            None
        };
        // Если статус двигает сотрудник, его грант едет с событием: вторая
        // сторона иначе видит незнакомый ключ и не может отличить сотрудника
        // от подделки.
        let actor_grant = self.own_staff_grant();
        // Возврат едет вместе с событием отмены — по той же причине, что
        // квитанция с оплатой: без документа это слово, а не возврат.
        let refund = if event.event.status == social_orders::OrderStatus::Cancelled {
            self.refund_for(order_id).cloned()
        } else {
            None
        };
        let payload = social_orders::OrderEnvelope::new(event.clone())
            .with_chain(&chain, social_orders::CHAIN_TAIL_LIMIT)
            .with_receipt(receipt)
            .with_refund(refund)
            .with_grant(actor_grant)
            .to_json()
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        let batch = social_bridge::seal_for_contacts(&payload, sender, std::slice::from_ref(&peer));
        let mut sealed = 0usize;
        let mut recipients = Vec::new();
        for item in batch.sealed {
            let wire = serde_json::to_string(&item.envelope)
                .map_err(|e| AppError::Canonical(e.to_string()))?;
            if !item.address.trim().is_empty() {
                self.outbox.enqueue_envelope(
                    format!("order:{}:{}", event.id(), item.to.as_str()),
                    item.address,
                    wire,
                    false,
                    now,
                )?;
            }
            sealed += 1;
            recipients.push(RecipientStatus {
                fp: item.to.as_str().to_string(),
                outcome: RecipientOutcome::Sealed,
            });
        }
        for fp in &batch.skipped {
            recipients.push(RecipientStatus {
                fp: fp.as_str().to_string(),
                outcome: RecipientOutcome::SkippedNoMaterial,
            });
        }
        let report = DeliveryReport {
            // Ключ — заказ, а не событие: свежий статус заменяет прежний отчёт,
            // иначе цепочка из пяти событий вытесняла бы отчёты о постах.
            id: format!("order:{order_id}"),
            kind: DeliveryKind::Order,
            ts: now,
            sealed,
            skipped: batch.skipped.len(),
            failed: 0,
            recipients,
        };
        self.record_delivery(report.clone());
        Ok(report)
    }

    /// Принять событие заказа из конверта: расшифровать, проверить подпись и
    /// место в цепочке. Дубль того же события статус не меняет.
    pub fn receive_order_envelope(
        &mut self,
        envelope: &social_delivery::SealedEnvelope,
        recipient_x25519_private_hex: &str,
        recipient_pq_seed_hex: &str,
    ) -> Result<social_orders::OrderStatus, AppError> {
        let plaintext = social_delivery::open_payload(
            envelope,
            recipient_x25519_private_hex,
            &envelope.from_x25519,
            recipient_pq_seed_hex,
        )
        .map_err(|e| AppError::Canonical(e.to_string()))?;
        let wire = social_orders::parse_wire_json(&plaintext)
            .map_err(|e| AppError::Canonical(format!("order envelope: {e}")))?;
        let (chain, signed, receipt) = (wire.chain, wire.event, wire.receipt);
        // Автор не продавец — значит это его команда, и права доказывает грант
        // владельца, а не самоподпись сотрудника. Без гранта такое событие
        // отвергается: незнакомый ключ не двигает чужой заказ.
        if self.order_actor_is_staff(&signed) {
            let grant = wire.actor_grant.as_ref().ok_or_else(|| {
                AppError::Canonical("order actor: staff event without a grant".into())
            })?;
            self.verify_order_actor_grant(&signed, grant)?;
        }
        // Хвост применяем в порядке цепочки: каждое событие проходит те же
        // проверки, что и одиночное, а уже известные дают Duplicate.
        for event in chain {
            self.receive_order_event(event)?;
        }
        let (status, _) = self.receive_order_event(signed)?;
        // Квитанция — отдельная претензия: событие принимается и без неё,
        // а квитанция ложится в книгу ТОЛЬКО если её подтверждает доверенный
        // ключ провайдера и она совпадает с местным счётом.
        if let Some(receipt) = receipt {
            self.accept_payment_receipt_logged(receipt);
        }
        if let Some(refund) = wire.refund {
            self.accept_refund_receipt_logged(refund);
        }
        Ok(status)
    }

    /// Доменный приём уже разобранного события заказа: подпись проверяется
    /// ещё в `parse_envelope_json`, здесь — место в цепочке и дубль.
    pub fn receive_order_event(
        &mut self,
        signed: social_orders::SignedOrderEvent,
    ) -> Result<(social_orders::OrderStatus, social_discussion::EventOutcome), AppError> {
        let order_id = signed.event.order_id.clone();
        // Повтор уже известного события — не ошибка: доставка повторяемая.
        if self.orders.knows(&signed.id()) {
            let status = self
                .orders
                .latest(&order_id)
                .map_or(signed.event.status, |latest| latest.event.status);
            return Ok((status, social_discussion::EventOutcome::Duplicate));
        }
        match signed.event.prev_event_id.clone() {
            None if signed.event.status == social_orders::OrderStatus::Requested => {}
            None => {
                // Цепочка начинается только с заявки: подписанный «оплачено»
                // без заявки выглядел бы как заказ.
                return Err(AppError::Canonical(
                    "order chain: unknown predecessor".into(),
                ));
            }
            Some(prev) => {
                let Some(latest) = self.orders.latest(&order_id).cloned() else {
                    return Err(AppError::Canonical(
                        "order chain: unknown predecessor".into(),
                    ));
                };
                if prev != latest.id() {
                    // Предшественник есть, но не последний: либо на него уже
                    // выросла другая ветка (цепочка разошлась), либо наша
                    // история не доехала до этого события.
                    if self.orders.has_child_of(&order_id, &prev) {
                        return Err(AppError::Canonical(
                            social_orders::OrderError::Fork { prev }.to_string(),
                        ));
                    }
                    return Err(AppError::Canonical(
                        social_orders::OrderError::MissingPredecessor {
                            expected: latest.id(),
                        }
                        .to_string(),
                    ));
                }
                social_orders::verify_transition(&latest, &signed)
                    .map_err(|e| AppError::Canonical(e.to_string()))?;
                let (client, seller) = self
                    .order_roles(&order_id)
                    .ok_or_else(|| AppError::Canonical("order chain: no request".into()))?;
                // Статус двигает сторона, за которой этот шаг: ленту не
                // переписывает тот, кому удобно. Отмена оплаченного — только
                // продавец: деньги получил он, возврат тоже его действие.
                let by_seller = match signed.event.status {
                    social_orders::OrderStatus::Accepted
                    | social_orders::OrderStatus::Invoiced
                    | social_orders::OrderStatus::Fulfilled => true,
                    social_orders::OrderStatus::Cancelled => {
                        latest.event.status == social_orders::OrderStatus::Paid
                    }
                    social_orders::OrderStatus::Requested
                    | social_orders::OrderStatus::Paid => false,
                };
                // Продавец известен (адресат заявки или первый откликнувшийся)
                // — шаг за ним. Если продавца нет вовсе (личная продажа «сам
                // себе», одна пара ключей), ограничивать некого.
                let seller_ok = match seller.as_ref() {
                    Some(seller) => seller.same(&signed.event.author.fp),
                    None => true,
                };
                let allowed = if by_seller {
                    seller_ok
                } else if signed.event.status == social_orders::OrderStatus::Paid {
                    // Оплату отмечает покупатель квитанцией, а продавец —
                    // наличными: оба варианта допустимы, но не третий.
                    signed.event.author.fp.same(&client)
                        || seller.as_ref().is_some_and(|s| s.same(&signed.event.author.fp))
                } else {
                    signed.event.author.fp.same(&client)
                };
                if !allowed {
                    return Err(AppError::Canonical(format!(
                        "order chain: {:?} must be signed by the other side",
                        signed.event.status
                    )));
                }
            }
        }
        // Новый заказ — а не очередное событие уже известного — не должен
        // упираться в предел: предел защищает память от чужого потока заявок.
        if self.orders.latest(&order_id).is_none() {
            let known_orders = self
                .orders
                .snapshot()
                .iter()
                .map(|event| event.event.order_id.clone())
                .collect::<std::collections::BTreeSet<_>>()
                .len();
            if known_orders >= MAX_ORDERS {
                return Err(AppError::Canonical(
                    "order queue is full: new orders are not accepted".into(),
                ));
            }
        }
        let status = signed.event.status;
        let ts = signed.event.ts;
        self.orders.push(signed);
        // Счёт сверяется с каталогом в момент приёма: покупатель должен узнать
        // о расхождении из заказа, а не из списания.
        if status == social_orders::OrderStatus::Invoiced {
            self.note_invoice_against_catalog(&order_id, ts);
            // Состав сверяется отдельно от суммы: счёт на «не то» может сойтись
            // по деньгам с каталогом, и сверка сумм промолчала бы.
            self.note_invoice_items_changed(&order_id, ts);
        }
        if status == social_orders::OrderStatus::Paid {
            self.note_payment_against_invoice(&order_id, ts);
        }
        Ok((status, social_discussion::EventOutcome::Inserted))
    }
    pub fn accept_order(
        &mut self,
        order_id: String,
        ts: u64,
        labels: Vec<String>,
        auto_reply: Option<String>,
    ) -> Result<social_orders::SignedOrderEvent, AppError> {
        self.require_order_right(social_staff::StaffAction::AcceptOrder)?;
        self.require_status_seller(&order_id, "accept")?;
        self.require_transition(&order_id, social_orders::OrderStatus::Accepted)?;
        // Текст автоответа выбирает правило, а не UI: явный текст человека
        // побеждает, иначе — шаблон метки, иначе — шаблон без меток.
        let auto_reply = self.crm.resolve(&labels, auto_reply);
        let prev = self
            .orders
            .latest(&order_id)
            .ok_or_else(|| AppError::Canonical("unknown order".into()))?;
        let event = social_orders::OrderEventV1::accept(
            self.identity.author().clone(),
            order_id,
            ts,
            labels,
            auto_reply,
            prev.id(),
        )
        .map_err(|e| AppError::Canonical(e.to_string()))?;
        let signed = event
            .sign(self.identity.signing_seed())
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        let id = signed.event.order_id.clone();
        self.orders.push(signed.clone());
        self.log_action("order.accept", id, ts, None);
        Ok(signed)
    }

    /// Выставить счёт (Invoice).
    pub fn invoice_order(
        &mut self,
        order_id: String,
        ts: u64,
        amount_kopecks: u64,
        items: Vec<social_orders::OrderItem>,
    ) -> Result<social_orders::SignedOrderEvent, AppError> {
        self.require_order_right(social_staff::StaffAction::Invoice)?;
        self.require_status_seller(&order_id, "invoice")?;
        self.require_transition(&order_id, social_orders::OrderStatus::Invoiced)?;
        let prev = self
            .orders
            .latest(&order_id)
            .ok_or_else(|| AppError::Canonical("unknown order".into()))?;
        let event = social_orders::OrderEventV1::invoice(
            self.identity.author().clone(),
            order_id,
            ts,
            amount_kopecks,
            items,
            prev.id(),
        )
        .map_err(|e| AppError::Canonical(e.to_string()))?;
        let signed = event
            .sign(self.identity.signing_seed())
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        let id = signed.event.order_id.clone();
        self.orders.push(signed.clone());
        self.log_action("order.invoice", id.clone(), ts, Some(format!("amount={amount_kopecks}")));
        // Свой счёт тоже сверяется: «вы выставили 3 500 ₽, в каталоге 2 990 ₽» —
        // это факт для продавца, а не ошибка покупателя.
        self.note_invoice_against_catalog(&id, ts);
        self.note_invoice_items_changed(&id, ts);
        Ok(signed)
    }

    /// Подтвердить оплату (PaymentProof) клиентом.
    pub fn pay_order(
        &mut self,
        order_id: String,
        ts: u64,
        amount_kopecks: u64,
    ) -> Result<social_orders::SignedOrderEvent, AppError> {
        // Платит клиент, прав сотрудника не нужно, но заплатить можно только
        // по выставленному счёту — иначе оплата предшествует счёту.
        self.require_transition(&order_id, social_orders::OrderStatus::Paid)?;
        let prev = self
            .orders
            .latest(&order_id)
            .ok_or_else(|| AppError::Canonical("unknown order".into()))?;
        let event = social_orders::OrderEventV1::payment(
            self.identity.author().clone(),
            order_id,
            ts,
            amount_kopecks,
            prev.id(),
        )
        .map_err(|e| AppError::Canonical(e.to_string()))?;
        let signed = event
            .sign(self.identity.signing_seed())
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        self.orders.push(signed.clone());
        // «Сколько просили» и «сколько заплатили» — разные суммы: если оплата
        // не покрывает счёт, это факт в аудите, а не тишина.
        let id = signed.event.order_id.clone();
        self.note_payment_against_invoice(&id, ts);
        Ok(signed)
    }

    /// Принять квитанцию провайдера и подтвердить оплату заказа.
    ///
    /// Квитанция проверяется ключом провайдера, известным снаружи
    /// (`provider`), и сверяется со счётом: заказ, продавец, сумма. Клиент
    /// может сколько угодно подписывать «я оплатил» — права это не даёт;
    /// платёж подтверждает только принявший деньги.
    pub fn attach_payment_proof(
        &mut self,
        order_id: String,
        receipt: social_receipt::SignedPaymentReceipt,
        provider: &Author,
        ts: u64,
    ) -> Result<social_orders::SignedOrderEvent, AppError> {
        let invoice = self
            .orders
            .history(&order_id)
            .into_iter()
            .filter(|e| e.event.status == social_orders::OrderStatus::Invoiced)
            .next_back()
            .ok_or_else(|| AppError::Canonical("order has no invoice".into()))?;
        let invoiced = invoice
            .event
            .amount_kopecks
            .ok_or_else(|| AppError::Canonical("invoice without amount".into()))?;
        let seller_fp = invoice.event.author.fp.clone();
        receipt
            .verify_for_invoice(provider, &order_id, &seller_fp, invoiced)
            .map_err(|e| AppError::Canonical(format!("payment receipt: {e}")))?;

        // Повтор той же квитанции не должен плодить события.
        let id = receipt.receipt.receipt_id();
        if self
            .receipts
            .iter()
            .any(|known| known.receipt.receipt_id() == id)
        {
            if let Some(latest) = self.orders.latest(&order_id) {
                return Ok(latest.clone());
            }
        }
        self.receipts.push(receipt.clone());

        let prev = self
            .orders
            .latest(&order_id)
            .ok_or_else(|| AppError::Canonical("unknown order".into()))?
            .clone();
        if prev.event.status == social_orders::OrderStatus::Paid {
            return Ok(prev);
        }
        self.require_transition(&order_id, social_orders::OrderStatus::Paid)?;
        let mut event = social_orders::OrderEventV1::payment(
            self.identity.author().clone(),
            order_id.clone(),
            ts,
            invoiced,
            prev.id(),
        )
        .map_err(|e| AppError::Canonical(e.to_string()))?;
        event.note = Some(format!(
            "receipt {} {}:{}",
            receipt.receipt.provider_ref, receipt.receipt.currency, invoiced
        ));
        let signed = event
            .sign(self.identity.signing_seed())
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        self.orders.push(signed.clone());
        self.log_action(
            "order.payment",
            order_id,
            ts,
            Some(format!("provider_ref={}", receipt.receipt.provider_ref)),
        );
        Ok(signed)
    }

    /// Ключ провайдера, квитанциям которого можно верить. Без него квитанции
    /// не принимаются вообще: доверие к платёжному провайдеру — настройка
    /// человека, а не свойство конверта.
    pub fn set_payment_provider(&mut self, provider: Author) {
        self.payment_provider = Some(provider);
    }

    #[must_use]
    pub fn payment_provider(&self) -> Option<&Author> {
        self.payment_provider.as_ref()
    }

    /// Принять чужую квитанцию: подпись доверенного провайдера и совпадение с
    /// местным счётом (заказ, продавец, сумма). Возвращает, легла ли она в книгу.
    pub fn accept_payment_receipt(
        &mut self,
        receipt: social_receipt::SignedPaymentReceipt,
    ) -> bool {
        let Some(provider) = self.payment_provider.clone() else {
            return false;
        };
        let order_id = receipt.receipt.order_id.clone();
        let provider_ref = receipt.receipt.provider_ref.clone();
        let Some((amount, seller)) = self.invoice_facts(&order_id) else {
            return false;
        };
        if receipt
            .verify_for_invoice(&provider, &order_id, &seller, amount)
            .is_err()
        {
            return false;
        }
        let id = receipt.receipt.receipt_id();
        if self
            .receipts
            .iter()
            .any(|known| known.receipt.receipt_id() == id)
        {
            return true;
        }
        self.store_receipt(receipt);
        self.log_action(
            "order.receipt.accepted",
            order_id,
            0,
            Some(format!("provider_ref={provider_ref}")),
        );
        true
    }

    /// То же, но отказ попадает в аудит: тихий отказ выглядел бы как
    /// «квитанции не было», хотя она пришла и не прошла проверку.
    pub fn accept_payment_receipt_logged(
        &mut self,
        receipt: social_receipt::SignedPaymentReceipt,
    ) -> bool {
        let order_id = receipt.receipt.order_id.clone();
        let accepted = self.accept_payment_receipt(receipt);
        if !accepted {
            self.log_action(
                "order.receipt.rejected",
                order_id,
                0,
                Some("untrusted provider or invoice mismatch".into()),
            );
        }
        accepted
    }

    /// Положить проверенную квитанцию в книгу. Книга ограничена: квитанции
    /// приходят от второй стороны, и без предела одна серия платежей вытесняет
    /// память устройства.
    fn store_receipt(&mut self, receipt: social_receipt::SignedPaymentReceipt) {
        self.receipts.push(receipt);
        if self.receipts.len() > MAX_RECEIPTS {
            let excess = self.receipts.len() - MAX_RECEIPTS;
            self.receipts.drain(0..excess);
        }
    }

    /// Сумма и продавец по последнему счёту заказа.
    fn invoice_facts(&self, order_id: &str) -> Option<(u64, Fingerprint)> {
        let invoice = self
            .orders
            .history(order_id)
            .into_iter()
            .filter(|event| event.event.status == social_orders::OrderStatus::Invoiced)
            .next_back()?;
        Some((invoice.event.amount_kopecks?, invoice.event.author.fp.clone()))
    }

    /// Вернуть деньги и закрыть заказ: квитанция возврата обязательна.
    ///
    /// Проверки те же, что у оплаты, но с обратным знаком: доверенный ключ
    /// провайдера, тот же заказ, тот же продавец, та же сумма, что была
    /// оплачена. Без документа возврат был бы словом.
    pub fn refund_order(
        &mut self,
        order_id: String,
        refund: social_receipt::SignedRefundReceipt,
        provider: &Author,
        ts: u64,
    ) -> Result<social_orders::SignedOrderEvent, AppError> {
        self.require_order_right(social_staff::StaffAction::Cancel)?;
        self.require_status_seller(&order_id, "refund")?;
        self.require_transition(&order_id, social_orders::OrderStatus::Cancelled)?;
        let Some(trusted) = self.payment_provider.clone() else {
            return Err(AppError::Canonical(
                "refund requires a trusted payment provider".into(),
            ));
        };
        if !trusted.fp.same(&provider.fp) {
            return Err(AppError::Canonical(
                "refund provider is not the trusted one".into(),
            ));
        }
        let (paid, seller) = self.paid_facts(&order_id).ok_or_else(|| {
            AppError::Canonical("order has no payment to refund".into())
        })?;
        // Полный возврат возвращает ОСТАТОК, а не «ещё раз всю сумму»: если
        // часть уже вернули, квитанция на всю сумму означала бы двойной возврат.
        let left = paid.saturating_sub(self.refunded_kopecks(&order_id));
        refund
            .verify_for_partial(&trusted, &order_id, &seller, left)
            .map_err(|e| AppError::Canonical(format!("refund receipt: {e}")))?;
        if refund.receipt.amount_kopecks != left {
            return Err(AppError::Canonical(format!(
                "refund must cover the remaining amount: left {left}, receipt {}",
                refund.receipt.amount_kopecks
            )));
        }

        self.store_refund(refund.clone());
        let prev = self
            .orders
            .latest(&order_id)
            .ok_or_else(|| AppError::Canonical("unknown order".into()))?;
        let mut event = social_orders::OrderEventV1::cancelled(
            self.identity.author().clone(),
            order_id.clone(),
            ts,
            Some(format!("refund {}", refund.receipt.provider_ref)),
            prev.id(),
        )
        .map_err(|e| AppError::Canonical(e.to_string()))?;
        event.note = Some(format!(
            "refund {} {}:{}",
            refund.receipt.provider_ref, refund.receipt.currency, paid
        ));
        let signed = event
            .sign(self.identity.signing_seed())
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        self.orders.push(signed.clone());
        self.log_action(
            "order.refund",
            order_id,
            ts,
            Some(format!("provider_ref={}", refund.receipt.provider_ref)),
        );
        Ok(signed)
    }

    /// Покупка доступа к каналу, подтверждённая оплатой.
    ///
    /// Заказ считается покупкой только если: последний статус — `Paid`,
    /// квитанция уже принята (доверенный провайдер + сверка с суммой),
    /// позиция выглядит как `channel:<id>:<months>`. Тогда покупателю можно
    /// выдать право, не спрашивая его ни о чём.
    #[must_use]
    pub fn channel_purchase(&self, order_id: &str) -> Option<ChannelPurchase> {
        let latest = self.orders.latest(order_id)?;
        if latest.event.status != social_orders::OrderStatus::Paid {
            return None;
        }
        if self.receipt_for(order_id).is_none() {
            return None;
        }
        // Возвращённые деньги — не покупка. Даже если статус остался `Paid`
        // (частичный возврат его не двигает), право по такому заказу не выдают:
        // «оплачено и вернули» — это не «куплено».
        if self.refunded_kopecks(order_id) > 0 {
            return None;
        }
        // Позиции лежат в заявке и счёте, а событие оплаты их не повторяет:
        // ищем по всей цепочке, а не только в последнем событии.
        let (channel_id, months) = self
            .orders
            .history(order_id)
            .into_iter()
            .flat_map(|event| event.event.items.clone())
            .find_map(|item| parse_channel_sku(&item.sku))?;
        // Покупатель — клиент заказа, а не автор события оплаты: при оплате
        // наличными `Paid` подписывает продавец, и право всё равно клиенту.
        let (buyer, _) = self.order_roles(order_id)?;
        Some(ChannelPurchase {
            buyer,
            channel_id,
            months,
            paid_kopecks: latest.event.amount_kopecks?,
        })
    }

    /// Покупка платного видео: те же признаки оплаченного заказа, что и у
    /// канала, но позиция `video:<id>:<days>`. Возвраты исключены.
    #[must_use]
    pub fn video_purchase(&self, order_id: &str) -> Option<VideoPurchase> {
        let latest = self.orders.latest(order_id)?;
        if latest.event.status != social_orders::OrderStatus::Paid {
            return None;
        }
        if self.receipt_for(order_id).is_none() || self.refunded_kopecks(order_id) > 0 {
            return None;
        }
        let (video_id, days) = self
            .orders
            .history(order_id)
            .into_iter()
            .flat_map(|event| event.event.items.clone())
            .find_map(|item| parse_video_sku(&item.sku))?;
        let (buyer, _) = self.order_roles(order_id)?;
        Some(VideoPurchase {
            buyer,
            video_id,
            days,
            paid_kopecks: latest.event.amount_kopecks?,
        })
    }

    /// Сколько было оплачено и кому — по событию `Paid` этого заказа.
    fn paid_facts(&self, order_id: &str) -> Option<(u64, Fingerprint)> {
        // Ищем последний `Paid` в истории, а не «последнее событие»: получатель
        // проверяет квитанцию уже после того, как применил отмену.
        let paid = self
            .orders
            .history(order_id)
            .into_iter()
            .filter(|event| event.event.status == social_orders::OrderStatus::Paid)
            .next_back()?;
        let seller = self
            .orders
            .history(order_id)
            .into_iter()
            .filter(|event| event.event.status == social_orders::OrderStatus::Invoiced)
            .next_back()?
            .event
            .author
            .fp
            .clone();
        Some((paid.event.amount_kopecks?, seller))
    }

    fn store_refund(&mut self, refund: social_receipt::SignedRefundReceipt) {
        let id = refund.receipt.refund_id();
        if self
            .refunds
            .iter()
            .any(|known| known.receipt.refund_id() == id)
        {
            return;
        }
        self.refunds.push(refund);
        if self.refunds.len() > MAX_REFUNDS {
            let excess = self.refunds.len() - MAX_REFUNDS;
            self.refunds.drain(0..excess);
        }
    }

    /// Квитанция возврата по заказу.
    #[must_use]
    pub fn refund_for(&self, order_id: &str) -> Option<&social_receipt::SignedRefundReceipt> {
        self.refunds
            .iter()
            .rev()
            .find(|refund| refund.receipt.order_id == order_id)
    }

    #[must_use]
    pub fn refunds_snapshot(&self) -> Vec<social_receipt::SignedRefundReceipt> {
        self.refunds.clone()
    }

    /// Восстановление книги возвратов: каждая квитанция проверяется по форме
    /// (подпись провайдера сверяется доверенным ключом при использовании).
    pub fn restore_refunds(
        &mut self,
        refunds: Vec<social_receipt::SignedRefundReceipt>,
    ) -> Result<(), AppError> {
        for refund in refunds {
            refund
                .verify_shape()
                .map_err(|e| AppError::Canonical(format!("stored refund: {e}")))?;
            self.store_refund(refund);
        }
        Ok(())
    }

    /// Принять чужой возврат: доверенный провайдер + сумма в пределах остатка.
    ///
    /// Раньше требовалось точное равенство с оплатой, и частичный возврат
    /// отвергался — хотя именно его провайдер и подписывает, когда вернули
    /// часть. Остаток считается по уже принятым возвратам: два «частичных» по
    /// половине не должны сложиться в возврат больше оплаты.
    pub fn accept_refund_receipt(
        &mut self,
        refund: social_receipt::SignedRefundReceipt,
    ) -> bool {
        let Some(provider) = self.payment_provider.clone() else {
            return false;
        };
        let order_id = refund.receipt.order_id.clone();
        let Some((paid, seller)) = self.paid_facts(&order_id) else {
            return false;
        };
        let left = paid.saturating_sub(self.refunded_kopecks(&order_id));
        if refund
            .verify_for_partial(&provider, &order_id, &seller, left)
            .is_err()
        {
            return false;
        }
        self.store_refund(refund);
        true
    }

    /// То же с записью отказа в аудит.
    pub fn accept_refund_receipt_logged(
        &mut self,
        refund: social_receipt::SignedRefundReceipt,
    ) -> bool {
        let order_id = refund.receipt.order_id.clone();
        let accepted = self.accept_refund_receipt(refund);
        if !accepted {
            self.log_action(
                "order.refund.rejected",
                order_id,
                0,
                Some("untrusted provider or payment mismatch".into()),
            );
        }
        accepted
    }

    /// Требовать квитанцию провайдера для выполнения заказа.
    pub fn set_require_receipt(&mut self, enabled: bool) {
        self.require_receipt = enabled;
    }

    #[must_use]
    pub fn require_receipt_enabled(&self) -> bool {
        self.require_receipt
    }

    /// Квитанция, принятая по этому заказу.
    #[must_use]
    pub fn receipt_for(&self, order_id: &str) -> Option<&social_receipt::SignedPaymentReceipt> {
        self.receipts
            .iter()
            .rev()
            .find(|r| r.receipt.order_id == order_id)
    }

    /// Snapshot квитанций для персистентности.
    #[must_use]
    pub fn receipts_snapshot(&self) -> Vec<social_receipt::SignedPaymentReceipt> {
        self.receipts.clone()
    }

    /// Восстановить квитанции из снимка.
    ///
    /// Здесь проверяется только форма: подпись требует ключа провайдера,
    /// которого в снимке нет. Доверие установлено в момент `attach`; снимок
    /// лишь хранит уже принятое, чтобы продавец видел, чем оплачен заказ.
    pub fn restore_receipts(
        &mut self,
        receipts: Vec<social_receipt::SignedPaymentReceipt>,
    ) -> Result<(), AppError> {
        for receipt in receipts {
            receipt
                .verify_shape()
                .map_err(|e| AppError::Canonical(format!("stored receipt: {e}")))?;
            self.receipts.push(receipt);
        }
        Ok(())
    }

    /// Включить/выключить поимённую аналитику доставки (opt-in).
    ///
    /// Выключение стирает уже собранные имена: согласие, действующее только
    /// на будущее, оставляет у продавца всё, что собрано раньше.
    pub fn set_delivery_analytics(&mut self, detailed: bool) {
        self.delivery.set_detailed(detailed);
    }

    #[must_use]
    pub fn delivery_analytics_enabled(&self) -> bool {
        self.delivery.detailed()
    }

    /// Отчёты о доставке собственных постов, свежие первыми.
    #[must_use]
    pub fn delivery_reports(&self) -> Vec<DeliveryReport> {
        self.delivery.reports()
    }

    #[must_use]
    pub fn delivery_report(&self, post_id: &str) -> Option<DeliveryReport> {
        self.delivery.report(post_id)
    }

    /// Итог: (поставлено в очередь, без материала, ошибок).
    #[must_use]
    pub fn delivery_totals(&self) -> (usize, usize, usize) {
        self.delivery.totals()
    }

    pub(crate) fn record_delivery(&mut self, report: DeliveryReport) {
        self.delivery.record(report);
    }

    /// Снимок отчётов для персиста (счётчики + отпечатки при согласии).
    #[must_use]
    pub fn delivery_snapshot(&self) -> Vec<DeliveryReport> {
        self.delivery.snapshot()
    }

    /// Восстановить отчёты после рестарта. Согласие применяется ДО
    /// восстановления, поэтому снимок с именами при отозванном согласии
    /// принимается без имён.
    pub fn restore_delivery_reports(&mut self, reports: Vec<DeliveryReport>) {
        self.delivery.restore(reports);
    }

    /// Отметить выполнение (Fulfilled) продавцом.
    pub fn fulfill_order(
        &mut self,
        order_id: String,
        ts: u64,
    ) -> Result<social_orders::SignedOrderEvent, AppError> {
        self.require_order_right(social_staff::StaffAction::Fulfill)?;
        self.require_status_seller(&order_id, "fulfill")?;
        self.require_transition(&order_id, social_orders::OrderStatus::Fulfilled)?;
        // Если продавец требует квитанцию провайдера, слово клиента «я оплатил»
        // закрыть заказ не даёт: нужно принятое доказательство оплаты.
        if self.require_receipt && self.receipt_for(&order_id).is_none() {
            return Err(AppError::Canonical(
                "order has no verified payment receipt".into(),
            ));
        }
        let prev = self
            .orders
            .latest(&order_id)
            .ok_or_else(|| AppError::Canonical("unknown order".into()))?;
        let event = social_orders::OrderEventV1::fulfilled(
            self.identity.author().clone(),
            order_id,
            ts,
            prev.id(),
        )
        .map_err(|e| AppError::Canonical(e.to_string()))?;
        let signed = event
            .sign(self.identity.signing_seed())
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        let id = signed.event.order_id.clone();
        self.orders.push(signed.clone());
        self.log_action("order.fulfill", id, ts, None);
        Ok(signed)
    }

    /// Отменить заказ (Cancelled) любой стороной.
    pub fn cancel_order(
        &mut self,
        order_id: String,
        ts: u64,
        note: Option<String>,
    ) -> Result<social_orders::SignedOrderEvent, AppError> {
        self.require_order_right(social_staff::StaffAction::Cancel)?;
        self.require_transition(&order_id, social_orders::OrderStatus::Cancelled)?;
        // Оплаченный заказ закрывается отменой только вместе с документом
        // возврата: иначе деньги у покупателя списаны, а заказ просто исчез.
        if self
            .orders
            .latest(&order_id)
            .is_some_and(|latest| latest.event.status == social_orders::OrderStatus::Paid)
        {
            return Err(AppError::Canonical(
                "paid order can be cancelled only with a refund receipt (refund_order)".into(),
            ));
        }
        let prev = self
            .orders
            .latest(&order_id)
            .ok_or_else(|| AppError::Canonical("unknown order".into()))?;
        let event = social_orders::OrderEventV1::cancelled(
            self.identity.author().clone(),
            order_id,
            ts,
            note,
            prev.id(),
        )
        .map_err(|e| AppError::Canonical(e.to_string()))?;
        let signed = event
            .sign(self.identity.signing_seed())
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        let id = signed.event.order_id.clone();
        self.orders.push(signed.clone());
        self.log_action("order.cancel", id, ts, None);
        Ok(signed)
    }

    /// Очередь заявок CRM.
    pub fn orders(&self) -> &social_orders::OrderQueue {
        &self.orders
    }

    /// Заявки по метке.
    pub fn orders_by_label(&self, label: &str) -> Vec<&social_orders::SignedOrderEvent> {
        self.orders.by_label(label)
    }

    /// Шаблон автоответа: `None` — заказы без меток.
    pub fn set_auto_reply(&mut self, label: Option<String>, text: impl Into<String>) {
        self.crm.set(label, text);
    }

    #[must_use]
    pub fn auto_reply_rules(&self) -> &[AutoReplyRule] {
        self.crm.rules()
    }

    pub fn clear_auto_replies(&mut self) {
        self.crm.clear();
    }

    /// Восстановить шаблоны из снимка: через `set`, чтобы пустые и дубли
    /// из старого файла не воскресали.
    pub fn restore_auto_replies(&mut self, rules: impl IntoIterator<Item = AutoReplyRule>) {
        self.crm.clear();
        for rule in rules {
            self.crm.set(rule.label, rule.text);
        }
    }

    /// Заявки по статусу.
    pub fn orders_by_status(&self, status: social_orders::OrderStatus) -> Vec<&social_orders::SignedOrderEvent> {
        self.orders.by_status(status)
    }

    /// История заказа.
    pub fn order_history(&self, order_id: &str) -> Vec<&social_orders::SignedOrderEvent> {
        self.orders.history(order_id)
    }

    // ── Сотрудники и аудит ──────────────────────────────────────────────

    /// Роль локального пользователя в этом бизнесе.
    ///
    /// Порядок честный и без догадок:
    /// 1) есть действующее назначение в книге → его роль;
    /// 2) я — владелец (карточка бизнеса моя, или в книге есть гранты с моим
    ///    `owner_fp`, или книга пуста вовсе — тогда это личный аккаунт);
    /// 3) иначе `None` и действие запрещено.
    ///
    /// Именно поэтому отозванный сотрудник не становится владельцем: его
    /// `role_of` пуст, а `owner_fp` в книге — чужой.
    #[must_use]
    pub fn staff_role(&self) -> Option<social_staff::StaffRole> {
        let me = self.identity.fingerprint();
        if let Some(role) = self.staff.role_of(me.as_str()) {
            return Some(role);
        }
        let owns_card = self
            .business_card
            .as_ref()
            .is_some_and(|card| card.card.author.fp.same(me));
        let owns_grants = self
            .staff
            .snapshot()
            .iter()
            .any(|grant| grant.grant.owner_fp == me.as_str());
        let empty_book = self.staff.snapshot().is_empty() && self.business_card.is_none();
        if owns_card || owns_grants || empty_book {
            Some(social_staff::StaffRole::Owner)
        } else {
            None
        }
    }

    /// Найти автора владельца по отпечатку, беря ключ СНАРУЖИ конверта.
    ///
    /// Три доверенных источника: собственный ключ, подписанная карточка
    /// бизнеса, адресная книга (`peers`). Если ключа нет ни в одном — владелец
    /// неизвестен, и такой грант доверия не получает.
    fn owner_author(&self, owner_fp: &str) -> Option<Author> {
        if owner_fp == self.identity.fingerprint().as_str() {
            return Some(self.identity.author().clone());
        }
        if let Some(card) = self.business_card.as_ref() {
            if card.card.author.fp.as_str() == owner_fp {
                return Some(card.card.author.clone());
            }
        }
        self.peers
            .iter()
            .find(|peer| peer.fp.as_str() == owner_fp && !peer.pub_key.trim().is_empty())
            .and_then(|peer| Author::from_public_key_hex(&peer.pub_key).ok())
    }

    /// Проверить право на действие с заявкой. Ошибка — не «мягкий» отказ,
    /// а запрет: вызывающий обязан его вернуть, а не проглотить.
    fn require_order_right(&self, action: social_staff::StaffAction) -> Result<(), AppError> {
        let Some(role) = self.staff_role() else {
            return Err(AppError::Canonical(
                "local identity is not the business owner or a staff member".into(),
            ));
        };
        let allowed = match action {
            social_staff::StaffAction::AcceptOrder => role.can_accept_orders(),
            social_staff::StaffAction::Invoice => role.can_invoice(),
            social_staff::StaffAction::Fulfill => role.can_fulfill(),
            social_staff::StaffAction::Cancel => role.can_cancel(),
            social_staff::StaffAction::ManageStaff => role.can_manage_staff(),
        };
        if !allowed {
            return Err(AppError::Canonical(format!(
                "role {} cannot perform {}",
                role.as_str(),
                action.as_str()
            )));
        }
        Ok(())
    }

    /// Записать действие в аудит. Подпись — ключом действующего лица.
    fn log_action(
        &mut self,
        action: impl Into<String>,
        subject: impl Into<String>,
        ts: u64,
        note: Option<String>,
    ) {
        let entry = social_staff::AuditEntryV1::new(
            self.identity.author(),
            action,
            subject,
            ts,
            note,
        );
        if let Ok(signed) = entry.sign(self.identity.signing_seed()) {
            self.audit.push(signed);
        }
    }

    /// Выдать роль сотруднику. Право — только у владельца.
    pub fn grant_staff(
        &mut self,
        staff_fp: &str,
        role: social_staff::StaffRole,
        label: Option<String>,
        ts: u64,
    ) -> Result<social_staff::SignedStaffGrant, AppError> {
        self.require_order_right(social_staff::StaffAction::ManageStaff)?;
        // Предел мест: не платный гейт (P1 обещает бесплатные операции), а
        // граница книги, чтобы «команда» не превращалась в бесконечный список.
        // Повторное назначение уже действующего сотрудника место не тратит.
        let already_active = self.staff.active().iter().any(|(fp, _)| fp == staff_fp);
        if !already_active && self.staff.active().len() >= social_staff::SEAT_LIMIT {
            return Err(AppError::Canonical(format!(
                "staff seat limit reached ({})",
                social_staff::SEAT_LIMIT
            )));
        }
        let grant = social_staff::StaffGrantV1::grant(
            self.identity.fingerprint().clone(),
            social_model::Fingerprint::from_str(staff_fp),
            role,
            label,
            ts,
        )
        .map_err(|e| AppError::Canonical(e.to_string()))?;
        let signed = grant
            .sign(self.identity.signing_seed())
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        signed
            .verify_for_owner(self.identity.author())
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        self.staff
            .accept(signed.clone())
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        self.log_action(
            "staff.grant",
            staff_fp,
            ts,
            Some(format!("role={}", role.as_str())),
        );
        Ok(signed)
    }

    /// Отозвать роль. Право — только у владельца.
    pub fn revoke_staff(
        &mut self,
        staff_fp: &str,
        ts: u64,
    ) -> Result<(), AppError> {
        self.require_order_right(social_staff::StaffAction::ManageStaff)?;
        let current = self
            .staff
            .snapshot()
            .into_iter()
            .filter(|g| g.grant.staff_fp == staff_fp)
            .max_by_key(|g| g.grant.ts)
            .ok_or_else(|| AppError::Canonical(format!("unknown staff member: {staff_fp}")))?;
        let signed = current
            .grant
            .revoke(ts)
            .sign(self.identity.signing_seed())
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        self.staff
            .accept(signed)
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        self.log_action("staff.revoke", staff_fp, ts, None);
        Ok(())
    }

    /// Действующие сотрудники.
    #[must_use]
    pub fn staff_active(&self) -> Vec<(String, social_staff::StaffRole)> {
        self.staff.active()
    }

    /// Роль конкретного сотрудника (для UI и проверок).
    #[must_use]
    pub fn staff_role_of(&self, fp: &str) -> Option<social_staff::StaffRole> {
        self.staff.role_of(fp)
    }

    /// Журнал аудита.
    #[must_use]
    pub fn audit_log(&self) -> &[social_staff::SignedAuditEntry] {
        &self.audit
    }

    /// Восстановить сотрудников из snapshot с проверкой каждой подписи
    /// против владельца из карточки бизнеса.
    pub fn restore_staff(
        &mut self,
        grants: Vec<social_staff::SignedStaffGrant>,
    ) -> Result<(), AppError> {
        for grant in grants {
            // Ключ владельца берётся снаружи конверта (свой, карточка или
            // адресная книга). Раньше проверка шла только при наличии
            // карточки, и без неё в книгу попадали непроверенные гранты.
            let owner = self.owner_author(&grant.grant.owner_fp).ok_or_else(|| {
                AppError::Canonical(format!(
                    "stored staff grant: unknown owner {}",
                    grant.grant.owner_fp
                ))
            })?;
            grant
                .verify_for_owner(&owner)
                .map_err(|e| AppError::Canonical(format!("stored staff grant: {e}")))?;
            self.staff
                .accept(grant)
                .map_err(|e| AppError::Canonical(e.to_string()))?;
        }
        Ok(())
    }

    /// Snapshot сотрудников для персистентности.
    #[must_use]
    pub fn staff_snapshot(&self) -> Vec<social_staff::SignedStaffGrant> {
        self.staff.snapshot()
    }

    /// Snapshot аудита.
    #[must_use]
    pub fn audit_snapshot(&self) -> Vec<social_staff::SignedAuditEntry> {
        self.audit.clone()
    }

    /// Восстановить аудит (подписи проверяются формой: ключ автора может
    /// быть неизвестен этой книге, но запись остаётся в истории как есть).
    pub fn restore_audit(&mut self, entries: Vec<social_staff::SignedAuditEntry>) {
        self.audit.extend(entries);
    }

    /// Собрать запрос лицензии для этого устройства. `device_cert` — из
    /// bundle связывания (аккаунт разрешил это устройство).
    pub fn license_request(
        &self,
        device_seed_hex: &str,
        device_fp: &str,
        ts: u64,
        nonce: &str,
        device_cert: Option<social_device::DeviceCert>,
    ) -> Result<social_license::LicenseRequest, String> {
        let account_pub = social_model::post::public_key_hex(self.identity.signing_seed())
            .map_err(|e| format!("account pub: {e}"))?;
        social_license::LicenseRequest::build(
            device_seed_hex,
            &account_pub,
            device_fp,
            ts,
            nonce,
            device_cert,
        )
    }
}
