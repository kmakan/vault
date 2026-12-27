//! Vault Sfera — тонкий слой Tauri-команд `social_*` (ADR-006 §9.1, §9.3).
//!
//! Правило: FFI — это только граница. Каждая команда вызывает ОДИН facade
//! `social-app`, превращает ошибку в типизированный `CommandError` и ловит
//! панику через `catch_unwind`. Никаких решений, форматов и правил здесь нет;
//! DTO версионированы, чтобы менять-wire явно.
//!
//! Tauri подключён с `default-features = false`: только макрос команд и IPC-типы,
//! без GUI-рантайма. Те же функции вызываются напрямую из тестов.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use sfera_billing::creator::{
    check_entitlement, parse_price_kopecks, renewal_end, sign_creator_catalog, sign_entitlement,
    verify_entitlement, CreatorCatalog, CreatorEntitlement, CreatorPlan, EntitlementKind,
};
use storage_api::Range;
use social_model::{Author, Fingerprint};
use social_app::{
    AppError, Audience, ContactRecord, MediaRef, PostAudience, ProfileLink,
    SferaApp, SignedPost, StoreCaps, SyncReport,
};

mod stream;
mod persistence;
mod invites;
mod requests;
mod blocked;
mod saved;
pub mod video;
pub mod video_live;
pub mod room_video;

pub use stream::{
    media_url, parse_http_range, parse_media_path, resolve_range, serve_range, serve_video_range,
    stream_info, valid_blob_id, video_media_url, MediaResponse, MediaTarget, RangeSpec, MEDIA_SCHEME,
};

/// Версия wire-контракта команд. Поднимать при ломающем изменении DTO.
pub const API_VERSION: u8 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandError {
    /// Машинный код: `version`, `input`, `app`, `transport`, `panic`, `lock`.
    pub code: String,
    pub message: String,
}

impl CommandError {
    pub fn is_retryable(&self) -> bool {
        self.code == "retryable"
    }
    fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into() }
    }
    fn version() -> Self { Self::new("version", "unsupported API version") }
    /// Проверка тестового/живого харнесса через ту же типизированную ошибку.
    pub fn for_harness(code: &str, message: impl Into<String>) -> Self { Self::new(code, message) }
    fn input(e: impl std::fmt::Display) -> Self { Self::new("input", e.to_string()) }
    fn backend(e: impl std::fmt::Display) -> Self { Self::new("backend", e.to_string()) }
    fn panic() -> Self { Self::new("panic", "command panicked; app state intact") }
    fn lock() -> Self { Self::new("lock", "app state lock poisoned") }
}

impl From<AppError> for CommandError {
    fn from(e: AppError) -> Self { Self::new("app", e.to_string()) }
}

/// Порт доставки: тонкий адаптер поверх email/relay. Решение о том, что
/// отправлять, принимает outbox; здесь только «отправить / не отправилось».
pub trait DeliveryPort: Send + Sync {
    fn send(&self, item: &social_app::OutboxItem) -> bool;
}

/// Состояние команд: приложение + порт доставки. Блокировка на всё время
/// команды — последовательный доступ к локальному состоянию фич.
pub struct SferaState {
    app: Mutex<SferaApp>,
    delivery: Option<Arc<dyn DeliveryPort>>,
    /// Манифесты только принятых и проверенных профилей; ключ не уходит в JS.
    received_avatars: Mutex<std::collections::HashMap<String, social_library::AvatarManifest>>,
    /// Каталог локальных ключей и метаданных (media_library.json).
    keys_dir: std::path::PathBuf,
    /// Выданные приглашения в контакты: без них принимать заявки нечем (ADR-008).
    invites: Mutex<social_invite::InviteBook>,
    /// Заблокированные авторы: держим на диске, иначе блокировка живёт до рестарта,
    /// а магазины требуют, чтобы она работала постоянно (UGC).
    blocked: Mutex<std::collections::BTreeSet<String>>,
    /// Избранные записи (ID постов): на диске, переживают перезапуск.
    saved: Mutex<std::collections::BTreeSet<String>>,
    /// Локальные публичные витрины. Путь фиксируется при старте состояния:
    /// команды не перечитывают env на каждый вызов.
    public_root: std::path::PathBuf,
}

impl SferaState {
    pub fn new(app: SferaApp, delivery: Option<Arc<dyn DeliveryPort>>) -> Self {
        let keys_dir = std::env::var("SFERA_KEYS_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| {
                dirs::home_dir()
                    .unwrap_or_else(|| std::path::PathBuf::from("."))
                    .join(".sfera")
                    .join("keys")
            });
        let public_root = std::env::var("SFERA_PUBLIC_ROOT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| keys_dir.join("public").join("channels"));
        Self {
            app: Mutex::new(app),
            delivery,
            received_avatars: Mutex::new(std::collections::HashMap::new()),
            keys_dir,
            invites: Mutex::new(social_invite::InviteBook::default()),
            blocked: Mutex::new(std::collections::BTreeSet::new()),
            saved: Mutex::new(std::collections::BTreeSet::new()),
            public_root,
        }
    }

    pub fn with_keys_dir(mut self, dir: impl Into<std::path::PathBuf>) -> Self {
        let dir = dir.into();
        // Витрина должна лежать в доступном на запись каталоге приложения, а не
        // считаться от home_dir: на Android home_dir — корень ФС (read-only),
        // и публикация открытого аккаунта падала с «Read-only file system».
        if std::env::var("SFERA_PUBLIC_ROOT").is_err() {
            self.public_root = dir.join("public").join("channels");
        }
        self.keys_dir = dir;
        self
    }

    /// Изолированный корень публичных витрин для тестов и локальной приёмки.
    #[doc(hidden)]
    pub fn with_public_root(mut self, dir: impl Into<std::path::PathBuf>) -> Self {
        self.public_root = dir.into();
        self
    }

    /// Восстановить принятую книгу после загрузки app data и до первой команды.
    /// Пустого файла нет — это первый запуск, а не потеря книги.
    pub fn load_received_profiles(self) -> Result<Self, CommandError> {
        let avatars = self.call(|app| {
            let avatars = persistence::load_at(&self.keys_dir, app).map_err(CommandError::from)?;
            persistence::load_discussion_at(&self.keys_dir, app).map_err(CommandError::from)?;
            Ok(avatars)
        })?;
        *self.received_avatars.lock().map_err(|_| CommandError::backend("received avatars lock"))? = avatars;
        let book = invites::load_at(&self.keys_dir).map_err(CommandError::backend)?;
        *self.invites.lock().map_err(|_| CommandError::backend("invites lock"))? = book;
        // Блокировки восстанавливаем в книгу контактов: лента и обсуждения смотрят на неё.
        let blocked = blocked::load_at(&self.keys_dir).map_err(CommandError::backend)?;
        {
            let mut app = self.app.lock().map_err(|_| CommandError::backend("app lock"))?;
            for fp in &blocked {
                let parsed = social_app::Fingerprint::from_str(fp);
                app.contacts_mut()
                    .upsert(social_contacts::ContactRecord::blocked(parsed));
            }
        }
        *self.blocked.lock().map_err(|_| CommandError::backend("blocked lock"))? = blocked;
        let saved = saved::load_at(&self.keys_dir).map_err(CommandError::backend)?;
        *self.saved.lock().map_err(|_| CommandError::backend("saved lock"))? = saved;
        Ok(self)
    }

    /// Сохранить книгу и манифесты после изменения профиля. Если диск отказал,
    /// команда возвращает ошибку, а не заявляет устойчивое сохранение.
    fn persist_received_profiles(&self, app: &SferaApp) -> Result<(), CommandError> {
        let path = self.keys_dir.join(persistence::FILE);
        // Битый файл не перезаписывается новым снимком: это была бы потеря
        // принятой книги без явной диагностики.
        if path.exists() {
            persistence::validate_at(&self.keys_dir).map_err(CommandError::from)?;
        }
        let avatars = self.received_avatars.lock()
            .map_err(|_| CommandError::backend("received avatars lock"))?;
        persistence::save_at(
            &self.keys_dir,
            app.profiles().snapshot(),
            app.feed_snapshot(),
            &avatars,
            app.discussion().snapshot_comments(),
            app.discussion().snapshot_reactions(),
            app.orders_snapshot(),
            app.license().cloned(),
            app.business_card().cloned(),
            app.peer_cards_snapshot(),
            app.staff_snapshot(),
            app.audit_snapshot(),
            app.receipts_snapshot(),
            app.require_receipt_enabled(),
            app.delivery_analytics_enabled(),
            app.delivery_snapshot(),
            app.auto_reply_rules(),
            app.payment_provider().map(|a| a.pub_key.as_str()),
            app.refunds_snapshot(),
        )
        .map_err(CommandError::from)
    }

    /// Быстрый отсев чужих конвертов: это не замена AEAD, а отказ от
    /// бессмысленной PQ-дешифровки и повторного сканирования такого письма.
    pub fn is_envelope_recipient(&self, envelope: &social_delivery::SealedEnvelope) -> bool {
        social_keys::load_at(&self.keys_dir).ok()
            .and_then(|keys| keys.fingerprint().ok())
            .is_some_and(|fp| fp.same(&envelope.to))
    }

    /// Единственный путь к ядру: паника поймана, poisoned-lock — ошибка.
    /// Используется и Tauri-командами, и CLI-приёмкой реального приложения.
    pub fn call<R>(&self, f: impl FnOnce(&mut SferaApp) -> Result<R, CommandError>) -> Result<R, CommandError> {
        match catch_unwind(AssertUnwindSafe(|| {
            let mut app = self.app.lock().map_err(|_| CommandError::lock())?;
            f(&mut app)
        })) {
            Ok(r) => r,
            Err(_) => Err(CommandError::panic()),
        }
    }

    /// Один и тот же drain для Tauri и CLI: статус меняется только после
    /// подтверждения транспортного порта, никакого «успеха» по таймеру.
    pub fn sync_outbox(&self, now: u64) -> Result<ReportDto, CommandError> {
        let delivery = self.delivery.clone().ok_or_else(|| CommandError::new("transport", "no delivery port"))?;
        self.call(move |app| {
            let r = app.sync_outbox(now, |item| delivery.send(item));
            Ok(ReportDto { v: API_VERSION, inserted: r.sent, duplicates: r.retried, rejected: r.failed })
        })
    }

    fn mutate<R>(&self, f: impl FnOnce(&mut SferaApp) -> Result<R, CommandError>) -> Result<R, CommandError> {
        self.call(|app| {
            let result = f(app)?;
            self.persist_received_profiles(app)?;
            Ok(result)
        })
    }
    /// Приватные ключи Sfera для приёма конверта: только внутрь Rust-команды,
    /// в DTO/JS не возвращаются.
    pub fn encryption(&self) -> Result<social_keys::EncryptionIdentity, CommandError> {
        social_keys::load_at(&self.keys_dir)
            .map_err(|e| CommandError::backend(format!("encryption: {e}")))
    }

    /// Общий inbox: открыть конверт один раз и маршрутизировать по типу
    /// проверенного payload, а не пытаться принять комментарий как профиль.
    pub fn receive_envelope(
        &self,
        envelope: &social_delivery::SealedEnvelope,
    ) -> Result<OutcomeDto, CommandError> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| CommandError::backend("system clock is before Unix epoch"))?
            .as_secs();
        self.receive_envelope_at(envelope, now)
    }

    /// Тестовые/транспортные часы задаёт Rust, не payload и не JS. Реальный
    /// IMAP использует `receive_envelope` и поэтому получает фактическое время.
    pub fn receive_envelope_at(
        &self,
        envelope: &social_delivery::SealedEnvelope,
        now: u64,
    ) -> Result<OutcomeDto, CommandError> {
        let encryption = self.encryption()?;
        let plaintext = social_delivery::open_payload(
            envelope, encryption.x25519_private_hex(), &envelope.from_x25519,
            encryption.pq_seed_hex(),
        ).map_err(|e| {
            if social_delivery::is_retryable_delivery_error(&e) {
                CommandError::new("retryable", e.to_string())
            } else {
                CommandError::input(e)
            }
        })?;
        // Пакет доступа приходит тем же адресным конвертом, что пост и
        // профиль: домен payload'а решает, куда его принять.
        if let Ok(package) = video_inbox::VideoAccessPackage::parse_json(&plaintext) {
            let own_fp = self.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
            package
                .check_subject_fp(&own_fp)
                .map_err(|e| CommandError::input(e.to_string()))?;
            let outcome = video_inbox::put_at(&self.keys_dir, package, now)
                .map_err(|e| CommandError::backend(e.to_string()))?;
            let outcome = match outcome {
                video_inbox::PutOutcome::Inserted => "inserted",
                video_inbox::PutOutcome::Updated => "updated",
            };
            return self.mutate(|_| {
                Ok(OutcomeDto {
                    v: API_VERSION,
                    kind: Some("video_access".to_string()),
                    event: Some("video_access".to_string()),
                    outcome: outcome.to_string(),
                })
            });
        }
        if let Ok(bundle) = social_paid::parse_bundle_wire_json(&plaintext) {
            let (_, replaced) = import_paid_bundle_checked(self, bundle, now)?;
            return self.mutate(|_| Ok(OutcomeDto {
                v: API_VERSION,
                kind: Some("paid_bundle".to_string()),
                event: Some("paid_bundle".to_string()),
                outcome: if replaced { "updated" } else { "inserted" }.to_string(),
            }));
        }
        if let Ok(offer) = serde_json::from_str::<video_replica::ReplicaOfferV1>(&plaintext) {
            if !offer.verify() {
                return Err(CommandError::input("invalid video replica offer"));
            }
            let own_fp = self.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
            if !offer
                .permission
                .allowed
                .iter()
                .any(|fp| fp == &own_fp || fp == "sfera-storage")
            {
                return Err(CommandError::input(
                    "video replica offer is not addressed to this device",
                ));
            }
            video_store::save_replica(&self.keys_dir, &offer.permission)
                .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
            video_store::save_replica_offer(&self.keys_dir, &offer)
                .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
            return Ok(OutcomeDto {
                v: API_VERSION,
                kind: Some("video_replica".to_string()),
                event: Some("video_replica_offer".to_string()),
                outcome: "inserted".to_string(),
            });
        }
        if let Ok(replica) = serde_json::from_str::<video_replica::ReplicaPermissionV1>(&plaintext) {
            if !video_replica::verify_replica(&replica) {
                return Err(CommandError::input("invalid video replica permission signature"));
            }
            if replica.active {
                let own_fp = self.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
                if !replica
                    .allowed
                    .iter()
                    .any(|fp| fp == &own_fp || fp == "sfera-storage")
                {
                    return Err(CommandError::input(
                        "video replica permission is not addressed to this device",
                    ));
                }
            }
            if !replica.active {
                if let Ok(Some(offer)) =
                    video_store::load_replica_offer(&self.keys_dir, &replica.video_id)
                {
                    for blob_id in video_store::manifest_blob_ids_for(&offer.manifest) {
                        let _ = video_store::remove_blob(&self.keys_dir, &blob_id);
                    }
                    let _ = video_store::remove_locators(&self.keys_dir, &replica.video_id);
                }
                let _ = video_store::remove_replica(&self.keys_dir, &replica.video_id);
                let _ = video_store::remove_replica_offer(&self.keys_dir, &replica.video_id);
                return Ok(OutcomeDto {
                    v: API_VERSION,
                    kind: Some("video_replica".to_string()),
                    event: Some("video_replica_revoked".to_string()),
                    outcome: "removed".to_string(),
                });
            }
            video_store::save_replica(&self.keys_dir, &replica)
                .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
            return Ok(OutcomeDto {
                v: API_VERSION,
                kind: Some("video_replica".to_string()),
                event: Some("video_replica".to_string()),
                outcome: "inserted".to_string(),
            });
        }

        let (kind, event, outcome, profile_id, manifest) = self.call(|app| {
            if let Ok(post) = social_post::parse_post_envelope_json(&plaintext) {
                let outcome = app.receive_post_payload(post, now)?;
                if outcome == social_discussion::EventOutcome::Inserted {
                    self.persist_received_profiles(app)?;
                }
                return Ok(("post".to_string(), "post".to_string(), outcome, String::new(), None));
            }
            // Событие заказа приходит тем же адресным конвертом. Без этой
            // ветки его пытались бы принять как профиль и теряли бы.
            if let Ok(wire) = social_orders::parse_wire_json(&plaintext) {
                // Хвост цепочки применяем первым: иначе событие с пропущенным
                // предшественником отклонилось бы, хотя хвост пришёл рядом.
                for event in wire.chain {
                    app.receive_order_event(event)?;
                }
                let (_, outcome) = app.receive_order_event(wire.event.clone())?;
                // Грант сотрудника проверяется тем же правилом, что в приёме
                // конверта: без него событие от незнакомого ключа — подделка.
                if let Some(grant) = wire.actor_grant.as_ref() {
                    app.verify_order_actor(&wire.event, grant)?;
                }
                // Квитанция ложится в книгу только с доверенным ключом
                // провайдера; без него событие всё равно принимается.
                if let Some(receipt) = wire.receipt {
                    app.accept_payment_receipt_logged(receipt);
                }
                if let Some(refund) = wire.refund {
                    app.accept_refund_receipt_logged(refund);
                }
                if outcome == social_discussion::EventOutcome::Inserted {
                    self.persist_received_profiles(app)?;
                }
                return Ok((
                    "order".to_string(),
                    "order".to_string(),
                    outcome,
                    String::new(),
                    None,
                ));
            }
            // Подписанная карточка организации приходит тем же адресным
            // конвертом, что и заказ. Без этой ветки inbox пытался бы принять
            // её как профиль, и покупатель не увидел бы каталог продавца.
            if let Ok(envelope) = social_business::BusinessCardEnvelope::parse_json(&plaintext) {
                let outcome = match app.receive_business_card(envelope.card)? {
                    social_app::BusinessCardOutcome::Inserted => social_discussion::EventOutcome::Inserted,
                    social_app::BusinessCardOutcome::Updated => social_discussion::EventOutcome::Updated,
                    social_app::BusinessCardOutcome::Duplicate => social_discussion::EventOutcome::Duplicate,
                };
                // Обновлённый каталог тоже обязан пережить рестарт: повторяем
                // персист не только для первой карточки контакта.
                if outcome != social_discussion::EventOutcome::Duplicate {
                    self.persist_received_profiles(app)?;
                }
                return Ok((
                    "business_card".to_string(),
                    "business_card".to_string(),
                    outcome,
                    String::new(),
                    None,
                ));
            }
            if let Ok(payload) = social_discussion::parse_envelope_json(&plaintext) {
                let event = match &payload {
                    social_discussion::DiscussionPayload::SocialComment(_)
                    | social_discussion::DiscussionPayload::CommentSubmission { .. }
                    | social_discussion::DiscussionPayload::CommentAttestation(_) => "comment",
 social_discussion::DiscussionPayload::PeerDelegate(_) => "delegate",
                    social_discussion::DiscussionPayload::SocialReaction(_)
                    | social_discussion::DiscussionPayload::ReactionSubmission { .. }
                    | social_discussion::DiscussionPayload::ReactionAttestation(_) => "reaction",
                };
                let outcome = app.receive_discussion_payload(payload, now)?;
                return Ok(("discussion".to_string(), event.to_string(), outcome, String::new(), None));
            }
            let received = app.receive_profile_envelope(
                envelope, encryption.x25519_private_hex(), encryption.pq_seed_hex(),
            )?;
            let outcome = match received.outcome {
                social_app::ProfileUpsertOutcome::Inserted => social_discussion::EventOutcome::Inserted,
                social_app::ProfileUpsertOutcome::Updated => social_discussion::EventOutcome::Updated,
                social_app::ProfileUpsertOutcome::Duplicate => social_discussion::EventOutcome::Duplicate,
                social_app::ProfileUpsertOutcome::Stale => social_discussion::EventOutcome::Stale,
            };
            Ok(("profile".to_string(), "profile".to_string(), outcome,
                received.profile_id, received.avatar_manifest))
        })?;
        if let Some(manifest) = manifest {
            self.received_avatars.lock().map_err(|_| CommandError::backend("received avatars lock"))?
                .insert(profile_id, manifest);
        }
        self.mutate(|_| Ok(OutcomeDto {
            v: API_VERSION, kind: Some(kind), event: Some(event),
            outcome: format!("{outcome:?}").to_lowercase(),
        }))
    }

    /// Обратная совместимость внешнего порта профиля.
    pub fn receive_profile_envelope(
        &self,
        envelope: &social_delivery::SealedEnvelope,
    ) -> Result<OutcomeDto, CommandError> {
        let encryption = self.encryption()?;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let (dto, manifest_info) = self.call(|app| {
            match app.receive_any_envelope(
                envelope,
                encryption.x25519_private_hex(),
                encryption.pq_seed_hex(),
                now_ms,
            )? {
                social_app::ReceivedEnvelope::Profile(r) => {
                    Ok((OutcomeDto::from(r.outcome), Some((r.profile_id, r.avatar_manifest))))
                }
                social_app::ReceivedEnvelope::Presence { accepted } => Ok((
                    OutcomeDto {
                        v: API_VERSION,
                        outcome: if accepted { "updated" } else { "stale" }.into(),
                        kind: Some("presence".into()),
                        event: None,
                    },
                    None,
                )),
                social_app::ReceivedEnvelope::Story { accepted } => Ok((
                    OutcomeDto {
                        v: API_VERSION,
                        outcome: if accepted { "updated" } else { "stale" }.into(),
                        kind: Some("story".into()),
                        event: None,
                    },
                    None,
                )),
                social_app::ReceivedEnvelope::Room { accepted } => Ok((
                    OutcomeDto {
                        v: API_VERSION,
                        outcome: if accepted { "updated" } else { "stale" }.into(),
                        kind: Some("room".into()),
                        event: None,
                    },
                    None,
                )),
            }
        })?;
        if let Some((profile_id, manifest)) = manifest_info {
            if let Some(manifest) = manifest {
                self.received_avatars
                    .lock()
                    .map_err(|_| CommandError::backend("received avatars lock"))?
                    .insert(profile_id, manifest);
            }
        }
        Ok(dto)
    }

    /// Контакты нового проверенного bundle: меняем сразу, не требуя перезапуска.
    pub fn set_link_contacts(&self, contacts: Vec<social_link::LinkedContact>) -> Result<(), String> {
        let mut app = self.app.lock().map_err(|_| "app state lock poisoned".to_string())?;
        app.set_link_contacts(contacts);
        Ok(())
    }

    /// Сертификат устройства из нового bundle: лицензия подписывается им.
    pub fn set_link_device_cert(&self, cert: social_device::DeviceCert) -> Result<(), String> {
        let mut app = self.app.lock().map_err(|_| "app state lock poisoned".to_string())?;
        app.set_link_device_cert(cert);
        Ok(())
    }

    /// Каталог ключей нужен потоковому HTTP-протоколу: URL содержит только
    /// blob_id, ключ и локальный путь наружу не уходят.
    pub fn keys_dir(&self) -> &std::path::Path {
        &self.keys_dir
    }

    /// Хендл хранилища для async-команд: копируем Arc и не держим mutex
    /// во время сетевой/дисковой записи.
    pub fn store_handle(&self) -> Result<Arc<dyn storage_api::BlobStore>, CommandError> {
        let app = self.app.lock().map_err(|_| CommandError::lock())?;
        Ok(app.store().clone())
    }

    fn identity(&self) -> Result<IdentityDto, CommandError> {
        self.call(|app| {
            Ok(IdentityDto {
                v: API_VERSION,
                fp: app.identity().fingerprint().as_str().to_string(),
                pub_key: app.identity().author().pub_key.clone(),
            })
        })
    }
}

// ── DTO с версией ────────────────────────────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IdentityDto { pub v: u8, pub fp: String, pub pub_key: String }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublishPostRequest {
    pub v: u8,
    pub ts: u64,
    pub body: String,
    pub audience: PostAudience,
    #[serde(default)]
    pub media: Vec<MediaRef>,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PostDto { pub v: u8, pub id: String, pub ts: u64 }

/// Структурное описание аудитории поста. Разбор wire-формы — на границе
/// Rust, подписи для людей — в локалях UI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudienceViewDto {
    /// `all` | `sphere` | `selected` | `except` | `public`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Сколько отпечатков перечислено (для `selected`/`except`).
    pub count: usize,
}

fn audience_view(spec: &Audience) -> AudienceViewDto {
    match spec {
        Audience::AllContacts => AudienceViewDto { kind: "all".into(), id: None, count: 0 },
        Audience::Sphere { id } => {
            AudienceViewDto { kind: "sphere".into(), id: Some(id.clone()), count: 0 }
        }
        Audience::Selected { fps } => {
            AudienceViewDto { kind: "selected".into(), id: None, count: fps.len() }
        }
        Audience::AllExcept { fps } => {
            AudienceViewDto { kind: "except".into(), id: None, count: fps.len() }
        }
        Audience::Public => AudienceViewDto { kind: "public".into(), id: None, count: 0 },
    }
}

/// Содержимое своего файла для просмотра. Ключ остался в Rust: наружу
/// уходит уже расшифрованный файл, MIME и размер plaintext.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LibraryContentDto {
    pub v: u8,
    pub blob_id: String,
    pub mime: String,
    pub kind: social_media_kind::MediaKind,
    pub size: u64,
    pub data_base64: String,
}

/// Запрос Range для стриминга: JS передаёт только границы. Выбор чанков,
/// расшифровка и кламп — в `social-library`, здесь нет протокольных решений.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LibraryRangeRequestDto {
    pub v: u8,
    pub blob_id: String,
    pub start: u64,
    /// `None` — до конца plaintext.
    pub end: Option<u64>,
}

/// Расшифрованный диапазон: границы после клампа и полный размер plaintext,
/// чтобы UI мог показать прогресс и запросить следующий кусок.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LibraryRangeDto {
    pub v: u8,
    pub blob_id: String,
    pub mime: String,
    pub size: u64,
    pub start: u64,
    pub end: u64,
    pub data_base64: String,
}

/// Адрес потокового просмотра. `url` собирает Rust с правильным для платформы
/// origin; JS только подставляет его в `<video>/<audio>`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StreamDto {
    pub v: u8,
    pub blob_id: String,
    pub mime: String,
    pub size: u64,
    pub url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReceivePostsRequest {
    pub v: u8,
    pub posts: Vec<SignedPost>,
    pub received_at: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ReportDto { pub v: u8, pub inserted: usize, pub duplicates: usize, pub rejected: usize }

impl From<SyncReport> for ReportDto {
    fn from(r: SyncReport) -> Self {
        Self { v: API_VERSION, inserted: r.inserted, duplicates: r.duplicates, rejected: r.rejected }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetProfileRequest {
    pub v: u8,
    pub ts: u64,
    pub display_name: String,
    pub bio: String,
    #[serde(default)]
    pub avatar: Option<social_app::AvatarRef>,
    #[serde(default)]
    pub links: Vec<ProfileLink>,
    pub now: u64,
    // Поля широкого профиля v2 (все необязательные: старый фронт их не шлёт,
    // и запрос идёт по прежнему пути v1). Заполнено хоть одно → публикуем v2.
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub birth_date: Option<String>,
    #[serde(default)]
    pub occupation: Option<String>,
    #[serde(default)]
    pub interests: Vec<String>,
    #[serde(default)]
    pub pronouns: Option<String>,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub visibility: Option<String>,
    #[serde(default)]
    pub storage: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AccessRequest {
    pub v: u8,
    pub viewer: social_app::Fingerprint,
    pub audience: Audience,
    #[serde(default)]
    pub viewer_spheres: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ContactRequestDto { pub v: u8, pub contact: ContactRecord }

/// Смена роли: только fp и роль. Состояние, сферы и overrides трогать нельзя —
/// это отдельные решения владельца (блокировка, история, точечные права).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetContactRoleDto {
    pub v: u8,
    pub fp: social_app::Fingerprint,
    pub role: social_app::Role,
}

/// Пресет прав роли для UI: честная подпись под селектором. Значения и права
/// приходят из `social-rights`; JS не держит свою таблицу соответствий.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleOptionDto {
    pub value: String,
    pub can_view_media: bool,
    pub can_react: bool,
    pub can_view_history: bool,
    pub can_request_chat: bool,
    pub profile: String,
}

fn role_options() -> Vec<RoleOptionDto> {
    social_app::Role::all()
        .into_iter()
        .map(|role| {
            let p = role.preset();
            RoleOptionDto {
                value: role.as_str().to_string(),
                can_view_media: p.can_view_media,
                can_react: p.can_react,
                can_view_history: p.can_view_history,
                can_request_chat: p.can_request_chat,
                profile: p.profile.as_str().to_string(),
            }
        })
        .collect()
}

/// Заявка на контакт: форма из social-contacts, без приватного ключа.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InviteDto { pub v: u8, pub request: social_contacts::ContactRequest }

/// Запрос на создание приглашения: seed и время приходят от UI (ядро не
/// генерирует случайность само — так поведение детерминировано и тестируемо).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreateInviteRequest {
    pub v: u8,
    /// 32 байта энтропии в hex; `code` приглашения = SHA-256(seed).
    pub seed_hex: String,
    /// `0` — бессрочное; иначе unix-время окончания.
    #[serde(default)]
    pub expires_at: u64,
}

/// Приглашение для передачи человеку: код + отпечаток и публичный ключ
/// владельца. Приватного ключа здесь нет и быть не может.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ContactInviteDto {
    pub v: u8,
    pub code: String,
    pub owner_fp: String,
    pub owner_pub_key: String,
    pub expires_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AudienceDto {
    pub v: u8,
    pub id: String,
    pub members: Vec<social_app::Fingerprint>,
}

/// Состав сферы для UI: id, текущая эпоха и отпечатки участников.
/// Ключи эпох остаются в Rust и не сериализуются.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AudienceMembersDto {
    pub v: u8,
    pub id: String,
    pub epoch: u64,
    pub members: Vec<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ChangedDto { pub v: u8, pub changed: bool }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OutcomeDto {
    pub v: u8,
    pub outcome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Подтип проверенного payload; нужен отчёту уведомлений, не UI-правилам.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
}

impl From<social_app::ProfileUpsertOutcome> for OutcomeDto {
    fn from(o: social_app::ProfileUpsertOutcome) -> Self {
        let outcome = profile_outcome_name(o);
        Self { v: API_VERSION, outcome: outcome.into(), kind: None, event: None }
    }
}

fn profile_outcome_name(o: social_app::ProfileUpsertOutcome) -> &'static str {
    match o {
        social_app::ProfileUpsertOutcome::Inserted => "inserted",
        social_app::ProfileUpsertOutcome::Updated => "updated",
        social_app::ProfileUpsertOutcome::Duplicate => "duplicate",
        social_app::ProfileUpsertOutcome::Stale => "stale",
    }
}

/// Результат публикации: сколько адресных конвертов готово и сколько контактов
/// осталось без ключей. Сами ключи и адреса в DTO не попадают.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProfilePublicationDto {
    pub v: u8,
    pub outcome: String,
    pub sealed: usize,
    pub skipped: usize,
}

impl From<social_app::ProfilePublication> for ProfilePublicationDto {
    fn from(p: social_app::ProfilePublication) -> Self {
        Self {
            v: API_VERSION,
            outcome: profile_outcome_name(p.outcome).into(),
            sealed: p.sealed,
            skipped: p.skipped,
        }
    }
}

/// Аватар для UI: ссылка на блоб, без ключа файла и локального пути.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AvatarDto {
    pub v: u8,
    pub avatar: social_app::AvatarRef,
}

fn check(v: u8) -> Result<(), CommandError> {
    if v == API_VERSION { Ok(()) } else { Err(CommandError::version()) }
}

/// DTO содержимого: уже расшифрованные байты, MIME и размер plaintext.
/// Ключ и формат блоба остаются в Rust.
fn content_dto(o: social_library::Opened) -> LibraryContentDto {
    use base64::Engine as _;
    LibraryContentDto {
        v: API_VERSION,
        blob_id: o.blob_id,
        mime: o.mime,
        kind: o.kind,
        size: o.size,
        data_base64: base64::engine::general_purpose::STANDARD.encode(&o.bytes),
    }
}

fn range_dto(o: social_library::OpenedRange) -> LibraryRangeDto {
    use base64::Engine as _;
    LibraryRangeDto {
        v: API_VERSION,
        blob_id: o.blob_id,
        mime: o.mime,
        size: o.size,
        start: o.start,
        end: o.end,
        data_base64: base64::engine::general_purpose::STANDARD.encode(&o.bytes),
    }
}

// ── Команды ──────────────────────────────────────────────────────────────

/// Версия wire-контракта: UI сверяет её перед вызовами.
#[tauri::command]
fn social_api_version() -> u8 { API_VERSION }

#[tauri::command]
fn social_identity(state: tauri::State<'_, SferaState>) -> Result<IdentityDto, CommandError> {
    state.identity()
}

/// Опубликовать пост. Возвращает id поста — единственное, что нужно UI.
#[tauri::command]
fn social_publish_post(state: tauri::State<'_, SferaState>, req: PublishPostRequest) -> Result<PostDto, CommandError> {
    check(req.v)?;
    state.call(|app| {
        let post = app.publish_post(req.ts, req.body, req.audience, req.media, req.now)?;
        let id = social_app::PostId::from_post(&post.post)
            .map_err(|e| CommandError::input(e))?
            .to_hex();
        state.persist_received_profiles(app)?;
        Ok(PostDto { v: API_VERSION, id, ts: post.post.ts })
    })
}

/// Принять входящие конверты с почты/релея.
#[tauri::command]
fn social_receive_posts(state: tauri::State<'_, SferaState>, req: ReceivePostsRequest) -> Result<ReportDto, CommandError> {
    check(req.v)?;
    state.mutate(|app| Ok(app.receive_posts(req.posts, req.received_at).into()))
}

/// Снимок ленты для UI. Порядок и дедуп посчитаны в `social-feed`.
/// Какие записи ленты показывать: посты заблокированных авторов — нет.
/// Вынесено из команды, чтобы полярность фильтра проверялась тестом, а не глазами:
/// перепутать «скрыть заблокированного» с «скрыть всех остальных» слишком легко.
fn visible_entries<'a>(
    entries: Vec<&'a ::social_feed::FeedEntry>,
    blocked: &std::collections::BTreeSet<String>,
) -> Vec<&'a ::social_feed::FeedEntry> {
    entries
        .into_iter()
        .filter(|e| !blocked.contains(e.post.post.author.fp.as_str()))
        .collect()
}

#[tauri::command]
fn social_feed(state: tauri::State<'_, SferaState>) -> Result<Vec<serde_json::Value>, CommandError> {
    state.call(|app| {
        let me = app.identity().fingerprint().clone();
        let blocked = state
            .blocked
            .lock()
            .map_err(|_| CommandError::backend("blocked lock"))?
            .clone();
        let entries = visible_entries(app.feed().ordered(), &blocked);
        entries
            .into_iter()
            .map(|e| {
                let mut value = serde_json::to_value(e).map_err(CommandError::input)?;
                // Аудитория и «мой пост» — структурными полями: UI не
                // разбирает wire-форму и не сравнивает ключи сам.
                if let Some(obj) = value.as_object_mut() {
                    obj.insert(
                        "audience_view".into(),
                        serde_json::to_value(audience_view(&e.post.post.audience.spec))
                            .map_err(CommandError::input)?,
                    );
                    obj.insert(
                        "is_mine".into(),
                        serde_json::to_value(e.post.post.author.fp.same(&me))
                            .map_err(CommandError::input)?,
                    );
                }
                Ok(value)
            })
            .collect()
    })
}

/// Заблокировать автора: его посты уходят из ленты, заявки игнорируются,
/// и блокировка переживает перезапуск (требование магазинов к UGC).
/// Добавить запись в «Избранное» (локально, на диске; идемпотентно).
#[tauri::command]
fn social_save_post(state: tauri::State<'_, SferaState>, post_id: String) -> Result<bool, CommandError> {
    let id = post_id.trim().to_string();
    if id.is_empty() || id.len() > 128 {
        return Err(CommandError::input("bad post_id"));
    }
    let mut set = state.saved.lock().map_err(|_| CommandError::backend("saved lock"))?;
    let inserted = set.insert(id);
    if inserted {
        saved::save_at(&state.keys_dir, &set).map_err(CommandError::backend)?;
    }
    Ok(inserted)
}

/// Убрать запись из «Избранного».
#[tauri::command]
fn social_unsave_post(state: tauri::State<'_, SferaState>, post_id: String) -> Result<bool, CommandError> {
    let mut set = state.saved.lock().map_err(|_| CommandError::backend("saved lock"))?;
    if !set.remove(post_id.trim()) {
        return Ok(false);
    }
    saved::save_at(&state.keys_dir, &set).map_err(CommandError::backend)?;
    Ok(true)
}

/// Список избранных записей (ID).
#[tauri::command]
fn social_saved_posts(state: tauri::State<'_, SferaState>) -> Result<Vec<String>, CommandError> {
    let set = state.saved.lock().map_err(|_| CommandError::backend("saved lock"))?;
    Ok(set.iter().cloned().collect())
}

#[tauri::command]
fn social_block_author(state: tauri::State<'_, SferaState>, fp: String) -> Result<bool, CommandError> {
    let parsed = social_app::Fingerprint::from_str(&fp);
    let key = parsed.as_str().to_string();
    {
        let mut set = state.blocked.lock().map_err(|_| CommandError::backend("blocked lock"))?;
        set.insert(key);
        blocked::save_at(&state.keys_dir, &set).map_err(CommandError::backend)?;
    }
    state.call(|app| {
        app.contacts_mut().upsert(social_contacts::ContactRecord::blocked(parsed));
        Ok(())
    })?;
    Ok(true)
}

/// Снять блокировку. Разблокировать можно только заблокированного — иначе
/// ошибка, чтобы UI не показывал «разблокирован» там, где ничего не менялось.
#[tauri::command]
fn social_unblock_author(state: tauri::State<'_, SferaState>, fp: String) -> Result<bool, CommandError> {
    let parsed = social_app::Fingerprint::from_str(&fp);
    let key = parsed.as_str().to_string();
    {
        let mut set = state.blocked.lock().map_err(|_| CommandError::backend("blocked lock"))?;
        if !set.remove(&key) {
            return Err(CommandError::input("автор не заблокирован"));
        }
        blocked::save_at(&state.keys_dir, &set).map_err(CommandError::backend)?;
    }
    state.call(|app| {
        app.contacts_mut().remove(&parsed);
        Ok(())
    })?;
    Ok(true)
}

/// Варианты адресата для экрана «Создать»: id, эпоха и спецификация уже в
/// той форме, которую принимает `social_publish_post`. UI только передаёт
/// выбранный вариант обратно, ничего не собирая сам.
#[tauri::command]
fn social_audiences(state: tauri::State<'_, SferaState>) -> Result<Vec<PostAudience>, CommandError> {
    state.call(|app| {
        Ok(app.audiences()
            .map(|k| {
                let id = k.audience_id().to_string();
                PostAudience {
                    id: id.clone(),
                    epoch: k.epoch(),
                    spec: social_app::Audience::Sphere { id },
                }
            })
            .collect())
    })
}

/// Контакты для вкладки «Контакты». Состав и состояние — из
/// `social-contacts`; FFI только сериализует записи.
#[tauri::command]
fn social_contacts(state: tauri::State<'_, SferaState>) -> Result<Vec<serde_json::Value>, CommandError> {
    state.call(|app| {
        app.contacts().contacts()
            .map(|c| serde_json::to_value(c).map_err(CommandError::input))
            .collect()
    })
}

#[tauri::command]
fn social_mark_read(state: tauri::State<'_, SferaState>, post_id: String) -> Result<bool, CommandError> {
    state.call(|app| {
        let id: social_app::PostId = post_id.parse().map_err(CommandError::input)?;
        Ok(app.mark_read(&id))
    })
}

#[tauri::command]
fn social_set_my_profile(state: tauri::State<'_, SferaState>, req: SetProfileRequest) -> Result<ProfilePublicationDto, CommandError> {
    check(req.v)?;
    let avatar = req.avatar.clone();
    let manifest = match avatar {
        Some(ref a) => {
            let stored = social_library::avatar_at(&state.keys_dir)
                .map_err(|e| CommandError::backend(format!("avatar: {e}")))?
                .ok_or_else(|| CommandError::input("avatar manifest not found; upload avatar first"))?;
            if stored.blob_id != a.blob_id.to_hex() {
                return Err(CommandError::input("avatar does not match the remembered manifest"));
            }
            Some(serde_json::to_value(stored).map_err(CommandError::input)?)
        }
        None => {
            social_library::forget_avatar_at(&state.keys_dir)
                .map_err(|e| CommandError::backend(format!("avatar: {e}")))?;
            None
        }
    };
    let has_v2 = req.username.is_some()
        || req.status.is_some()
        || req.location.is_some()
        || req.birth_date.is_some()
        || req.occupation.is_some()
        || !req.interests.is_empty()
        || req.pronouns.is_some()
        || !req.languages.is_empty()
        || req.visibility.is_some()
        || req.storage.is_some();
    let mut pending_public: Option<social_profile::v2::SignedProfileV2> = None;
    let dto = state.mutate(|app| {
        // v1-публикация и рассылка контактам идут всегда (dual-publish):
        // старые клиенты видят профиль как раньше.
        let publication = app.set_my_profile(
            req.ts,
            req.display_name.clone(),
            req.bio.clone(),
            req.avatar.clone(),
            req.links.clone(),
            req.now,
            manifest,
        )?;
        if has_v2 {
            let fields = social_profile::v2::ProfileV2Fields {
                username: req.username.clone(),
                status: req.status.clone(),
                location: req.location.clone(),
                birth_date: req.birth_date.clone(),
                occupation: req.occupation.clone(),
                interests: req.interests.clone(),
                pronouns: req.pronouns.clone(),
                languages: req.languages.clone(),
                visibility: req.visibility.clone(),
                storage: req.storage.clone(),
            };
            app.set_my_profile_v2(
                req.ts,
                req.display_name.clone(),
                req.bio.clone(),
                req.avatar.clone(),
                req.links.clone(),
                fields,
                req.now,
            )?;
            if let Some(v2) = app.profile_v2_of(&app.identity().fingerprint()) {
                if v2.profile.is_public() {
                    pending_public = Some(v2.clone());
                }
            }
        }
        Ok(publication.into())
    })?;
    // Открытый аккаунт выкладывается на локальную витрину (для релея/сайта).
    // Закрытый и с неверной подписью `publish_account` отклонит сам.
    if let Some(signed) = pending_public {
        if let Ok(mut catalog) = catalog_at(&state) {
            if let Err(e) = catalog.publish_account(&signed) {
                eprintln!("public account not published: {e}");
            }
        }
    }
    Ok(dto)
}

#[tauri::command]
fn social_publish_presence(
    state: tauri::State<'_, SferaState>,
    ts: u64,
    ttl_ms: u64,
) -> Result<serde_json::Value, CommandError> {
    state.mutate(|app| {
        let s = app.publish_my_presence(ts, ttl_ms)?;
        serde_json::to_value(s).map_err(CommandError::input)
    })
}

#[tauri::command]
fn social_receive_presence(state: tauri::State<'_, SferaState>, json: String) -> Result<bool, CommandError> {
    let signed: social_model::presence::SignedPresence =
        serde_json::from_str(&json).map_err(CommandError::input)?;
    state.mutate(|app| Ok(app.receive_presence(signed)?))
}

#[tauri::command]
fn social_presence(
    state: tauri::State<'_, SferaState>,
    fp: String,
    now_ms: u64,
) -> Result<serde_json::Value, CommandError> {
    state.call(|app| {
        let fp = social_app::Fingerprint::from_str(&fp);
        let online = app.is_peer_online(&fp, now_ms);
        let presence = app
            .presence_of(&fp)
            .and_then(|p| serde_json::to_value(p).ok());
        Ok(serde_json::json!({ "online": online, "presence": presence }))
    })
}

#[tauri::command]
fn social_publish_presence_contacts(
    state: tauri::State<'_, SferaState>,
    ts: u64,
    ttl_ms: u64,
    now: u64,
) -> Result<usize, CommandError> {
    state.mutate(|app| Ok(app.publish_presence_to_contacts(ts, ttl_ms, now)?.1))
}

/// Разбор управляющего кадра комнаты (из /relay/room-ws) в ядре: JS-адаптер
/// не решает сам, управляющий это кадр или медиа-данные.
/// План входа в комнату в ядре: открыта ли комната, билет этому участнику и
/// от хоста, не истёк → транспорт (`mesh`/`sfu`) или причина отказа.
/// Выдать билет на вход в комнату участнику с публичным ключом `peer_pub_hex`
/// (хост комнаты подписывает; TTL 5 мин — в ядре). Билет передаётся участнику
/// вне ленты (QR/ссылка/адресный конверт).
#[tauri::command]
fn social_issue_room_ticket(
    state: tauri::State<'_, SferaState>,
    room_id: String,
    peer_pub_hex: String,
    ts: u64,
) -> Result<serde_json::Value, CommandError> {
    state.call(|app| {
        let seed = app.identity().signing_seed();
        let ticket = social_model::room::issue_ticket(seed, &room_id, &peer_pub_hex, ts)
            .map_err(CommandError::input)?;
        Ok(serde_json::to_value(ticket).map_err(CommandError::input)?)
    })
}

/// Подписать ключ комнаты (32 байта hex) хостом; TTL 6 ч — в ядре.
#[tauri::command]
fn social_issue_room_key(
    state: tauri::State<'_, SferaState>,
    room_id: String,
    key_hex: String,
    ts: u64,
) -> Result<serde_json::Value, CommandError> {
    state.call(|app| {
        let seed = app.identity().signing_seed();
        let signed = social_model::room::issue_room_key(seed, &room_id, &key_hex, ts)
            .map_err(CommandError::input)?;
        Ok(serde_json::to_value(signed).map_err(CommandError::input)?)
    })
}

/// Зашифровать аудио-кадр ключом комнаты (base64 → base64 кадра). Ключ и
/// шифр — только в Rust, релей получает непрозрачные байты.
#[tauri::command]
fn social_room_audio_seal(
    key_hex: String,
    room_id: String,
    seq: u64,
    data_base64: String,
) -> Result<String, CommandError> {
    use base64::Engine as _;
    let data = base64::engine::general_purpose::STANDARD
        .decode(data_base64)
        .map_err(CommandError::input)?;
    let frame = social_media::seal_audio_frame(&key_hex, &room_id, seq, &data)
        .map_err(CommandError::input)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(frame))
}

/// Расшифровать кадр комнаты: base64 кадра → `{ seq, data_base64 }`.
#[tauri::command]
fn social_room_audio_open(
    key_hex: String,
    room_id: String,
    frame_base64: String,
) -> Result<serde_json::Value, CommandError> {
    use base64::Engine as _;
    let frame = base64::engine::general_purpose::STANDARD
        .decode(frame_base64)
        .map_err(CommandError::input)?;
    let (seq, pt) =
        social_media::open_audio_frame(&key_hex, &room_id, &frame).map_err(CommandError::input)?;
    Ok(serde_json::json!({
        "seq": seq,
        "data_base64": base64::engine::general_purpose::STANDARD.encode(pt),
    }))
}

#[tauri::command]
fn social_room_plan_join(
    room_json: String,
    ticket_json: String,
    peer_fp: String,
    now_ms: u64,
) -> Result<serde_json::Value, CommandError> {
    let room: social_model::room::SignedRoom =
        serde_json::from_str(&room_json).map_err(CommandError::input)?;
    let ticket: social_model::room::SignedRoomTicket =
        serde_json::from_str(&ticket_json).map_err(CommandError::input)?;
    match social_model::room::plan_join(&room, &ticket, &peer_fp, now_ms) {
        Ok(t) => Ok(match t {
            social_model::room::RoomTransport::Mesh { max_peers } => {
                serde_json::json!({ "ok": true, "mode": "mesh", "max_peers": max_peers })
            }
            social_model::room::RoomTransport::Sfu { max_peers, paid } => {
                serde_json::json!({ "ok": true, "mode": "sfu", "max_peers": max_peers, "paid": paid })
            }
        }),
        Err(d) => {
            let reason = match d {
                social_model::room::JoinDenied::RoomClosed => "room_closed",
                social_model::room::JoinDenied::TicketInvalid => "ticket_invalid",
                social_model::room::JoinDenied::WrongPeer => "wrong_peer",
            };
            Ok(serde_json::json!({ "ok": false, "reason": reason }))
        }
    }
}

#[tauri::command]
fn social_room_signal(text: String) -> Option<serde_json::Value> {
    if !social_model::room::RoomSignal::is_control(&text) {
        return None;
    }
    social_model::room::RoomSignal::parse(&text)
        .and_then(|s| serde_json::to_value(s).ok())
}

#[tauri::command]
fn social_publish_sticker_pack(
    state: tauri::State<'_, SferaState>,
    ts: u64,
    pack_id: String,
    title: String,
    price_kopecks: u64,
    stickers: Vec<String>,
) -> Result<serde_json::Value, CommandError> {
    let signed = state.mutate(|app| {
        let refs: Vec<&str> = stickers.iter().map(|s| s.as_str()).collect();
        Ok(app.publish_my_sticker_pack(ts, &pack_id, &title, price_kopecks, &refs)?)
    })?;
    // Подписанный пак уходит в витрину (если каталог задан); битый/подменённый
    // publish_pack отклонит сам.
    if let Ok(mut catalog) = catalog_at(&state) {
        if let Err(e) = catalog.publish_pack(&signed) {
            eprintln!("sticker pack not published: {e}");
        }
    }
    Ok(serde_json::json!({ "pack": signed }))
}

/// Начать покупку стикер-пака через общий заказ-конвейер Sfera: SKU и
/// адресат продавца строятся в ядре из подписанного пака (цена — из пака,
/// подменить в JS нельзя). Дальше обычный путь заказа (accept → invoice → pay).
#[tauri::command]
fn social_sticker_order_create(
    state: tauri::State<'_, SferaState>,
    pack_json: String,
    ts: u64,
    note: Option<String>,
) -> Result<OrderEventDto, CommandError> {
    let signed: social_model::sticker::SignedStickerPack =
        serde_json::from_str(&pack_json).map_err(CommandError::input)?;
    if !social_model::sticker::verify_pack(&signed) {
        return Err(CommandError::input("sticker pack signature invalid"));
    }
    let seller_fp = signed.pack.author.fp.as_str().to_string();
    let dto = OrderRequestDto {
        v: API_VERSION,
        ts,
        items: vec![social_orders::OrderItem {
            sku: social_model::sticker::order_sku(&seller_fp, &signed.pack.pack_id),
            quantity: 1,
        }],
        slot: None,
        note,
        to: Some(seller_fp),
    };
    state.mutate(|app| create_order_from_dto(app, dto))
}

#[tauri::command]
fn social_issue_sticker_entitlement(
    state: tauri::State<'_, SferaState>,
    pack_id: String,
    buyer_pub_hex: String,
    ts: u64,
    price_kopecks: u64,
) -> Result<serde_json::Value, CommandError> {
    state.call(|app| {
        let signed =
            app.issue_my_sticker_entitlement(&pack_id, &buyer_pub_hex, ts, price_kopecks)?;
        Ok(serde_json::to_value(signed).map_err(CommandError::input)?)
    })
}

#[tauri::command]
fn social_receive_sticker_entitlement(
    state: tauri::State<'_, SferaState>,
    json: String,
    pack_id: String,
) -> Result<bool, CommandError> {
    let signed: social_model::sticker::SignedEntitlement =
        serde_json::from_str(&json).map_err(CommandError::input)?;
    state.mutate(|app| Ok(app.receive_sticker_entitlement(signed, &pack_id)?))
}

#[tauri::command]
fn social_has_sticker_entitlement(
    state: tauri::State<'_, SferaState>,
    pack_id: String,
    seller_fp: String,
) -> Result<bool, CommandError> {
    state.call(|app| Ok(app.has_sticker_entitlement(&pack_id, &seller_fp)))
}

#[tauri::command]
fn social_sticker_packs(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<serde_json::Value>, CommandError> {
    state.call(|app| {
        Ok(app
            .sticker_packs()
            .iter()
            .filter_map(|p| serde_json::to_value(p).ok())
            .collect())
    })
}

#[tauri::command]
fn social_publish_room(
    state: tauri::State<'_, SferaState>,
    ts: u64,
    room_id: String,
    title: String,
    mode: String,
    max_peers: u16,
    now: u64,
) -> Result<serde_json::Value, CommandError> {
    let mode = match mode.as_str() {
        "mesh" => social_model::room::RoomMode::Mesh,
        "sfu" => social_model::room::RoomMode::Sfu,
        _ => return Err(CommandError::input("mode must be mesh or sfu")),
    };
    state.mutate(|app| {
        let (signed, sealed) =
            app.publish_room_to_contacts(ts, &room_id, &title, mode, max_peers, now)?;
        Ok(serde_json::json!({ "sealed": sealed, "room": signed }))
    })
}

#[tauri::command]
fn social_rooms(
    state: tauri::State<'_, SferaState>,
    now_ms: u64,
) -> Result<Vec<serde_json::Value>, CommandError> {
    state.call(|app| {
        Ok(app
            .open_rooms(now_ms)
            .into_iter()
            .filter_map(|r| serde_json::to_value(r).ok())
            .collect())
    })
}

#[tauri::command]
fn social_stories_all(
    state: tauri::State<'_, SferaState>,
    now_ms: u64,
) -> Result<Vec<serde_json::Value>, CommandError> {
    state.call(|app| {
        Ok(app
            .all_stories(now_ms)
            .into_iter()
            .filter_map(|s| serde_json::to_value(s).ok())
            .collect())
    })
}

#[tauri::command]
fn social_publish_story(
    state: tauri::State<'_, SferaState>,
    ts: u64,
    text: String,
    now: u64,
) -> Result<serde_json::Value, CommandError> {
    state.mutate(|app| {
        let (signed, sealed) = app.publish_story_to_contacts(ts, &text, now)?;
        Ok(serde_json::json!({ "sealed": sealed, "story": signed }))
    })
}

#[tauri::command]
fn social_stories(
    state: tauri::State<'_, SferaState>,
    fp: String,
    now_ms: u64,
) -> Result<Vec<serde_json::Value>, CommandError> {
    state.call(|app| {
        let fp = social_app::Fingerprint::from_str(&fp);
        Ok(app
            .stories_of(&fp, now_ms)
            .into_iter()
            .filter_map(|s| serde_json::to_value(s).ok())
            .collect())
    })
}

#[tauri::command]
fn social_account_kind(state: tauri::State<'_, SferaState>) -> Result<&'static str, CommandError> {
    state.call(|app| Ok(app.account_kind_name()))
}

#[tauri::command]
fn social_set_account_kind(state: tauri::State<'_, SferaState>, kind: String) -> Result<&'static str, CommandError> {
    state.mutate(|app| Ok(app.set_account_kind_name(&kind).map_err(CommandError::input)?))?;
    state.call(|app| Ok(app.account_kind_name()))
}

#[tauri::command]
fn social_public_accounts(state: tauri::State<'_, SferaState>) -> Result<Vec<serde_json::Value>, CommandError> {
    Ok(catalog_at(&state)?.accounts_summary())
}

#[tauri::command]
fn social_profile(state: tauri::State<'_, SferaState>, fp: String) -> Result<Option<serde_json::Value>, CommandError> {
    state.call(|app| {
        let fp = social_app::Fingerprint::from_str(&fp);
        match app.profile_of(&fp) {
            None => Ok(None),
            Some(p) => {
                let mut value = serde_json::to_value(p).map_err(CommandError::input)?;
                if let (Some(avatar), Some(id)) = (
                    value.get_mut("profile").and_then(|p| p.get_mut("avatar")),
                    p.profile.avatar.as_ref().map(|_| social_profile::profile_id(p)),
                ) {
                    if let Some(object) = avatar.as_object_mut() {
                        object.insert("profile_id".into(), serde_json::Value::String(id));
                    }
                }
                // Широкий профиль v2, если он есть в книге v2: отдельный ключ,
                // форма v1-ответа не меняется (старые читатели его игнорируют).
                if let Some(v2) = app.profile_v2_of(&fp) {
                    if let Ok(v2v) = serde_json::to_value(v2) {
                        if let Some(object) = value.as_object_mut() {
                            object.insert("profile_v2".into(), v2v);
                        }
                    }
                }
                Ok(Some(value))
            }
        }
    })
}

/// Принять адресный профиль: ключи читаются из app data и не покидают Rust.
#[tauri::command]
fn social_receive_profile(
    state: tauri::State<'_, SferaState>,
    envelope: social_delivery::SealedEnvelope,
) -> Result<OutcomeDto, CommandError> {
    state.receive_profile_envelope(&envelope)
}

/// Единственное решение о доступе — в `social-rights`; FFI только передаёт.
#[tauri::command]
fn social_access(state: tauri::State<'_, SferaState>, req: AccessRequest) -> Result<Option<serde_json::Value>, CommandError> {
    check(req.v)?;
    state.call(|app| {
        Ok(app.access(&req.viewer, &req.audience, &req.viewer_spheres)
            .map(|a| serde_json::to_value(a).map_err(CommandError::input))
            .transpose()?)
    })
}

#[tauri::command]
fn social_put_contact(state: tauri::State<'_, SferaState>, req: ContactRequestDto) -> Result<(), CommandError> {
    check(req.v)?;
    state.call(|app| { app.put_contact(req.contact); Ok(()) })
}

/// Смена роли принятого контакта: проверку и запись делает `social-contacts`.
#[tauri::command]
fn social_set_contact_role(
    state: tauri::State<'_, SferaState>,
    req: SetContactRoleDto,
) -> Result<(), CommandError> {
    check(req.v)?;
    state.call(|app| {
        app.set_contact_role(&req.fp, req.role)
            .map_err(|e| CommandError::input(format!("{e:?}")))
    })
}

/// Пресеты прав по ролям — для подписи под селектором в UI.
#[tauri::command]
fn social_role_options() -> Result<Vec<RoleOptionDto>, CommandError> {
    Ok(role_options())
}

#[tauri::command]
fn social_create_audience(state: tauri::State<'_, SferaState>, req: AudienceDto) -> Result<(), CommandError> {
    check(req.v)?;
    state.call(|app| { app.create_audience(req.id, req.members); Ok(()) })
}

#[tauri::command]
fn social_set_audience_members(state: tauri::State<'_, SferaState>, req: AudienceDto) -> Result<ChangedDto, CommandError> {
    check(req.v)?;
    state.call(|app| {
        Ok(ChangedDto {
            v: API_VERSION,
            changed: app.set_audience_members(&req.id, req.members)?
                == social_app::MembershipChange::Changed,
        })
    })
}

/// Состав сферы для экрана «Контакты»: без ключей, только отпечатки и эпоха.
#[tauri::command]
fn social_audience_members(
    state: tauri::State<'_, SferaState>,
    id: String,
) -> Result<AudienceMembersDto, CommandError> {
    state.call(|app| {
        let keys = app
            .audience(&id)
            .ok_or_else(|| CommandError::input("unknown audience"))?;
        Ok(AudienceMembersDto {
            v: API_VERSION,
            id: keys.audience_id().to_string(),
            epoch: keys.epoch(),
            members: keys.members().map(str::to_string).collect(),
        })
    })
}

/// Опубликовать пост с уже загруженным медиа. `MediaRef` и E2E-манифест
/// собираются в Rust из результата загрузки: UI не знает ни ключ, ни локатор.
#[tauri::command]
fn social_publish_with_media(
    state: tauri::State<'_, SferaState>,
    req: PublishPostRequest,
    uploaded: Vec<social_upload::UploadResult>,
) -> Result<PostDto, CommandError> {
    check(req.v)?;
    let mut media = Vec::with_capacity(uploaded.len());
    let mut manifests = Vec::with_capacity(uploaded.len());
    for u in &uploaded {
        let blob_id = storage_api::BlobId::from_bytes(
            hex::decode(&u.blob_id)
                .map_err(|e| CommandError::input(format!("blob id: {e}")))?
                .try_into()
                .map_err(|_| CommandError::input("blob id must be 32 bytes"))?,
        );
        media.push(social_post::MediaRef {
            blob_id,
            // Миниатюра — отдельный блоб; её id нужен получателю, чтобы
            // показать превью без скачивания полного файла.
            thumb_blob_id: u.thumb.as_ref().and_then(|t| {
                hex::decode(&t.blob_id)
                    .ok()?
                    .try_into()
                    .ok()
                    .map(storage_api::BlobId::from_bytes)
            }),
            mime: u.mime.clone(),
            size: u.size,
        });
        // post_id станет известен после подписи; манифест собираем там же.
        manifests.push(u.clone());
    }
    state.call(|app| {
        let post = app.publish_post(req.ts, req.body, req.audience, media, req.now)?;
        let id = social_app::PostId::from_post(&post.post)
            .map_err(|e| CommandError::input(e))?
            .to_hex();
        for u in &manifests {
            let m = social_upload::build_manifest(&id, u)
                .map_err(|e| CommandError::input(format!("manifest: {e:?}")))?;
            // Манифест едет в E2E-конверте; здесь проверяем форму до отправки.
            m.validate().map_err(|e| CommandError::input(format!("manifest: {e:?}")))?;
        }
        Ok(PostDto { v: API_VERSION, id, ts: post.post.ts })
    })
}

/// Загрузить файл: шифрование в `social-media`, запись через `BlobStore`.
/// base64 приходит из UI; ключ файла уходит только в ответе и должен попасть
/// в E2E-конверт, а не в хранилище или логи (ADR-006 §5.2).
/// Общая загрузка медиа: ключ сохраняется в каталоге, наружу не уходит.
async fn upload_media(
    state: &SferaState,
    mime: String,
    data_base64: String,
) -> Result<social_upload::UploadResult, CommandError> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&data_base64)
        .map_err(|e| CommandError::input(format!("bad base64: {e}")))?;
    let store = state.store_handle()?;
    let result = social_upload::upload_encrypted(store.as_ref(), &mime, &bytes)
        .await
        .map_err(|e| CommandError::backend(format!("upload: {e}")))?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    social_library::remember_at(&state.keys_dir, &result, now)
        .map_err(|e| CommandError::backend(format!("library: {e}")))?;
    Ok(result)
}

#[tauri::command]
async fn social_upload_media(
    state: tauri::State<'_, SferaState>,
    mime: String,
    data_base64: String,
) -> Result<social_upload::UploadResult, CommandError> {
    upload_media(&state, mime, data_base64).await
}

/// Загрузить аватар и запомнить его манифест. В ответе только `AvatarRef`:
/// file_key, URI и ключи шифрования профиля в JS не попадают.
#[tauri::command]
async fn social_upload_avatar(
    state: tauri::State<'_, SferaState>,
    mime: String,
    data_base64: String,
) -> Result<AvatarDto, CommandError> {
    let result = upload_media(&state, mime, data_base64).await?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    social_library::remember_avatar_at(&state.keys_dir, &result.blob_id, now)
        .map_err(|e| CommandError::backend(format!("avatar: {e}")))?;
    let blob_id = storage_api::BlobId::from_bytes(
        hex::decode(&result.blob_id)
            .map_err(|e| CommandError::input(format!("blob id: {e}")))?
            .try_into()
            .map_err(|_| CommandError::input("blob id must be 32 bytes"))?,
    );
    Ok(AvatarDto {
        v: API_VERSION,
        avatar: social_app::AvatarRef { blob_id, mime: result.mime, size: result.size },
    })
}

/// Список своих файлов для галереи: без ключей и локальных путей.
#[tauri::command]
fn social_library_items(state: tauri::State<'_, SferaState>) -> Result<Vec<social_library::LibraryItem>, CommandError> {
    social_library::items_at(&state.keys_dir)
        .map_err(|e| CommandError::backend(format!("library: {e}")))
}

/// Убрать файл из локального каталога. Сам зашифрованный блоб остаётся в
/// хранилище: удаление из списка не равно удалению данных (ADR-006 §5.2).
#[tauri::command]
fn social_library_forget(state: tauri::State<'_, SferaState>, blob_id: String) -> Result<bool, CommandError> {
    social_library::forget_at(&state.keys_dir, &blob_id)
        .map_err(|e| CommandError::backend(format!("library: {e}")))
}

/// Прочитать и расшифровать свой файл для предпросмотра. Расшифровка и
/// поиск ключа — в `social-library`; FFI только кодирует байты в base64.
/// `None` — файла нет в каталоге (например, запись удалена).
#[tauri::command]
async fn social_library_open(
    state: tauri::State<'_, SferaState>,
    blob_id: String,
) -> Result<Option<LibraryContentDto>, CommandError> {
    let store = state.store_handle()?;
    let opened = social_library::open_at(&state.keys_dir, store.as_ref(), &blob_id)
        .await
        .map_err(|e| CommandError::backend(format!("library: {e}")))?;
    Ok(opened.map(content_dto))
}

/// Прочитать полуоткрытый диапазон своего файла, не загружая его целиком.
/// Границы и версия проверяются на границе, чанки и шифр — в `social-library`.
async fn library_open_range(
    state: &SferaState,
    req: LibraryRangeRequestDto,
) -> Result<Option<LibraryRangeDto>, CommandError> {
    check(req.v)?;
    let range = Range::new(req.start, req.end).map_err(CommandError::input)?;
    let store = state.store_handle()?;
    let opened = social_library::open_range_at(&state.keys_dir, store.as_ref(), &req.blob_id, range)
        .await
        .map_err(|e| CommandError::backend(format!("library: {e}")))?;
    Ok(opened.map(range_dto))
}

#[tauri::command]
async fn social_library_open_range(
    state: tauri::State<'_, SferaState>,
    req: LibraryRangeRequestDto,
) -> Result<Option<LibraryRangeDto>, CommandError> {
    library_open_range(&state, req).await
}

/// Потоковый адрес своего файла без чтения самого файла. `None` — записи нет
/// в каталоге; `mime` и размер приходят из заголовка VAULTBLOB1.
#[tauri::command]
async fn social_library_stream(
    state: tauri::State<'_, SferaState>,
    blob_id: String,
) -> Result<Option<StreamDto>, CommandError> {
    let Some((mime, size)) = stream_info(&state, &blob_id).await? else {
        return Ok(None);
    };
    Ok(Some(StreamDto {
        v: API_VERSION,
        url: media_url(&blob_id),
        blob_id,
        mime,
        size,
    }))
}

/// Прочитать и расшифровать миниатюру своего файла. `None` — миниатюры нет
/// (не изображение или файл загружен до её появления).
#[tauri::command]
async fn social_library_thumb(
    state: tauri::State<'_, SferaState>,
    blob_id: String,
) -> Result<Option<LibraryContentDto>, CommandError> {
    let store = state.store_handle()?;
    let opened = social_library::open_thumb_at(&state.keys_dir, store.as_ref(), &blob_id)
        .await
        .map_err(|e| CommandError::backend(format!("library: {e}")))?;
    Ok(opened.map(content_dto))
}

/// Открыть ЧУЖОЙ аватар по стабильному ID автора. Манифест и его ключ были
/// приняты проверенным E2E-конвертом и остаются внутри Rust.
#[tauri::command]
async fn social_open_received_avatar(
    state: tauri::State<'_, SferaState>,
    profile_id: String,
) -> Result<LibraryContentDto, CommandError> {
    let manifest = state.received_avatars.lock()
        .map_err(|_| CommandError::backend("received avatars lock"))?
        .get(&profile_id).cloned()
        .ok_or_else(|| CommandError::input("profile has no received avatar"))?;
    let store = state.store_handle()?;
    let opened = social_library::open_avatar_with_optional_store(Some(store.as_ref()), &manifest)
        .await
        .map_err(|e| CommandError::backend(format!("avatar: {e}")))?;
    Ok(content_dto(opened))
}

/// Создание комментария: целевая аудитория берётся из поста в Rust.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommentRequest {
    pub v: u8,
    pub post_id: String,
    pub parent_id: Option<String>,
    pub ts: u64,
    pub body: String,
    #[serde(default)]
    pub media: Vec<MediaRef>,
    pub now: u64,
}

#[tauri::command]
fn social_comment_on_post(
    state: tauri::State<'_, SferaState>, req: CommentRequest,
) -> Result<social_discussion::SignedComment, CommandError> {
    check(req.v)?;
    let post_id: social_app::PostId = req.post_id.parse().map_err(CommandError::input)?;
    state.mutate(|app| Ok(app.comment_on_post(
        &post_id, req.parent_id, req.ts, &req.body, req.media, req.now,
    )?))
}

#[tauri::command]
fn social_receive_comment(
    state: tauri::State<'_, SferaState>, post_id: String,
    comment: social_discussion::SignedComment,
) -> Result<String, CommandError> {
    let post_id: social_app::PostId = post_id.parse().map_err(CommandError::input)?;
    state.mutate(|app| Ok(format!("{:?}", app.receive_comment(&post_id, comment)?).to_lowercase()))
}

/// Реакция: следующую версию вычисляет Rust по сохранённым событиям.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReactionRequest {
    pub v: u8,
    pub post_id: String,
    pub emoji: String,
    #[serde(default)]
    pub removed: bool,
    pub now: u64,
}

#[tauri::command]
fn social_react_to_post(
    state: tauri::State<'_, SferaState>, req: ReactionRequest,
) -> Result<social_discussion::SignedReaction, CommandError> {
    check(req.v)?;
    let post_id: social_app::PostId = req.post_id.parse().map_err(CommandError::input)?;
    state.mutate(|app| Ok(app.react_to_post(&post_id, &req.emoji, req.removed, req.now)?))
}

#[tauri::command]
fn social_receive_reaction(
    state: tauri::State<'_, SferaState>, post_id: String,
    reaction: social_discussion::SignedReaction,
) -> Result<String, CommandError> {
    let post_id: social_app::PostId = post_id.parse().map_err(CommandError::input)?;
    state.mutate(|app| Ok(format!("{:?}", app.receive_reaction(&post_id, reaction)?).to_lowercase()))
}

#[tauri::command]
fn social_discussion(
    state: tauri::State<'_, SferaState>, post_id: String,
) -> Result<serde_json::Value, CommandError> {
    let post_id: social_app::PostId = post_id.parse().map_err(CommandError::input)?;
    let target = post_id.to_hex().parse::<social_discussion::PostRef>()
        .map_err(|e| CommandError::input(e.to_string()))?;
    state.call(|app| {
        let comments = app.discussion().comments_for(&target);
        let mut reactions = app.discussion().reactions_for(&target);
        reactions.sort_by(|a, b| a.reaction.author.fp.as_str().cmp(b.reaction.author.fp.as_str())
            .then_with(|| a.reaction.emoji.cmp(&b.reaction.emoji)));
        let mut grouped: Vec<serde_json::Value> = Vec::new();
        for reaction in reactions {
            let author = reaction.reaction.author.fp.as_str().to_string();
            let emoji = reaction.reaction.emoji.clone();
            if let Some(group) = grouped.iter_mut().find(|g| g["emoji"] == emoji) {
                group["count"] = serde_json::json!(group["count"].as_u64().unwrap_or(0) + 1);
                group["authors"].as_array_mut().expect("reaction authors").push(serde_json::json!(author));
            } else {
                grouped.push(serde_json::json!({"emoji": emoji, "count": 1, "authors": [author]}));
            }
        }
        grouped.sort_by(|a, b| a["emoji"].as_str().unwrap_or("").cmp(b["emoji"].as_str().unwrap_or("")));
        Ok(serde_json::json!({
            "v": API_VERSION, "post_id": post_id.to_hex(),
            "comments": comments, "reactions": grouped,
        }))
    })
}

/// Принять приглашение/заявку: дедуп по (from,to,nonce) и переход состояния
/// живут в social-contacts; FFI только передаёт готовую форму (ADR-006 §4.1).
#[tauri::command]
fn social_accept_contact_request(
    state: tauri::State<'_, SferaState>,
    req: InviteDto,
) -> Result<bool, CommandError> {
    check(req.v)?;
    state.call(|app| {
        let outcome = app.contacts_mut().accept_request(&req.request)
            .map_err(|e| CommandError::input(format!("{e:?}")))?;
        Ok(outcome == social_contacts::RequestOutcome::Accepted)
    })
}

/// Создать приглашение в контакты. Код = SHA-256(seed), отпечаток и публичный
/// ключ берутся из собственной Identity — приватный ключ ядро не отдаёт.
#[tauri::command]
fn social_create_invite(
    state: tauri::State<'_, SferaState>,
    req: CreateInviteRequest,
) -> Result<ContactInviteDto, CommandError> {
    check(req.v)?;
    let invite = state.call(|app| {
        let seed = hex::decode(&req.seed_hex)
            .map_err(|e| CommandError::input(format!("bad seed: {e}")))?;
        social_invite::Invite::new(
            &seed,
            app.identity().fingerprint().clone(),
            app.identity().author().pub_key.clone(),
            req.expires_at,
        )
        .map_err(CommandError::input)
    })?;
    // Книга приглашений — единственное доказательство «код выдали мы» (ADR-008),
    // поэтому сохраняем до ответа в UI: иначе принятая заявка после рестарта
    // не пройдёт проверку приглашения.
    {
        let mut book = state
            .invites
            .lock()
            .map_err(|_| CommandError::backend("invites lock"))?;
        book.issue(invite.clone());
        invites::save_at(&state.keys_dir, &book).map_err(CommandError::backend)?;
    }
    Ok(ContactInviteDto {
        v: API_VERSION,
        code: invite.code,
        owner_fp: invite.owner_fp.as_str().to_string(),
        owner_pub_key: invite.owner_pub_key,
        expires_at: invite.expires_at,
    })
}

/// Запрос на сборку заявки в контакты от лица владельца устройства.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuildContactRequest {
    pub v: u8,
    /// Код приглашения, которое выдал получатель.
    pub invite: String,
    /// Отпечаток получателя (`fp`), не адрес: адрес — лишь подсказка доставки.
    pub to_fp: String,
    pub nonce: String,
    #[serde(default)]
    pub message: String,
    /// Адрес заявителя для доставки письма.
    #[serde(default)]
    pub address: String,
}

/// Готовая подписанная заявка: то, что человек передаёт получателю (QR/письмо).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignedContactRequestDto {
    pub v: u8,
    pub signed: social_contacts::SignedContactRequest,
    /// Тот же конверт строкой JSON — так его удобно передать по QR или письмом.
    pub json: String,
}

fn unix_now() -> Result<u64, CommandError> {
    Ok(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs())
}

/// Собрать и подписать заявку в контакты (ADR-008). Ключ устройства не покидает
/// мост: наружу уходит только подписанный конверт.
#[tauri::command]
fn social_build_contact_request(
    state: tauri::State<'_, SferaState>,
    req: BuildContactRequest,
) -> Result<SignedContactRequestDto, CommandError> {
    check(req.v)?;
    let now = unix_now()?;
    let signed = state.call(|app| {
        let to = social_model::Fingerprint::from_str(&req.to_fp);
        requests::build_signed_request(
            app.identity().signing_seed(),
            to,
            now,
            req.nonce.clone(),
            req.message.clone(),
            req.address.clone(),
            req.invite.clone(),
        )
        .map_err(CommandError::input)
    })?;
    let json = serde_json::to_string(&signed)
        .map_err(|e| CommandError::backend(format!("request json: {e}")))?;
    Ok(SignedContactRequestDto { v: API_VERSION, signed, json })
}

/// Принять подписанную заявку: подпись → свежесть → наше приглашение → дедуп.
/// Неподписанный путь (`social_accept_contact_request`) оставлен для старых
/// конвертов, но UI обязан звать этот.
#[tauri::command]
fn social_accept_signed_request(
    state: tauri::State<'_, SferaState>,
    req: SignedContactRequestDto,
) -> Result<serde_json::Value, CommandError> {
    check(req.v)?;
    let now = unix_now()?;
    state.call(|app| {
        let invites = state
            .invites
            .lock()
            .map_err(|_| CommandError::backend("invites lock"))?;
        let outcome = requests::accept_signed_request(
            app.contacts_mut(),
            &invites,
            &req.signed,
            now,
        )
        .map_err(CommandError::input)?;
        Ok(serde_json::json!({
            "v": API_VERSION,
            "accepted": outcome == social_contacts::RequestOutcome::Accepted,
            "peer_fp": req.signed.request.from.as_str(),
        }))
    })
}

/// Что видно в ленте про очередь: только числа. UI честно покажет, что
/// порт доставки не подключён, вместо выдуманного «Отправлено».
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncStatusDto {
    pub v: u8,
    pub pending: usize,
    pub failed: usize,
    pub sent: usize,
    pub due: usize,
    pub has_transport: bool,
}

fn sync_status(app: &SferaApp, now: u64, has_transport: bool) -> SyncStatusDto {
    let outbox = app.outbox();
    SyncStatusDto {
        v: API_VERSION,
        pending: outbox.pending_count(),
        failed: outbox.failed_count(),
        sent: outbox.sent_count(),
        due: outbox.due(now).len(),
        has_transport,
    }
}

#[tauri::command]
fn social_sync_status(
    state: tauri::State<'_, SferaState>,
    now: u64,
) -> Result<SyncStatusDto, CommandError> {
    let has_transport = state.delivery.is_some();
    state.call(|app| Ok(sync_status(app, now, has_transport)))
}

/// Прогнать outbox через порт доставки. Без порта — типизированная ошибка.
#[tauri::command]
fn social_sync_outbox(state: tauri::State<'_, SferaState>, now: u64) -> Result<ReportDto, CommandError> {
    state.sync_outbox(now)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SyncPublicChannelRequest {
    pub v: u8,
    pub channel_id: String,
    pub base_url: String,
    pub upload_token: String,
}

#[tauri::command]
fn social_sync_public_channel(
    state: tauri::State<'_, SferaState>,
    req: SyncPublicChannelRequest,
) -> Result<social_public::SyncReport, CommandError> {
    social_sync_public_channel_impl(&state, req)
}

/// Тот же production-путь используется изолированным CLI-харнессом: Tauri IPC
/// не требуется, но HTTP, проверки и DTO не дублируются.
#[doc(hidden)]
pub fn sync_public_channel_for_test(
    state: &SferaState,
    req: SyncPublicChannelRequest,
) -> Result<social_public::SyncReport, CommandError> {
    social_sync_public_channel_impl(state, req)
}

fn social_sync_public_channel_impl(
    state: &SferaState,
    req: SyncPublicChannelRequest,
) -> Result<social_public::SyncReport, CommandError> {
    check(req.v)?;
    if !social_paid::is_valid_channel_id(&req.channel_id) {
        return Err(CommandError::input("invalid public channel id"));
    }
    if !(req.base_url.starts_with("https://") || req.base_url.starts_with("http://")) {
        return Err(CommandError::input("public relay URL must be HTTP(S)"));
    }
    if req.upload_token.is_empty() {
        return Err(CommandError::input("public relay upload token is required"));
    }
    let feed = social_paid::PublicFeed::load_from(&public_root(&state).join(format!("{}.json", req.channel_id)))
        .map_err(|e| CommandError::backend(e.to_string()))?
        .ok_or_else(|| CommandError::input("unknown public channel"))?;
    let url = format!(
        "{}/sfera/public/channels/{}",
        req.base_url.trim_end_matches('/'),
        req.channel_id,
    );
    let mut response = ureq::put(&url)
        .header("Authorization", &format!("Bearer {}", req.upload_token))
        .header("Content-Type", "application/json")
        .send_json(&feed)
        .map_err(|e| CommandError::new("transport", format!("public relay upload failed: {e}")))?;
    response
        .body_mut()
        .read_json::<social_public::SyncReport>()
        .map_err(|e| CommandError::new("transport", format!("invalid relay sync report: {e}")))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UploadPublicMediaRequest {
    pub v: u8,
    pub blob_id: String,
    pub base_url: String,
    pub upload_token: String,
}

#[doc(hidden)]
pub async fn upload_media_for_test(
    state: &SferaState,
    mime: String,
    data_base64: String,
) -> Result<social_upload::UploadResult, CommandError> {
    upload_media(state, mime, data_base64).await
}

#[doc(hidden)]
pub async fn upload_public_media_for_test(
    state: &SferaState,
    req: UploadPublicMediaRequest,
) -> Result<social_public::attachment::PublicAttachment, CommandError> {
    social_upload_public_media_impl(state, req).await
}

#[tauri::command]
async fn social_upload_public_media(
    state: tauri::State<'_, SferaState>,
    req: UploadPublicMediaRequest,
) -> Result<social_public::attachment::PublicAttachment, CommandError> {
    check(req.v)?;
    social_upload_public_media_impl(&state, req).await
}

async fn social_upload_public_media_impl(
    state: &SferaState,
    req: UploadPublicMediaRequest,
) -> Result<social_public::attachment::PublicAttachment, CommandError> {
    check(req.v)?;
    let store = state.store_handle()?;
    let opened = social_library::open_at(&state.keys_dir, store.as_ref(), &req.blob_id)
        .await
        .map_err(|e| CommandError::backend(format!("public media: {e}")))?
        .ok_or_else(|| CommandError::input("public media is not in the local library"))?;
    let attachment = social_public::attachment::PublicAttachment::from_plaintext(opened.mime, &opened.bytes)
        .map_err(CommandError::input)?;
    if !(req.base_url.starts_with("https://") || req.base_url.starts_with("http://")) {
        return Err(CommandError::input("public relay URL must be HTTP(S)"));
    }
    if req.upload_token.is_empty() {
        return Err(CommandError::input("public relay upload token is required"));
    }
    let url = format!("{}/sfera/public/media/{}", req.base_url.trim_end_matches('/'), attachment.blob_id);
    ureq::put(&url)
        .header("Authorization", &format!("Bearer {}", req.upload_token))
        .header("Content-Type", &attachment.mime)
        .send(opened.bytes.as_slice())
        .map_err(|e| CommandError::new("transport", format!("public media upload failed: {e}")))?;
    Ok(attachment)
}

#[tauri::command]
fn social_store_caps(state: tauri::State<'_, SferaState>) -> Result<StoreCaps, CommandError> {
    state.call(|app| Ok(app.store().caps()))
}

// ── Публичные каналы ─────────────────────────────────────────────────────
// Локальный каталог витрин: подпись проверяется при загрузке (`PublicCatalog`).
// Создание канала и публикация подписываются seed'ом устройства в Rust;
// JS получает только DTO. Публичный пост не рассылается по почте — он
// складывается в локальную витрину, которую может раздавать релей/сайт.

fn public_root(state: &SferaState) -> &std::path::Path {
    &state.public_root
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicChannelSummaryDto {
    pub v: u8,
    pub id: String,
    pub title: String,
    pub description: String,
    pub creator_fp: String,
    pub created_at: u64,
    pub posts: usize,
    pub latest_ts: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicPostDto {
    pub id: String,
    pub ts: u64,
    pub body: String,
    /// Подписанный оригинал нужен для последующего комментария. Публичный
    /// пост не содержит E2E-ключа; приёмник всё равно проверяет подпись.
    pub signed: social_post::SignedPost,
    #[serde(default)]
    pub media: Vec<social_public::attachment::PublicAttachment>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicChannelViewDto {
    pub v: u8,
    pub channel: PublicChannelSummaryDto,
    /// Подписанная витрина тарифов, уже проверенная Rust при загрузке.
    #[serde(default)]
    pub catalog: Option<CreatorCatalog>,
    pub posts: Vec<PublicPostDto>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreatePublicChannelRequest {
    pub v: u8,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublishPublicPostRequest {
    pub v: u8,
    pub channel_id: String,
    pub ts: u64,
    pub body: String,
    #[serde(default)]
    pub media: Vec<social_public::attachment::PublicAttachment>,
    pub now: u64,
}

fn summary_of(feed: &social_paid::PublicFeed) -> PublicChannelSummaryDto {
    PublicChannelSummaryDto {
        v: API_VERSION,
        id: feed.channel.id.clone(),
        title: feed.channel.title.clone(),
        description: feed.channel.description.clone(),
        creator_fp: feed.channel.creator.fp.as_str().to_string(),
        created_at: feed.channel.created_at,
        posts: feed.posts.len(),
        latest_ts: feed.posts.iter().map(|p| p.post.ts).max(),
    }
}

fn catalog_at(state: &SferaState) -> Result<social_public::PublicCatalog, CommandError> {
    social_public::PublicCatalog::open(public_root(state))
        .map_err(|e| CommandError::backend(e.to_string()))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdatePublicChannelRequest {
    pub v: u8,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
}

#[tauri::command]
fn social_update_public_channel(
    state: tauri::State<'_, SferaState>,
    req: UpdatePublicChannelRequest,
) -> Result<PublicChannelSummaryDto, CommandError> {
    check(req.v)?;
    social_update_public_channel_impl(&state, req)
}

#[doc(hidden)]
pub fn update_public_channel_for_test(
    state: &SferaState,
    req: UpdatePublicChannelRequest,
) -> Result<PublicChannelSummaryDto, CommandError> {
    check(req.v)?;
    social_update_public_channel_impl(state, req)
}

fn social_update_public_channel_impl(
    state: &SferaState,
    req: UpdatePublicChannelRequest,
) -> Result<PublicChannelSummaryDto, CommandError> {
    if !social_paid::is_valid_channel_id(&req.id) {
        return Err(CommandError::input("invalid public channel id"));
    }
    let path = public_root(state).join(format!("{}.json", req.id));
    let mut feed = social_paid::PublicFeed::load_from(&path)
        .map_err(|e| CommandError::backend(e.to_string()))?
        .ok_or_else(|| CommandError::input("unknown public channel"))?;
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    feed.channel = feed.channel.update_profile(&seed, req.title, req.description)
        .map_err(|e| CommandError::input(e.to_string()))?;
    feed.verify().map_err(|e| CommandError::input(e.to_string()))?;
    feed.save_to(&path).map_err(|e| CommandError::backend(e.to_string()))?;
    Ok(summary_of(&feed))
}

/// Один тариф из формы автора. Цена — строкой в рублях: перевод в копейки и
/// запрет округления живут в Rust (`sfera_billing::creator`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreatorPlanInput {
    pub plan: String,
    #[serde(default)]
    pub title: String,
    pub months: u16,
    pub amount: String,
    #[serde(default = "default_currency")]
    pub currency: String,
}

fn default_currency() -> String {
    "RUB".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetCreatorCatalogRequest {
    pub v: u8,
    pub channel_id: String,
    pub plans: Vec<CreatorPlanInput>,
}

#[tauri::command]
fn social_set_creator_catalog(
    state: tauri::State<'_, SferaState>,
    req: SetCreatorCatalogRequest,
) -> Result<CreatorCatalog, CommandError> {
    check(req.v)?;
    social_set_creator_catalog_impl(&state, req)
}

#[doc(hidden)]
pub fn set_creator_catalog_for_test(
    state: &SferaState,
    req: SetCreatorCatalogRequest,
) -> Result<CreatorCatalog, CommandError> {
    check(req.v)?;
    social_set_creator_catalog_impl(state, req)
}

fn social_set_creator_catalog_impl(
    state: &SferaState,
    req: SetCreatorCatalogRequest,
) -> Result<CreatorCatalog, CommandError> {
    if !social_paid::is_valid_channel_id(&req.channel_id) {
        return Err(CommandError::input("invalid public channel id"));
    }
    let path = public_root(state).join(format!("{}.json", req.channel_id));
    let mut feed = social_paid::PublicFeed::load_from(&path)
        .map_err(|e| CommandError::backend(e.to_string()))?
        .ok_or_else(|| CommandError::input("unknown public channel"))?;
    let plans = req
        .plans
        .into_iter()
        .map(|input| {
            Ok(CreatorPlan {
                plan: input.plan,
                title: input.title,
                kind: EntitlementKind::Channel,
                months: input.months,
                kopecks: parse_price_kopecks(&input.amount)
                    .map_err(|e| CommandError::input(e.to_string()))?,
                currency: input.currency,
            })
        })
        .collect::<Result<Vec<_>, CommandError>>()?;
    let catalog = CreatorCatalog {
        creator: feed.channel.creator.fp.clone(),
        plans,
        sig: String::new(),
    };
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let signed = sign_creator_catalog(&catalog, &seed)
        .map_err(|e| CommandError::input(e.to_string()))?;
    feed.set_catalog(signed.clone())
        .map_err(|e| CommandError::input(e.to_string()))?;
    feed.save_to(&path).map_err(|e| CommandError::backend(e.to_string()))?;
    Ok(signed)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClearCreatorCatalogRequest {
    pub v: u8,
    pub channel_id: String,
}

/// Снять витрину тарифов: канал снова бесплатный. Уже выданные права не
/// отзываются — это отдельное действие автора.
#[tauri::command]
fn social_clear_creator_catalog(
    state: tauri::State<'_, SferaState>,
    req: ClearCreatorCatalogRequest,
) -> Result<PublicChannelSummaryDto, CommandError> {
    check(req.v)?;
    social_clear_creator_catalog_impl(&state, req)
}

#[doc(hidden)]
pub fn clear_creator_catalog_for_test(
    state: &SferaState,
    req: ClearCreatorCatalogRequest,
) -> Result<PublicChannelSummaryDto, CommandError> {
    check(req.v)?;
    social_clear_creator_catalog_impl(state, req)
}

fn social_clear_creator_catalog_impl(
    state: &SferaState,
    req: ClearCreatorCatalogRequest,
) -> Result<PublicChannelSummaryDto, CommandError> {
    if !social_paid::is_valid_channel_id(&req.channel_id) {
        return Err(CommandError::input("invalid public channel id"));
    }
    let path = public_root(state).join(format!("{}.json", req.channel_id));
    let mut feed = social_paid::PublicFeed::load_from(&path)
        .map_err(|e| CommandError::backend(e.to_string()))?
        .ok_or_else(|| CommandError::input("unknown public channel"))?;
    feed.clear_catalog();
    feed.save_to(&path).map_err(|e| CommandError::backend(e.to_string()))?;
    Ok(summary_of(&feed))
}

// --- Платные каналы: книга, право, ключ и контент -------------------------
//
// Фаза A (самозанятый): деньги собирает сам автор, платформа их не касается.
// Автор добавляет подписчика, подписывает право своим ключом и выдаёт ключ
// эпохи, обёрнутый E2E-примитивом. Контент канала шифруется ключом эпохи,
// поэтому релей и посредник видят только шифротекст.

fn paid_book_path(state: &SferaState) -> std::path::PathBuf {
    state.keys_dir.join("paid-channels.json")
}

fn load_paid_book(state: &SferaState) -> Result<social_paid::ChannelBook, CommandError> {
    social_paid::ChannelBook::load_from(&paid_book_path(state))
        .map_err(|e| CommandError::backend(e.to_string()))
}

fn save_paid_book(
    state: &SferaState,
    book: &social_paid::ChannelBook,
) -> Result<(), CommandError> {
    book.save_to(&paid_book_path(state))
        .map_err(|e| CommandError::backend(e.to_string()))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaidChannelSummaryDto {
    pub v: u8,
    pub id: String,
    pub title: String,
    pub creator: String,
    pub epoch: u64,
    pub key_id: String,
    pub subscribers: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaidGrantDto {
    pub subject: String,
    pub plan: String,
    pub period_start: u64,
    pub period_end: u64,
    pub key_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaidChannelViewDto {
    pub v: u8,
    pub channel: PaidChannelSummaryDto,
    pub members: Vec<String>,
    /// Выданные права: кто и до какого срока. Пусто — прав ещё не выдавали.
    #[serde(default)]
    pub grants: Vec<PaidGrantDto>,
}

fn paid_channel_view(channel: &social_paid::PaidChannel) -> PaidChannelViewDto {
    let mut grants: Vec<PaidGrantDto> = channel
        .entitlements()
        .map(|token| PaidGrantDto {
            subject: token.subject.as_str().to_string(),
            plan: token.plan.clone(),
            period_start: token.period_start,
            period_end: token.period_end,
            key_id: token.key_id.clone(),
        })
        .collect();
    grants.sort_by(|a, b| a.subject.cmp(&b.subject));
    PaidChannelViewDto {
        v: API_VERSION,
        channel: paid_summary(channel),
        members: channel.subscribers().map(str::to_string).collect(),
        grants,
    }
}

fn paid_summary(channel: &social_paid::PaidChannel) -> PaidChannelSummaryDto {
    PaidChannelSummaryDto {
        v: API_VERSION,
        id: channel.id().to_string(),
        title: channel.title().to_string(),
        creator: channel.creator().as_str().to_string(),
        epoch: channel.epoch(),
        key_id: channel.current_key_id(),
        subscribers: channel.subscriber_count(),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreatePaidChannelRequest {
    pub v: u8,
    pub id: String,
    pub title: String,
}

#[tauri::command]
fn social_create_paid_channel(
    state: tauri::State<'_, SferaState>,
    req: CreatePaidChannelRequest,
) -> Result<PaidChannelSummaryDto, CommandError> {
    check(req.v)?;
    social_create_paid_channel_impl(&state, req)
}

#[doc(hidden)]
pub fn create_paid_channel_for_test(
    state: &SferaState,
    req: CreatePaidChannelRequest,
) -> Result<PaidChannelSummaryDto, CommandError> {
    check(req.v)?;
    social_create_paid_channel_impl(state, req)
}

fn social_create_paid_channel_impl(
    state: &SferaState,
    req: CreatePaidChannelRequest,
) -> Result<PaidChannelSummaryDto, CommandError> {
    if !social_paid::is_valid_channel_id(&req.id) {
        return Err(CommandError::input("invalid paid channel id"));
    }
    if req.title.trim().is_empty() {
        return Err(CommandError::input("paid channel title is required"));
    }
    let mut book = load_paid_book(state)?;
    if book.get(&req.id).is_some() {
        return Err(CommandError::input("paid channel already exists"));
    }
    let creator = state.call(|app| Ok(app.identity().fingerprint().clone()))?;
    let channel = social_paid::PaidChannel::create(req.id, creator, req.title);
    let summary = paid_summary(&channel);
    book.insert(channel);
    save_paid_book(state, &book)?;
    Ok(summary)
}

#[tauri::command]
fn social_paid_channels(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<PaidChannelSummaryDto>, CommandError> {
    let book = load_paid_book(&state)?;
    Ok(book.iter().map(paid_summary).collect())
}

#[tauri::command]
fn social_paid_channel(
    state: tauri::State<'_, SferaState>,
    id: String,
) -> Result<PaidChannelViewDto, CommandError> {
    let book = load_paid_book(&state)?;
    let channel = book
        .get(&id)
        .ok_or_else(|| CommandError::input("unknown paid channel"))?;
    Ok(paid_channel_view(channel))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaidSubscriberRequest {
    pub v: u8,
    pub channel_id: String,
    pub fp: String,
    /// Время действия для аудита. `0` допустим (старый интерфейс), но тогда
    /// запись аудита не сможет сказать «когда» — поэтому UI присылает своё.
    #[serde(default)]
    pub ts: u64,
}

#[tauri::command]
fn social_add_paid_subscriber(
    state: tauri::State<'_, SferaState>,
    req: PaidSubscriberRequest,
) -> Result<PaidChannelViewDto, CommandError> {
    check(req.v)?;
    social_paid_subscriber_impl(&state, req, true)
}

#[tauri::command]
fn social_remove_paid_subscriber(
    state: tauri::State<'_, SferaState>,
    req: PaidSubscriberRequest,
) -> Result<PaidChannelViewDto, CommandError> {
    check(req.v)?;
    social_paid_subscriber_impl(&state, req, false)
}

fn social_paid_subscriber_impl(
    state: &SferaState,
    req: PaidSubscriberRequest,
    add: bool,
) -> Result<PaidChannelViewDto, CommandError> {
    if !social_paid::is_valid_channel_id(&req.channel_id) {
        return Err(CommandError::input("invalid paid channel id"));
    }
    let subject = Fingerprint::from_str(&req.fp);
    if subject.as_str().is_empty() {
        return Err(CommandError::input("subscriber fingerprint is required"));
    }
    let mut book = load_paid_book(state)?;
    let channel = book
        .get_mut(&req.channel_id)
        .ok_or_else(|| CommandError::input("unknown paid channel"))?;
    if !add && subject.same(channel.creator()) {
        return Err(CommandError::input("the creator cannot be removed from the channel"));
    }
    if add {
        channel.subscribe(&subject);
    } else {
        channel.unsubscribe(&subject);
    }
    let view = paid_channel_view(channel);
    save_paid_book(state, &book)?;
    // Ручное изменение состава видно в аудите так же, как отзыв по возврату:
    // иначе «убрали подписчика» остаётся без следа и без объяснения.
    let action = if add {
        "channel.access.granted"
    } else {
        "channel.access.revoked"
    };
    let channel_id = req.channel_id.clone();
    let member = req.fp.clone();
    state.mutate(|app| {
        app.note_channel_membership(action, &channel_id, &channel_id, &member, req.ts);
        Ok(())
    })?;
    Ok(view)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IssueEntitlementRequest {
    pub v: u8,
    pub channel_id: String,
    pub subject: String,
    pub plan: String,
    pub period_start: u64,
    pub period_end: u64,
    #[serde(default)]
    pub payment_id: String,
    pub now: u64,
}

/// Автор подписывает право подписчику. Подписчик обязан быть в канале:
/// иначе право не на что выдать, а ключ эпохи ему не положен.
#[tauri::command]
fn social_issue_channel_entitlement(
    state: tauri::State<'_, SferaState>,
    req: IssueEntitlementRequest,
) -> Result<CreatorEntitlement, CommandError> {
    check(req.v)?;
    social_issue_channel_entitlement_impl(&state, req)
}

#[doc(hidden)]
pub fn issue_channel_entitlement_for_test(
    state: &SferaState,
    req: IssueEntitlementRequest,
) -> Result<CreatorEntitlement, CommandError> {
    check(req.v)?;
    social_issue_channel_entitlement_impl(state, req)
}

fn social_issue_channel_entitlement_impl(
    state: &SferaState,
    req: IssueEntitlementRequest,
) -> Result<CreatorEntitlement, CommandError> {
    if !social_paid::is_valid_channel_id(&req.channel_id) {
        return Err(CommandError::input("invalid paid channel id"));
    }
    if req.plan.trim().is_empty() {
        return Err(CommandError::input("entitlement plan is required"));
    }
    if req.period_end <= req.period_start {
        return Err(CommandError::input("entitlement period is empty or reversed"));
    }
    let subject = Fingerprint::from_str(&req.subject);
    let book = load_paid_book(state)?;
    let channel = book
        .get(&req.channel_id)
        .ok_or_else(|| CommandError::input("unknown paid channel"))?;
    if !channel.is_subscriber(&subject) {
        return Err(CommandError::input("subject is not a subscriber of this channel"));
    }
    let token = CreatorEntitlement {
        v: sfera_billing::creator::ENTITLEMENT_VERSION,
        kind: EntitlementKind::Channel,
        creator: channel.creator().clone(),
        subject,
        plan: req.plan,
        key_id: channel.current_key_id(),
        period_start: req.period_start,
        period_end: req.period_end,
        issued_at: req.now,
        payment_id: req.payment_id,
        sig: String::new(),
    };
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    sign_entitlement(token, &seed).map_err(|e| CommandError::input(e.to_string()))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WrapPaidKeyRequest {
    pub v: u8,
    pub channel_id: String,
    pub recipient: String,
}

/// Выдать ключ текущей эпохи подписчику. Обёртка адресная: ключ видит только
/// получатель, релей — нет. Не-подписчику ключ не выдаётся.
#[tauri::command]
fn social_wrap_paid_channel_key(
    state: tauri::State<'_, SferaState>,
    req: WrapPaidKeyRequest,
) -> Result<social_delivery::WrappedAudienceKey, CommandError> {
    check(req.v)?;
    social_wrap_paid_channel_key_impl(&state, req)
}

#[doc(hidden)]
pub fn wrap_paid_channel_key_for_test(
    state: &SferaState,
    req: WrapPaidKeyRequest,
) -> Result<social_delivery::WrappedAudienceKey, CommandError> {
    check(req.v)?;
    social_wrap_paid_channel_key_impl(state, req)
}

fn social_wrap_paid_channel_key_impl(
    state: &SferaState,
    req: WrapPaidKeyRequest,
) -> Result<social_delivery::WrappedAudienceKey, CommandError> {
    if !social_paid::is_valid_channel_id(&req.channel_id) {
        return Err(CommandError::input("invalid paid channel id"));
    }
    let recipient = Fingerprint::from_str(&req.recipient);
    let book = load_paid_book(state)?;
    let channel = book
        .get(&req.channel_id)
        .ok_or_else(|| CommandError::input("unknown paid channel"))?;
    if !channel.is_subscriber(&recipient) {
        return Err(CommandError::input("recipient is not a subscriber of this channel"));
    }
    let link = state.call(|app| {
        app.link_contacts()
            .iter()
            .find(|link| link.fp.same(&recipient))
            .cloned()
            .ok_or_else(|| CommandError::input("recipient has no verified delivery keys"))
    })?;
    let material = social_delivery::RecipientKeyMaterial::from_linked(&link);
    if !material.can_seal() {
        return Err(CommandError::input("recipient delivery keys are incomplete"));
    }
    let sender = state.encryption()?.sender_material();
    channel
        .wrap_current_key(&sender, &material)
        .map_err(|e| CommandError::input(e.to_string()))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OpenPaidPostRequest {
    pub v: u8,
    /// Кто подписал право. В фазе A это сам создатель канала.
    pub issuer: Author,
    /// Создатель канала: его ключом проверяется пост.
    pub creator: Author,
    pub token: CreatorEntitlement,
    pub wrapped: social_delivery::WrappedAudienceKey,
    pub post: SignedPost,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaidPostDto {
    pub v: u8,
    /// Идентификатор подписанного поста (hex), нужен для открытия по кнопке.
    pub id: String,
    pub channel_id: String,
    pub epoch: u64,
    pub key_id: String,
    pub ts: u64,
    pub body: String,
}

/// Открыть платный пост: проверить право, пост и подпись, развернуть ключ
/// эпохи и расшифровать тело. Ключ наружу не отдаётся — только текст.
#[tauri::command]
fn social_open_paid_post(
    state: tauri::State<'_, SferaState>,
    req: OpenPaidPostRequest,
) -> Result<PaidPostDto, CommandError> {
    check(req.v)?;
    social_open_paid_post_impl(&state, req)
}

#[doc(hidden)]
pub fn open_paid_post_for_test(
    state: &SferaState,
    req: OpenPaidPostRequest,
) -> Result<PaidPostDto, CommandError> {
    check(req.v)?;
    social_open_paid_post_impl(state, req)
}

fn social_open_paid_post_impl(
    state: &SferaState,
    req: OpenPaidPostRequest,
) -> Result<PaidPostDto, CommandError> {
    let own = state.call(|app| Ok(app.identity().fingerprint().clone()))?;
    check_entitlement(&req.token, &req.issuer, &req.creator.fp, &own, req.now)
        .map_err(|e| CommandError::input(e.to_string()))?;
    if !social_post::verify_post(&req.post) {
        return Err(CommandError::input("paid post signature is invalid"));
    }
    if !req.post.post.author.fp.same(&req.creator.fp) {
        return Err(CommandError::input("paid post author is not the channel creator"));
    }
    let channel_id = req
        .wrapped
        .audience_id
        .strip_prefix("paid:")
        .ok_or_else(|| CommandError::input("wrapped key is not for a paid channel"))?;
    if req.post.post.audience.id != channel_id {
        return Err(CommandError::input("paid post belongs to another channel"));
    }
    if req.post.post.audience.epoch != req.wrapped.epoch {
        return Err(CommandError::input("paid post epoch differs from the key epoch"));
    }
    if !matches!(
        &req.post.post.audience.spec,
        ::social_rights::Audience::Sphere { id } if id == channel_id
    ) {
        return Err(CommandError::input("paid post audience is not the channel sphere"));
    }
    let encryption = state.encryption()?;
    let key = social_delivery::unwrap_audience_key(
        &req.wrapped,
        encryption.x25519_private_hex(),
        &req.wrapped.from_x25519,
        encryption.pq_seed_hex(),
    )
    .map_err(|e| CommandError::input(e.to_string()))?;
    let access = social_paid::ChannelAccess::from_key(
        req.wrapped.audience_id.clone(),
        req.wrapped.epoch,
        key,
    );
    if access.key_id() != req.token.key_id {
        return Err(CommandError::input("entitlement is for another key epoch"));
    }
    let plaintext = social_paid::open_channel_payload(&access, &req.post.post.body)
        .map_err(|e| CommandError::input(e.to_string()))?;
    let body = String::from_utf8(plaintext)
        .map_err(|_| CommandError::input("paid post body is not UTF-8"))?;
    Ok(PaidPostDto {
        v: API_VERSION,
        id: social_app::PostId::from_post(&req.post.post)
            .map_err(CommandError::input)?
            .to_hex(),
        channel_id: channel_id.to_string(),
        epoch: access.epoch(),
        key_id: access.key_id().to_string(),
        ts: req.post.post.ts,
        body,
    })
}

// ── Платный канал: публикация, выдача доступа, входящие подписчика ───────
//
// Фаза A: автор собирает оплату сам и передаёт пакет доступа подписчику
// любым каналом связи. Пакет — право + обёрнутый ключ эпохи + посты этой
// эпохи; открытого ключа в нём нет. Лента платных постов хранит только
// шифротекст, поэтому её можно раздавать.

fn paid_feed_path(state: &SferaState, channel_id: &str) -> std::path::PathBuf {
    state
        .keys_dir
        .join("paid-posts")
        .join(format!("{channel_id}.json"))
}

fn paid_inbox_path(state: &SferaState) -> std::path::PathBuf {
    state.keys_dir.join("paid-inbox.json")
}

fn load_paid_feed(
    state: &SferaState,
    channel_id: &str,
) -> Result<social_paid::PaidFeed, CommandError> {
    social_paid::PaidFeed::load_for(&paid_feed_path(state, channel_id), channel_id)
        .map_err(|e| CommandError::backend(e.to_string()))
}

fn load_paid_inbox(state: &SferaState) -> Result<social_paid::PaidInbox, CommandError> {
    social_paid::PaidInbox::load_from(&paid_inbox_path(state))
        .map_err(|e| CommandError::backend(e.to_string()))
}

fn save_paid_inbox(
    state: &SferaState,
    inbox: &social_paid::PaidInbox,
) -> Result<(), CommandError> {
    inbox
        .save_to(&paid_inbox_path(state))
        .map_err(|e| CommandError::backend(e.to_string()))
}

fn paid_post_dto(
    channel_id: &str,
    access: &social_paid::ChannelAccess,
    post: &social_post::SignedPost,
    body: String,
) -> Result<PaidPostDto, CommandError> {
    Ok(PaidPostDto {
        v: API_VERSION,
        id: social_app::PostId::from_post(&post.post)
            .map_err(CommandError::input)?
            .to_hex(),
        channel_id: channel_id.to_string(),
        epoch: access.epoch(),
        key_id: access.key_id().to_string(),
        ts: post.post.ts,
        body,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublishPaidPostRequest {
    pub v: u8,
    pub channel_id: String,
    pub body: String,
    pub ts: u64,
    pub now: u64,
}

/// Опубликовать пост платного канала. Тело шифруется ключом эпохи до
/// подписи: в файле, ленте и у посредника остаётся только шифротекст.
#[tauri::command]
fn social_publish_paid_post(
    state: tauri::State<'_, SferaState>,
    req: PublishPaidPostRequest,
) -> Result<PaidPostDto, CommandError> {
    check(req.v)?;
    social_publish_paid_post_impl(&state, req)
}

#[doc(hidden)]
pub fn publish_paid_post_for_test(
    state: &SferaState,
    req: PublishPaidPostRequest,
) -> Result<PaidPostDto, CommandError> {
    check(req.v)?;
    social_publish_paid_post_impl(state, req)
}

fn social_publish_paid_post_impl(
    state: &SferaState,
    req: PublishPaidPostRequest,
) -> Result<PaidPostDto, CommandError> {
    if !social_paid::is_valid_channel_id(&req.channel_id) {
        return Err(CommandError::input("invalid paid channel id"));
    }
    if req.body.trim().is_empty() {
        return Err(CommandError::input("paid post body is required"));
    }
    let book = load_paid_book(state)?;
    let channel = book
        .get(&req.channel_id)
        .ok_or_else(|| CommandError::input("unknown paid channel"))?;
    let own = state.call(|app| Ok(app.identity().fingerprint().clone()))?;
    if !own.same(channel.creator()) {
        return Err(CommandError::input(
            "only the channel creator can publish paid posts",
        ));
    }
    let access = channel.creator_access();
    let sealed = social_paid::seal_channel_payload(&access, req.body.as_bytes())
        .map_err(|e| CommandError::input(e.to_string()))?;
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let post = ::social_post::compose(
        &seed,
        req.ts,
        sealed,
        ::social_post::PostAudience {
            id: req.channel_id.clone(),
            epoch: access.epoch(),
            spec: ::social_rights::Audience::Sphere {
                id: req.channel_id.clone(),
            },
        },
        vec![],
    )
    .map_err(|e| CommandError::input(e.to_string()))?;
    let mut feed = load_paid_feed(state, &req.channel_id)?;
    feed.publish(post.clone())
        .map_err(|e| CommandError::input(e.to_string()))?;
    feed.save_to(&paid_feed_path(state, &req.channel_id))
        .map_err(|e| CommandError::backend(e.to_string()))?;
    paid_post_dto(&req.channel_id, &access, &post, req.body)
}

/// Свои посты платного канала, уже расшифрованные. Создатель читает все
/// эпохи: ключи прошлых эпох остаются в книге канала.
#[tauri::command]
fn social_paid_own_posts(
    state: tauri::State<'_, SferaState>,
    channel_id: String,
) -> Result<Vec<PaidPostDto>, CommandError> {
    social_paid_own_posts_impl(&state, channel_id)
}

#[doc(hidden)]
pub fn paid_own_posts_for_test(
    state: &SferaState,
    channel_id: String,
) -> Result<Vec<PaidPostDto>, CommandError> {
    social_paid_own_posts_impl(state, channel_id)
}

fn social_paid_own_posts_impl(
    state: &SferaState,
    channel_id: String,
) -> Result<Vec<PaidPostDto>, CommandError> {
    if !social_paid::is_valid_channel_id(&channel_id) {
        return Err(CommandError::input("invalid paid channel id"));
    }
    let book = load_paid_book(state)?;
    let channel = book
        .get(&channel_id)
        .ok_or_else(|| CommandError::input("unknown paid channel"))?;
    let own = state.call(|app| Ok(app.identity().fingerprint().clone()))?;
    if !own.same(channel.creator()) {
        return Err(CommandError::input("only the channel creator can read paid posts"));
    }
    let feed = load_paid_feed(state, &channel_id)?;
    feed.latest(200)
        .into_iter()
        .map(|post| {
            let access = channel
                .access_for_epoch(post.post.audience.epoch)
                .ok_or_else(|| CommandError::input("channel key for this epoch is gone"))?;
            let plaintext = social_paid::open_channel_payload(&access, &post.post.body)
                .map_err(|e| CommandError::input(e.to_string()))?;
            let body = String::from_utf8(plaintext)
                .map_err(|_| CommandError::input("paid post body is not UTF-8"))?;
            paid_post_dto(&channel_id, &access, post, body)
        })
        .collect()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GrantPaidAccessRequest {
    pub v: u8,
    pub channel_id: String,
    pub subject: String,
    pub plan: String,
    /// Срок в месяцах; считается по 30 дней, чтобы не зависеть от часового
    /// пояса и календаря. Фаза A — ручная выдача, точная дата не критична.
    pub months: u16,
    #[serde(default)]
    pub payment_id: String,
    pub now: u64,
}

const PAID_ACCESS_MONTH_SECS: u64 = 30 * 86_400;

/// Итог выдачи: пакет и что с ним стало. `queued` — адресный конверт уже в
/// исходящей очереди и уйдёт почтой; `manual` — адреса доставки нет, пакет
/// передаётся человеку вручную.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GrantPaidAccessResult {
    pub v: u8,
    pub bundle: social_paid::PaidBundle,
    pub delivery: String,
    #[serde(default)]
    pub address: String,
}

/// Выдать доступ: подписать право, обернуть ключ текущей эпохи, собрать пакет
/// с постами этой эпохи и поставить адресный конверт в очередь доставки.
#[tauri::command]
fn social_grant_paid_access(
    state: tauri::State<'_, SferaState>,
    req: GrantPaidAccessRequest,
) -> Result<GrantPaidAccessResult, CommandError> {
    check(req.v)?;
    social_grant_paid_access_impl(&state, req)
}

/// Покупка подписки на канал: оплаченный заказ с квитанцией и позицией
/// `channel:<id>:<months>`. Покупатель становится подписчиком, право уходит
/// ему адресным конвертом — без ручной выдачи автором.
#[tauri::command]
fn social_grant_channel_access_for_order(
    state: tauri::State<'_, SferaState>,
    order_id: String,
    now: u64,
) -> Result<GrantPaidAccessResult, CommandError> {
    grant_channel_access_for_order_impl(&state, &order_id, now)
}

#[doc(hidden)]
pub fn grant_channel_access_for_order_for_test(
    state: &SferaState,
    order_id: &str,
    now: u64,
) -> Result<GrantPaidAccessResult, CommandError> {
    grant_channel_access_for_order_impl(state, order_id, now)
}

fn grant_channel_access_for_order_impl(
    state: &SferaState,
    order_id: &str,
    now: u64,
) -> Result<GrantPaidAccessResult, CommandError> {
    let purchase = state
        .call(|app| Ok(app.channel_purchase(order_id)))?
        .ok_or_else(|| {
            CommandError::input(
                "order is not a paid channel purchase (needs Paid + accepted receipt + channel sku)",
            )
        })?;

    // Канал должен принадлежать этому устройству: иначе покупка на чужом
    // канале выдавала бы право от чужого имени.
    let mut book = load_paid_book(state)?;
    let channel = book
        .get(&purchase.channel_id)
        .ok_or_else(|| CommandError::input("unknown paid channel"))?;
    let own = state.call(|app| Ok(app.identity().fingerprint().clone()))?;
    if !own.same(channel.creator()) {
        return Err(CommandError::input("only the channel creator can grant access"));
    }

    // Покупка означает подписку: без членства право не выдают. Ротация эпохи
    // при подписке — существующая семантика, новых подписчиков она не ломает.
    if !channel.is_subscriber(&purchase.buyer) {
        if let Some(channel) = book.get_mut(&purchase.channel_id) {
            channel.subscribe(&purchase.buyer);
        }
        save_paid_book(state, &book)?;
    }

    social_grant_paid_access_impl(
        state,
        GrantPaidAccessRequest {
            v: API_VERSION,
            channel_id: purchase.channel_id,
            subject: purchase.buyer.as_str().to_string(),
            plan: "order".to_string(),
            months: purchase.months,
            payment_id: order_id.to_string(),
            now,
        },
    )
}

#[doc(hidden)]
pub fn grant_paid_access_for_test(
    state: &SferaState,
    req: GrantPaidAccessRequest,
) -> Result<GrantPaidAccessResult, CommandError> {
    check(req.v)?;
    social_grant_paid_access_impl(state, req)
}

fn social_grant_paid_access_impl(
    state: &SferaState,
    req: GrantPaidAccessRequest,
) -> Result<GrantPaidAccessResult, CommandError> {
    if !social_paid::is_valid_channel_id(&req.channel_id) {
        return Err(CommandError::input("invalid paid channel id"));
    }
    if req.plan.trim().is_empty() {
        return Err(CommandError::input("entitlement plan is required"));
    }
    if !(1..=36).contains(&req.months) {
        return Err(CommandError::input("access period must be 1 to 36 months"));
    }
    let subject = Fingerprint::from_str(&req.subject);
    if subject.as_str().is_empty() {
        return Err(CommandError::input("subscriber fingerprint is required"));
    }
    let mut book = load_paid_book(state)?;
    let channel = book
        .get(&req.channel_id)
        .ok_or_else(|| CommandError::input("unknown paid channel"))?;
    let existing = channel.entitlement_for(&subject).cloned();
    let own = state.call(|app| Ok(app.identity().fingerprint().clone()))?;
    if !own.same(channel.creator()) {
        return Err(CommandError::input("only the channel creator can grant access"));
    }
    if !channel.is_subscriber(&subject) {
        return Err(CommandError::input("subject is not a subscriber of this channel"));
    }
    let link = state.call(|app| {
        app.link_contacts()
            .iter()
            .find(|link| link.fp.same(&subject))
            .cloned()
            .ok_or_else(|| CommandError::input("subscriber has no verified delivery keys"))
    })?;
    let material = social_delivery::RecipientKeyMaterial::from_linked(&link);
    if !material.can_seal() {
        return Err(CommandError::input("subscriber delivery keys are incomplete"));
    }
    let sender = state.encryption()?.sender_material();
    let wrapped = channel
        .wrap_current_key(&sender, &material)
        .map_err(|e| CommandError::input(e.to_string()))?;
    // `LinkedContact.fp` — идентичность аккаунта Ed25519, а адрес E2E —
    // отпечаток X25519-ключа. Конверт адресуется второму, как в рассылке постов;
    // членство в канале уже проверено выше по идентичности аккаунта.
    let mut envelope_material = material.clone();
    envelope_material.fp = Fingerprint::from_public_key_hex(&envelope_material.x25519_public_hex)
        .map_err(|_| CommandError::input("subscriber delivery key is invalid"))?;
    let period_end = renewal_end(
        existing.as_ref(),
        req.now,
        req.months,
        PAID_ACCESS_MONTH_SECS,
    );
    let token = CreatorEntitlement {
        v: sfera_billing::creator::ENTITLEMENT_VERSION,
        kind: EntitlementKind::Channel,
        creator: channel.creator().clone(),
        subject,
        plan: req.plan,
        key_id: channel.current_key_id(),
        period_start: req.now,
        period_end,
        issued_at: req.now,
        payment_id: req.payment_id,
        sig: String::new(),
    };
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let token = sign_entitlement(token, &seed).map_err(|e| CommandError::input(e.to_string()))?;
    let title = channel.title().to_string();
    // Право остаётся у автора: по нему он видит, кто и до какого срока
    // оплачен, и продлевает без повторного ввода.
    if let Some(channel) = book.get_mut(&req.channel_id) {
        channel.record_entitlement(token.clone());
    }
    save_paid_book(state, &book)?;
    let feed = load_paid_feed(state, &req.channel_id)?;
    let posts = feed
        .latest(50)
        .into_iter()
        .filter(|post| post.post.audience.epoch == wrapped.epoch)
        .cloned()
        .collect();
    let bundle = social_paid::PaidBundle {
        v: social_paid::PAID_BUNDLE_VERSION,
        channel_id: req.channel_id,
        title,
        creator: state.call(|app| Ok(app.identity().author().clone()))?,
        token,
        wrapped,
        posts,
    };
    bundle
        .verify_shape()
        .map_err(|e| CommandError::input(e.to_string()))?;
    let plaintext = social_paid::bundle_wire_json(&bundle)
        .map_err(|e| CommandError::backend(format!("paid bundle payload: {e}")))?;
    let envelope = social_delivery::seal_payload(&plaintext, &sender, &envelope_material)
        .map_err(|e| CommandError::input(e.to_string()))?;
    let wire = serde_json::to_string(&envelope)
        .map_err(|e| CommandError::backend(format!("paid bundle envelope: {e}")))?;
    let address = link.address.trim().to_string();
    if address.is_empty() {
        return Ok(GrantPaidAccessResult {
            v: API_VERSION,
            bundle,
            delivery: "manual".into(),
            address: String::new(),
        });
    }
    let delivery_id = social_paid::bundle_delivery_id(&bundle);
    state.call(|app| {
        app.enqueue_envelope(delivery_id, address.clone(), wire, req.now)?;
        Ok(())
    })?;
    Ok(GrantPaidAccessResult {
        v: API_VERSION,
        bundle,
        delivery: "queued".into(),
        address,
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImportPaidBundleRequest {
    pub v: u8,
    pub bundle: social_paid::PaidBundle,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaidInboxPostRef {
    pub id: String,
    pub ts: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaidInboxChannelDto {
    pub v: u8,
    pub id: String,
    pub title: String,
    pub creator: String,
    pub expires_at: u64,
    /// `active` | `pending` | `expired` — решает Rust по часам вызывающего,
    /// а не сравнение дат в интерфейсе.
    pub status: String,
    /// Ссылки на посты: тело по-прежнему открывается отдельной командой,
    /// поэтому UI не получает открытый текст списком.
    pub posts: Vec<PaidInboxPostRef>,
    pub latest_ts: Option<u64>,
}

fn inbox_summary(bundle: &social_paid::PaidBundle, now: u64) -> PaidInboxChannelDto {
    let status = if now < bundle.token.period_start {
        "pending"
    } else if now >= bundle.token.period_end {
        "expired"
    } else {
        "active"
    };
    let mut posts = bundle
        .posts
        .iter()
        .filter_map(|post| {
            social_app::PostId::from_post(&post.post)
                .ok()
                .map(|id| PaidInboxPostRef {
                    id: id.to_hex(),
                    ts: post.post.ts,
                })
        })
        .collect::<Vec<_>>();
    posts.sort_by(|a, b| b.ts.cmp(&a.ts).then_with(|| a.id.cmp(&b.id)));
    PaidInboxChannelDto {
        v: API_VERSION,
        id: bundle.channel_id.clone(),
        title: bundle.title.clone(),
        creator: bundle.creator.fp.as_str().to_string(),
        expires_at: bundle.token.period_end,
        status: status.to_string(),
        posts,
        latest_ts: bundle.posts.iter().map(|post| post.post.ts).max(),
    }
}

/// Принять пакет доступа. Подпись права, адресат и совпадение ключа с
/// `key_id` проверяются до записи: испорченный пакет не попадёт в входящие.
#[tauri::command]
fn social_import_paid_bundle(
    state: tauri::State<'_, SferaState>,
    req: ImportPaidBundleRequest,
) -> Result<PaidInboxChannelDto, CommandError> {
    check(req.v)?;
    social_import_paid_bundle_impl(&state, req)
}

#[doc(hidden)]
pub fn import_paid_bundle_for_test(
    state: &SferaState,
    req: ImportPaidBundleRequest,
) -> Result<PaidInboxChannelDto, CommandError> {
    check(req.v)?;
    social_import_paid_bundle_impl(state, req)
}

fn social_import_paid_bundle_impl(
    state: &SferaState,
    req: ImportPaidBundleRequest,
) -> Result<PaidInboxChannelDto, CommandError> {
    import_paid_bundle_checked(state, req.bundle, req.now).map(|(summary, _)| summary)
}

/// Общий путь импорта для команды и для приёма почты: второй элемент —
/// пакет заменил уже лежавший (повторная доставка), а не добавил новый.
fn import_paid_bundle_checked(
    state: &SferaState,
    bundle: social_paid::PaidBundle,
    now: u64,
) -> Result<(PaidInboxChannelDto, bool), CommandError> {
    bundle
        .verify_shape()
        .map_err(|e| CommandError::input(e.to_string()))?;
    let own = state.call(|app| Ok(app.identity().fingerprint().clone()))?;
    if !bundle.token.subject.same(&own) {
        return Err(CommandError::input("paid bundle is addressed to another subscriber"));
    }
    check_entitlement(
        &bundle.token,
        &bundle.creator,
        &bundle.creator.fp,
        &own,
        now,
    )
    .map_err(|e| CommandError::input(e.to_string()))?;
    let encryption = state.encryption()?;
    let key = social_delivery::unwrap_audience_key(
        &bundle.wrapped,
        encryption.x25519_private_hex(),
        &bundle.wrapped.from_x25519,
        encryption.pq_seed_hex(),
    )
    .map_err(|e| CommandError::input(e.to_string()))?;
    if social_paid::key_id(&key) != bundle.token.key_id {
        return Err(CommandError::input("paid bundle key does not match the entitlement"));
    }
    let summary = inbox_summary(&bundle, now);
    let mut inbox = load_paid_inbox(state)?;
    let replaced = inbox.upsert(bundle).is_some();
    save_paid_inbox(state, &inbox)?;
    Ok((summary, replaced))
}

#[tauri::command]
fn social_paid_inbox(
    state: tauri::State<'_, SferaState>,
    now: u64,
) -> Result<Vec<PaidInboxChannelDto>, CommandError> {
    let inbox = load_paid_inbox(&state)?;
    Ok(inbox.iter().map(|bundle| inbox_summary(bundle, now)).collect())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OpenPaidInboxPostRequest {
    pub v: u8,
    pub channel_id: String,
    pub post_id: String,
    pub now: u64,
}

/// Открыть пост из входящих: право, адресат, подпись и эпоха проверяются
/// заново, ключ разворачивается приватным ключом устройства.
#[tauri::command]
fn social_open_paid_inbox_post(
    state: tauri::State<'_, SferaState>,
    req: OpenPaidInboxPostRequest,
) -> Result<PaidPostDto, CommandError> {
    check(req.v)?;
    social_open_paid_inbox_post_impl(&state, req)
}

#[doc(hidden)]
pub fn open_paid_inbox_post_for_test(
    state: &SferaState,
    req: OpenPaidInboxPostRequest,
) -> Result<PaidPostDto, CommandError> {
    check(req.v)?;
    social_open_paid_inbox_post_impl(state, req)
}

fn social_open_paid_inbox_post_impl(
    state: &SferaState,
    req: OpenPaidInboxPostRequest,
) -> Result<PaidPostDto, CommandError> {
    if !social_paid::is_valid_channel_id(&req.channel_id) {
        return Err(CommandError::input("invalid paid channel id"));
    }
    let inbox = load_paid_inbox(state)?;
    let bundle = inbox
        .get(&req.channel_id)
        .ok_or_else(|| CommandError::input("unknown paid channel in the inbox"))?;
    let own = state.call(|app| Ok(app.identity().fingerprint().clone()))?;
    // Срок здесь не проверяется: пакет принят по активному праву, а окончание
    // подписки останавливает ВЫДАЧУ новых эпох, а не чтение уже полученного —
    // честное ограничение E2E, зафиксированное в дизайне.
    verify_entitlement(&bundle.token, &bundle.creator)
        .map_err(|e| CommandError::input(e.to_string()))?;
    if !bundle.token.creator.same(&bundle.creator.fp) {
        return Err(CommandError::input("entitlement belongs to another creator"));
    }
    if !bundle.token.subject.same(&own) {
        return Err(CommandError::input("entitlement is addressed to another subscriber"));
    }
    let encryption = state.encryption()?;
    let key = social_delivery::unwrap_audience_key(
        &bundle.wrapped,
        encryption.x25519_private_hex(),
        &bundle.wrapped.from_x25519,
        encryption.pq_seed_hex(),
    )
    .map_err(|e| CommandError::input(e.to_string()))?;
    let access = social_paid::ChannelAccess::from_key(
        bundle.wrapped.audience_id.clone(),
        bundle.wrapped.epoch,
        key,
    );
    if access.key_id() != bundle.token.key_id {
        return Err(CommandError::input("entitlement is for another key epoch"));
    }
    let post = bundle
        .posts
        .iter()
        .find(|post| {
            social_app::PostId::from_post(&post.post)
                .map(|id| id.to_hex() == req.post_id)
                .unwrap_or(false)
        })
        .ok_or_else(|| CommandError::input("unknown paid post"))?;
    if !social_post::verify_post(post) {
        return Err(CommandError::input("paid post signature is invalid"));
    }
    let plaintext = social_paid::open_channel_payload(&access, &post.post.body)
        .map_err(|e| CommandError::input(e.to_string()))?;
    let body = String::from_utf8(plaintext)
        .map_err(|_| CommandError::input("paid post body is not UTF-8"))?;
    paid_post_dto(&req.channel_id, &access, post, body)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicCommentRequest {
    pub v: u8,
    pub channel_id: String,
    pub post: social_post::SignedPost,
    pub parent_id: Option<String>,
    pub ts: u64,
    pub body: String,
    pub base_url: String,
}

#[tauri::command]
fn social_submit_public_comment(
    state: tauri::State<'_, SferaState>,
    req: PublicCommentRequest,
) -> Result<social_discussion::SignedComment, CommandError> {
    check(req.v)?;
    social_submit_public_comment_impl(&state, req)
}

#[doc(hidden)]
pub fn submit_public_comment_for_test(
    state: &SferaState,
    req: PublicCommentRequest,
) -> Result<social_discussion::SignedComment, CommandError> {
    check(req.v)?;
    social_submit_public_comment_impl(state, req)
}

fn social_submit_public_comment_impl(
    state: &SferaState,
    req: PublicCommentRequest,
) -> Result<social_discussion::SignedComment, CommandError> {
    if req.body.trim().is_empty() { return Err(CommandError::input("comment must not be empty")); }
    if !(req.base_url.starts_with("https://") || req.base_url.starts_with("http://")) {
        return Err(CommandError::input("public relay URL must be HTTP(S)"));
    }
    if !social_paid::is_valid_channel_id(&req.channel_id) {
        return Err(CommandError::input("invalid public channel id"));
    }
    let feed = social_paid::PublicFeed::load_from(&public_root(state).join(format!("{}.json", req.channel_id)))
        .map_err(|e| CommandError::backend(e.to_string()))?
        .ok_or_else(|| CommandError::input("unknown public channel"))?;
    let post = feed.posts.iter().find(|known| known.sig == req.post.sig)
        .ok_or_else(|| CommandError::input("public comment target is not in the local channel"))?;
    social_public::comment::post_ref(post).map_err(|e| CommandError::input(e.to_string()))?;
    if post.post != req.post.post {
        return Err(CommandError::input("public comment target differs from the signed post"));
    }
    let post = post.clone();
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let comment = social_discussion::compose_comment(
        &seed,
        &social_discussion::new_comment_id().map_err(|e| CommandError::input(e.to_string()))?,
        social_discussion::DiscussionTarget {
            post_id: social_public::comment::post_ref(&post).map_err(|e| CommandError::input(e.to_string()))?,
            post_author: feed.channel.creator.fp.clone(),
            audience: post.post.audience.clone(),
        },
        req.parent_id,
        req.ts,
        &req.body,
        vec![],
    ).map_err(|e| CommandError::input(e.to_string()))?;
    social_public::comment::verify_for_post(&feed, &post, &comment).map_err(|e| CommandError::input(e.to_string()))?;
    let url = format!(
        "{}/sfera/public/comments/{}/{}",
        req.base_url.trim_end_matches('/'), req.channel_id, comment.comment.target.post_id.to_hex(),
    );
    let response = ureq::post(&url)
        .header("Content-Type", "application/json")
        .send_json(&comment);
    match response {
        Ok(_) => Ok(comment),
        Err(ureq::Error::StatusCode(status)) => {
            Err(CommandError::input(format!("public comment rejected by relay: HTTP {status}")))
        }
        Err(e) => Err(CommandError::new("transport", format!("public comment failed: {e}"))),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LicenseRequestDto {
    pub v: u8,
    pub device_seed: String,
    pub device_fp: String,
    pub ts: u64,
    pub nonce: String,
    pub device_cert: Option<social_device::DeviceCert>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LicenseGrantDto {
    pub v: u8,
    pub token: String,
    pub plan: String,
    pub paid_until: u64,
    pub sub: u64,
}

#[tauri::command]
fn social_license_request(
    state: tauri::State<'_, SferaState>,
    req: LicenseRequestDto,
) -> Result<serde_json::Value, CommandError> {
    check(req.v)?;
    state.call(|app| {
        let request = app.license_request(
            &req.device_seed,
            &req.device_fp,
            req.ts,
            &req.nonce,
            req.device_cert,
        ).map_err(CommandError::input)?;
        serde_json::to_value(request).map_err(CommandError::input)
    })
}

#[tauri::command]
fn social_license_grant(
    state: tauri::State<'_, SferaState>,
    status: u16,
    body: String,
) -> Result<LicenseGrantDto, CommandError> {
    let grant = social_license::parse_grant(status, &body)
        .map_err(|e| CommandError::new("license", format!("{e:?}")))?;
    state.call(|app| {
        app.set_license(grant.clone());
        Ok(LicenseGrantDto {
            v: API_VERSION,
            token: grant.token,
            plan: grant.plan,
            paid_until: grant.paid_until,
            sub: grant.sub,
        })
    })
}

#[tauri::command]
fn social_license_active(state: tauri::State<'_, SferaState>, now: u64) -> Result<bool, CommandError> {
    state.call(|app| Ok(app.license_active(now)))
}

#[tauri::command]
fn social_license(state: tauri::State<'_, SferaState>) -> Result<Option<LicenseGrantDto>, CommandError> {
    state.call(|app| {
        Ok(app.license().map(|grant| LicenseGrantDto {
            v: API_VERSION,
            token: grant.token.clone(),
            plan: grant.plan.clone(),
            paid_until: grant.paid_until,
            sub: grant.sub,
        }))
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FetchLicenseRequest {
    pub v: u8,
    pub base_url: String,
    pub ts: u64,
    pub nonce: String,
}

/// Запросить лицензию у релея: подпись ключом устройства (identity в app),
/// fingerprint и сертификат — из того же состояния (link bundle). HTTP здесь.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BusinessCardDto {
    pub v: u8,
    pub category: String,
    pub hours: Vec<social_business::BusinessHours>,
    pub contacts: social_business::BusinessContacts,
    pub catalog: Vec<social_business::CatalogItem>,
    pub links: Vec<social_profile::ProfileLink>,
    pub domain: Option<String>,
    pub ts: u64,
}

#[tauri::command]
fn social_business_card(state: tauri::State<'_, SferaState>) -> Result<Option<serde_json::Value>, CommandError> {
    state.call(|app| {
        Ok(app.business_card().map(|card| {
            serde_json::to_value(card).map_err(CommandError::input)
        }).transpose()?)
    })
}

#[tauri::command]
fn social_set_business_card(
    state: tauri::State<'_, SferaState>,
    req: BusinessCardDto,
) -> Result<serde_json::Value, CommandError> {
    check(req.v)?;
    state.call(|app| {
        let category = match req.category.as_str() {
            "cafe" => social_business::BusinessCategory::Cafe,
            "shop" => social_business::BusinessCategory::Shop,
            "service" => social_business::BusinessCategory::Service,
            "workshop" => social_business::BusinessCategory::Workshop,
            other => social_business::BusinessCategory::Other(other.to_string()),
        };
        let card = social_business::BusinessCardV1::new(
            app.identity().author().clone(),
            req.ts,
            category,
            req.hours,
            req.contacts,
            req.catalog,
            req.links,
            req.domain,
        ).map_err(|e| CommandError::input(format!("{e}")))?;
        let signed = card.sign(app.identity().signing_seed())
            .map_err(|e| CommandError::input(format!("{e}")))?;
        signed.verify().map_err(|e| CommandError::input(format!("{e}")))?;
        app.set_business_card(signed.clone());
        serde_json::to_value(signed).map_err(CommandError::input)
    })
}

#[tauri::command]
fn social_business_expected_txt(state: tauri::State<'_, SferaState>) -> Result<Option<String>, CommandError> {
    state.call(|app| Ok(app.expected_domain_txt()))
}

#[tauri::command]
fn social_business_verify_domain(state: tauri::State<'_, SferaState>, response: String) -> Result<bool, CommandError> {
    state.call(|app| Ok(app.verify_domain(&response)))
}

#[tauri::command]
fn social_business_storefront(state: tauri::State<'_, SferaState>, exported_at: u64) -> Result<String, CommandError> {
    state.call(|app| app.storefront_json(exported_at).map_err(CommandError::from))
}

/// Та же витрина готовой страницей: статическому хостингу не нужен JS,
/// чтобы показать карточку и подписи.
#[tauri::command]
fn social_business_storefront_html(
    state: tauri::State<'_, SferaState>,
    exported_at: u64,
    avatar_mime: Option<String>,
    avatar_base64: Option<String>,
) -> Result<String, CommandError> {
    // Аватар необязателен: без него страница просто без картинки. Битый
    // base64 — ошибка, а не «молча экспортируем без аватара».
    let avatar = match (avatar_mime, avatar_base64) {
        (Some(mime), Some(encoded)) => {
            let bytes = base64::Engine::decode(
                &base64::engine::general_purpose::STANDARD,
                encoded.as_bytes(),
            )
            .map_err(|e| CommandError::input(format!("avatar base64: {e}")))?;
            Some((mime, bytes))
        }
        _ => None,
    };
    state.call(|app| {
        app.storefront_html_with_avatar(
            exported_at,
            avatar.as_ref().map(|(mime, bytes)| (mime.as_str(), bytes.as_slice())),
        )
        .map_err(CommandError::from)
    })
}

/// Отправить свою подписанную карточку одному контакту. Карточка и ключи
/// остаются в Rust: JS передаёт только отпечаток получателя и часы.
#[tauri::command]
fn social_deliver_business_card(
    state: tauri::State<'_, SferaState>,
    peer: String,
    ts: u64,
) -> Result<DeliveryReportDto, CommandError> {
    let fp = social_app::Fingerprint::from_str(&peer);
    if fp.as_str().is_empty() {
        return Err(CommandError::input("business card recipient is required"));
    }
    state.call(|app| Ok(delivery_report_dto(app.deliver_business_card(&fp, ts)?)))
}

/// Разослать свою карточку всей книге контактов.
///
/// Отдельная команда, а не цикл в UI: обход по одному молчит о тех, кому
/// материал не ушёл, а продавец должен видеть, что его новый каталог дошёл не
/// до всех.
#[tauri::command]
fn social_deliver_business_card_to_contacts(
    state: tauri::State<'_, SferaState>,
    ts: u64,
) -> Result<DeliveryReportDto, CommandError> {
    state.call(|app| {
        Ok(delivery_report_dto(
            app.deliver_business_card_to_contacts(ts)?,
        ))
    })
}

/// Принятые карточки контактов: покупатель показывает каталог продавца,
/// а не вводит SKU вручную. Проверку подписи уже сделал приём inbox.
#[tauri::command]
fn social_peer_business_cards(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<serde_json::Value>, CommandError> {
    state.call(|app| {
        app.peer_cards_snapshot()
            .into_iter()
            .map(|card| serde_json::to_value(card).map_err(CommandError::input))
            .collect()
    })
}

#[tauri::command]
fn social_fetch_license(
    state: tauri::State<'_, SferaState>,
    req: FetchLicenseRequest,
) -> Result<LicenseGrantDto, CommandError> {
    check(req.v)?;
    if !(req.base_url.starts_with("https://") || req.base_url.starts_with("http://")) {
        return Err(CommandError::input("relay URL must be HTTP(S)"));
    }
    let request = state.call(|app| {
        let device_seed = app.identity().signing_seed().to_string();
        let device_fp = social_model::post::public_key_hex(&device_seed)
            .map_err(CommandError::input)?;
        let device_cert = app.link_device_cert().cloned();
        app.license_request(
            &device_seed,
            &device_fp,
            req.ts,
            &req.nonce,
            device_cert,
        ).map_err(CommandError::input)
    })?;
    let url = format!("{}/relay/license", req.base_url.trim_end_matches('/'));
    let mut response = ureq::post(&url)
        .header("Content-Type", "application/json")
        .send_json(&request)
        .map_err(|e| {
            let status = match &e {
                ureq::Error::StatusCode(code) => *code,
                _ => 0,
            };
            CommandError::new("transport", format!("license request failed ({status}): {e}"))
        })?;
    let status = response.status();
    let body = response.body_mut().read_to_string()
        .map_err(|e| CommandError::new("transport", format!("license body read: {e}")))?;
    let grant = social_license::parse_grant(status.as_u16(), &body)
        .map_err(|e| CommandError::new("license", format!("{e:?}")))?;
    state.call(|app| {
        app.set_license(grant.clone());
        Ok(LicenseGrantDto {
            v: API_VERSION,
            token: grant.token,
            plan: grant.plan,
            paid_until: grant.paid_until,
            sub: grant.sub,
        })
    })
}

// ── Заявки / заказы / брони (P1 монетизация) ────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrderRequestDto {
    pub v: u8,
    pub ts: u64,
    pub items: Vec<social_orders::OrderItem>,
    pub slot: Option<social_orders::TimeSlot>,
    pub note: Option<String>,
    /// Кому адресована заявка. Без адресата заказ остаётся локальным
    /// черновиком: `deliver_order` не найдёт вторую сторону.
    #[serde(default)]
    pub to: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrderEventDto {
    pub v: u8,
    pub order_id: String,
    pub ts: u64,
    pub status: String,
    /// Сумма заказа для отображения: счёт, а если счёта нет — оплата.
    pub amount_kopecks: Option<u64>,
    /// Сколько просили (последний счёт). Отдельно от оплаты: одно не должно
    /// затирать другое.
    #[serde(default)]
    pub invoice_kopecks: Option<u64>,
    /// Сколько заплатили (последняя оплата).
    #[serde(default)]
    pub paid_kopecks: Option<u64>,
    /// Оплата минус счёт: минус — недоплата, плюс — переплата. `None` — нет
    /// счёта или оплаты, сверять нечего.
    #[serde(default)]
    pub payment_difference_kopecks: Option<i64>,
    /// Сколько уже вернули (сумма всех принятых возвратов).
    #[serde(default)]
    pub refunded_kopecks: u64,
    /// Сколько ещё можно вернуть. `None` — оплаты не было, считать не от чего.
    #[serde(default)]
    pub refundable_kopecks: Option<u64>,
    /// Возврат по этому заказу отзовёт доступ к каналу: право неделимо, даже
    /// если вернули часть денег. Экран предупреждает человека до нажатия.
    #[serde(default)]
    pub refund_revokes_access: bool,
    /// Состав счёта отличается от заявки: продавец выставил «не то».
    /// Сумма при этом может сойтись с каталогом, поэтому флаг отдельный.
    #[serde(default)]
    pub invoice_items_changed: bool,
    /// Позиции, которые просил покупатель (для показа рядом с составом счёта).
    #[serde(default)]
    pub requested_items: Vec<social_orders::OrderItem>,
    pub items: Vec<social_orders::OrderItem>,
    pub labels: Vec<String>,
    /// Автоответ продавца, вписанный в `Accepted`. Живёт только в том
    /// событии, поэтому берётся из истории, а не из последнего статуса.
    #[serde(default)]
    pub auto_reply: Option<String>,
    /// Комментарий клиента и бронь — данные заявки, а не вывод UI из `signed`:
    /// продавец должен видеть их, не разбирая конверт.
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub slot: Option<social_orders::TimeSlot>,
    /// Вторая сторона заказа: клиент для продавца, продавец для клиента.
    /// Отпечаток, а не имя: имя подставляет UI из своей книги контактов.
    #[serde(default)]
    pub counterparty: Option<String>,
    /// Шаги, доступные этому устройству, — их считает ядро (правила перехода
    /// и «чья сторона»), чтобы экран не выводил кнопки из статуса сам.
    #[serde(default)]
    pub allowed: Vec<String>,
    /// Сумма заказа по каталогу продавца. `None` — каталога нет, сверять нечем;
    /// это не «всё честно», поэтому поле отдельное, а не нулевая сумма.
    #[serde(default)]
    pub quote: Option<OrderQuoteDto>,
    /// Счёт минус каталог: плюс — продавец выставил дороже каталога, минус —
    /// скидка. `None` — счёта ещё нет или сверять нечем.
    #[serde(default)]
    pub invoice_difference_kopecks: Option<i64>,
    /// Счёт совпал с каталогом и каталог покрыл все позиции. `false` при
    /// отсутствии каталога: зелёная галочка на несверенном счёте — ложь.
    #[serde(default)]
    pub invoice_matches_catalog: bool,
    pub signed: serde_json::Value,
}

/// Строка сверки счёта с каталогом продавца.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuoteLineDto {
    pub sku: String,
    pub title: String,
    pub quantity: u32,
    pub price_kopecks: u64,
    pub sum_kopecks: u64,
    pub in_stock: bool,
}

/// Сумма заказа по каталогу продавца.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrderQuoteDto {
    /// Отпечаток продавца, чей каталог считал сумму.
    pub seller: String,
    pub total_kopecks: u64,
    /// Все позиции нашлись в каталоге — сумме можно верить целиком.
    pub complete: bool,
    /// SKU, которых в каталоге нет: их сумма не посчитана.
    pub unknown: Vec<String>,
    /// SKU, помеченные продавцом «нет в наличии».
    pub out_of_stock: Vec<String>,
    pub lines: Vec<QuoteLineDto>,
}

fn order_quote_dto(quote: social_app::OrderQuote) -> OrderQuoteDto {
    OrderQuoteDto {
        seller: quote.seller,
        total_kopecks: quote.total_kopecks,
        complete: quote.complete,
        unknown: quote.unknown,
        out_of_stock: quote.out_of_stock,
        lines: quote
            .lines
            .into_iter()
            .map(|line| QuoteLineDto {
                sku: line.sku,
                title: line.title,
                quantity: line.quantity,
                price_kopecks: line.price_kopecks,
                sum_kopecks: line.sum_kopecks,
                in_stock: line.in_stock,
            })
            .collect(),
    }
}

fn order_dto(
    app: &SferaApp,
    signed: &social_orders::SignedOrderEvent,
) -> Result<OrderEventDto, CommandError> {
    // Поля заявки (позиции, комментарий, бронь, метки, автоответ) живут только
    // в своих событиях. Если читать их из последнего статуса, то после оплаты
    // карточка теряет состав заказа, а после принятия — комментарий и бронь.
    // Поэтому собираем из истории: последнее непустое значение по каждому полю.
    let history = app.order_history(&signed.event.order_id);
    let request = history.first();
    let items = history
        .iter()
        .rev()
        .find(|event| !event.event.items.is_empty())
        .map(|event| event.event.items.clone())
        .unwrap_or_default();
    let labels = history
        .iter()
        .rev()
        .find(|event| !event.event.labels.is_empty())
        .map(|event| event.event.labels.clone())
        .unwrap_or_default();
    // Сумм в заказе две: счёт («сколько просят») и оплата («сколько
    // заплатили»). Раньше здесь бралась последняя сумма из истории, и оплата
    // затирала выставленный счёт — продавец видел «оплачено 1 ₽» без суммы,
    // которую сам просил.
    let amounts = app.order_amounts(&signed.event.order_id);
    let amount_kopecks = amounts.invoice_kopecks.or(amounts.paid_kopecks);
    let auto_reply = history
        .iter()
        .rev()
        .find_map(|event| event.event.auto_reply.clone());
    let check = app.invoice_check(&signed.event.order_id);
    let refunds = app.refund_summary(&signed.event.order_id);
    let items_change = app.invoice_items_change(&signed.event.order_id);
    Ok(OrderEventDto {
        v: API_VERSION,
        order_id: signed.event.order_id.clone(),
        ts: signed.event.ts,
        status: format!("{:?}", signed.event.status),
        amount_kopecks,
        invoice_kopecks: amounts.invoice_kopecks,
        paid_kopecks: amounts.paid_kopecks,
        payment_difference_kopecks: amounts.difference_kopecks,
        refunded_kopecks: refunds.refunded_kopecks,
        refundable_kopecks: refunds.refundable_kopecks,
        refund_revokes_access: app.is_access_purchase(&signed.event.order_id),
        invoice_items_changed: items_change.is_some(),
        requested_items: items_change
            .map(|change| change.requested)
            .unwrap_or_default(),
        items,
        labels,
        auto_reply,
        note: request.and_then(|event| event.event.note.clone()),
        slot: request.and_then(|event| event.event.slot),
        counterparty: app
            .order_counterparty(&signed.event.order_id)
            .map(|fp| fp.as_str().to_string()),
        allowed: app
            .order_actions(&signed.event.order_id)
            .into_iter()
            .map(str::to_string)
            .collect(),
        // Сверка счёта с каталогом: без неё покупатель видел сумму счёта, но
        // не мог понять, та ли это цена, что была в карточке продавца.
        quote: check.as_ref().map(|check| order_quote_dto(check.quote.clone())),
        invoice_difference_kopecks: check
            .as_ref()
            .and_then(|check| check.invoiced_kopecks.map(|_| check.difference_kopecks)),
        invoice_matches_catalog: check.as_ref().is_some_and(|check| check.matches),
        signed: serde_json::to_value(signed).map_err(CommandError::input)?,
    })
}

/// Создать заявку из DTO. Отдельная функция, а не тело команды: адресат
/// (`to`) должен проверяться тестом без `tauri::State`, иначе забытое поле
/// снова сделает заказ локальным черновиком.
fn create_order_from_dto(
    app: &mut SferaApp,
    req: OrderRequestDto,
) -> Result<OrderEventDto, CommandError> {
    check(req.v)?;
    let OrderRequestDto {
        v: _,
        ts,
        items,
        slot,
        note,
        to,
    } = req;
    let to = to.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let signed = app
        .create_order_to(ts, items, slot, note, to)
        .map_err(CommandError::from)?;
    order_dto(app, &signed)
}

#[tauri::command]
fn social_order_create(
    state: tauri::State<'_, SferaState>,
    req: OrderRequestDto,
) -> Result<OrderEventDto, CommandError> {
    state.mutate(|app| create_order_from_dto(app, req))
}

#[tauri::command]
fn social_order_accept(
    state: tauri::State<'_, SferaState>,
    order_id: String,
    ts: u64,
    labels: Vec<String>,
    auto_reply: Option<String>,
) -> Result<OrderEventDto, CommandError> {
    state.mutate(|app| {
        let signed = app.accept_order(order_id, ts, labels, auto_reply)
            .map_err(CommandError::from)?;
        order_dto(app, &signed)
    })
}

#[tauri::command]
fn social_order_invoice(
    state: tauri::State<'_, SferaState>,
    order_id: String,
    ts: u64,
    amount_kopecks: u64,
    items: Vec<social_orders::OrderItem>,
) -> Result<OrderEventDto, CommandError> {
    state.mutate(|app| {
        let signed = app.invoice_order(order_id, ts, amount_kopecks, items)
            .map_err(CommandError::from)?;
        order_dto(app, &signed)
    })
}

#[tauri::command]
fn social_order_pay(
    state: tauri::State<'_, SferaState>,
    order_id: String,
    ts: u64,
    amount_kopecks: u64,
) -> Result<OrderEventDto, CommandError> {
    state.mutate(|app| {
        let signed = app.pay_order(order_id, ts, amount_kopecks)
            .map_err(CommandError::from)?;
        order_dto(app, &signed)
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReceiptDto {
    pub v: u8,
    pub order_id: String,
    pub provider_ref: String,
    pub amount_kopecks: u64,
    pub currency: String,
    pub paid_at: u64,
    pub issuer_fp: String,
    /// Подпись квитанции остаётся в конверте: UI её не проверяет, но
    /// показывает, что квитанция пришла целиком.
    pub signed: serde_json::Value,
}

fn receipt_dto(signed: &social_receipt::SignedPaymentReceipt) -> ReceiptDto {
    ReceiptDto {
        v: API_VERSION,
        order_id: signed.receipt.order_id.clone(),
        provider_ref: signed.receipt.provider_ref.clone(),
        amount_kopecks: signed.receipt.amount_kopecks,
        currency: signed.receipt.currency.clone(),
        paid_at: signed.receipt.paid_at,
        issuer_fp: signed.receipt.issuer.fp.as_str().to_string(),
        signed: serde_json::to_value(signed).unwrap_or(serde_json::Value::Null),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StaffSeatsDto {
    pub v: u8,
    pub limit: usize,
    pub active: usize,
    pub available: usize,
}

#[tauri::command]
fn social_staff_seats(
    state: tauri::State<'_, SferaState>,
) -> Result<StaffSeatsDto, CommandError> {
    state.call(|app| {
        let active = app.staff_active().len();
        Ok(StaffSeatsDto {
            v: API_VERSION,
            limit: social_staff::SEAT_LIMIT,
            active,
            available: social_staff::SEAT_LIMIT.saturating_sub(active),
        })
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeliveryRecipientDto {
    pub fp: String,
    pub outcome: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeliveryReportDto {
    pub v: u8,
    /// ID отправленного элемента (пост, комментарий) или поста для реакции.
    pub id: String,
    /// `post` | `comment` | `reaction`.
    pub kind: String,
    pub ts: u64,
    pub sealed: usize,
    pub skipped: usize,
    pub failed: usize,
    pub delivered_percent: Option<u32>,
    pub has_problems: bool,
    /// Пуст, если поимённая аналитика выключена.
    pub recipients: Vec<DeliveryRecipientDto>,
}

fn delivery_report_dto(report: social_app::DeliveryReport) -> DeliveryReportDto {
    DeliveryReportDto {
        v: API_VERSION,
        delivered_percent: report.delivered_percent(),
        has_problems: report.has_problems(),
        id: report.id,
        kind: report.kind.as_str().to_string(),
        ts: report.ts,
        sealed: report.sealed,
        skipped: report.skipped,
        failed: report.failed,
        recipients: report
            .recipients
            .into_iter()
            .map(|r| DeliveryRecipientDto {
                fp: r.fp,
                outcome: r.outcome.as_str().to_string(),
            })
            .collect(),
    }
}

#[tauri::command]
fn social_delivery_reports(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<DeliveryReportDto>, CommandError> {
    state.call(|app| Ok(app.delivery_reports().into_iter().map(delivery_report_dto).collect()))
}

#[tauri::command]
fn social_delivery_report(
    state: tauri::State<'_, SferaState>,
    id: String,
) -> Result<Option<DeliveryReportDto>, CommandError> {
    state.call(|app| Ok(app.delivery_report(&id).map(delivery_report_dto)))
}

#[tauri::command]
fn social_order_deliver(
    state: tauri::State<'_, SferaState>,
    order_id: String,
    ts: u64,
) -> Result<DeliveryReportDto, CommandError> {
    state.call(|app| Ok(delivery_report_dto(app.deliver_order(&order_id, ts)?)))
}

#[tauri::command]
fn social_order_receive(
    state: tauri::State<'_, SferaState>,
    envelope_json: String,
    recipient_x25519_private_hex: String,
    recipient_pq_seed_hex: String,
) -> Result<String, CommandError> {
    let envelope: social_delivery::SealedEnvelope = serde_json::from_str(&envelope_json)
        .map_err(|e| {
            CommandError::from(social_app::AppError::Canonical(format!(
                "order envelope json: {e}"
            )))
        })?;
    state.call(|app| {
        let status = app.receive_order_envelope(
            &envelope,
            &recipient_x25519_private_hex,
            &recipient_pq_seed_hex,
        )?;
        Ok(format!("{status:?}").to_lowercase())
    })
}

/// Шаблон автоответа CRM: `label = None` — для заказов без меток.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AutoReplyRuleDto {
    pub label: Option<String>,
    pub text: String,
}

#[tauri::command]
fn social_order_auto_reply_set(
    state: tauri::State<'_, SferaState>,
    label: Option<String>,
    text: String,
) -> Result<Vec<AutoReplyRuleDto>, CommandError> {
    state.call(|app| {
        app.set_auto_reply(label, text);
        // Шаблон — настройка человека: если диск отказал, команда возвращает
        // ошибку, а не показывает сохранённым то, что пропадёт после рестарта.
        state.persist_received_profiles(app)?;
        Ok(app
            .auto_reply_rules()
            .iter()
            .map(|rule| AutoReplyRuleDto {
                label: rule.label.clone(),
                text: rule.text.clone(),
            })
            .collect())
    })
}

#[tauri::command]
fn social_order_auto_replies(state: tauri::State<'_, SferaState>) -> Result<Vec<AutoReplyRuleDto>, CommandError> {
    state.call(|app| {
        Ok(app
            .auto_reply_rules()
            .iter()
            .map(|rule| AutoReplyRuleDto {
                label: rule.label.clone(),
                text: rule.text.clone(),
            })
            .collect())
    })
}

#[tauri::command]
fn social_delivery_set_detailed(
    state: tauri::State<'_, SferaState>,
    enabled: bool,
) -> Result<bool, CommandError> {
    state.call(|app| {
        app.set_delivery_analytics(enabled);
        Ok(app.delivery_analytics_enabled())
    })
}

#[tauri::command]
fn social_delivery_enabled(state: tauri::State<'_, SferaState>) -> Result<bool, CommandError> {
    state.call(|app| Ok(app.delivery_analytics_enabled()))
}

#[tauri::command]
fn social_order_attach_receipt(
    state: tauri::State<'_, SferaState>,
    order_id: String,
    receipt_json: String,
    provider_pub_key_hex: String,
    ts: u64,
) -> Result<OrderEventDto, CommandError> {
    let receipt: social_receipt::SignedPaymentReceipt = serde_json::from_str(&receipt_json)
        .map_err(|e| CommandError::from(social_app::AppError::Canonical(format!(
            "payment receipt json: {e}"
        ))))?;
    let provider = social_app::Author::from_public_key_hex(&provider_pub_key_hex)
        .map_err(|e| CommandError::from(social_app::AppError::Canonical(format!(
            "payment provider key: {e}"
        ))))?;
    state.mutate(|app| {
        let signed = app
            .attach_payment_proof(order_id, receipt, &provider, ts)
            .map_err(CommandError::from)?;
        order_dto(app, &signed)
    })
}

/// Доверенный ключ платёжного провайдера: без него чужие квитанции
/// не принимаются, как бы правдоподобно они ни выглядели.
#[tauri::command]
fn social_order_set_payment_provider(
    state: tauri::State<'_, SferaState>,
    provider_pub_key_hex: String,
) -> Result<Option<String>, CommandError> {
    let provider = social_app::Author::from_public_key_hex(&provider_pub_key_hex).map_err(|e| {
        CommandError::from(social_app::AppError::Canonical(format!(
            "payment provider key: {e}"
        )))
    })?;
    state.mutate(|app| {
        app.set_payment_provider(provider);
        Ok(app.payment_provider().map(|a| a.pub_key.clone()))
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RefundDto {
    pub v: u8,
    pub order_id: String,
    pub provider_ref: String,
    pub amount_kopecks: u64,
    pub currency: String,
    pub refunded_at: u64,
    pub issuer_fp: String,
    /// Подписанная квитанция целиком: UI её не разбирает, но может передать
    /// дальше (архив, спор, сверка).
    pub signed: serde_json::Value,
}

fn refund_dto(signed: &social_receipt::SignedRefundReceipt) -> RefundDto {
    RefundDto {
        v: API_VERSION,
        order_id: signed.receipt.order_id.clone(),
        provider_ref: signed.receipt.provider_ref.clone(),
        amount_kopecks: signed.receipt.amount_kopecks,
        currency: signed.receipt.currency.clone(),
        refunded_at: signed.receipt.refunded_at,
        issuer_fp: signed.receipt.issuer.fp.as_str().to_string(),
        signed: serde_json::to_value(signed).unwrap_or(serde_json::Value::Null),
    }
}

/// Вернуть деньги по оплаченному заказу: без квитанции возврата отмена
/// оплаченного заказа запрещена.
#[tauri::command]
fn social_order_refund(
    state: tauri::State<'_, SferaState>,
    order_id: String,
    refund_json: String,
    provider_pub_key_hex: String,
    ts: u64,
) -> Result<OrderEventDto, CommandError> {
    let refund: social_receipt::SignedRefundReceipt = serde_json::from_str(&refund_json)
        .map_err(|e| {
            CommandError::from(social_app::AppError::Canonical(format!(
                "refund receipt json: {e}"
            )))
        })?;
    let provider = social_app::Author::from_public_key_hex(&provider_pub_key_hex).map_err(|e| {
        CommandError::from(social_app::AppError::Canonical(format!(
            "payment provider key: {e}"
        )))
    })?;
    let dto = state.mutate(|app| {
        let signed = app
            .refund_order(order_id.clone(), refund, &provider, ts)
            .map_err(CommandError::from)?;
        order_dto(app, &signed)
    })?;
    // Деньги вернули — доступ по этой покупке больше не оплачен. Отзыв делает
    // слой, который хранит книгу каналов, а факт остаётся в аудите заказа.
    revoke_channel_access_after_refund(&state, &order_id, ts)?;
    Ok(dto)
}

/// Отозвать доступ по возвращённой покупке канала.
///
/// Возвращает id канала, если отзыв был. Устройство, на котором канала нет в
/// книге, ничего не отзывает: чужая покупка не делает его хозяином канала.
///
/// Честная граница отзыва: `unsubscribe` ротирует ключ канала, поэтому новых
/// постов человек не получит. Уже скачанные эпохи отозвать нельзя — это
/// свойство E2E-доставки, а не дефект: обещать «мы забрали скачанное» было бы
/// ложью.
#[doc(hidden)]
pub fn revoke_channel_access_after_refund_for_test(
    state: &SferaState,
    order_id: &str,
    ts: u64,
) -> Result<Option<String>, CommandError> {
    revoke_channel_access_after_refund(state, order_id, ts)
}

fn revoke_channel_access_after_refund(
    state: &SferaState,
    order_id: &str,
    ts: u64,
) -> Result<Option<String>, CommandError> {
    let (channel_sku, buyer) = state.call(|app| {
        Ok((
            app.channel_sku_in_order(order_id),
            app.order_roles(order_id).map(|(buyer, _)| buyer),
        ))
    })?;
    let (Some((channel_id, _months)), Some(buyer)) = (channel_sku, buyer) else {
        return Ok(None);
    };
    let mut book = load_paid_book(state)?;
    let Some(channel) = book.get_mut(&channel_id) else {
        return Ok(None);
    };
    if buyer.same(channel.creator()) {
        return Ok(None);
    }
    let was_member = channel.is_subscriber(&buyer);
    let had_entitlement = channel.forget_entitlement(&buyer).is_some();
    channel.unsubscribe(&buyer);
    if !was_member && !had_entitlement {
        return Ok(None);
    }
    save_paid_book(state, &book)?;
    let subject = buyer.as_str().to_string();
    state.mutate(|app| {
        app.note_channel_access_revoked(order_id, &channel_id, &subject, ts);
        Ok(())
    })?;
    Ok(Some(channel_id))
}

/// Вернуть часть денег, не закрывая заказ.
///
/// Отдельная команда, а не флаг у полного возврата: у них разные последствия —
/// полный закрывает заказ отменой, частичный оставляет сделку живой. Ответ —
/// сколько осталось вернуть, чтобы экран не считал это сам.
#[tauri::command]
fn social_order_partial_refund(
    state: tauri::State<'_, SferaState>,
    order_id: String,
    refund_json: String,
    ts: u64,
) -> Result<u64, CommandError> {
    let refund: social_receipt::SignedRefundReceipt = serde_json::from_str(&refund_json)
        .map_err(|e| {
            CommandError::from(social_app::AppError::Canonical(format!(
                "refund receipt json: {e}"
            )))
        })?;
    let left = state.mutate(|app| {
        app.partial_refund_order(order_id.clone(), refund, ts)
            .map_err(CommandError::from)
    })?;
    // Деньги вернули — доступ по этой покупке больше не оплачен, даже если
    // вернули часть: право неделимо. Отзыв идемпотентен.
    if state.call(|app| Ok(app.is_access_purchase(&order_id)))? {
        revoke_channel_access_after_refund(&state, &order_id, ts)?;
    }
    Ok(left)
}

#[tauri::command]
fn social_order_refund_receipt(
    state: tauri::State<'_, SferaState>,
    order_id: String,
) -> Result<Option<RefundDto>, CommandError> {
    state.call(|app| Ok(app.refund_for(&order_id).map(refund_dto)))
}

#[tauri::command]
fn social_order_set_require_receipt(
    state: tauri::State<'_, SferaState>,
    enabled: bool,
) -> Result<bool, CommandError> {
    state.mutate(|app| {
        app.set_require_receipt(enabled);
        Ok(app.require_receipt_enabled())
    })
}

/// Текущая настройка «требовать квитанцию»: экран заказов показывает её
/// состояние, а не гадает по умолчанию.
#[tauri::command]
fn social_order_require_receipt(
    state: tauri::State<'_, SferaState>,
) -> Result<bool, CommandError> {
    state.call(|app| Ok(app.require_receipt_enabled()))
}

/// Доверенный ключ платёжного провайдера (если настроен) — только публичная
/// часть и только для отображения.
#[tauri::command]
fn social_order_payment_provider(
    state: tauri::State<'_, SferaState>,
) -> Result<Option<String>, CommandError> {
    state.call(|app| Ok(app.payment_provider().map(|a| a.pub_key.clone())))
}

#[tauri::command]
fn social_order_receipt(
    state: tauri::State<'_, SferaState>,
    order_id: String,
) -> Result<Option<ReceiptDto>, CommandError> {
    state.call(|app| Ok(app.receipt_for(&order_id).map(receipt_dto)))
}

#[tauri::command]
fn social_order_fulfill(
    state: tauri::State<'_, SferaState>,
    order_id: String,
    ts: u64,
) -> Result<OrderEventDto, CommandError> {
    state.mutate(|app| {
        let signed = app.fulfill_order(order_id, ts)
            .map_err(CommandError::from)?;
        order_dto(app, &signed)
    })
}

#[tauri::command]
fn social_order_cancel(
    state: tauri::State<'_, SferaState>,
    order_id: String,
    ts: u64,
    note: Option<String>,
) -> Result<OrderEventDto, CommandError> {
    state.mutate(|app| {
        let signed = app.cancel_order(order_id, ts, note)
            .map_err(CommandError::from)?;
        order_dto(app, &signed)
    })
}

#[tauri::command]
fn social_order_list(
    state: tauri::State<'_, SferaState>,
    status: Option<String>,
    label: Option<String>,
) -> Result<Vec<OrderEventDto>, CommandError> {
    state.call(|app| {
        let events: Vec<_> = match (status.as_deref(), label.as_deref()) {
            (Some(s), _) => {
                let st = match s {
                    "Requested" => social_orders::OrderStatus::Requested,
                    "Accepted" => social_orders::OrderStatus::Accepted,
                    "Invoiced" => social_orders::OrderStatus::Invoiced,
                    "Paid" => social_orders::OrderStatus::Paid,
                    "Fulfilled" => social_orders::OrderStatus::Fulfilled,
                    "Cancelled" => social_orders::OrderStatus::Cancelled,
                    _ => return Err(CommandError::input("unknown order status")),
                };
                app.orders_by_status(st)
            }
            (_, Some(l)) => app.orders_by_label(l),
            _ => app.orders().by_status(social_orders::OrderStatus::Requested)
                .into_iter()
                .chain(app.orders().by_status(social_orders::OrderStatus::Accepted))
                .chain(app.orders().by_status(social_orders::OrderStatus::Invoiced))
                .chain(app.orders().by_status(social_orders::OrderStatus::Paid))
                .collect(),
        };
        events.into_iter().map(|event| order_dto(app, event)).collect()
    })
}

#[tauri::command]
fn social_order_history(
    state: tauri::State<'_, SferaState>,
    order_id: String,
) -> Result<Vec<OrderEventDto>, CommandError> {
    state.call(|app| {
        app.order_history(&order_id)
            .into_iter()
            .map(|event| order_dto(app, event))
            .collect()
    })
}

/// Оплаченные заказы, по которым доступ к каналу ещё не выдан. Форму SKU и
/// признаки покупки (`Paid` + принятая квитанция) решает ядро: JS не разбирает
/// `channel:<id>:<months>` и не гадает, оплачен ли заказ.
#[tauri::command]
fn social_channel_purchase_orders(
    state: tauri::State<'_, SferaState>,
    channel_id: String,
) -> Result<Vec<OrderEventDto>, CommandError> {
    channel_purchase_orders_impl(&state, &channel_id)
}

#[doc(hidden)]
pub fn channel_purchase_orders_for_test(
    state: &SferaState,
    channel_id: &str,
) -> Result<Vec<OrderEventDto>, CommandError> {
    channel_purchase_orders_impl(state, channel_id)
}

fn channel_purchase_orders_impl(
    state: &SferaState,
    channel_id: &str,
) -> Result<Vec<OrderEventDto>, CommandError> {
    let book = load_paid_book(state)?;
    let granted: Vec<&str> = book
        .get(channel_id)
        .map(|channel| channel.entitlements().map(|token| token.payment_id.as_str()).collect())
        .unwrap_or_default();
    state.call(|app| {
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        for event in app.orders().snapshot() {
            let id = event.event.order_id.clone();
            if !seen.insert(id.clone()) {
                continue;
            }
            let Some(purchase) = app.channel_purchase(&id) else {
                continue;
            };
            if purchase.channel_id != channel_id {
                continue;
            }
            // Выданное право помнит заказ: второй раз та же покупка не
            // предлагается, иначе кнопка «выдать» продлевала бы срок молча.
            if granted.iter().any(|payment| *payment == id) {
                continue;
            }
            if let Some(latest) = app.orders().latest(&id) {
                out.push(order_dto(app, latest)?);
            }
        }
        out.sort_by_key(|order| std::cmp::Reverse(order.ts));
        Ok(out)
    })
}

// ── Сотрудники бизнеса и аудит ──────────────────────────────────────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StaffMemberDto {
    pub fp: String,
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuditEntryDto {
    pub actor_fp: String,
    pub action: String,
    pub subject: String,
    pub ts: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[tauri::command]
fn social_staff_grant(
    state: tauri::State<'_, SferaState>,
    staff_fp: String,
    role: String,
    label: Option<String>,
    ts: u64,
) -> Result<StaffMemberDto, CommandError> {
    let parsed = social_staff::StaffRole::parse(&role)
        .ok_or_else(|| CommandError::input("unknown staff role"))?;
    state.mutate(|app| {
        let signed = app
            .grant_staff(&staff_fp, parsed, label.clone(), ts)
            .map_err(CommandError::from)?;
        Ok(StaffMemberDto {
            fp: signed.grant.staff_fp,
            role: signed.grant.role.as_str().to_string(),
            label: signed.grant.label,
        })
    })
}

#[tauri::command]
fn social_staff_revoke(
    state: tauri::State<'_, SferaState>,
    staff_fp: String,
    ts: u64,
) -> Result<serde_json::Value, CommandError> {
    state.mutate(|app| {
        app.revoke_staff(&staff_fp, ts).map_err(CommandError::from)?;
        Ok(serde_json::json!({ "revoked": staff_fp }))
    })
}

#[tauri::command]
fn social_staff_list(state: tauri::State<'_, SferaState>) -> Result<Vec<StaffMemberDto>, CommandError> {
    state.call(|app| {
        Ok(app
            .staff_active()
            .into_iter()
            .map(|(fp, role)| StaffMemberDto {
                fp,
                role: role.as_str().to_string(),
                label: None,
            })
            .collect())
    })
}

#[tauri::command]
fn social_staff_role(state: tauri::State<'_, SferaState>) -> Result<Option<String>, CommandError> {
    state.call(|app| Ok(app.staff_role().map(|r| r.as_str().to_string())))
}

#[tauri::command]
fn social_audit_log(state: tauri::State<'_, SferaState>) -> Result<Vec<AuditEntryDto>, CommandError> {
    state.call(|app| {
        Ok(app
            .audit_log()
            .iter()
            .map(|signed| AuditEntryDto {
                actor_fp: signed.entry.actor_fp.clone(),
                action: signed.entry.action.clone(),
                subject: signed.entry.subject.clone(),
                ts: signed.entry.ts,
                note: signed.entry.note.clone(),
            })
            .collect())
    })
}

#[tauri::command]
fn social_public_comments(
    _state: tauri::State<'_, SferaState>,
    channel_id: String,
    post_id: String,
    base_url: String,
) -> Result<Vec<social_discussion::SignedComment>, CommandError> {
    if !social_paid::is_valid_channel_id(&channel_id) || post_id.len() != 64 || !post_id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(CommandError::input("invalid public comment target"));
    }
    if !(base_url.starts_with("https://") || base_url.starts_with("http://")) {
        return Err(CommandError::input("public relay URL must be HTTP(S)"));
    }
    let url = format!("{}/sfera/public/comments/{channel_id}/{post_id}", base_url.trim_end_matches('/'));
    let mut response = ureq::get(&url).call().map_err(|e| CommandError::new("transport", format!("public comments failed: {e}")))?;
    #[derive(Deserialize)]
    struct CommentsResponse { comments: Vec<social_discussion::SignedComment> }
    Ok(response.body_mut().read_json::<CommentsResponse>().map_err(|e| CommandError::new("transport", format!("invalid comments response: {e}")))?.comments)
}

#[tauri::command]
fn social_public_channels(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<PublicChannelSummaryDto>, CommandError> {
    let catalog = catalog_at(&state)?;
    Ok(catalog.ids().filter_map(|id| catalog.get(id)).map(summary_of).collect())
}

#[tauri::command]
fn social_public_channel(
    state: tauri::State<'_, SferaState>,
    id: String,
) -> Result<PublicChannelViewDto, CommandError> {
    let catalog = catalog_at(&state)?;
    let feed = catalog
        .get(&id)
        .ok_or_else(|| CommandError::input("unknown public channel"))?;
    let posts = feed
        .latest(200)
        .into_iter()
        .map(|p| {
            let id = social_app::PostId::from_post(&p.post)
                .map_err(CommandError::input)?
                .to_hex();
            Ok(PublicPostDto {
                id,
                ts: p.post.ts,
                body: p.post.body.clone(),
                signed: p.clone(),
                media: social_public::attachment::validate_post_media(&p.post.media)
                    .map_err(CommandError::backend)?,
            })
        })
        .collect::<Result<Vec<_>, CommandError>>()?;
    Ok(PublicChannelViewDto {
        v: API_VERSION,
        channel: summary_of(feed),
        catalog: feed.catalog.clone(),
        posts,
    })
}

#[tauri::command]
fn social_create_public_channel(
    state: tauri::State<'_, SferaState>,
    req: CreatePublicChannelRequest,
) -> Result<PublicChannelSummaryDto, CommandError> {
    check(req.v)?;
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let channel = social_paid::PublicChannel::create(req.id, &seed, req.title, req.description, req.now)
        .map_err(|e| CommandError::input(e.to_string()))?;
    let feed = social_paid::PublicFeed::new(channel).map_err(|e| CommandError::input(e.to_string()))?;
    let summary = summary_of(&feed);
    let path = public_root(&state).join(format!("{}.json", feed.channel.id));
    feed.create_to(&path).map_err(|e| {
        if path.exists() {
            CommandError::input("public channel already exists")
        } else {
            CommandError::backend(e.to_string())
        }
    })?;
    Ok(summary)
}

#[doc(hidden)]
pub fn publish_public_post_for_test(
    state: &SferaState,
    req: PublishPublicPostRequest,
) -> Result<PublicPostDto, CommandError> {
    check(req.v)?;
    social_publish_public_post_impl(state, req)
}

#[tauri::command]
fn social_publish_public_post(
    state: tauri::State<'_, SferaState>,
    req: PublishPublicPostRequest,
) -> Result<PublicPostDto, CommandError> {
    check(req.v)?;
    social_publish_public_post_impl(&state, req)
}

fn social_publish_public_post_impl(
    state: &SferaState,
    req: PublishPublicPostRequest,
) -> Result<PublicPostDto, CommandError> {
    let media = req.media.into_iter().map(|attachment| {
        Ok(social_post::MediaRef {
            blob_id: attachment.blob_id().map_err(CommandError::input)?,
            thumb_blob_id: None,
            mime: attachment.mime,
            size: attachment.size,
        })
    }).collect::<Result<Vec<_>, CommandError>>()?;
    social_public::attachment::validate_post_media(&media).map_err(CommandError::input)?;
    let mut catalog = catalog_at(&state)?;
    let post = state.call(|app| {
        let post = app.publish_post(
            req.ts,
            req.body,
            ::social_post::PostAudience {
                id: req.channel_id.clone(),
                epoch: 1,
                spec: ::social_rights::Audience::Public,
            },
            media,
            req.now,
        )?;
        state.persist_received_profiles(app)?;
        Ok(post)
    })?;
    catalog
        .publish(post.clone())
        .map_err(|e| CommandError::backend(e.to_string()))?;
    let id = social_app::PostId::from_post(&post.post).map_err(CommandError::input)?.to_hex();
    Ok(PublicPostDto {
        id,
        ts: post.post.ts,
        body: post.post.body.clone(),
        signed: post.clone(),
        media: social_public::attachment::validate_post_media(&post.post.media)
            .map_err(CommandError::input)?,
    })
}

#[tauri::command]
fn social_video_media_url(
    state: tauri::State<'_, SferaState>,
    req: video::VideoMediaUrlRequest,
) -> Result<video::VideoMediaUrlDto, CommandError> {
    video::media_url(&state, req)
}

#[tauri::command]
async fn social_video_publish(
    state: tauri::State<'_, SferaState>,
    req: video::VideoPublishRequest,
) -> Result<video::VideoPublishDto, CommandError> {
    video::check_version(req.v)?;
    let keys_dir = state.keys_dir().to_path_buf();
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let fp = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    tokio::task::spawn_blocking(move || video::publish_at(&keys_dir, &seed, &fp, req))
        .await
        .map_err(|e| CommandError::backend(format!("video publish task: {e}")))?
}

#[tauri::command]
fn social_video_issue_audience(
    state: tauri::State<'_, SferaState>,
    req: video::VideoAudienceRequest,
) -> Result<video::VideoAudienceGrantDto, CommandError> {
    video::check_version(req.v)?;
    let record = video::load_issuable(state.keys_dir(), &req.video_id)?;
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let owner_fp = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let contacts = state.call(|app| Ok(app.contacts().clone()))?;
    let linked = state.call(|app| Ok(app.link_contacts().to_vec()))?;
    let sender = state.encryption()?.sender_material();
    let book = if record.policy.visibility == video_policy::VideoVisibility::Subscribers {
        Some(load_paid_book(&state)?)
    } else {
        None
    };
    video::issue_audience_at(
        state.keys_dir(),
        &record,
        &seed,
        &owner_fp,
        &sender,
        &contacts,
        &linked,
        book.as_ref(),
        req,
    )
}

#[tauri::command]
fn social_video_issue_public(
    state: tauri::State<'_, SferaState>,
    req: video::VideoIssueRequest,
) -> Result<video::VideoGrantDto, CommandError> {
    video::check_version(req.v)?;
    let keys_dir = state.keys_dir().to_path_buf();
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    video::issue_public_at(&keys_dir, &seed, req)
}

#[tauri::command]
fn social_video_issue_link(
    state: tauri::State<'_, SferaState>,
    req: video::VideoIssueRequest,
) -> Result<video::VideoLinkGrantDto, CommandError> {
    video::check_version(req.v)?;
    let keys_dir = state.keys_dir().to_path_buf();
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    video::issue_link_at(&keys_dir, &seed, req)
}

#[tauri::command]
fn social_video_issue_password(
    state: tauri::State<'_, SferaState>,
    req: video::VideoIssuePasswordRequest,
) -> Result<video::VideoGrantDto, CommandError> {
    video::check_version(req.v)?;
    let keys_dir = state.keys_dir().to_path_buf();
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    video::issue_password_at(&keys_dir, &seed, req)
}

#[tauri::command]
async fn social_video_publish_library(
    state: tauri::State<'_, SferaState>,
    req: video::VideoPublishLibraryRequest,
) -> Result<video::VideoPublishDto, CommandError> {
    video::check_version(req.v)?;
    let keys_dir = state.keys_dir().to_path_buf();
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let fp = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let library_store = state.store_handle()?;
    let dto = video::publish_library_at(&keys_dir, &seed, &fp, library_store.as_ref(), req).await?;
    let video_store = video::video_store_handle(&keys_dir)?;
    let _ = video::upload_video_blobs(&keys_dir, video_store.as_ref(), &dto.video_id).await;
    Ok(dto)
}

#[tauri::command]
fn social_video_update_visibility(
    state: tauri::State<'_, SferaState>,
    req: video::VideoUpdateVisibilityRequest,
) -> Result<video::VideoUpdateVisibilityDto, CommandError> {
    video::check_version(req.v)?;
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let owner = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    video::update_visibility_at(state.keys_dir(), &seed, &owner, req)
}

#[tauri::command]
async fn social_video_replicate_pending(
    state: tauri::State<'_, SferaState>,
) -> Result<video::VideoReplicationReport, CommandError> {
    let keys_dir = state.keys_dir().to_path_buf();
    let store = video::video_store_handle(&keys_dir)?;
    let report = video::replicate_pending_at(&keys_dir, store.as_ref()).await?;
    // Фоновая репликация могла добавить/заменить шифроблобы: держателям реплик
    // уходит обновлённый оффер с новыми locators (иначе они не догрузят новые).
    if report.uploaded > 0 {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if let Ok(ids) = video::replica_offer_refresh_ids(&keys_dir) {
            for id in ids {
                let _ = send_replica_offer(&state, &id, now);
            }
        }
    }
    Ok(report)
}

#[tauri::command]
async fn social_video_upload(
    state: tauri::State<'_, SferaState>,
    req: video::VideoUploadRequest,
) -> Result<video::VideoUploadDto, CommandError> {
    video::check_version(req.v)?;
    let keys_dir = state.keys_dir().to_path_buf();
    let store = video::video_store_handle(&keys_dir)?;
    let dto = video::upload_at(&keys_dir, store.as_ref(), req).await?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = send_replica_offer(&state, &dto.video_id, now);
    Ok(dto)
}

#[tauri::command]
fn social_video_export_package(
    state: tauri::State<'_, SferaState>,
    req: video::VideoExportPackageRequest,
) -> Result<video::VideoPackageDto, CommandError> {
    video::export_package_at(state.keys_dir(), req)
}

#[tauri::command]
fn social_video_import_package(
    state: tauri::State<'_, SferaState>,
    req: video::VideoImportPackageRequest,
) -> Result<video::VideoImportPackageDto, CommandError> {
    video::check_version(req.v)?;
    let fp = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let encryption = state.encryption()?;
    video::import_package_at(
        state.keys_dir(),
        &fp,
        encryption.x25519_private_hex(),
        encryption.pq_seed_hex(),
        req,
    )
}

#[tauri::command]
fn social_video_inbox_play(
    state: tauri::State<'_, SferaState>,
    req: video::VideoInboxPlayRequest,
) -> Result<video::VideoPlayDto, CommandError> {
    video::check_version(req.v)?;
    let fp = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let encryption = state.encryption()?;
    video::inbox_play_at(
        state.keys_dir(),
        &fp,
        encryption.x25519_private_hex(),
        encryption.pq_seed_hex(),
        req,
    )
}

#[tauri::command]
fn social_video_delete(
    state: tauri::State<'_, SferaState>,
    req: video::VideoDeleteRequest,
) -> Result<video::VideoDeleteDto, CommandError> {
    let video_id = req.video_id.clone();
    let replica = video_store::load_replica(state.keys_dir(), &video_id).ok().flatten();
    let dto = video::delete_at(state.keys_dir(), req)?;
    // Удаление видео отзывает разрешения реплик у связанных контактов.
    if let Some(doc) = replica.filter(|d| d.active) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
        if let Ok(revoke) = video_replica::sign_replica(&seed, &video_id, &[], now, false) {
            let linked = state.call(|app| Ok(app.link_contacts().to_vec()))?;
            let sender = state.encryption()?.sender_material();
            for fp in &doc.allowed {
                if fp == "sfera-storage" {
                    continue;
                }
                let Some(lc) = linked.iter().find(|lc| lc.fp.as_str() == fp.as_str()) else {
                    continue;
                };
                let mut material = social_delivery::RecipientKeyMaterial::from_linked(lc);
                if let Ok(delivery_fp) =
                    social_model::Fingerprint::from_public_key_hex(&lc.x25519_pub)
                {
                    material.fp = delivery_fp;
                    let address = lc.address.trim().to_string();
                    if material.can_seal() && !address.is_empty() {
                        if let Ok(plaintext) = serde_json::to_string(&revoke) {
                            if let Ok(envelope) =
                                social_delivery::seal_payload(&plaintext, &sender, &material)
                            {
                                if let Ok(wire) = serde_json::to_string(&envelope) {
                                    let delivery_id =
                                        format!("video-replica-revoke:{}:{}", video_id, fp);
                                    let _ = state.call(|app| {
                                        app.enqueue_envelope(delivery_id, address, wire, now)?;
                                        Ok(())
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(dto)
}

#[tauri::command]
fn social_video_catalog(
    state: tauri::State<'_, SferaState>,
    req: video::VideoCatalogRequest,
) -> Result<video::VideoCatalogDto, CommandError> {
    video::catalog_at(state.keys_dir(), req)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoOrderDto {
    pub v: u8,
    pub order_id: String,
    pub video_id: String,
    pub days: u32,
    pub status: String,
    pub amount_kopecks: Option<u64>,
    /// `buyer` или `seller` — кем является это устройство в заказе.
    pub role: String,
    pub ts: u64,
}

#[tauri::command]
fn social_video_orders(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<VideoOrderDto>, CommandError> {
    let own = state.call(|app| Ok(app.identity().fingerprint().clone()))?;
    state.call(|app| {
        let mut ids = std::collections::BTreeSet::new();
        for event in app.orders().snapshot() {
            ids.insert(event.event.order_id.clone());
        }
        let mut out = Vec::new();
        for id in ids {
            let history = app.orders().history(&id);
            let Some((video_id, days)) = history
                .iter()
                .flat_map(|event| event.event.items.clone())
                .find_map(|item| social_app::parse_video_sku(&item.sku))
            else {
                continue;
            };
            let Some(latest) = app.orders().latest(&id) else { continue; };
            let Some((client, seller)) = app.order_roles(&id) else { continue; };
            let role = if client.same(&own) {
                "buyer"
            } else if seller.as_ref().map(|s| s.same(&own)).unwrap_or(false) {
                "seller"
            } else {
                continue;
            };
            out.push(VideoOrderDto {
                v: API_VERSION,
                order_id: id,
                video_id,
                days,
                status: format!("{:?}", latest.event.status),
                amount_kopecks: latest.event.amount_kopecks,
                role: role.to_string(),
                ts: latest.event.ts,
            });
        }
        out.sort_by_key(|o| std::cmp::Reverse(o.ts));
        Ok(out)
    })
}

#[tauri::command]
fn social_video_order_invoice(
    state: tauri::State<'_, SferaState>,
    order_id: String,
    now: u64,
) -> Result<OrderEventDto, CommandError> {
    video_invoice_order_impl(&state, &order_id, now)
}

fn video_invoice_order_impl(
    state: &SferaState,
    order_id: &str,
    now: u64,
) -> Result<OrderEventDto, CommandError> {
    let order_id = order_id.to_string();
    let info = state.call(|app| {
        let history = app.orders().history(&order_id);
        let sku = history
            .iter()
            .flat_map(|event| event.event.items.clone())
            .find_map(|item| social_app::parse_video_sku(&item.sku));
        let latest = app.orders().latest(&order_id).map(|e| e.event.status);
        let roles = app.order_roles(&order_id);
        Ok((sku, latest, roles))
    })?;
    let (sku, latest, roles) = info;
    let (video_id, days) = sku.ok_or_else(|| CommandError::input("order has no video sku"))?;
    let status = latest.ok_or_else(|| CommandError::input("unknown order"))?;
    if status != social_orders::OrderStatus::Requested
        && status != social_orders::OrderStatus::Accepted
    {
        return Err(CommandError::input("order is not awaiting an invoice"));
    }
    let own = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let (_, seller) = roles.ok_or_else(|| CommandError::input("order has no roles"))?;
    if seller.as_ref().map(|fp| fp.as_str()) != Some(own.as_str()) {
        return Err(CommandError::input("only the video owner can invoice this order"));
    }
    let record = video::load_issuable(state.keys_dir(), &video_id)?;
    if record.policy.owner_fp != own {
        return Err(CommandError::input("only the video owner can invoice this order"));
    }
    let sku_doc = video::sku_for_order_days(state.keys_dir(), &video_id, days)?;
    state.mutate(|app| {
        if status == social_orders::OrderStatus::Requested {
            app.accept_order(order_id.clone(), now, vec![], None)
                .map_err(CommandError::from)?;
        }
        let signed = app
            .invoice_order(
                order_id.clone(),
                now,
                sku_doc.price_kopecks,
                vec![social_orders::OrderItem {
                    sku: format!("video:{video_id}:{days}"),
                    quantity: 1,
                }],
            )
            .map_err(CommandError::from)?;
        order_dto(app, &signed)
    })
}

#[tauri::command]
fn social_video_order_from_offer(
    state: tauri::State<'_, SferaState>,
    req: video::VideoOfferOrderRequest,
) -> Result<OrderEventDto, CommandError> {
    video::check_version(req.v)?;
    let parsed = video::parse_offer_link(&req.link)?;
    let dto = OrderRequestDto {
        v: API_VERSION,
        ts: req.now,
        items: vec![social_orders::OrderItem { sku: parsed.sku, quantity: 1 }],
        slot: None,
        note: Some(format!("video offer {}", parsed.video_id)),
        to: Some(parsed.owner_fp),
    };
    let event = state.mutate(|app| create_order_from_dto(app, dto))?;
    let order_id = event.order_id.clone();
    // Заказ по ссылке сразу уходит продавцу, если он в контактах; ошибка
    // доставки не отменяет созданный заказ — его можно отправить из экрана заказов.
    let _ = state.call(|app| {
        let _ = app.deliver_order(&order_id, req.now)?;
        Ok(())
    });
    Ok(event)
}

fn send_replica_offer(
    state: &SferaState,
    video_id: &str,
    now: u64,
) -> Result<usize, CommandError> {
    let Some(offer) = video::build_replica_offer_at(state.keys_dir(), video_id)? else {
        return Ok(0);
    };
    let plaintext = serde_json::to_string(&offer)
        .map_err(|e| CommandError::backend(format!("replica json: {e}")))?;
    let linked = state.call(|app| Ok(app.link_contacts().to_vec()))?;
    let sender = state.encryption()?.sender_material();
    let mut delivered = 0usize;
    for fp in &offer.permission.allowed {
        if fp == "sfera-storage" {
            continue;
        }
        let Some(lc) = linked.iter().find(|lc| lc.fp.as_str() == fp) else {
            continue;
        };
        let mut material = social_delivery::RecipientKeyMaterial::from_linked(lc);
        if let Ok(delivery_fp) = social_model::Fingerprint::from_public_key_hex(&lc.x25519_pub) {
            material.fp = delivery_fp;
            let address = lc.address.trim().to_string();
            if material.can_seal() && !address.is_empty() {
                let envelope = social_delivery::seal_payload(&plaintext, &sender, &material)
                    .map_err(|e| CommandError::input(e.to_string()))?;
                let wire = serde_json::to_string(&envelope)
                    .map_err(|e| CommandError::backend(format!("replica envelope: {e}")))?;
                let delivery_id = format!("video-replica:{}:{}", video_id, fp);
                if state
                    .call(|app| {
                        app.enqueue_envelope(delivery_id, address, wire, now)?;
                        Ok(())
                    })
                    .is_ok()
                {
                    delivered += 1;
                }
            }
        }
    }
    Ok(delivered)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoReplicaRefreshDto {
    pub v: u8,
    pub video_id: String,
    pub delivered: usize,
    pub locators: usize,
}

#[tauri::command]
fn social_video_replica_set(
    state: tauri::State<'_, SferaState>,
    req: video::VideoReplicaSetRequest,
) -> Result<video::VideoReplicaDto, CommandError> {
    video::check_version(req.v)?;
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let own = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let video_id = req.video_id.clone();
    let now = req.now;
    let old_allowed = video_store::load_replica(state.keys_dir(), &video_id)
        .ok()
        .flatten()
        .map(|d| d.allowed)
        .unwrap_or_default();
    let dto = video::set_replica_at(state.keys_dir(), &seed, &own, req)?;
    if dto.active {
        let _ = send_replica_offer(&state, &video_id, now)?;
    }
    let removed: Vec<String> = old_allowed
        .into_iter()
        .filter(|fp| fp != "sfera-storage" && !dto.allowed.contains(fp))
        .collect();
    if !removed.is_empty() {
        if let Ok(revoke) = video_replica::sign_replica(&seed, &video_id, &[], now, false) {
            let linked = state.call(|app| Ok(app.link_contacts().to_vec()))?;
            let sender = state.encryption()?.sender_material();
            for fp in removed {
                let Some(lc) = linked.iter().find(|lc| lc.fp.as_str() == fp) else {
                    continue;
                };
                let mut material = social_delivery::RecipientKeyMaterial::from_linked(lc);
                if let Ok(delivery_fp) =
                    social_model::Fingerprint::from_public_key_hex(&lc.x25519_pub)
                {
                    material.fp = delivery_fp;
                    let address = lc.address.trim().to_string();
                    if material.can_seal() && !address.is_empty() {
                        if let Ok(plaintext) = serde_json::to_string(&revoke) {
                            if let Ok(envelope) =
                                social_delivery::seal_payload(&plaintext, &sender, &material)
                            {
                                if let Ok(wire) = serde_json::to_string(&envelope) {
                                    let delivery_id = format!("video-replica-revoke:{}:{}", video_id, fp);
                                    let _ = state.call(|app| {
                                        app.enqueue_envelope(delivery_id, address, wire, now)?;
                                        Ok(())
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    Ok(dto)
}

#[tauri::command]
fn social_video_replica_refresh(
    state: tauri::State<'_, SferaState>,
    video_id: String,
    now: u64,
) -> Result<VideoReplicaRefreshDto, CommandError> {
    let delivered = send_replica_offer(&state, &video_id, now)?;
    let locators = video_store::locators_for(state.keys_dir(), &video_id)
        .map(|v| v.len())
        .unwrap_or(0);
    Ok(VideoReplicaRefreshDto {
        v: API_VERSION,
        video_id,
        delivered,
        locators,
    })
}

#[tauri::command]
async fn social_video_replica_fetch(
    state: tauri::State<'_, SferaState>,
    video_id: String,
) -> Result<video::VideoReplicaFetchDto, CommandError> {
    let keys_dir = state.keys_dir().to_path_buf();
    video::replica_fetch_at(&keys_dir, &video_id).await
}

#[tauri::command]
fn social_video_replica_offers(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<video::VideoReplicaOfferDto>, CommandError> {
    video::replica_offers_at(state.keys_dir())
}

#[tauri::command]
fn social_video_replica_get(
    state: tauri::State<'_, SferaState>,
    video_id: String,
) -> Result<Option<video::VideoReplicaDto>, CommandError> {
    video::get_replica_at(state.keys_dir(), &video_id)
}

#[tauri::command]
fn social_video_offers(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<video::VideoOfferDto>, CommandError> {
    video::offers_at(state.keys_dir())
}

#[tauri::command]
fn social_video_grant_for_order(
    state: tauri::State<'_, SferaState>,
    order_id: String,
    now: u64,
) -> Result<video::VideoOrderGrantDto, CommandError> {
    video_grant_for_order_impl(&state, &order_id, now)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoAutoGrantReport {
    pub v: u8,
    pub invoiced: usize,
    pub granted: usize,
    pub revoked: usize,
    pub already: usize,
    pub failed: usize,
}

/// Фоновая обработка video-заказов: новые заявки принимаются и получают счёт
/// по SKU, оплаченные — адресный грант. Ручное действие не нужно; ошибка
/// одного заказа не останавливает остальные.
#[tauri::command]
fn social_video_grant_paid_orders(
    state: tauri::State<'_, SferaState>,
    now: u64,
) -> Result<VideoAutoGrantReport, CommandError> {
    auto_grant_video_orders(&state, now)
}

/// Фоновый вход обработки video-заказов (тот же путь, что у команды).
pub fn auto_grant_video_orders(
    state: &SferaState,
    now: u64,
) -> Result<VideoAutoGrantReport, CommandError> {
    let own = state.call(|app| Ok(app.identity().fingerprint().clone()))?;
    let orders = state.call(|app| {
        let mut ids = std::collections::BTreeSet::new();
        for event in app.orders().snapshot() {
            ids.insert(event.event.order_id.clone());
        }
        let mut out = Vec::new();
        for id in ids {
            let history = app.orders().history(&id);
            if !history
                .iter()
                .flat_map(|event| event.event.items.clone())
                .any(|item| social_app::parse_video_sku(&item.sku).is_some())
            {
                continue;
            }
            let latest = app.orders().latest(&id).map(|e| e.event.status);
            let seller_own = app
                .order_roles(&id)
                .and_then(|(_, seller)| seller)
                .map(|seller| seller.same(&own))
                .unwrap_or(false);
            out.push((id, latest, seller_own));
        }
        Ok(out)
    })?;
    let mut report = VideoAutoGrantReport {
        v: API_VERSION,
        invoiced: 0,
        granted: 0,
        revoked: 0,
        already: 0,
        failed: 0,
    };
    for (order_id, status, seller_own) in orders {
        if !seller_own {
            continue;
        }
        if matches!(
            status,
            Some(social_orders::OrderStatus::Requested | social_orders::OrderStatus::Accepted)
        ) {
            match video_invoice_order_impl(state, &order_id, now) {
                Ok(_) => report.invoiced += 1,
                Err(_) => report.failed += 1,
            }
            continue;
        }
        let refunded = state.call(|app| Ok(app.refunded_kopecks(&order_id) > 0))?;
        if refunded {
            let n = video_store::revoke_subject(state.keys_dir(), &order_id)
                .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
            report.revoked += n;
            continue;
        }
        let purchase = state.call(|app| Ok(app.video_purchase(&order_id)))?;
        let Some(purchase) = purchase else {
            continue;
        };
        let exists = video::load_issuable(state.keys_dir(), &purchase.video_id)
            .map(|record| {
                record.grants.iter().any(|g| {
                    g.grant.subject_kind == video_grant::GrantSubjectKind::Entitlement
                        && g.grant.subject == order_id
                })
            })
            .unwrap_or(false);
        if exists {
            report.already += 1;
            continue;
        }
        match video_grant_for_order_impl(state, &order_id, now) {
            Ok(_) => report.granted += 1,
            Err(_) => report.failed += 1,
        }
    }
    Ok(report)
}

fn video_grant_for_order_impl(
    state: &SferaState,
    order_id: &str,
    now: u64,
) -> Result<video::VideoOrderGrantDto, CommandError> {
    let purchase = state
        .call(|app| Ok(app.video_purchase(order_id)))?
        .ok_or_else(|| {
            CommandError::input(
                "order is not a paid video purchase (needs Paid + accepted receipt + video sku)",
            )
        })?;
    let own = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let record = video::load_issuable(state.keys_dir(), &purchase.video_id)?;
    if record.policy.owner_fp != own {
        return Err(CommandError::input("only the video owner can grant access"));
    }
    let _sku = video::sku_for_purchase(state.keys_dir(), &purchase)?;
    if let Some(existing) = video_store::grant_by_subject(state.keys_dir(), &purchase.video_id, order_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?
    {
        return Ok(video::VideoOrderGrantDto {
            v: API_VERSION,
            order_id: order_id.to_string(),
            video_id: purchase.video_id,
            recipient_fp: purchase.buyer.as_str().to_string(),
            grant_id: existing.grant.grant_id,
            delivery: "already".into(),
            delivery_id: String::new(),
        });
    }
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let linked = state.call(|app| Ok(app.link_contacts().to_vec()))?;
    let sender = state.encryption()?.sender_material();
    let grant = video::issue_paid_grant_for(
        state.keys_dir(),
        &seed,
        &own,
        &linked,
        &sender,
        &record,
        purchase.buyer.as_str(),
        order_id,
        now,
        if purchase.days == 0 {
            None
        } else {
            Some(now.saturating_add(u64::from(purchase.days) * 86_400))
        },
    )?;
    // Пакет собирается из АКТУАЛЬНОЙ записи: `record` выше загружена до выдачи
    // и нового гранта в ней нет — prepare_grant_delivery_to отвечал «video grant
    // not found», и авто-выдача считала заказ failed (грант при этом оставался).
    let record = video::load_issuable(state.keys_dir(), &purchase.video_id)?;
    let (delivery_id, address, wire) = video::prepare_grant_delivery_to(
        state.keys_dir(),
        &record,
        &grant.grant.grant_id,
        Some(purchase.buyer.as_str()),
        &sender,
        &linked,
        None,
    )?;
    let delivery_for_outbox = delivery_id.clone();
    state.call(|app| {
        app.enqueue_envelope(delivery_for_outbox, address, wire, now)?;
        Ok(())
    })?;
    Ok(video::VideoOrderGrantDto {
        v: API_VERSION,
        order_id: order_id.to_string(),
        video_id: purchase.video_id,
        recipient_fp: purchase.buyer.as_str().to_string(),
        grant_id: grant.grant.grant_id,
        delivery: "queued".into(),
        delivery_id,
    })
}

#[tauri::command]
fn social_video_sku_set(
    state: tauri::State<'_, SferaState>,
    req: video::VideoSkuSetRequest,
) -> Result<video::VideoSkuDto, CommandError> {
    video::check_version(req.v)?;
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let owner = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    video::set_sku_at(state.keys_dir(), &seed, &owner, req)
}

#[tauri::command]
fn social_video_sku_clear(
    state: tauri::State<'_, SferaState>,
    video_id: String,
) -> Result<bool, CommandError> {
    let own = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    video::clear_sku_at(state.keys_dir(), &own, &video_id)
}

#[tauri::command]
fn social_video_sku_get(
    state: tauri::State<'_, SferaState>,
    req: video::VideoSkuGetRequest,
) -> Result<Option<video::VideoSkuDto>, CommandError> {
    video::get_sku_at(state.keys_dir(), req)
}

#[tauri::command]
fn social_video_issue_entitlement(
    state: tauri::State<'_, SferaState>,
    req: video::VideoIssueEntitlementRequest,
) -> Result<video::VideoGrantDto, CommandError> {
    video::check_version(req.v)?;
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let owner = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let linked = state.call(|app| Ok(app.link_contacts().to_vec()))?;
    let sender = state.encryption()?.sender_material();
    video::issue_entitlement_grant_at(
        state.keys_dir(),
        &seed,
        &owner,
        &linked,
        &sender,
        req,
    )
}

#[tauri::command]
fn social_video_storage_get(
    state: tauri::State<'_, SferaState>,
    req: serde_json::Value,
) -> Result<video::VideoStorageDto, CommandError> {
    let v = req.get("v").and_then(|x| x.as_u64()).unwrap_or(0) as u8;
    video::storage_get_at(state.keys_dir(), v)
}

#[tauri::command]
fn social_video_storage_set(
    state: tauri::State<'_, SferaState>,
    req: video::VideoStorageSetRequest,
) -> Result<video::VideoStorageDto, CommandError> {
    // Pro-пресет «relay»: токен подписки берём из активной лицензии, если
    // пользователь не ввёл секрет вручную (сам токен он не видит).
    let token = state.call(|app| Ok(app.license().map(|l| l.token.clone())))?;
    video::storage_set_with_license_at(state.keys_dir(), req, token.as_deref())
}

#[tauri::command]
fn social_video_position_get(
    state: tauri::State<'_, SferaState>,
    req: video::VideoPositionRequest,
) -> Result<video::VideoPositionDto, CommandError> {
    video::position_get_at(state.keys_dir(), req)
}

#[tauri::command]
fn social_video_position_set(
    state: tauri::State<'_, SferaState>,
    req: video::VideoPositionSetRequest,
) -> Result<video::VideoPositionDto, CommandError> {
    video::position_set_at(state.keys_dir(), req)
}

#[tauri::command]
fn social_video_view_complete(
    state: tauri::State<'_, SferaState>,
    req: video::VideoCompletionRequest,
) -> Result<video::VideoCompletionDto, CommandError> {
    video::view_complete_at(state.keys_dir(), req)
}

#[tauri::command]
fn social_video_stats(
    state: tauri::State<'_, SferaState>,
    req: video::VideoStatsRequest,
) -> Result<video::VideoStatsDto, CommandError> {
    video::stats_at(state.keys_dir(), req)
}

#[tauri::command]
fn social_video_revoke_grant(
    state: tauri::State<'_, SferaState>,
    req: video::VideoRevokeGrantRequest,
) -> Result<video::VideoRevokeGrantDto, CommandError> {
    video::revoke_grant_at(state.keys_dir(), req)
}

#[tauri::command]
fn social_video_grants(
    state: tauri::State<'_, SferaState>,
    req: video::VideoGrantsRequest,
) -> Result<Vec<video::VideoGrantInfoDto>, CommandError> {
    video::grants_at(state.keys_dir(), req)
}

#[tauri::command]
fn social_video_list(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<video::VideoOwnerItemDto>, CommandError> {
    video::list_owner_at(state.keys_dir())
}

#[tauri::command]
fn social_video_play(
    state: tauri::State<'_, SferaState>,
    req: video::VideoPlayRequest,
) -> Result<video::VideoPlayDto, CommandError> {
    video::play_at(state.keys_dir(), req)
}

#[tauri::command]
fn social_video_send_grant(
    state: tauri::State<'_, SferaState>,
    req: video::VideoSendGrantRequest,
) -> Result<video::VideoSendGrantDto, CommandError> {
    video::check_version(req.v)?;
    let record = video::load_issuable(state.keys_dir(), &req.video_id)?;
    let sender = state.encryption()?.sender_material();
    let linked = state.call(|app| Ok(app.link_contacts().to_vec()))?;
    let (delivery_id, address, wire) = video::prepare_grant_delivery(
        state.keys_dir(),
        &record,
        &req.grant_id,
        &sender,
        &linked,
        req.address.as_deref(),
    )?;
    let delivery_id_for_outbox = delivery_id.clone();
    state.call(|app| {
        app.enqueue_envelope(delivery_id_for_outbox, address, wire, req.now)?;
        Ok(())
    })?;
    Ok(video::VideoSendGrantDto {
        v: API_VERSION,
        video_id: req.video_id,
        grant_id: req.grant_id,
        delivery: "queued".into(),
        delivery_id,
    })
}

#[tauri::command]
fn social_video_inbox(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<video_inbox::VideoInboxItem>, CommandError> {
    video::inbox_at(state.keys_dir())
}

#[tauri::command]
fn social_video_revoke_order(
    state: tauri::State<'_, SferaState>,
    order_id: String,
) -> Result<video::VideoRevokeOrderDto, CommandError> {
    video::revoke_order_at(state.keys_dir(), &order_id)
}

#[tauri::command]
fn social_video_backup_export(
    state: tauri::State<'_, SferaState>,
    now: u64,
) -> Result<String, CommandError> {
    video_store::export_metadata(state.keys_dir(), now)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))
}

#[tauri::command]
fn social_video_backup_import(
    state: tauri::State<'_, SferaState>,
    json: String,
) -> Result<video_store::BackupImportReport, CommandError> {
    video_store::import_metadata(state.keys_dir(), &json)
        .map_err(|e| CommandError::input(format!("video backup: {e}")))
}

#[tauri::command]
fn social_video_blocked_videos(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<String>, CommandError> {
    let list = video_store::load_blocklist(state.keys_dir())
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(list.videos.into_iter().collect())
}

#[tauri::command]
fn social_video_block_video(
    state: tauri::State<'_, SferaState>,
    video_id: String,
) -> Result<Vec<String>, CommandError> {
    if video_id.trim().is_empty() {
        return Err(CommandError::input("video id is empty"));
    }
    let list = video_store::block_video(state.keys_dir(), &video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(list.videos.into_iter().collect())
}

#[tauri::command]
fn social_video_unblock_video(
    state: tauri::State<'_, SferaState>,
    video_id: String,
) -> Result<Vec<String>, CommandError> {
    let list = video_store::unblock_video(state.keys_dir(), &video_id)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(list.videos.into_iter().collect())
}

#[tauri::command]
fn social_video_report(
    state: tauri::State<'_, SferaState>,
    req: video::VideoReportRequest,
) -> Result<video_moderation::VideoReportV1, CommandError> {
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let own = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let report = video::report_at(state.keys_dir(), &seed, &own, req)?;
    // Если владелец в связанных контактах — жалоба уходит шифрованным конвертом
    // (тот же inbox, что пакеты доступа и заказы); иначе остаётся JSON для передачи.
    let linked = state.call(|app| Ok(app.link_contacts().to_vec()))?;
    if let Some(lc) = linked.iter().find(|lc| lc.fp.as_str() == report.owner_fp) {
        let mut material = social_delivery::RecipientKeyMaterial::from_linked(lc);
        if let Ok(delivery_fp) = social_model::Fingerprint::from_public_key_hex(&lc.x25519_pub) {
            material.fp = delivery_fp;
            let address = lc.address.trim().to_string();
            if material.can_seal() && !address.is_empty() {
                let plaintext = serde_json::to_string(&report)
                    .map_err(|e| CommandError::backend(format!("video report json: {e}")))?;
                let envelope = social_delivery::seal_payload(
                    &plaintext,
                    &state.encryption()?.sender_material(),
                    &material,
                )
                .map_err(|e| CommandError::input(e.to_string()))?;
                let wire = serde_json::to_string(&envelope)
                    .map_err(|e| CommandError::backend(format!("video report envelope: {e}")))?;
                let delivery_id = format!("video-report:{}", &report.sig[..32.min(report.sig.len())]);
                state.call(|app| {
                    app.enqueue_envelope(delivery_id, address, wire, report.created_at)?;
                    Ok(())
                })?;
            }
        }
    }
    Ok(report)
}

#[tauri::command]
fn social_video_report_import(
    state: tauri::State<'_, SferaState>,
    json: String,
) -> Result<Vec<video_moderation::VideoReportV1>, CommandError> {
    let report: video_moderation::VideoReportV1 =
        serde_json::from_str(&json).map_err(|e| CommandError::input(format!("report json: {e}")))?;
    let own = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    video::import_report_at(state.keys_dir(), &own, report)
}

#[tauri::command]
fn social_video_report_moderate(
    state: tauri::State<'_, SferaState>,
    sig: String,
    action: String,
) -> Result<video::VideoModerationResult, CommandError> {
    let own = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    video::moderate_report_at(state.keys_dir(), &own, &sig, &action)
}

#[tauri::command]
fn social_video_reports(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<video_moderation::VideoReportV1>, CommandError> {
    video::reports_at(state.keys_dir())
}

#[tauri::command]
fn social_video_blocked_authors(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<String>, CommandError> {
    let list = video_store::load_blocklist(state.keys_dir())
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(list.authors.into_iter().collect())
}

#[tauri::command]
fn social_video_block_author(
    state: tauri::State<'_, SferaState>,
    fp: String,
) -> Result<Vec<String>, CommandError> {
    if fp.trim().is_empty() {
        return Err(CommandError::input("author fingerprint is empty"));
    }
    let list = video_store::block_author(state.keys_dir(), &fp)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(list.authors.into_iter().collect())
}

#[tauri::command]
fn social_video_unblock_author(
    state: tauri::State<'_, SferaState>,
    fp: String,
) -> Result<Vec<String>, CommandError> {
    let list = video_store::unblock_author(state.keys_dir(), &fp)
        .map_err(|e| CommandError::backend(format!("video store: {e}")))?;
    Ok(list.authors.into_iter().collect())
}

#[tauri::command]
fn social_video_resolve(
    req: video::VideoResolveRequest,
) -> Result<video::ResolvedVideoBlobDto, CommandError> {
    video::resolve(req)
}

#[tauri::command]
fn social_video_manifest_id(
    req: video::VideoManifestIdRequest,
) -> Result<video::VideoManifestIdDto, CommandError> {
    video::manifest_id_checked(req)
}

#[tauri::command]
fn social_video_policy_evaluate(
    req: video::VideoPolicyRequest,
) -> Result<video::VideoPolicyAccessDto, CommandError> {
    video::policy_evaluate(req)
}


// ───────────────────── Эфиры: video-live (L4, video-streaming.md) ─────────────────────

#[tauri::command]
fn social_video_live_start(
    state: tauri::State<'_, SferaState>,
    req: video_live::VideoLiveStartRequest,
) -> Result<video_live::VideoLiveStartDto, CommandError> {
    check(req.v)?;
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let fp = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let pro = state.call(|app| Ok(app.license_active(req.now / 1000)))?;
    video_live::start_with_plan_at(state.keys_dir(), &seed, &fp, pro, req)
}

#[tauri::command]
fn social_video_live_stop(
    state: tauri::State<'_, SferaState>,
    req: video_live::VideoLiveStopRequest,
) -> Result<video_live::VideoLiveStopDto, CommandError> {
    check(req.v)?;
    let fp = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    video_live::stop_at(state.keys_dir(), &fp, req)
}

#[tauri::command]
fn social_video_live_state(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<video_live::VideoLiveStateDto>, CommandError> {
    let fp = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    video_live::state_at(state.keys_dir(), &fp)
}

#[tauri::command]
fn social_video_live_manifest(
    state: tauri::State<'_, SferaState>,
    live_id: String,
) -> Result<video_live::SignedLiveManifest, CommandError> {
    video_live::manifest_at(state.keys_dir(), &live_id)
}

#[tauri::command]
fn social_video_live_grant(
    state: tauri::State<'_, SferaState>,
    req: video_live::VideoLiveGrantRequest,
) -> Result<video_live::VideoLiveGrantDto, CommandError> {
    check(req.v)?;
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let fp = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    video_live::grant_at(state.keys_dir(), &seed, &fp, req)
}

#[tauri::command]
fn social_video_live_join(
    state: tauri::State<'_, SferaState>,
    req: video_live::VideoLiveJoinRequest,
) -> Result<video_live::VideoLiveJoinedDto, CommandError> {
    check(req.v)?;
    let fp = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let contacts = state.call(|app| Ok(app.contacts().clone()))?;
    let me = Fingerprint::from_str(&fp);
    let is_contact = contacts.contacts().any(|c| c.fp.same(&me));
    // Подписка на платный канал из политики эфира (Subscribers).
    let mut subscribed_channels = Vec::new();
    if let Some(ch) = req.manifest.manifest.policy.subscribers_channel.clone() {
        if let Ok(book) = load_paid_book(&state) {
            if let Some(channel) = book.get(&ch) {
                if channel.subscribers().any(|f| f == fp.as_str()) {
                    subscribed_channels.push(ch);
                }
            }
        }
    }
    let enc = state.encryption()?;
    let keys = (
        enc.x25519_private_hex().to_string(),
        enc.pq_seed_hex().to_string(),
    );
    let flags = video_live::ViewerFlags {
        is_contact,
        subscribed_channels,
        has_entitlement: false,
    };
    video_live::join_with_keys(
        state.keys_dir(),
        &fp,
        &flags,
        Some((keys.0.as_str(), keys.1.as_str())),
        req,
    )
}

#[tauri::command]
fn social_video_live_list(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<video_live::VideoLiveJoinedDto>, CommandError> {
    video_live::list_at(state.keys_dir())
}

#[tauri::command]
fn social_video_live_block(
    state: tauri::State<'_, SferaState>,
    req: video_live::VideoLiveBlockRequest,
) -> Result<video_live::VideoLiveBlockDto, CommandError> {
    check(req.v)?;
    video_live::block_at(state.keys_dir(), req)
}

#[tauri::command]
async fn social_video_live_watch(
    state: tauri::State<'_, SferaState>,
    req: video_live::VideoLiveWatchRequest,
) -> Result<video_live::VideoLiveWatchDto, CommandError> {
    check(req.v)?;
    let keys_dir = state.keys_dir().to_path_buf();
    let relay_url = live_relay_url_for(&state, &req.live_id, &req.relay_url)?;
    let token = live_relay_token(&state)?;
    video_live::watch_at(&keys_dir, &relay_url, &token, req).await
}

fn live_relay_token(state: &SferaState) -> Result<String, CommandError> {
    let from_license = state.call(|app| Ok(app.license().map(|l| l.token.clone())))?;
    if let Some(t) = from_license.filter(|t| !t.trim().is_empty()) {
        return Ok(t);
    }
    // Запасной путь: read-токен релея, введённый для Pro-пресета видеохранения.
    match video_storage::load_secret() {
        Ok(Some(s)) if !s.trim().is_empty() => Ok(s.trim().to_string()),
        _ => Err(CommandError::new(
            "license",
            "relay read token is required for live",
        )),
    }
}

fn live_relay_url_for(
    state: &SferaState,
    live_id: &str,
    requested: &str,
) -> Result<String, CommandError> {
    let req = requested.trim();
    if !req.is_empty() {
        return Ok(req.to_string());
    }
    if let Some(u) = video_live::stored_relay_url(state.keys_dir(), live_id)? {
        if !u.trim().is_empty() {
            return Ok(u);
        }
    }
    if let Ok(Some(cfg)) = video_storage::load_config(state.keys_dir()) {
        if cfg.preset == "relay" {
            if let Some(u) = cfg.url.filter(|u| !u.trim().is_empty()) {
                return Ok(u);
            }
        }
    }
    Ok(video_live::DEFAULT_RELAY_URL.to_string())
}

/// Адрес релея и read-токен для `sfera-live://` (лицензия или секрет
/// Pro-пресета видеохранения).
pub(crate) async fn live_relay_access(
    state: &SferaState,
    live_id: &str,
) -> Result<(String, String), CommandError> {
    let url = live_relay_url_for(state, live_id, "")?;
    let token = live_relay_token(state)?;
    Ok((url, token))
}

#[tauri::command]
fn social_video_live_grant_addressed(
    state: tauri::State<'_, SferaState>,
    req: video_live::VideoLiveAddressedGrantRequest,
) -> Result<video_live::VideoLiveGrantDto, CommandError> {
    check(req.v)?;
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let fp = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let contacts = state.call(|app| Ok(app.contacts().clone()))?;
    let linked = state.call(|app| Ok(app.link_contacts().to_vec()))?;
    let sender = state.encryption()?.sender_material();
    video_live::grant_addressed_at(
        state.keys_dir(),
        &seed,
        &fp,
        &sender,
        &contacts,
        &linked,
        req,
    )
}

#[tauri::command]
fn social_video_live_grant_audience(
    state: tauri::State<'_, SferaState>,
    req: video_live::VideoLiveAudienceRequest,
) -> Result<video_live::VideoLiveAudienceDto, CommandError> {
    check(req.v)?;
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let fp = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let contacts = state.call(|app| Ok(app.contacts().clone()))?;
    let linked = state.call(|app| Ok(app.link_contacts().to_vec()))?;
    let sender = state.encryption()?.sender_material();
    let book = load_paid_book(&state).ok();
    video_live::grant_audience_at(
        state.keys_dir(),
        &seed,
        &fp,
        &sender,
        &contacts,
        &linked,
        book.as_ref(),
        req,
    )
}

#[tauri::command]
fn social_video_live_publish(
    state: tauri::State<'_, SferaState>,
    req: video_live::VideoLivePublishRequest,
) -> Result<video_live::VideoLivePublishDto, CommandError> {
    check(req.v)?;
    let keys_dir = state.keys_dir().to_path_buf();
    let live_id = req.live_id.clone();
    let relay_url = live_relay_url_for(&state, &live_id, req.relay_url.as_deref().unwrap_or(""))?;
    let token = live_relay_token(&state)?;
    video_live::start_publish_at(&keys_dir, &live_id, &relay_url, &token, req)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveVodPublishRequest {
    pub v: u8,
    pub live_id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub visibility: Option<video_policy::VideoVisibility>,
    pub now: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VideoLiveVodPublishDto {
    pub v: u8,
    pub live_id: String,
    pub video_id: String,
    pub title: String,
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub renditions: Vec<video::VideoRenditionDto>,
    pub policy_hash: String,
}

/// L5: опубликовать локальную запись эфира в VOD существующим путём
/// `video::publish_at` (VOD-крейты не меняются). Запись берётся из своего
/// store, проверки — в `video_live::vod_recording_at`.
#[tauri::command]
async fn social_video_live_publish_to_vod(
    state: tauri::State<'_, SferaState>,
    req: VideoLiveVodPublishRequest,
) -> Result<VideoLiveVodPublishDto, CommandError> {
    check(req.v)?;
    let keys_dir = state.keys_dir().to_path_buf();
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let fp = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let visibility = req
        .visibility
        .or(Some(video_policy::VideoVisibility::Unlisted));
    let now = req.now;
    let title_override = req.title;
    let desc_override = req.description;
    let live_id = req.live_id.clone();
    tokio::task::spawn_blocking(move || {
        let rec = video_live::vod_recording_at(&keys_dir, &fp, &live_id)?;
        let vreq = video::VideoPublishRequest {
            v: req.v,
            input_path: rec.path.to_string_lossy().into_owned(),
            work_dir: None,
            title: title_override.unwrap_or(rec.title),
            description: desc_override.unwrap_or(rec.description),
            policy: None,
            visibility,
            password_required: false,
            spheres: Vec::new(),
            selected_fps: Vec::new(),
            channel_id: None,
            now,
        };
        let dto = video::publish_at(&keys_dir, &seed, &fp, vreq)?;
        Ok(VideoLiveVodPublishDto {
            v: API_VERSION,
            live_id: rec.live_id,
            video_id: dto.video_id,
            title: dto.title,
            duration_ms: dto.duration_ms,
            width: dto.width,
            height: dto.height,
            renditions: dto.renditions,
            policy_hash: dto.policy_hash,
        })
    })
    .await
    .map_err(|e| CommandError::backend(format!("video live publish task: {e}")))?
}

#[tauri::command]
fn social_video_live_report(
    state: tauri::State<'_, SferaState>,
    req: video_live::VideoLiveReportRequest,
) -> Result<video_live::LiveReportV1, CommandError> {
    check(req.v)?;
    let seed = state.call(|app| Ok(app.identity().signing_seed().to_string()))?;
    let own = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    let report = video_live::report_at(state.keys_dir(), &seed, &own, req)?;
    // Если владелец эфира в связанных контактах — жалоба уходит шифрованным
    // конвертом (тот же путь, что у VOD-жалоб); иначе остаётся подписанный JSON.
    let linked = state.call(|app| Ok(app.link_contacts().to_vec()))?;
    if let Some(lc) = linked.iter().find(|lc| lc.fp.as_str() == report.owner_fp) {
        let mut material = social_delivery::RecipientKeyMaterial::from_linked(lc);
        if let Ok(delivery_fp) = social_model::Fingerprint::from_public_key_hex(&lc.x25519_pub) {
            material.fp = delivery_fp;
            let address = lc.address.trim().to_string();
            if material.can_seal() && !address.is_empty() {
                let plaintext = serde_json::to_string(&report)
                    .map_err(|e| CommandError::backend(format!("live report json: {e}")))?;
                let envelope = social_delivery::seal_payload(
                    &plaintext,
                    &state.encryption()?.sender_material(),
                    &material,
                )
                .map_err(|e| CommandError::input(e.to_string()))?;
                let wire = serde_json::to_string(&envelope)
                    .map_err(|e| CommandError::backend(format!("live report envelope: {e}")))?;
                let delivery_id =
                    format!("live-report:{}", &report.sig[..32.min(report.sig.len())]);
                state.call(|app| {
                    app.enqueue_envelope(delivery_id, address, wire, report.created_at)?;
                    Ok(())
                })?;
            }
        }
    }
    Ok(report)
}

#[tauri::command]
fn social_video_live_report_import(
    state: tauri::State<'_, SferaState>,
    json: String,
) -> Result<Vec<video_live::LiveReportV1>, CommandError> {
    let report: video_live::LiveReportV1 =
        serde_json::from_str(&json).map_err(|e| CommandError::input(format!("report json: {e}")))?;
    let own = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    video_live::import_report_at(state.keys_dir(), &own, report)
}

#[tauri::command]
fn social_video_live_report_moderate(
    state: tauri::State<'_, SferaState>,
    sig: String,
    action: String,
) -> Result<video_live::VideoLiveModerationResult, CommandError> {
    let own = state.call(|app| Ok(app.identity().fingerprint().as_str().to_string()))?;
    video_live::moderate_report_at(state.keys_dir(), &own, &sig, &action)
}

#[tauri::command]
fn social_video_live_reports(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<video_live::LiveReportV1>, CommandError> {
    video_live::reports_at(state.keys_dir())
}

#[tauri::command]
fn social_video_live_replica_get(
    state: tauri::State<'_, SferaState>,
    req: video_live::VideoLiveReplicaGetRequest,
) -> Result<video_live::VideoLiveReplicaBlobDto, CommandError> {
    video_live::replica_get_at(state.keys_dir(), req)
}

#[tauri::command]
fn social_video_live_replica_put(
    state: tauri::State<'_, SferaState>,
    req: video_live::VideoLiveReplicaPutRequest,
) -> Result<video_live::VideoLiveReplicaPutDto, CommandError> {
    video_live::replica_put_at(state.keys_dir(), req)
}

#[tauri::command]
async fn social_video_live_bridge_start(
    state: tauri::State<'_, SferaState>,
    req: video_live::VideoLiveBridgeStartRequest,
) -> Result<video_live::VideoLiveBridgeDto, CommandError> {
    let keys_dir = state.keys_dir().to_path_buf();
    video_live::bridge_start_at(&keys_dir, req).await
}

#[tauri::command]
fn social_video_live_bridge_stop() -> Result<bool, CommandError> {
    Ok(video_live::bridge_stop_at())
}

#[tauri::command]
fn social_video_live_bridge_status() -> Result<Option<String>, CommandError> {
    Ok(video_live::bridge_status_at())
}

#[tauri::command]
fn social_video_live_peer_add(
    state: tauri::State<'_, SferaState>,
    req: video_live::VideoLivePeerRequest,
) -> Result<Vec<video_live::VideoLivePeerDto>, CommandError> {
    video_live::add_peer_at(state.keys_dir(), req)
}

#[tauri::command]
fn social_video_live_peer_list(
    state: tauri::State<'_, SferaState>,
) -> Result<Vec<video_live::VideoLivePeerDto>, CommandError> {
    video_live::list_peers_at(state.keys_dir())
}

#[tauri::command]
fn social_video_live_peer_remove(
    state: tauri::State<'_, SferaState>,
    url: String,
) -> Result<Vec<video_live::VideoLivePeerDto>, CommandError> {
    video_live::remove_peer_at(state.keys_dir(), &url)
}

#[tauri::command]
fn social_room_video_seal(
    req: room_video::RoomVideoSealRequest,
) -> Result<room_video::RoomVideoFrameDto, CommandError> {
    room_video::seal_at(req)
}

#[tauri::command]
fn social_room_video_open(
    req: room_video::RoomVideoOpenRequest,
) -> Result<room_video::RoomVideoOpenedDto, CommandError> {
    room_video::open_at(req)
}

#[tauri::command]
fn social_room_video_plan(
    req: room_video::RoomVideoPlanRequest,
) -> Result<room_video::RoomVideoPlanDto, CommandError> {
    room_video::plan_at(req)
}

/// Какие команды обслуживает этот крейт. Оболочке нужно собрать несколько
/// handler'ов в один `invoke_handler` (tauri допускает только один), поэтому
/// список имён живёт рядом с командами, а не в оболочке.
pub fn handles(command: &str) -> bool {
    matches!(
        command,
        "social_api_version"
            | "social_identity"
            | "social_publish_post"
            | "social_comment_on_post"
            | "social_receive_comment"
            | "social_react_to_post"
            | "social_receive_reaction"
            | "social_discussion"
            | "social_receive_posts"
            | "social_feed"
            | "social_contacts"
            | "social_audiences"
            | "social_mark_read"
            | "social_set_my_profile"
            | "social_publish_presence"
            | "social_receive_presence"
            | "social_presence"
            | "social_publish_presence_contacts"
            | "social_publish_story"
            | "social_stories"
            | "social_stories_all"
            | "social_publish_room"
            | "social_publish_sticker_pack"
            | "social_sticker_packs"
            | "social_issue_sticker_entitlement"
            | "social_sticker_order_create"
            | "social_receive_sticker_entitlement"
            | "social_has_sticker_entitlement"
            | "social_rooms"
            | "social_room_signal"
            | "social_room_plan_join"
            | "social_issue_room_key"
            | "social_room_audio_seal"
            | "social_room_audio_open"
            | "social_issue_room_ticket"
            | "social_account_kind"
            | "social_set_account_kind"
            | "social_public_accounts"
            | "social_receive_profile"
            | "social_profile"
            | "social_access"
            | "social_put_contact"
            | "social_set_contact_role"
            | "social_role_options"
            | "social_accept_contact_request"
            | "social_create_invite"
            | "social_build_contact_request"
            | "social_accept_signed_request"
            | "social_block_author"
            | "social_save_post"
            | "social_unsave_post"
            | "social_saved_posts"
            | "social_unblock_author"
            | "social_upload_media"
            | "social_upload_avatar"
            | "social_library_items"
            | "social_library_forget"
            | "social_library_open"
            | "social_library_open_range"
            | "social_library_stream"
            | "social_library_thumb"
            | "social_open_received_avatar"
            | "social_publish_with_media"
            | "social_create_audience"
            | "social_set_audience_members"
            | "social_audience_members"
            | "social_sync_outbox"
            | "social_sync_status"
            | "social_store_caps"
            | "social_public_channels"
            | "social_public_channel"
            | "social_create_public_channel"
            | "social_publish_public_post"
            | "social_sync_public_channel"
            | "social_set_creator_catalog"
            | "social_clear_creator_catalog"
            | "social_create_paid_channel"
            | "social_paid_channels"
            | "social_paid_channel"
            | "social_add_paid_subscriber"
            | "social_remove_paid_subscriber"
            | "social_issue_channel_entitlement"
            | "social_wrap_paid_channel_key"
            | "social_open_paid_post"
            | "social_publish_paid_post"
            | "social_paid_own_posts"
            | "social_grant_paid_access"
            | "social_import_paid_bundle"
            | "social_paid_inbox"
            | "social_open_paid_inbox_post"
            | "social_update_public_channel"
            | "social_video_resolve"
            | "social_video_manifest_id"
            | "social_video_policy_evaluate"
            | "social_video_media_url"
            | "social_video_publish"
            | "social_video_issue_public"
            | "social_video_issue_link"
            | "social_video_issue_password"
            | "social_video_issue_audience"
            | "social_video_send_grant"
            | "social_video_inbox"
            | "social_video_list"
            | "social_video_play"
            | "social_video_publish_library"
            | "social_video_grants"
            | "social_video_inbox_play"
            | "social_video_export_package"
            | "social_video_import_package"
            | "social_video_upload"
            | "social_video_revoke_grant"
            | "social_video_delete"
            | "social_video_replicate_pending"
            | "social_video_update_visibility"
            | "social_video_position_get"
            | "social_video_position_set"
            | "social_video_view_complete"
            | "social_video_stats"
            | "social_video_catalog"
            | "social_video_storage_get"
            | "social_video_storage_set"
            | "social_video_issue_entitlement"
            | "social_video_sku_set"
            | "social_video_sku_get"
            | "social_video_sku_clear"
            | "social_video_grant_for_order"
            | "social_video_grant_paid_orders"
            | "social_video_offers"
            | "social_video_order_from_offer"
            | "social_video_order_invoice"
            | "social_video_block_author"
            | "social_video_unblock_author"
            | "social_video_blocked_authors"
            | "social_video_report"
            | "social_video_report_import"
            | "social_video_reports"
            | "social_video_report_moderate"
            | "social_video_revoke_order"
            | "social_video_orders"
            | "social_video_replica_set"
            | "social_video_replica_get"
            | "social_video_replica_fetch"
            | "social_video_replica_offers"
            | "social_video_replica_refresh"
            | "social_video_block_video"
            | "social_video_unblock_video"
            | "social_video_blocked_videos"
            | "social_video_backup_export"
            | "social_video_backup_import"
            | "social_video_live_start"
            | "social_video_live_stop"
            | "social_video_live_state"
            | "social_video_live_manifest"
            | "social_video_live_grant"
            | "social_video_live_join"
            | "social_video_live_list"
            | "social_video_live_block"
            | "social_video_live_watch"
            | "social_video_live_grant_addressed"
            | "social_video_live_grant_audience"
            | "social_video_live_publish"
            | "social_video_live_publish_to_vod"
            | "social_video_live_report"
            | "social_video_live_report_import"
            | "social_video_live_report_moderate"
            | "social_video_live_reports"
            | "social_video_live_replica_get"
            | "social_video_live_replica_put"
            | "social_video_live_bridge_start"
            | "social_video_live_bridge_stop"
            | "social_video_live_bridge_status"
            | "social_video_live_peer_add"
            | "social_video_live_peer_list"
            | "social_video_live_peer_remove"
            | "social_room_video_seal"
            | "social_room_video_open"
            | "social_room_video_plan"
    )
}

/// Регистратор всех `social_*` команд для Tauri-приложения.
///
/// Команды намеренно приватные: `#[tauri::command]` на `pub fn` в tauri 2.12
/// создаёт `#[macro_export]` для `__cmd__*`, и имена сталкиваются в глобальной
/// области модуля (E0255). `generate_handler!` видит приватные команды в этом
/// же модуле, поэтому наружу отдаётся только готовый handler.
pub fn social_commands_handler<R: tauri::Runtime>(
) -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        social_api_version,
        social_identity,
        social_publish_post,
        social_comment_on_post,
        social_receive_comment,
        social_react_to_post,
        social_receive_reaction,
        social_discussion,
        social_receive_posts,
        social_feed,
        social_contacts,
        social_audiences,
        social_mark_read,
        social_set_my_profile,
        social_publish_presence,
        social_receive_presence,
        social_presence,
        social_publish_presence_contacts,
        social_publish_story,
        social_stories,
        social_stories_all,
        social_publish_room,
        social_publish_sticker_pack,
        social_sticker_packs,
        social_issue_sticker_entitlement,
        social_sticker_order_create,
        social_receive_sticker_entitlement,
        social_has_sticker_entitlement,
        social_rooms,
        social_room_signal,
        social_room_plan_join,
        social_issue_room_key,
        social_room_audio_seal,
        social_room_audio_open,
        social_issue_room_ticket,
        social_account_kind,
        social_set_account_kind,
        social_public_accounts,
        social_receive_profile,
        social_profile,
        social_access,
        social_put_contact,
        social_set_contact_role,
        social_role_options,
        social_accept_contact_request,
        social_create_invite,
        social_build_contact_request,
        social_accept_signed_request,
        social_block_author,
        social_save_post,
        social_unsave_post,
        social_saved_posts,
        social_unblock_author,
        social_upload_media,
        social_upload_avatar,
        social_library_items,
        social_library_forget,
        social_library_open,
        social_library_open_range,
        social_library_stream,
        social_library_thumb,
        social_open_received_avatar,
        social_publish_with_media,
        social_create_audience,
        social_set_audience_members,
        social_audience_members,
        social_sync_outbox,
        social_sync_status,
        social_store_caps,
        social_public_channels,
        social_public_channel,
        social_create_public_channel,
        social_update_public_channel,
        social_publish_public_post,
        social_sync_public_channel,
        social_set_creator_catalog,
        social_clear_creator_catalog,
        social_create_paid_channel,
        social_paid_channels,
        social_paid_channel,
        social_add_paid_subscriber,
        social_remove_paid_subscriber,
        social_issue_channel_entitlement,
        social_wrap_paid_channel_key,
        social_open_paid_post,
        social_publish_paid_post,
        social_paid_own_posts,
        social_grant_paid_access,
        social_grant_channel_access_for_order,
        social_import_paid_bundle,
        social_paid_inbox,
        social_open_paid_inbox_post,
        social_upload_public_media,
        social_submit_public_comment,
        social_public_comments,
        social_fetch_license,
        social_business_card,
        social_set_business_card,
        social_business_expected_txt,
        social_business_verify_domain,
        social_business_storefront,
        social_business_storefront_html,
        social_deliver_business_card,
        social_deliver_business_card_to_contacts,
        social_peer_business_cards,
        social_license_request,
        social_license_grant,
        social_license_active,
        social_license,
        social_order_create,
        social_order_accept,
        social_order_invoice,
        social_order_pay,
        social_order_attach_receipt,
        social_order_set_require_receipt,
        social_order_require_receipt,
        social_order_payment_provider,
        social_order_set_payment_provider,
        social_order_refund,
        social_order_partial_refund,
        social_order_refund_receipt,
        social_order_receipt,
        social_order_fulfill,
        social_order_cancel,
        social_order_list,
        social_order_history,
        social_channel_purchase_orders,
        social_staff_grant,
        social_staff_revoke,
        social_staff_list,
        social_staff_role,
        social_staff_seats,
        social_audit_log,
        social_delivery_reports,
        social_delivery_report,
        social_delivery_set_detailed,
        social_delivery_enabled,
        social_order_deliver,
        social_order_receive,
        social_order_auto_reply_set,
        social_order_auto_replies,
        social_video_resolve,
        social_video_manifest_id,
        social_video_policy_evaluate,
        social_video_media_url,
        social_video_publish,
        social_video_issue_public,
        social_video_issue_link,
        social_video_issue_password,
        social_video_issue_audience,
        social_video_send_grant,
        social_video_inbox,
        social_video_list,
        social_video_play,
        social_video_publish_library,
        social_video_grants,
        social_video_inbox_play,
        social_video_export_package,
        social_video_import_package,
        social_video_upload,
        social_video_revoke_grant,
        social_video_delete,
        social_video_replicate_pending,
        social_video_update_visibility,
        social_video_position_get,
        social_video_position_set,
        social_video_view_complete,
        social_video_stats,
        social_video_catalog,
        social_video_storage_get,
        social_video_storage_set,
        social_video_issue_entitlement,
        social_video_sku_set,
        social_video_sku_get,
        social_video_sku_clear,
        social_video_grant_for_order,
        social_video_grant_paid_orders,
        social_video_offers,
        social_video_order_from_offer,
        social_video_order_invoice,
        social_video_block_author,
        social_video_unblock_author,
        social_video_blocked_authors,
        social_video_report,
        social_video_report_import,
        social_video_reports,
        social_video_report_moderate,
        social_video_revoke_order,
        social_video_orders,
        social_video_replica_set,
        social_video_replica_get,
        social_video_replica_fetch,
        social_video_replica_offers,
        social_video_replica_refresh,
        social_video_block_video,
        social_video_unblock_video,
        social_video_blocked_videos,
        social_video_backup_export,
        social_video_backup_import,
        social_video_live_start,
        social_video_live_stop,
        social_video_live_state,
        social_video_live_manifest,
        social_video_live_grant,
        social_video_live_join,
        social_video_live_list,
        social_video_live_block,
        social_video_live_watch,
        social_video_live_grant_addressed,
        social_video_live_grant_audience,
        social_video_live_publish,
        social_video_live_publish_to_vod,
        social_video_live_report,
        social_video_live_report_import,
        social_video_live_report_moderate,
        social_video_live_reports,
        social_video_live_replica_get,
        social_video_live_replica_put,
        social_video_live_bridge_start,
        social_video_live_bridge_stop,
        social_video_live_bridge_status,
        social_video_live_peer_add,
        social_video_live_peer_list,
        social_video_live_peer_remove,
        social_room_video_seal,
        social_room_video_open,
        social_room_video_plan,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;
    use social_app::Identity;
    use social_library::AvatarManifest;
    use social_profile::ProfileV1;
    use social_sync::{Quota, RetryPolicy};
    use storage_local::LocalStore;

    const SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";

    fn state() -> SferaState {
        // Каталог живёт до конца теста: `TempDir` удаляет его на выходе, а
        // `LocalStore` и `keys_dir` должны указывать на существующий путь.
        // Ключи — в свой каталог, а не в общий `~/.sfera/keys`: иначе
        // параллельные тесты гоняются за один `received_profiles(.json).tmp`.
        let dir = tempfile::tempdir().unwrap().keep();
        let store = LocalStore::new(&dir).unwrap();
        let app = SferaApp::new(
            Identity::from_seed(SEED).unwrap(),
            Arc::new(store),
            RetryPolicy::default(),
            Quota::new(60, 10_000, 10, 0),
        );
        SferaState::new(app, None)
            .with_keys_dir(dir.join("keys"))
            .with_public_root(dir.join("channels"))
    }

    #[test]
    fn order_request_keeps_addressee() {
        let st = state();
        let seller = "aa:bb:cc:dd:ee:ff:00:11:****";
        let dto = st
            .mutate(|app| {
                create_order_from_dto(
                    app,
                    OrderRequestDto {
                        v: API_VERSION,
                        ts: 1_000,
                        items: vec![social_orders::OrderItem {
                            sku: "coffee-1".into(),
                            quantity: 2,
                        }],
                        slot: Some(social_orders::TimeSlot {
                            start: 2_000,
                            end: 3_600,
                        }),
                        note: Some("без сахара".into()),
                        to: Some(seller.into()),
                    },
                )
            })
            .unwrap();
        assert_eq!(dto.signed["event"]["to"], seller);
        assert_eq!(dto.signed["event"]["note"], "без сахара");
        assert_eq!(dto.note.as_deref(), Some("без сахара"));
        assert_eq!(dto.slot.map(|s| (s.start, s.end)), Some((2_000, 3_600)));
        assert_eq!(dto.counterparty.as_deref(), Some(seller));
        assert_eq!(dto.items[0].quantity, 2);
    }

    /// Счёт сверяется с каталогом на стороне ядра, а не в JS: DTO несёт и
    /// сумму по каталогу, и разницу со счётом. Иначе экран показывал «к оплате
    /// 350 ₽» и человек не знал, что в каталоге было 299 ₽.
    #[test]
    fn order_dto_carries_catalog_sum_and_invoice_gap() {
        let dir = tempfile::tempdir().unwrap();
        let store = LocalStore::new(dir.path()).unwrap();
        let app = SferaApp::new(
            Identity::from_seed(SEED).unwrap(),
            Arc::new(store),
            RetryPolicy::default(),
            Quota::new(60, 10_000, 10, 0),
        );
        let st = SferaState::new(app, None);
        let dto = st
            .mutate(|app| {
                let card = social_business::BusinessCardV1::new(
                    app.identity().author().clone(),
                    900,
                    social_business::BusinessCategory::Cafe,
                    vec![],
                    social_business::BusinessContacts {
                        phone: None,
                        email: None,
                        address: None,
                    },
                    vec![social_business::CatalogItem {
                        sku: "coffee-1".into(),
                        title: "Капучино".into(),
                        price_kopecks: 29_900,
                        in_stock: true,
                    }],
                    vec![],
                    None,
                )
                .unwrap()
                .sign(app.identity().signing_seed())
                .unwrap();
                app.set_business_card(card);
                let created = create_order_from_dto(
                    app,
                    OrderRequestDto {
                        v: API_VERSION,
                        ts: 1_000,
                        items: vec![social_orders::OrderItem {
                            sku: "coffee-1".into(),
                            quantity: 2,
                        }],
                        slot: None,
                        note: None,
                        to: None,
                    },
                )?;
                let id = created.order_id.clone();
                app.accept_order(id.clone(), 1_100, vec![], None)
                    .map_err(CommandError::from)?;
                let invoice = app
                    .invoice_order(
                        id,
                        1_200,
                        35_000,
                        vec![social_orders::OrderItem {
                            sku: "coffee-1".into(),
                            quantity: 2,
                        }],
                    )
                    .map_err(CommandError::from)?;
                order_dto(app, &invoice)
            })
            .unwrap();
        let quote = dto.quote.expect("каталог свой — сумма считается");
        assert_eq!(quote.total_kopecks, 59_800, "29 900 × 2");
        assert!(quote.complete);
        assert_eq!(quote.lines.len(), 1);
        assert_eq!(dto.invoice_difference_kopecks, Some(-24_800));
        assert_eq!(
            dto.amount_kopecks,
            Some(35_000),
            "счёт показывается как есть"
        );
        assert!(!dto.invoice_matches_catalog, "35 000 ≠ 59 800");
        assert!(
            !dto.invoice_items_changed,
            "состав в счёте тот же, что в заявке — тревоги нет"
        );
    }

    /// Счёт на другой состав виден в DTO отдельно от суммы: цифры могут сойтись
    /// с каталогом, а заказ — нет.
    #[test]
    fn order_dto_reports_changed_items() {
        let dir = tempfile::tempdir().unwrap();
        let store = LocalStore::new(dir.path()).unwrap();
        let app = SferaApp::new(
            Identity::from_seed(SEED).unwrap(),
            Arc::new(store),
            RetryPolicy::default(),
            Quota::new(60, 10_000, 10, 0),
        );
        let st = SferaState::new(app, None);
        let dto = st
            .mutate(|app| {
                let created = create_order_from_dto(
                    app,
                    OrderRequestDto {
                        v: API_VERSION,
                        ts: 1_000,
                        items: vec![social_orders::OrderItem {
                            sku: "coffee-1".into(),
                            quantity: 2,
                        }],
                        slot: None,
                        note: None,
                        to: None,
                    },
                )?;
                let id = created.order_id.clone();
                app.accept_order(id.clone(), 1_100, vec![], None)
                    .map_err(CommandError::from)?;
                let invoice = app
                    .invoice_order(
                        id,
                        1_200,
                        29_900,
                        vec![social_orders::OrderItem {
                            sku: "tea-9".into(),
                            quantity: 1,
                        }],
                    )
                    .map_err(CommandError::from)?;
                order_dto(app, &invoice)
            })
            .unwrap();
        assert!(dto.invoice_items_changed, "состав заменён — флаг стоит");
        assert_eq!(
            dto.requested_items.len(),
            1,
            "покупатель видит, что просил"
        );
        assert_eq!(dto.requested_items[0].sku, "coffee-1");
        assert_eq!(dto.requested_items[0].quantity, 2);
        assert_eq!(dto.items[0].sku, "tea-9", "в счёте — другой товар");
    }

    /// Оплата не затирает счёт: DTO отдаёт обе суммы и разницу. Раньше
    /// `amount_kopecks` брался как «последняя сумма в истории», и после оплаты
    /// в 1 ₽ продавец видел заказ на 1 ₽ вместо выставленных 299 ₽.
    #[test]
    fn order_dto_keeps_invoice_sum_after_payment() {
        let dir = tempfile::tempdir().unwrap();
        let store = LocalStore::new(dir.path()).unwrap();
        let app = SferaApp::new(
            Identity::from_seed(SEED).unwrap(),
            Arc::new(store),
            RetryPolicy::default(),
            Quota::new(60, 10_000, 10, 0),
        );
        let st = SferaState::new(app, None);
        let dto = st
            .mutate(|app| {
                let created = create_order_from_dto(
                    app,
                    OrderRequestDto {
                        v: API_VERSION,
                        ts: 1_000,
                        items: vec![social_orders::OrderItem {
                            sku: "coffee-1".into(),
                            quantity: 1,
                        }],
                        slot: None,
                        note: None,
                        to: None,
                    },
                )?;
                let id = created.order_id.clone();
                app.accept_order(id.clone(), 1_100, vec![], None)
                    .map_err(CommandError::from)?;
                app.invoice_order(
                    id.clone(),
                    1_200,
                    29_900,
                    vec![social_orders::OrderItem {
                        sku: "coffee-1".into(),
                        quantity: 1,
                    }],
                )
                .map_err(CommandError::from)?;
                let paid = app
                    .pay_order(id, 1_300, 100)
                    .map_err(CommandError::from)?;
                order_dto(app, &paid)
            })
            .unwrap();
        assert_eq!(dto.invoice_kopecks, Some(29_900), "счёт сохранился");
        assert_eq!(dto.paid_kopecks, Some(100));
        assert_eq!(dto.payment_difference_kopecks, Some(-29_800));
        assert_eq!(
            dto.amount_kopecks,
            Some(29_900),
            "сумма заказа — счёт, а не последняя оплата"
        );
    }

    /// Частичный возврат виден в DTO: сколько вернули и сколько ещё можно.
    /// Раньше возврат требовал ровного совпадения с оплатой и закрывал заказ —
    /// вернувшего часть продавца ядро просто не слушало.
    #[test]
    fn order_dto_exposes_partial_refund_remainder() {
        const PROVIDER_SEED: &str =
            "0700000000000000000000000000000000000000000000000000000000000000";
        let dir = tempfile::tempdir().unwrap();
        let store = LocalStore::new(dir.path()).unwrap();
        let app = SferaApp::new(
            Identity::from_seed(SEED).unwrap(),
            Arc::new(store),
            RetryPolicy::default(),
            Quota::new(60, 10_000, 10, 0),
        );
        let st = SferaState::new(app, None);
        let dto = st
            .mutate(|app| {
                let provider = social_app::Author::from_public_key_hex(
                    &social_model::post::public_key_hex(PROVIDER_SEED).unwrap(),
                )
                .unwrap();
                app.set_payment_provider(provider.clone());
                let created = create_order_from_dto(
                    app,
                    OrderRequestDto {
                        v: API_VERSION,
                        ts: 1_000,
                        items: vec![social_orders::OrderItem {
                            sku: "coffee-1".into(),
                            quantity: 1,
                        }],
                        slot: None,
                        note: None,
                        to: None,
                    },
                )?;
                let id = created.order_id.clone();
                app.accept_order(id.clone(), 1_100, vec![], None)
                    .map_err(CommandError::from)?;
                app.invoice_order(
                    id.clone(),
                    1_200,
                    29_900,
                    vec![social_orders::OrderItem {
                        sku: "coffee-1".into(),
                        quantity: 1,
                    }],
                )
                .map_err(CommandError::from)?;
                let paid = app
                    .pay_order(id.clone(), 1_300, 29_900)
                    .map_err(CommandError::from)?;
                let refund = social_receipt::RefundReceiptV1::new(
                    id.clone(),
                    app.identity().author().fp.as_str(),
                    "yk-ffi-partial",
                    10_000,
                    social_receipt::DEFAULT_CURRENCY,
                    1_400,
                    provider,
                )
                .unwrap()
                .sign(PROVIDER_SEED)
                .unwrap();
                app.partial_refund_order(id, refund, 1_400)
                    .map_err(CommandError::from)?;
                order_dto(app, &paid)
            })
            .unwrap();
        assert_eq!(dto.refunded_kopecks, 10_000);
        assert_eq!(dto.refundable_kopecks, Some(19_900));
        assert_eq!(
            dto.paid_kopecks,
            Some(29_900),
            "оплата остаётся прежней: возврат её не переписывает"
        );
    }

    #[test]
    fn order_dto_keeps_request_fields_after_status_moves() {
        // Каталог держим живым: `state()` создаёт временный и роняет его на
        // выходе, а этому тесту нужны записи в хранилище на каждом шаге.
        let dir = tempfile::tempdir().unwrap();
        let store = LocalStore::new(dir.path()).unwrap();
        let app = SferaApp::new(
            Identity::from_seed(SEED).unwrap(),
            Arc::new(store),
            RetryPolicy::default(),
            Quota::new(60, 10_000, 10, 0),
        );
        let st = SferaState::new(app, None);
        let dto = st
            .mutate(|app| {
                let created = create_order_from_dto(
                    app,
                    OrderRequestDto {
                        v: API_VERSION,
                        ts: 1_000,
                        items: vec![social_orders::OrderItem {
                            sku: "coffee-1".into(),
                            quantity: 2,
                        }],
                        slot: Some(social_orders::TimeSlot {
                            start: 2_000,
                            end: 3_600,
                        }),
                        note: Some("без сахара".into()),
                        to: None,
                    },
                )?;
                let id = created.order_id;
                app.accept_order(id.clone(), 1_100, vec!["vip".into()], Some("Спасибо".into()))
                    .map_err(CommandError::from)?;
                app.invoice_order(
                    id.clone(),
                    1_200,
                    9_900,
                    vec![social_orders::OrderItem {
                        sku: "coffee-1".into(),
                        quantity: 2,
                    }],
                )
                .map_err(CommandError::from)?;
                app.pay_order(id.clone(), 1_300, 9_900)
                    .map_err(CommandError::from)?;
                let latest = app
                    .orders()
                    .latest(&id)
                    .cloned()
                    .ok_or_else(|| CommandError::input("order disappeared"))?;
                order_dto(app, &latest)
            })
            .unwrap();
        assert_eq!(dto.status, "Paid");
        assert_eq!(dto.items[0].sku, "coffee-1");
        assert_eq!(dto.note.as_deref(), Some("без сахара"));
        assert_eq!(dto.slot.map(|slot| (slot.start, slot.end)), Some((2_000, 3_600)));
        assert_eq!(dto.labels, vec!["vip"]);
        assert_eq!(dto.auto_reply.as_deref(), Some("Спасибо"));
        assert_eq!(dto.amount_kopecks, Some(9_900));
    }

    #[test]
    fn public_channel_lifecycle_via_ffi() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("channels");
        let st = state().with_keys_dir(dir.path().join("keys"));

        let created = st.call(|app| {
            let seed = app.identity().signing_seed().to_string();
            let channel = social_paid::PublicChannel::create("news", &seed, "Новости", "Описание", 100).unwrap();
            let feed = social_paid::PublicFeed::new(channel).unwrap();
            feed.create_to(&root.join("news.json")).unwrap();
            Ok::<(), CommandError>(())
        });
        created.unwrap();
        st.call(|app| {
            let seed = app.identity().signing_seed().to_string();
            let channel = social_paid::PublicChannel::create("news", &seed, "Подмена", "", 101).unwrap();
            let feed = social_paid::PublicFeed::new(channel).unwrap();
            assert!(feed.create_to(&root.join("news.json")).is_err());
            Ok::<(), CommandError>(())
        }).unwrap();

        let catalog = social_public::PublicCatalog::open(&root).unwrap();
        assert_eq!(catalog.len(), 1);
        let summary = summary_of(catalog.get("news").unwrap());
        assert_eq!(summary.title, "Новости");
        assert_eq!(summary.posts, 0);

        let post = st.call(|app| {
            app.publish_post(
                200,
                "первый пост",
                ::social_post::PostAudience { id: "news".into(), epoch: 1, spec: ::social_rights::Audience::Public },
                vec![],
                200,
            )
            .map_err(CommandError::from)
        }).unwrap();
        let mut catalog = social_public::PublicCatalog::open(&root).unwrap();
        assert!(catalog.publish(post).unwrap());

        let view = catalog.get("news").unwrap();
        assert_eq!(view.posts.len(), 1);
        assert_eq!(view.posts[0].post.body, "первый пост");
        assert_eq!(view.latest(1)[0].post.body, "первый пост");
    }

    #[test]
    fn creator_catalog_is_signed_and_reloaded() {
        let dir = tempfile::tempdir().unwrap();
        let st = state()
            .with_keys_dir(dir.path().join("keys"))
            .with_public_root(dir.path().join("channels"));
        let seed = st.call(|app| Ok(app.identity().signing_seed().to_string())).unwrap();
        let channel = social_paid::PublicChannel::create("news", &seed, "Новости", "", 100).unwrap();
        social_paid::PublicFeed::new(channel)
            .unwrap()
            .create_to(&public_root(&st).join("news.json"))
            .unwrap();

        let signed = set_creator_catalog_for_test(
            &st,
            SetCreatorCatalogRequest {
                v: API_VERSION,
                channel_id: "news".into(),
                plans: vec![CreatorPlanInput {
                    plan: "monthly".into(),
                    title: "Месяц".into(),
                    months: 1,
                    amount: "299".into(),
                    currency: "RUB".into(),
                }],
            },
        )
        .unwrap();
        assert_eq!(signed.plans[0].kopecks, 29_900);
        assert!(!signed.sig.is_empty());

        let feed = social_paid::PublicFeed::load_from(&public_root(&st).join("news.json"))
            .unwrap()
            .unwrap();
        assert_eq!(feed.catalog.as_ref().unwrap().sig, signed.sig);

        // Ноль и мусор в цене не подписываются и не сохраняются.
        for amount in ["0", "29,999", "десять"] {
            let error = set_creator_catalog_for_test(
                &st,
                SetCreatorCatalogRequest {
                    v: API_VERSION,
                    channel_id: "news".into(),
                    plans: vec![CreatorPlanInput {
                        plan: "monthly".into(),
                        title: "Месяц".into(),
                        months: 1,
                        amount: amount.into(),
                        currency: "RUB".into(),
                    }],
                },
            )
            .unwrap_err();
            assert_eq!(error.code, "input", "amount={amount}");
        }

        clear_creator_catalog_for_test(
            &st,
            ClearCreatorCatalogRequest { v: API_VERSION, channel_id: "news".into() },
        )
        .unwrap();
        let feed = social_paid::PublicFeed::load_from(&public_root(&st).join("news.json"))
            .unwrap()
            .unwrap();
        assert!(feed.catalog.is_none(), "витрина снимается, а не остаётся старой");
    }

    #[test]
    fn paid_channel_loop_issues_key_and_stops_at_expiry() {
        let author_dir = tempfile::tempdir().unwrap();
        let subscriber_dir = tempfile::tempdir().unwrap();
        let author_enc = social_keys::EncryptionIdentity::generate([11; 32]).unwrap();
        let subscriber_enc = social_keys::EncryptionIdentity::generate([22; 32]).unwrap();
        social_keys::save_at(&author_dir.path().join("keys"), &author_enc).unwrap();
        social_keys::save_at(&subscriber_dir.path().join("keys"), &subscriber_enc).unwrap();

        let author_state = SferaState::new(
            SferaApp::new(
                Identity::from_seed(SEED).unwrap(),
                Arc::new(LocalStore::new(author_dir.path().join("blobs")).unwrap()),
                RetryPolicy::default(),
                Quota::new(60, 10_000, 10, 0),
            ),
            None,
        ).with_keys_dir(author_dir.path().join("keys"));
        let subscriber_state = SferaState::new(
            SferaApp::new(
                Identity::from_seed("0200000000000000000000000000000000000000000000000000000000000002").unwrap(),
                Arc::new(LocalStore::new(subscriber_dir.path().join("blobs")).unwrap()),
                RetryPolicy::default(),
                Quota::new(60, 10_000, 10, 0),
            ),
            None,
        ).with_keys_dir(subscriber_dir.path().join("keys"));

        let subscriber_fp = subscriber_state
            .call(|app| Ok(app.identity().fingerprint().clone()))
            .unwrap();
        let author = author_state.call(|app| Ok(app.identity().author().clone())).unwrap();
        author_state.call(|app| {
            app.set_link_contacts(vec![social_link::LinkedContact {
                fp: subscriber_fp.clone(),
                pub_key: String::new(),
                label: String::new(),
                x25519_pub: subscriber_enc.x25519_public_hex().into(),
                pq_ek: subscriber_enc.pq_ek_b64().into(),
                address: "subscriber@example.org".into(),
            }]);
            Ok(())
        }).unwrap();

        create_paid_channel_for_test(
            &author_state,
            CreatePaidChannelRequest {
                v: API_VERSION,
                id: "paid-news".into(),
                title: "Платные новости".into(),
            },
        ).unwrap();

        let outsider = "0300000000000000000000000000000000000000000000000000000000000003";
        let denied = wrap_paid_channel_key_for_test(
            &author_state,
            WrapPaidKeyRequest {
                v: API_VERSION,
                channel_id: "paid-news".into(),
                recipient: outsider.into(),
            },
        )
        .unwrap_err();
        assert_eq!(denied.code, "input", "ключ не выдаётся постороннему");

        let view = social_paid_subscriber_impl(
            &author_state,
            PaidSubscriberRequest {
                v: API_VERSION,
                channel_id: "paid-news".into(),
                fp: subscriber_fp.as_str().to_string(),
                ts: 1_000,
            },
            true,
        )
        .unwrap();
        assert_eq!(view.members.len(), 2, "создатель и подписчик");

        let token = issue_channel_entitlement_for_test(
            &author_state,
            IssueEntitlementRequest {
                v: API_VERSION,
                channel_id: "paid-news".into(),
                subject: subscriber_fp.as_str().to_string(),
                plan: "monthly".into(),
                period_start: 1_000,
                period_end: 2_000,
                payment_id: "external-payment-1".into(),
                now: 1_000,
            },
        )
        .unwrap();
        let wrapped = wrap_paid_channel_key_for_test(
            &author_state,
            WrapPaidKeyRequest {
                v: API_VERSION,
                channel_id: "paid-news".into(),
                recipient: subscriber_fp.as_str().to_string(),
            },
        )
        .unwrap();

        let book = load_paid_book(&author_state).unwrap();
        let access = book.get("paid-news").unwrap().creator_access();
        let sealed = social_paid::seal_channel_payload(&access, "Платный пост".as_bytes()).unwrap();
        let seed = author_state.call(|app| Ok(app.identity().signing_seed().to_string())).unwrap();
        let post = ::social_post::compose(
            &seed,
            1_100,
            sealed,
            ::social_post::PostAudience {
                id: "paid-news".into(),
                epoch: access.epoch(),
                spec: ::social_rights::Audience::Sphere { id: "paid-news".into() },
            },
            vec![],
        )
        .unwrap();

        let opened = open_paid_post_for_test(
            &subscriber_state,
            OpenPaidPostRequest {
                v: API_VERSION,
                issuer: author.clone(),
                creator: author.clone(),
                token: token.clone(),
                wrapped: wrapped.clone(),
                post: post.clone(),
                now: 1_500,
            },
        )
        .unwrap();
        assert_eq!(opened.body, "Платный пост");
        assert_eq!(opened.key_id, token.key_id);

        let expired = open_paid_post_for_test(
            &subscriber_state,
            OpenPaidPostRequest {
                v: API_VERSION,
                issuer: author.clone(),
                creator: author.clone(),
                token: token.clone(),
                wrapped: wrapped.clone(),
                post: post.clone(),
                now: 2_000,
            },
        )
        .unwrap_err();
        assert_eq!(expired.code, "input", "после окончания подписки ключ не действует");

        // Новый подписчик ротирует эпоху: старый токен не открывает новый ключ.
        social_paid_subscriber_impl(
            &author_state,
            PaidSubscriberRequest {
                v: API_VERSION,
                channel_id: "paid-news".into(),
                fp: outsider.into(),
                ts: 1_000,
            },
            true,
        )
        .unwrap();
        let rotated = wrap_paid_channel_key_for_test(
            &author_state,
            WrapPaidKeyRequest {
                v: API_VERSION,
                channel_id: "paid-news".into(),
                recipient: subscriber_fp.as_str().to_string(),
            },
        )
        .unwrap();
        let book = load_paid_book(&author_state).unwrap();
        let next_access = book.get("paid-news").unwrap().creator_access();
        let next_sealed =
            social_paid::seal_channel_payload(&next_access, "Пост новой эпохи".as_bytes()).unwrap();
        let seed = author_state.call(|app| Ok(app.identity().signing_seed().to_string())).unwrap();
        let next_post = ::social_post::compose(
            &seed,
            1_200,
            next_sealed,
            ::social_post::PostAudience {
                id: "paid-news".into(),
                epoch: next_access.epoch(),
                spec: ::social_rights::Audience::Sphere { id: "paid-news".into() },
            },
            vec![],
        )
        .unwrap();
        let stale = open_paid_post_for_test(
            &subscriber_state,
            OpenPaidPostRequest {
                v: API_VERSION,
                issuer: author.clone(),
                creator: author.clone(),
                token,
                wrapped: rotated,
                post: next_post,
                now: 1_500,
            },
        )
        .unwrap_err();
        assert_eq!(stale.code, "input", "право старой эпохи не открывает новую");
        assert!(
            stale.message.contains("another key epoch"),
            "ожидался отказ по key_id, получено: {}",
            stale.message
        );
    }

    /// Полный путь фазы A: автор публикует платный пост, выдаёт пакет
    /// доступа, подписчик импортирует его и открывает пост. Ни ключ, ни
    /// открытый текст в JS/на диске подписчика до открытия не появляются.
    #[test]
    fn paid_bundle_loop_publishes_grants_imports_and_opens() {
        let author_dir = tempfile::tempdir().unwrap();
        let subscriber_dir = tempfile::tempdir().unwrap();
        let author_enc = social_keys::EncryptionIdentity::generate([11; 32]).unwrap();
        let subscriber_enc = social_keys::EncryptionIdentity::generate([22; 32]).unwrap();
        social_keys::save_at(&author_dir.path().join("keys"), &author_enc).unwrap();
        social_keys::save_at(&subscriber_dir.path().join("keys"), &subscriber_enc).unwrap();

        let author_state = SferaState::new(
            SferaApp::new(
                Identity::from_seed(SEED).unwrap(),
                Arc::new(LocalStore::new(author_dir.path().join("blobs")).unwrap()),
                RetryPolicy::default(),
                Quota::new(60, 200_000, 10, 0),
            ),
            None,
        ).with_keys_dir(author_dir.path().join("keys"));
        let subscriber_state = SferaState::new(
            SferaApp::new(
                Identity::from_seed("0200000000000000000000000000000000000000000000000000000000000002").unwrap(),
                Arc::new(LocalStore::new(subscriber_dir.path().join("blobs")).unwrap()),
                RetryPolicy::default(),
                Quota::new(60, 10_000, 10, 0),
            ),
            None,
        ).with_keys_dir(subscriber_dir.path().join("keys"));

        let subscriber_fp = subscriber_state
            .call(|app| Ok(app.identity().fingerprint().clone()))
            .unwrap();
        author_state.call(|app| {
            app.set_link_contacts(vec![social_link::LinkedContact {
                fp: subscriber_fp.clone(),
                pub_key: String::new(),
                label: String::new(),
                x25519_pub: subscriber_enc.x25519_public_hex().into(),
                pq_ek: subscriber_enc.pq_ek_b64().into(),
                address: "subscriber@example.org".into(),
            }]);
            Ok(())
        }).unwrap();

        create_paid_channel_for_test(
            &author_state,
            CreatePaidChannelRequest {
                v: API_VERSION,
                id: "paid-news".into(),
                title: "Платные новости".into(),
            },
        ).unwrap();
        social_paid_subscriber_impl(
            &author_state,
            PaidSubscriberRequest {
                v: API_VERSION,
                channel_id: "paid-news".into(),
                fp: subscriber_fp.as_str().to_string(),
                ts: 1_000,
            },
            true,
        ).unwrap();

        let published = publish_paid_post_for_test(
            &author_state,
            PublishPaidPostRequest {
                v: API_VERSION,
                channel_id: "paid-news".into(),
                body: "Только для подписчиков".into(),
                ts: 1_100,
                now: 1_100,
            },
        ).unwrap();
        assert_eq!(published.body, "Только для подписчиков");

        let own = paid_own_posts_for_test(&author_state, "paid-news".into()).unwrap();
        assert_eq!(own.len(), 1);
        assert_eq!(own[0].id, published.id);
        assert_eq!(own[0].body, "Только для подписчиков");

        // На диске — только шифротекст: открытого текста нет ни в файле
        // ленты, ни в пакете доступа.
        let feed_bytes = std::fs::read(paid_feed_path(&author_state, "paid-news")).unwrap();
        let feed_text = String::from_utf8_lossy(&feed_bytes);
        assert!(!feed_text.contains("Только для подписчиков"), "лента не хранит открытый текст");

        let granted = grant_paid_access_for_test(
            &author_state,
            GrantPaidAccessRequest {
                v: API_VERSION,
                channel_id: "paid-news".into(),
                subject: subscriber_fp.as_str().to_string(),
                plan: "monthly".into(),
                months: 1,
                payment_id: "external-payment-1".into(),
                now: 1_200,
            },
        ).unwrap();
        assert_eq!(granted.delivery, "queued", "адрес известен — пакет уходит почтой");
        assert_eq!(granted.address, "subscriber@example.org");
        let bundle = granted.bundle;
        assert_eq!(bundle.posts.len(), 1);
        let bundle_json = serde_json::to_string(&bundle).unwrap();
        assert!(!bundle_json.contains("Только для подписчиков"), "пакет не содержит открытый текст");
        let stored = load_paid_book(&author_state)
            .unwrap()
            .get("paid-news")
            .and_then(|channel| channel.entitlement_for(&subscriber_fp).cloned())
            .expect("право сохранено у автора");
        assert_eq!(stored.period_end, bundle.token.period_end);
        assert_eq!(stored.key_id, bundle.token.key_id);

        // Автоматическая доставка: конверт из очереди автора принимается
        // подписчиком тем же путём, что и почта, без ручного импорта.
        let envelope: social_delivery::SealedEnvelope = author_state
            .call(|app| {
                let item = app
                    .outbox()
                    .due(1_200)
                    .into_iter()
                    .find(|item| item.to.as_deref() == Some("subscriber@example.org"))
                    .ok_or_else(|| CommandError::backend("paid bundle envelope is not queued"))?;
                serde_json::from_str(item.envelope.as_deref().unwrap_or_default())
                    .map_err(|e| CommandError::backend(e.to_string()))
            })
            .unwrap();
        let received = subscriber_state.receive_envelope_at(&envelope, 1_250).unwrap();
        assert_eq!(received.kind.as_deref(), Some("paid_bundle"));
        assert_eq!(received.outcome, "inserted");
        assert_eq!(
            load_paid_inbox(&subscriber_state).unwrap().iter().count(),
            1,
            "пакет принят из почты без ручного импорта"
        );

        // Повторная выдача того же пакета не создаёт второй конверт.
        // Повторная выдача — продление: новый период начинается с конца
        // активного, оплаченные дни не сгорают.
        let again = grant_paid_access_for_test(
            &author_state,
            GrantPaidAccessRequest {
                v: API_VERSION,
                channel_id: "paid-news".into(),
                subject: subscriber_fp.as_str().to_string(),
                plan: "monthly".into(),
                months: 1,
                payment_id: "external-payment-1".into(),
                now: 1_200,
            },
        ).unwrap();
        assert_eq!(again.delivery, "queued");
        assert_eq!(
            again.bundle.token.period_start, 1_200,
            "новое право действует сразу — доступа не прерывается"
        );
        assert_eq!(
            again.bundle.token.period_end,
            bundle.token.period_end + PAID_ACCESS_MONTH_SECS,
            "продление добавляет месяц к текущему концу"
        );
        assert_eq!(
            author_state.call(|app| Ok(app.outbox().due(1_200).len())).unwrap(),
            2,
            "продление — новый пакет, а не дубль прежнего"
        );
        let first_wire = serde_json::to_string(&envelope).unwrap();
        let renewed: social_delivery::SealedEnvelope = author_state
            .call(|app| {
                let item = app
                    .outbox()
                    .due(1_200)
                    .into_iter()
                    .filter(|item| item.to.as_deref() == Some("subscriber@example.org"))
                    .filter(|item| item.envelope.as_deref() != Some(first_wire.as_str()))
                    .next()
                    .ok_or_else(|| CommandError::backend("renewed envelope is not queued"))?;
                serde_json::from_str(item.envelope.as_deref().unwrap_or_default())
                    .map_err(|e| CommandError::backend(e.to_string()))
            })
            .unwrap();
        let renewed_result = subscriber_state.receive_envelope_at(&renewed, 1_250).unwrap();
        assert_eq!(renewed_result.outcome, "updated", "входящие обновились новым сроком");

        let imported = import_paid_bundle_for_test(
            &subscriber_state,
            ImportPaidBundleRequest {
                v: API_VERSION,
                bundle: bundle.clone(),
                now: 1_300,
            },
        ).unwrap();
        assert_eq!(imported.id, "paid-news");
        assert_eq!(imported.posts.len(), 1);
        assert_eq!(imported.posts[0].id, published.id);
        assert_eq!(
            load_paid_inbox(&subscriber_state).unwrap().iter().count(),
            1,
            "пакет попал во входящие подписчика"
        );

        let opened = open_paid_inbox_post_for_test(
            &subscriber_state,
            OpenPaidInboxPostRequest {
                v: API_VERSION,
                channel_id: "paid-news".into(),
                post_id: published.id.clone(),
                now: 1_400,
            },
        ).unwrap();
        assert_eq!(opened.body, "Только для подписчиков");
        assert_eq!(opened.key_id, bundle.token.key_id);

        let expired = import_paid_bundle_for_test(
            &subscriber_state,
            ImportPaidBundleRequest {
                v: API_VERSION,
                bundle: bundle.clone(),
                now: bundle.token.period_end,
            },
        ).unwrap_err();
        assert_eq!(expired.code, "input", "просроченный пакет не принимается");

        // Окончание подписки останавливает выдачу новых эпох, но не чтение
        // уже полученного: пакет принят по активному праву.
        let still_open = open_paid_inbox_post_for_test(
            &subscriber_state,
            OpenPaidInboxPostRequest {
                v: API_VERSION,
                channel_id: "paid-news".into(),
                post_id: published.id.clone(),
                now: bundle.token.period_end + 10,
            },
        ).unwrap();
        assert_eq!(still_open.body, "Только для подписчиков");

        // Подмена тела поста ломает подпись ещё до записи во входящие.
        let mut tampered = bundle.clone();
        tampered.posts[0].post.body = "подмена".into();
        let rejected = import_paid_bundle_for_test(
            &subscriber_state,
            ImportPaidBundleRequest { v: API_VERSION, bundle: tampered, now: 1_300 },
        ).unwrap_err();
        assert_eq!(rejected.code, "input");
        assert!(rejected.message.contains("signature"), "ожидался отказ по подписи: {}", rejected.message);

        // Чужой адресат: пакет не для этого устройства.
        let mut foreign = bundle;
        foreign.token.subject = social_model::Fingerprint::from_str(
            "0300000000000000000000000000000000000000000000000000000000000003",
        );
        let denied = import_paid_bundle_for_test(
            &subscriber_state,
            ImportPaidBundleRequest { v: API_VERSION, bundle: foreign, now: 1_300 },
        ).unwrap_err();
        assert_eq!(denied.code, "input", "пакет чужому не импортируется");

        // Без адреса доставки пакет не теряется: он возвращается автору для
        // ручной передачи, а очередь остаётся прежней.
        author_state.call(|app| {
            app.set_link_contacts(vec![social_link::LinkedContact {
                fp: subscriber_fp.clone(),
                pub_key: String::new(),
                label: String::new(),
                x25519_pub: subscriber_enc.x25519_public_hex().into(),
                pq_ek: subscriber_enc.pq_ek_b64().into(),
                address: String::new(),
            }]);
            Ok(())
        }).unwrap();
        let manual = grant_paid_access_for_test(
            &author_state,
            GrantPaidAccessRequest {
                v: API_VERSION,
                channel_id: "paid-news".into(),
                subject: subscriber_fp.as_str().to_string(),
                plan: "monthly".into(),
                months: 2,
                payment_id: "external-payment-2".into(),
                now: 1_260,
            },
        ).unwrap();
        assert_eq!(manual.delivery, "manual");
        assert!(manual.address.is_empty());
        assert_eq!(
            author_state.call(|app| Ok(app.outbox().due(1_260).len())).unwrap(),
            2,
            "без адреса новый конверт не ставится"
        );
    }

    /// Покупка канала проходит весь путь без ручной выдачи: покупатель
    /// оформляет заказ с позицией `channel:<id>:<months>`, продавец доводит его
    /// до `Paid` с квитанцией, а команда выдачи (та же, что зовёт интерфейс)
    /// делает покупателя подписчиком, подписывает право и ставит пакет в
    /// адресную очередь. Неоплаченный заказ права не даёт.
    #[test]
    fn paid_channel_purchase_grant_flows_end_to_end() {
        const BUYER_SEED: &str = "0200000000000000000000000000000000000000000000000000000000000002";
        const PROVIDER_SEED: &str = "0400000000000000000000000000000000000000000000000000000000000004";
        const SKU: &str = "channel:paid-news:1";

        let author_dir = tempfile::tempdir().unwrap();
        let buyer_dir = tempfile::tempdir().unwrap();
        let author_enc = social_keys::EncryptionIdentity::generate([11; 32]).unwrap();
        let buyer_enc = social_keys::EncryptionIdentity::generate([22; 32]).unwrap();
        social_keys::save_at(&author_dir.path().join("keys"), &author_enc).unwrap();
        social_keys::save_at(&buyer_dir.path().join("keys"), &buyer_enc).unwrap();

        let author_state = SferaState::new(
            SferaApp::new(
                Identity::from_seed(SEED).unwrap(),
                Arc::new(LocalStore::new(author_dir.path().join("blobs")).unwrap()),
                RetryPolicy::default(),
                Quota::new(60, 200_000, 10, 0),
            ),
            None,
        ).with_keys_dir(author_dir.path().join("keys"));
        let buyer_state = SferaState::new(
            SferaApp::new(
                Identity::from_seed(BUYER_SEED).unwrap(),
                Arc::new(LocalStore::new(buyer_dir.path().join("blobs")).unwrap()),
                RetryPolicy::default(),
                Quota::new(60, 10_000, 10, 0),
            ),
            None,
        ).with_keys_dir(buyer_dir.path().join("keys"));

        let author_fp = author_state.call(|app| Ok(app.identity().fingerprint().clone())).unwrap();
        let buyer_fp = buyer_state.call(|app| Ok(app.identity().fingerprint().clone())).unwrap();

        author_state.call(|app| {
            app.set_link_contacts(vec![social_link::LinkedContact {
                fp: buyer_fp.clone(),
                pub_key: String::new(),
                label: String::new(),
                x25519_pub: buyer_enc.x25519_public_hex().into(),
                pq_ek: buyer_enc.pq_ek_b64().into(),
                address: "buyer@example.org".into(),
            }]);
            Ok(())
        }).unwrap();
        create_paid_channel_for_test(
            &author_state,
            CreatePaidChannelRequest {
                v: API_VERSION,
                id: "paid-news".into(),
                title: "Платные новости".into(),
            },
        ).unwrap();

        let order = buyer_state.call(|app| {
            app.create_order_to(
                1_000,
                vec![social_orders::OrderItem { sku: SKU.into(), quantity: 1 }],
                None,
                Some("подписка".into()),
                Some(author_fp.as_str()),
            ).map_err(CommandError::from)
        }).unwrap();
        let order_id = order.event.order_id.clone();
        author_state.call(|app| {
            app.receive_order_event(order).map_err(CommandError::from)?;
            Ok(())
        }).unwrap();

        // Заявка ещё не оплачена — права нет, и отказ объясняет, чего не хватает.
        let unpaid = grant_channel_access_for_order_for_test(&author_state, &order_id, 1_100)
            .unwrap_err();
        assert_eq!(unpaid.code, "input");
        assert!(unpaid.message.contains("not a paid channel purchase"), "{}", unpaid.message);

        let provider = Identity::from_seed(PROVIDER_SEED).unwrap().author().clone();
        author_state.call(|app| {
            app.set_payment_provider(provider.clone());
            app.accept_order(order_id.clone(), 1_100, vec!["подписка".into()], None)
                .map_err(CommandError::from)?;
            app.invoice_order(
                order_id.clone(),
                1_200,
                14_900,
                vec![social_orders::OrderItem { sku: SKU.into(), quantity: 1 }],
            ).map_err(CommandError::from)?;
            app.pay_order(order_id.clone(), 1_300, 14_900).map_err(CommandError::from)?;
            Ok(())
        }).unwrap();
        let receipt = social_receipt::PaymentReceiptV1::new(
            order_id.clone(),
            author_fp.as_str(),
            "yk-e2e-1",
            14_900,
            social_receipt::DEFAULT_CURRENCY,
            1_300,
            provider.clone(),
        ).unwrap().sign(PROVIDER_SEED).unwrap();
        author_state.call(|app| {
            app.attach_payment_proof(order_id.clone(), receipt, &provider, 1_310)
                .map_err(CommandError::from)?;
            Ok(())
        }).unwrap();

        // Интерфейс не разбирает SKU: список оплаченных покупок канала считает
        // ядро. До выдачи заказ в нём есть, после — уже нет.
        let offers = channel_purchase_orders_for_test(&author_state, "paid-news").unwrap();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].order_id, order_id);
        assert_eq!(offers[0].status, "Paid");

        let granted = grant_channel_access_for_order_for_test(&author_state, &order_id, 1_400)
            .unwrap();
        assert_eq!(granted.delivery, "queued", "адрес известен — пакет уходит почтой");
        assert_eq!(granted.address, "buyer@example.org");
        assert_eq!(granted.bundle.channel_id, "paid-news");
        assert_eq!(
            granted.bundle.token.subject.as_str(),
            buyer_fp.as_str(),
            "право получает тот, кто заплатил"
        );
        assert_eq!(granted.bundle.token.period_start, 1_400);

        let book = load_paid_book(&author_state).unwrap();
        let channel = book.get("paid-news").unwrap();
        assert!(channel.is_subscriber(&buyer_fp), "покупка делает покупателя подписчиком");
        assert_eq!(
            channel.subscriber_count(),
            2,
            "в канале ровно два места: автор и покупатель"
        );
        assert!(channel.entitlement_for(&buyer_fp).is_some(), "право сохранено у автора");

        // Пакет едет адресным конвертом и принимается как обычная почта.
        let envelope: social_delivery::SealedEnvelope = author_state.call(|app| {
            let item = app
                .outbox()
                .due(1_400)
                .into_iter()
                .find(|item| item.to.as_deref() == Some("buyer@example.org"))
                .ok_or_else(|| CommandError::backend("paid bundle envelope is not queued"))?;
            serde_json::from_str(item.envelope.as_deref().unwrap_or_default())
                .map_err(|e| CommandError::backend(e.to_string()))
        }).unwrap();
        let received = buyer_state.receive_envelope_at(&envelope, 1_450).unwrap();
        assert_eq!(received.kind.as_deref(), Some("paid_bundle"));

        // Повторная выдача по тому же заказу — продление: срок растёт, место
        // в канале остаётся одно.
        let renewed = grant_channel_access_for_order_for_test(&author_state, &order_id, 1_400)
            .unwrap();
        assert_eq!(
            renewed.bundle.token.period_end,
            granted.bundle.token.period_end + PAID_ACCESS_MONTH_SECS
        );
        assert_eq!(
            load_paid_book(&author_state).unwrap().get("paid-news").unwrap().subscriber_count(),
            2,
            "продление не добавляет места"
        );
        assert!(
            channel_purchase_orders_for_test(&author_state, "paid-news").unwrap().is_empty(),
            "выданный заказ больше не предлагается к выдаче"
        );

        // Возврат денег отзывает доступ: подписка и право снимаются, ключ
        // канала ротируется (новых постов человек не получит), а факт остаётся
        // в аудите заказа — иначе доступ пропадал бы «сам».
        // Сначала ЧАСТИЧНЫЙ возврат: право неделимо, поэтому доступ отзывает и
        // он — «вернул половину, остался доступ» не существует.
        let partial = social_receipt::RefundReceiptV1::new(
            order_id.clone(),
            author_fp.as_str(),
            "yk-e2e-partial-1",
            5_000,
            social_receipt::DEFAULT_CURRENCY,
            1_470,
            provider.clone(),
        )
        .unwrap()
        .sign(PROVIDER_SEED)
        .unwrap();
        author_state
            .call(|app| {
                app.partial_refund_order(order_id.clone(), partial, 1_470)
                    .map_err(CommandError::from)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(
            revoke_channel_access_after_refund_for_test(&author_state, &order_id, 1_470).unwrap(),
            Some("paid-news".to_string()),
            "частичный возврат тоже отзывает доступ"
        );

        // Затем полный: возвращается ОСТАТОК, а не вся сумма заново.
        let refund = social_receipt::RefundReceiptV1::new(
            order_id.clone(),
            author_fp.as_str(),
            "yk-e2e-refund-1",
            9_900,
            social_receipt::DEFAULT_CURRENCY,
            1_500,
            provider.clone(),
        )
        .unwrap()
        .sign(PROVIDER_SEED)
        .unwrap();
        author_state
            .call(|app| {
                app.refund_order(order_id.clone(), refund, &provider, 1_500)
                    .map_err(CommandError::from)?;
                Ok(())
            })
            .unwrap();
        let revoked = revoke_channel_access_after_refund_for_test(&author_state, &order_id, 1_500)
            .unwrap();
        assert_eq!(
            revoked, None,
            "частичный возврат уже отозвал доступ — полный отзывать больше нечего"
        );
        let book = load_paid_book(&author_state).unwrap();
        let channel = book.get("paid-news").unwrap();
        assert!(
            !channel.is_subscriber(&buyer_fp),
            "после возврата подписки нет: новых постов он не получит"
        );
        assert!(
            channel.entitlement_for(&buyer_fp).is_none(),
            "право снято, а не просто скрыто"
        );
        assert!(
            author_state
                .call(|app| Ok(app
                    .audit_log()
                    .iter()
                    .any(|entry| entry.entry.action == "channel.access.revoked")))
                .unwrap(),
            "отзыв записан в аудит"
        );
        // Повторный отзыв ничего не ломает: отзывать больше нечего.
        assert_eq!(
            revoke_channel_access_after_refund_for_test(&author_state, &order_id, 1_600).unwrap(),
            None
        );
    }

    /// Ручное добавление и удаление подписчика видно в аудите: состав канала не
    /// меняется «сам», и спросить потом есть кого.
    #[test]
    fn manual_membership_change_is_audited() {
        let st = state();
        create_paid_channel_for_test(
            &st,
            CreatePaidChannelRequest {
                v: API_VERSION,
                id: "manual-chan".into(),
                title: "Ручной".into(),
            },
        )
        .unwrap();
        let member = "0200000000000000000000000000000000000000000000000000000000000002";
        social_paid_subscriber_impl(
            &st,
            PaidSubscriberRequest {
                v: API_VERSION,
                channel_id: "manual-chan".into(),
                fp: member.into(),
                ts: 1_000,
            },
            true,
        )
        .unwrap();
        social_paid_subscriber_impl(
            &st,
            PaidSubscriberRequest {
                v: API_VERSION,
                channel_id: "manual-chan".into(),
                fp: member.into(),
                ts: 1_100,
            },
            false,
        )
        .unwrap();
        let actions = st
            .call(|app| {
                let entries = app
                    .audit_log()
                    .iter()
                    .filter(|entry| entry.entry.action.starts_with("channel.access"))
                    .map(|entry| {
                        (
                            entry.entry.action.clone(),
                            entry.entry.note.clone().unwrap_or_default(),
                        )
                    })
                    .collect::<Vec<_>>();
                Ok(entries)
            })
            .unwrap();
        assert_eq!(actions.len(), 2, "два действия — две записи: {actions:?}");
        assert_eq!(actions[0].0, "channel.access.granted");
        assert_eq!(actions[1].0, "channel.access.revoked");
        assert!(
            actions[1].1.contains("channel=manual-chan") && actions[1].1.contains(member),
            "в записи есть канал и человек: {}",
            actions[1].1
        );
    }

    #[test]
    fn public_post_is_not_mailed_to_contacts() {
        let st = state();
        let post = st.call(|app| {
            app.publish_post(
                300,
                "публичный",
                ::social_post::PostAudience { id: "pub".into(), epoch: 1, spec: ::social_rights::Audience::Public },
                vec![],
                300,
            )
            .map_err(CommandError::from)
        }).unwrap();
        assert!(matches!(post.post.audience.spec, ::social_rights::Audience::Public));
        let outbox_empty = st.call(|app| Ok(app.outbox().is_empty())).unwrap();
        assert!(outbox_empty, "публичный пост не уходит в адресный outbox");
    }

    #[test]
    fn version_and_identity_contract() {
        assert_eq!(social_api_version(), API_VERSION);
        let id = state().identity().unwrap();
        assert_eq!(id.v, API_VERSION);
        assert!((16..=64).contains(&id.fp.len()), "fp len {}", id.fp.len());
        assert!(!id.pub_key.is_empty());
    }

    #[test]
    fn audience_view_is_structural_not_localized() {
        use social_model::Fingerprint;
        let all = audience_view(&Audience::AllContacts);
        assert_eq!(all.kind, "all");
        assert_eq!(all.id, None);

        let sphere = audience_view(&Audience::Sphere { id: "fam".into() });
        assert_eq!(sphere.kind, "sphere");
        assert_eq!(sphere.id.as_deref(), Some("fam"));

        let fp = |s: &str| Fingerprint::from_str(s);
        let selected = audience_view(&Audience::Selected {
            fps: vec![fp("02:00:00:00:00:00:00:00:****"), fp("03:00:00:00:00:00:00:00:****")],
        });
        assert_eq!(selected.kind, "selected");
        assert_eq!(selected.count, 2);

        let except = audience_view(&Audience::AllExcept { fps: vec![fp("02:00:00:00:00:00:00:00:****")] });
        assert_eq!(except.kind, "except");
        assert_eq!(except.count, 1);

        let public = audience_view(&Audience::Public);
        assert_eq!(public.kind, "public");
        assert_eq!(public.id, None);
        assert_eq!(public.count, 0);
    }

    #[test]
    fn sync_status_reports_queue_and_missing_port() {
        let st = state();
        let s = st.call(|app| Ok(sync_status(app, 1000, false))).unwrap();
        assert_eq!(s.v, API_VERSION);
        assert_eq!(s.pending, 0);
        assert_eq!(s.failed, 0);
        assert_eq!(s.sent, 0);
        assert_eq!(s.due, 0);
        assert!(!s.has_transport);
    }

    #[test]
    fn discussion_goes_from_sealed_outbox_to_inbox_without_plaintext() {
        let dir = tempfile::tempdir().unwrap();
        let recipient = social_keys::EncryptionIdentity::generate([22; 32]).unwrap();
        social_keys::save_at(&dir.path().join("keys"), &recipient).unwrap();
        let store = Arc::new(LocalStore::new(dir.path().join("blobs")).unwrap());
        let mut app = SferaApp::new(Identity::from_seed(SEED).unwrap(), store,
            RetryPolicy::default(), Quota::new(60, 10_000, 10, 0));
        app.set_encryption_identity(
            social_keys::EncryptionIdentity::generate([11; 32]).unwrap().sender_material());
        let st = SferaState::new(app, None).with_keys_dir(dir.path().join("keys"));
        let post = st.call(|app| Ok(app.publish_post(1, "post", PostAudience {
            id: "family".into(), epoch: 1, spec: Audience::AllContacts,
        }, vec![], 1)?)).unwrap();
        let _id = social_app::PostId::from_post(&post.post).unwrap();
        st.call(|app| Ok(app.receive_posts([post.clone()], 1))).unwrap();
        st.call(|app| {
            let fp = social_model::Fingerprint::from_public_key_hex(
                &social_model::post::public_key_hex(&"02".repeat(32)).unwrap()).unwrap();
            app.put_contact(ContactRecord::contact(fp, social_app::Role::Friend, vec![], true));
            let recipient_fp = social_model::Fingerprint::from_public_key_hex(
                &social_model::post::public_key_hex(&"03".repeat(32)).unwrap()).unwrap();
            app.put_contact(ContactRecord::contact(recipient_fp.clone(), social_app::Role::Acquaintance, vec![], true));
            app.set_link_contacts(vec![social_link::LinkedContact {
                fp: recipient_fp, pub_key: String::new(), label: String::new(),
                x25519_pub: recipient.x25519_public_hex().into(), pq_ek: recipient.pq_ek_b64().into(), address: "readonly@example.org".into(),
            }]);
            Ok(())
        }).unwrap();
        let comment = social_discussion::compose_comment(
            &"02".repeat(32), &"44".repeat(32),
            social_discussion::DiscussionTarget {
                post_id: social_discussion::PostRef::from_post(&post.post).unwrap(),
                post_author: post.post.author.fp.clone(), audience: post.post.audience.clone(),
            }, None, 2, "СЕКРЕТНЫЙ_ОТВЕТ", vec![],
        ).unwrap();
        let plaintext = social_discussion::envelope_json(
            &social_discussion::DiscussionPayload::CommentSubmission {
                comment, post: post.clone(),
            }).unwrap();
        let sender = social_keys::EncryptionIdentity::generate([11; 32]).unwrap();
        let envelope = social_delivery::seal_payload(&plaintext, &sender.sender_material(),
            &social_delivery::RecipientKeyMaterial {
                fp: recipient.fingerprint().unwrap(),
                x25519_public_hex: recipient.x25519_public_hex().into(),
                pq_ek_b64: recipient.pq_ek_b64().into(), address: "peer@example.org".into(),
            }).unwrap();
        assert!(!serde_json::to_string(&envelope).unwrap().contains("СЕКРЕТНЫЙ_ОТВЕТ"));
        let result = st.receive_envelope_at(&envelope, 1234).unwrap();
        assert_eq!(result.kind.as_deref(), Some("discussion"));
        assert_eq!(result.outcome, "inserted");
        st.call(|app| {
            let items = app.outbox().due(1234);
            let items: Vec<_> = items.into_iter().filter(|item| item.to.is_some()).collect();
            assert_eq!(items.len(), 1, "одно подтверждение read-only получателю");
            let envelope: social_delivery::SealedEnvelope = serde_json::from_str(
                items[0].envelope.as_deref().unwrap()).unwrap();
            let plaintext = social_delivery::open_payload(
                &envelope, recipient.x25519_private_hex(), &envelope.from_x25519,
                recipient.pq_seed_hex()).unwrap();
            let social_discussion::DiscussionPayload::CommentAttestation(attested) =
                social_discussion::parse_envelope_json(&plaintext).unwrap()
                else { panic!("ожидалось подтверждение владельца") };
            assert_eq!(attested.ts, 1234);
            Ok(())
        }).unwrap();
        st.call(|app| {
            let target = social_discussion::PostRef::from_post(&post.post).unwrap();
            assert_eq!(app.discussion().comments_for(&target).len(), 1);
            assert_eq!(app.discussion().comments_for(&target)[0].comment.body, "СЕКРЕТНЫЙ_ОТВЕТ");
            Ok(())
        }).unwrap();
    }

    #[test]
    fn feed_and_discussion_survive_state_restart() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(LocalStore::new(dir.path().join("blobs")).unwrap());
        let app = SferaApp::new(Identity::from_seed(SEED).unwrap(), store.clone(),
            RetryPolicy::default(), Quota::new(60, 10_000, 10, 0));
        let st = SferaState::new(app, None).with_keys_dir(dir.path());
        let post = st.call(|app| Ok(app.publish_post(10, "Сохранённый пост", PostAudience {
            id: "family".into(), epoch: 1, spec: Audience::AllContacts,
        }, vec![], 10)?)).unwrap();
        let id = social_app::PostId::from_post(&post.post).unwrap();
        st.call(|app| Ok(app.receive_posts([post.clone()], 10))).unwrap();
        st.call(|app| Ok(app.comment_on_post(&id, None, 20, "Сохранённый ответ", vec![], 20)?)).unwrap();
        st.call(|app| Ok(app.react_to_post(&id, "❤️", false, 20)?)).unwrap();
        st.call(|app| st.persist_received_profiles(app)).unwrap();

        let restored = SferaState::new(SferaApp::new(Identity::from_seed(SEED).unwrap(), store,
            RetryPolicy::default(), Quota::new(60, 10_000, 10, 0)), None)
            .with_keys_dir(dir.path()).load_received_profiles().unwrap();
        restored.call(|app| {
            assert_eq!(app.feed_snapshot().len(), 1);
            let target = social_discussion::PostRef::from_post(&post.post).unwrap();
            assert_eq!(app.discussion().comments_for(&target).len(), 1);
            assert_eq!(app.discussion().reactions_for(&target).len(), 1);
            Ok(())
        }).unwrap();
    }

    /// Карточка продавца приходит тем же адресным конвертом, что и заказ:
    /// inbox обязан отличить её от профиля, положить в книгу и сохранить.
    #[test]
    fn business_card_envelope_is_routed_and_survives_restart() {
        const SELLER_SEED: &str = "0200000000000000000000000000000000000000000000000000000000000000";
        let dir = tempfile::tempdir().unwrap();
        let recipient = social_keys::EncryptionIdentity::generate([22; 32]).unwrap();
        let keys_dir = dir.path().join("keys");
        social_keys::save_at(&keys_dir, &recipient).unwrap();
        let store = Arc::new(LocalStore::new(dir.path().join("blobs")).unwrap());
        let app = SferaApp::new(
            Identity::from_seed(SEED).unwrap(),
            store.clone(),
            RetryPolicy::default(),
            Quota::new(60, 10_000, 10, 0),
        );
        let st = SferaState::new(app, None).with_keys_dir(keys_dir.clone());

        let seller = Identity::from_seed(SELLER_SEED).unwrap();
        let seller_fp = seller.author().fp.clone();
        let signed = social_business::BusinessCardV1::new(
            seller.author().clone(),
            1_000,
            social_business::BusinessCategory::Cafe,
            vec![],
            social_business::BusinessContacts { phone: None, email: None, address: None },
            vec![social_business::CatalogItem {
                sku: "coffee-1".into(),
                title: "Капучино".into(),
                price_kopecks: 29_900,
                in_stock: true,
            }],
            vec![],
            None,
        )
        .unwrap()
        .sign(seller.signing_seed())
        .unwrap();
        let plaintext = social_business::BusinessCardEnvelope::new(signed).to_json().unwrap();
        let sender = social_keys::EncryptionIdentity::generate([11; 32]).unwrap();
        let envelope = social_delivery::seal_payload(
            &plaintext,
            &sender.sender_material(),
            &social_delivery::RecipientKeyMaterial {
                fp: recipient.fingerprint().unwrap(),
                x25519_public_hex: recipient.x25519_public_hex().into(),
                pq_ek_b64: recipient.pq_ek_b64().into(),
                address: "peer@example.org".into(),
            },
        )
        .unwrap();

        let outcome = st.receive_envelope_at(&envelope, 1_234).unwrap();
        assert_eq!(outcome.kind.as_deref(), Some("business_card"));
        assert_eq!(outcome.event.as_deref(), Some("business_card"));
        assert_eq!(outcome.outcome, "inserted");
        st.call(|app| {
            assert_eq!(
                app.peer_business_card(&seller_fp).unwrap().card.catalog[0].sku,
                "coffee-1"
            );
            Ok::<(), CommandError>(())
        })
        .unwrap();

        // Повтор письма — дубль, а не вторая карточка.
        assert_eq!(st.receive_envelope_at(&envelope, 1_235).unwrap().outcome, "duplicate");

        // Принятый каталог переживает рестарт: подпись проверяется при чтении.
        let restored = SferaState::new(
            SferaApp::new(
                Identity::from_seed(SEED).unwrap(),
                store,
                RetryPolicy::default(),
                Quota::new(60, 10_000, 10, 0),
            ),
            None,
        )
        .with_keys_dir(keys_dir)
        .load_received_profiles()
        .unwrap();
        restored
            .call(|app| {
                assert_eq!(
                    app.peer_business_card(&seller_fp).unwrap().card.catalog[0].price_kopecks,
                    29_900
                );
                Ok::<(), CommandError>(())
            })
            .unwrap();
    }

    #[test]
    fn received_book_survives_new_state_and_profile_dto_has_avatar_id() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(LocalStore::new(dir.path().join("blobs")).unwrap());
        let app = SferaApp::new(
            Identity::from_seed(SEED).unwrap(), store.clone(),
            RetryPolicy::default(), Quota::new(60, 10_000, 10, 0),
        );
        let st = SferaState::new(app, None).with_keys_dir(dir.path());
        let blob_id = "44".repeat(32);
        let manifest = AvatarManifest {
            blob_id: blob_id.clone(), content_id: "received".into(), uri: "sha256-".to_string() + &blob_id,
            file_key_hex: "55".repeat(32), nonce_prefix_hex: "00".repeat(8),
            mime: "image/png".into(), size: 3, store_id: "local".into(), thumb: None, set_at: 1,
        };
        let identity = social_app::Identity::from_seed("02".repeat(32).as_str()).unwrap();
        let author = identity.author();
        let signed = social_profile::sign_profile(
            &"02".repeat(32),
            &ProfileV1::new(
                author.clone(), 1, "Persisted Peer", "",
                Some(social_app::AvatarRef { blob_id: storage_api::BlobId::from_bytes([0x44; 32]), mime: "image/png".into(), size: 3 }),
                Vec::new(),
            ).unwrap(),
        ).unwrap();
        st.call(|app| { app.receive_profile(signed.clone())?; Ok(()) }).unwrap();
        persistence::save_at(dir.path(), vec![signed.clone()], vec![], &HashMap::from([(social_profile::profile_id(&signed), manifest)]), vec![], vec![], vec![], None, None, vec![], vec![], vec![], vec![], false, false, vec![], &[], None, vec![]).unwrap();
        assert!(dir.path().join(persistence::FILE).exists());

        let restored = SferaState::new(
            SferaApp::new(Identity::from_seed(SEED).unwrap(), store,
                RetryPolicy::default(), Quota::new(60, 10_000, 10, 0)),
            None,
        ).with_keys_dir(dir.path()).load_received_profiles().unwrap();
        let profile = restored.call(|app| {
            let p = app.profile_of(&signed.profile.author.fp)
                .ok_or_else(|| CommandError::input("profile not restored"))?;
            let mut value = serde_json::to_value(p).map_err(CommandError::input)?;
            value["profile"]["avatar"]["profile_id"] = serde_json::Value::String(social_profile::profile_id(p));
            Ok(value)
        }).unwrap();
        assert_eq!(profile["profile"]["display_name"], "Persisted Peer");
        assert_eq!(profile["profile"]["avatar"]["profile_id"], social_profile::profile_id(&signed));
        let bytes = std::fs::read_to_string(dir.path().join(persistence::FILE)).unwrap();
        assert!(bytes.contains("Persisted Peer"));
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(dir.path().join(persistence::FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // Манифест восстановлен вместе с профилем: открытие не требует нового письма.
        assert_eq!(restored.received_avatars.lock().unwrap().len(), 1);
        let mut damaged: serde_json::Value = serde_json::from_str(&bytes).unwrap();
        damaged["profiles"][0]["sig"] = serde_json::Value::String("00".repeat(64));
        std::fs::write(dir.path().join(persistence::FILE), serde_json::to_vec(&damaged).unwrap()).unwrap();
        assert!(persistence::load_at(dir.path(), &mut SferaApp::new(
            Identity::from_seed(SEED).unwrap(), Arc::new(LocalStore::new(dir.path().join("other")).unwrap()),
            RetryPolicy::default(), Quota::new(60, 10_000, 10, 0),
        )).is_err());
    }

    #[tokio::test]
    async fn avatar_upload_returns_ref_without_key_and_remembers_manifest() {
        use base64::Engine as _;
        let dir = tempfile::tempdir().unwrap();
        let store = LocalStore::new(dir.path().join("blobs")).unwrap();
        let app = SferaApp::new(
            Identity::from_seed(SEED).unwrap(),
            Arc::new(store),
            RetryPolicy::default(),
            Quota::new(60, 10_000, 10, 0),
        );
        let st = SferaState::new(app, None).with_keys_dir(dir.path());
        let dto = upload_media(
            &st,
            "image/png".into(),
            base64::engine::general_purpose::STANDARD.encode(b"avatar bytes"),
        ).await.unwrap();
        social_library::remember_avatar_at(dir.path(), &dto.blob_id, 30).unwrap();
        let stored = social_library::avatar_at(dir.path()).unwrap().unwrap();
        assert_eq!(stored.blob_id, dto.blob_id);
        let blob_id = storage_api::BlobId::from_bytes(
            hex::decode(&dto.blob_id).unwrap().try_into().unwrap(),
        );
        let response = AvatarDto {
            v: API_VERSION,
            avatar: social_app::AvatarRef { blob_id, mime: dto.mime.clone(), size: dto.size },
        };
        let wire = serde_json::to_string(&response).unwrap();
        assert!(!wire.contains(&dto.file_key_hex));
        assert!(!wire.contains(&dto.uri));
        assert_eq!(response.avatar.blob_id.to_hex(), dto.blob_id);
    }

    #[test]
    fn profile_publication_dto_reports_delivery_counts() {
        let dto = ProfilePublicationDto::from(social_app::ProfilePublication {
            outcome: social_app::ProfileUpsertOutcome::Updated,
            sealed: 2,
            skipped: 1,
        });
        assert_eq!(dto.outcome, "updated");
        assert_eq!(dto.sealed, 2);
        assert_eq!(dto.skipped, 1);
    }

    #[test]
    fn version_check_rejects_foreign_wire() {
        assert_eq!(check(API_VERSION).map(|_| ()).map_err(|e| e.code), Ok(()));
        assert_eq!(check(API_VERSION + 1).unwrap_err().code, "version");
    }

    #[test]
    fn no_delivery_port_is_typed_error() {
        let st = state();
        let delivery: Result<Arc<dyn DeliveryPort>, CommandError> = st.delivery.clone()
            .ok_or_else(|| CommandError::new("transport", "no delivery port"));
        assert_eq!(delivery.err().map(|e| e.code), Some("transport".to_string()));
    }

    #[test]
    fn contacts_are_listed_after_put() {
        let st = state();
        let fp = social_app::Fingerprint::from_str("02:00:00:00:00:00:00:00:****");
        let record = ContactRecord::contact(
            fp.clone(),
            social_app::Role::Friend,
            vec!["close".into()],
            false,
        );
        st.call(|app| { app.put_contact(record); Ok(()) }).unwrap();
        let listed: Vec<serde_json::Value> = st
            .call(|app| {
                app.contacts().contacts()
                    .map(|c| serde_json::to_value(c).map_err(CommandError::input))
                    .collect()
            })
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["fp"], serde_json::json!(fp.as_str()));
        assert_eq!(listed[0]["role"], serde_json::json!("friend"));
    }

    #[test]
    fn role_options_come_from_rights_not_ui() {
        let options = role_options();
        assert_eq!(options.len(), 4);
        assert_eq!(options[0].value, "close");
        assert!(options[0].can_view_history);
        // У знакомого история выключена дефолтом, а profile — краткий.
        let acquaintance = options.iter().find(|o| o.value == "acquaintance").unwrap();
        assert!(acquaintance.can_view_media);
        assert!(!acquaintance.can_view_history);
        assert_eq!(acquaintance.profile, "brief");
        let restricted = options.iter().find(|o| o.value == "restricted").unwrap();
        assert!(!restricted.can_view_media);
        assert_eq!(restricted.profile, "none");
    }

    #[test]
    fn set_contact_role_command_changes_only_role() {
        let st = state();
        let fp = social_app::Fingerprint::from_str("02:00:00:00:00:00:00:00:****");
        st.call(|app| {
            app.put_contact(ContactRecord::contact(
                fp.clone(),
                social_app::Role::Friend,
                vec!["work".into()],
                true,
            ));
            Ok(())
        }).unwrap();

        let req = SetContactRoleDto {
            v: API_VERSION,
            fp: fp.clone(),
            role: social_app::Role::Restricted,
        };
        // Тело команды вызывается напрямую: tauri::State вне рантайма не создать.
        st.call(|app| app.set_contact_role(&req.fp, req.role)
            .map_err(|e| CommandError::input(format!("{e:?}")))).unwrap();

        let listed: Vec<serde_json::Value> = st.call(|app| {
            app.contacts().contacts()
                .map(|c| serde_json::to_value(c).map_err(CommandError::input))
                .collect()
        }).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["role"], serde_json::json!("restricted"));
        assert_eq!(listed[0]["state"], serde_json::json!("contact"));
        assert_eq!(listed[0]["history_granted"], serde_json::json!(true));
    }

    #[test]
    fn audience_options_are_post_ready() {
        let st = state();
        let fp = social_app::Fingerprint::from_str("02:00:00:00:00:00:00:00:****");
        let fp_str = fp.as_str().to_string();
        st.call(|app| { app.create_audience("sphere_close", vec![fp]); Ok(()) }).unwrap();
        let options: Vec<PostAudience> = st
            .call(|app| {
                Ok(app.audiences()
                    .map(|k| {
                        let id = k.audience_id().to_string();
                        PostAudience {
                            id: id.clone(),
                            epoch: k.epoch(),
                            spec: social_app::Audience::Sphere { id },
                        }
                    })
                    .collect())
            })
            .unwrap();
        assert_eq!(options.len(), 1);
        assert_eq!(options[0].id, "sphere_close");
        assert_eq!(options[0].epoch, 1);
        assert_eq!(options[0].spec, social_app::Audience::Sphere { id: "sphere_close".into() });

        // Состав для UI: отпечатки и эпоха, без ключей.
        let members: Vec<String> = st
            .call(|app| {
                Ok(app
                    .audience("sphere_close")
                    .expect("audience")
                    .members()
                    .map(str::to_string)
                    .collect())
            })
            .unwrap();
        assert_eq!(members, vec![fp_str]);
    }

    #[tokio::test]
    async fn library_range_command_returns_clamped_plaintext() {
        use base64::Engine as _;
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(LocalStore::new(dir.path().join("blobs")).unwrap());
        let plaintext: Vec<u8> = (0..25u32).map(|i| (i % 251) as u8).collect();
        let up = social_upload::upload_encrypted(store.as_ref(), "video/mp4", &plaintext)
            .await
            .unwrap();
        social_library::remember_at(dir.path(), &up, 1).unwrap();

        let app = SferaApp::new(
            Identity::from_seed(SEED).unwrap(),
            store,
            RetryPolicy::default(),
            Quota::new(60, 10_000, 10, 0),
        );
        let st = SferaState::new(app, None).with_keys_dir(dir.path());

        let dto = library_open_range(&st, LibraryRangeRequestDto {
            v: API_VERSION,
            blob_id: up.blob_id.clone(),
            start: 5,
            end: Some(19),
        })
        .await
        .unwrap()
        .expect("range");
        assert_eq!(dto.v, API_VERSION);
        assert_eq!((dto.start, dto.end, dto.size), (5, 19, 25));
        assert_eq!(dto.mime, "video/mp4");
        let got = base64::engine::general_purpose::STANDARD
            .decode(&dto.data_base64)
            .unwrap();
        assert_eq!(got, plaintext[5..19]);

        // Открытый конец клампится к размеру plaintext.
        let tail = library_open_range(&st, LibraryRangeRequestDto {
            v: API_VERSION,
            blob_id: up.blob_id.clone(),
            start: 22,
            end: None,
        })
        .await
        .unwrap()
        .expect("tail");
        assert_eq!((tail.start, tail.end), (22, 25));

        // Чужая версия и невалидные границы не доходят до хранилища.
        let err = library_open_range(&st, LibraryRangeRequestDto {
            v: API_VERSION + 1,
            blob_id: up.blob_id.clone(),
            start: 0,
            end: Some(1),
        })
        .await
        .unwrap_err();
        assert_eq!(err.code, "version");
        let err = library_open_range(&st, LibraryRangeRequestDto {
            v: API_VERSION,
            blob_id: up.blob_id,
            start: 10,
            end: Some(5),
        })
        .await
        .unwrap_err();
        assert_eq!(err.code, "input");
    }

    #[test]
    fn handles_only_own_commands() {
        assert!(handles("social_library_open_range"));
        assert!(handles("social_feed"));
        assert!(handles("social_audiences"));
        assert!(!handles("social_companion_action"));
        assert!(!handles("not_a_command"));
    }

    #[test]
    fn panic_is_converted_to_typed_error() {
        let st = state();
        let r: Result<(), CommandError> = st.call(|_| panic!("boom"));
        assert_eq!(r.unwrap_err().code, "panic");
    }

    /// Шаблон автоответа — настройка, которая переживает рестарт.
    /// Иначе «включил автоответ» тихо отключается после перезапуска.
    #[test]
    fn auto_reply_templates_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let state = SferaState::new(
            SferaApp::new(
                Identity::from_seed(SEED).unwrap(),
                Arc::new(LocalStore::new(dir.path().join("blobs")).unwrap()),
                RetryPolicy::default(),
                Quota::new(60, 10_000, 10, 0),
            ),
            None,
        )
        .with_keys_dir(dir.path().to_path_buf());

        state
            .call(|app| {
                app.set_auto_reply(None, "принят");
                app.set_auto_reply(Some("торт".into()), "торт в работе");
                Ok(())
            })
            .unwrap();
        state.call(|app| state.persist_received_profiles(app)).unwrap();

        let restored = SferaState::new(
            SferaApp::new(
                Identity::from_seed(SEED).unwrap(),
                Arc::new(LocalStore::new(dir.path().join("blobs2")).unwrap()),
                RetryPolicy::default(),
                Quota::new(60, 10_000, 10, 0),
            ),
            None,
        )
        .with_keys_dir(dir.path().to_path_buf())
        .load_received_profiles()
        .unwrap();

        let rules = restored.call(|app| Ok(app.auto_reply_rules().to_vec())).unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(
            restored
                .call(|app| Ok(app.auto_reply_rules().first().and_then(|r| r.label.clone())))
                .unwrap(),
            None,
            "запасной шаблон на месте"
        );
    }

    /// Общий inbox обязан распознавать конверт заказа. Иначе событие
    /// проваливается в приём профиля и теряется с чужой ошибкой.
    #[test]
    fn order_envelope_is_recognised_by_generic_inbox() {
        let client_dir = tempfile::tempdir().unwrap();
        let seller_dir = tempfile::tempdir().unwrap();
        let seller_seed = "0200000000000000000000000000000000000000000000000000000000000002";
        let seller_pub = social_model::post::public_key_hex(seller_seed).unwrap();
        let seller_fp = social_model::Fingerprint::from_public_key_hex(&seller_pub).unwrap();
        let seller_enc = social_keys::EncryptionIdentity::generate([2u8; 32]).unwrap();
        let client_enc = social_keys::EncryptionIdentity::generate([1u8; 32]).unwrap();
        social_keys::save_at(seller_dir.path(), &seller_enc).unwrap();

        let client = SferaState::new(
            SferaApp::new(
                Identity::from_seed(SEED).unwrap(),
                Arc::new(LocalStore::new(client_dir.path()).unwrap()),
                RetryPolicy::default(),
                Quota::new(60, 10_000, 10, 0),
            ),
            None,
        )
        .with_keys_dir(client_dir.path().to_path_buf());
        let seller = SferaState::new(
            SferaApp::new(
                Identity::from_seed(seller_seed).unwrap(),
                Arc::new(LocalStore::new(seller_dir.path()).unwrap()),
                RetryPolicy::default(),
                Quota::new(60, 10_000, 10, 0),
            ),
            None,
        )
        .with_keys_dir(seller_dir.path().to_path_buf());

        let envelope = client
            .call(|app| {
                app.set_encryption_identity(client_enc.sender_material());
                app.merge_link_contacts([social_link::LinkedContact {
                    fp: seller_fp.clone(),
                    pub_key: seller_pub.clone(),
                    label: String::new(),
                    x25519_pub: seller_enc.x25519_public_hex().to_string(),
                    pq_ek: seller_enc.pq_ek_b64().to_string(),
                    address: "seller@example.org".into(),
                }]);
                let request = app.create_order_to(
                    1_000,
                    vec![social_orders::OrderItem {
                        sku: "coffee-1".into(),
                        quantity: 1,
                    }],
                    None,
                    None,
                    Some(seller_fp.as_str()),
                )?;
                app.deliver_order(&request.event.order_id, 1_050)?;
                let wire = app
                    .outbox()
                    .due(1_050)
                    .first()
                    .and_then(|item| item.envelope.clone())
                    .ok_or_else(|| CommandError::input("no order envelope"))?;
                Ok(serde_json::from_str(&wire).unwrap())
            })
            .unwrap();

        let first = seller.receive_envelope_at(&envelope, 1_060).unwrap();
        assert_eq!(first.kind.as_deref(), Some("order"));
        assert_eq!(first.event.as_deref(), Some("order"));
        assert_eq!(first.outcome, "inserted");

        let again = seller.receive_envelope_at(&envelope, 1_070).unwrap();
        assert_eq!(again.outcome, "duplicate", "повтор не меняет очередь");
    }

    /// Отчёт о доставке должен переживать рестарт: иначе автор после каждого
    /// запуска снова видит «всё доставлено».
    #[test]
    fn delivery_report_survives_restart() {
        use social_app::{Audience, PostAudience};
        use social_contacts::ContactRecord;
        use social_rights::Role;

        let dir = tempfile::tempdir().unwrap();
        let peer_seed = "0200000000000000000000000000000000000000000000000000000000000002";
        let peer_pub = social_model::post::public_key_hex(peer_seed).unwrap();
        let peer_fp = social_model::Fingerprint::from_public_key_hex(&peer_pub).unwrap();

        let mut app = SferaApp::new(
            Identity::from_seed(SEED).unwrap(),
            Arc::new(LocalStore::new(dir.path().join("blobs")).unwrap()),
            RetryPolicy::default(),
            Quota::new(60, 10_000, 10, 0),
        );
        let enc = social_keys::EncryptionIdentity::generate([7u8; 32]).unwrap();
        app.set_encryption_identity(enc.sender_material());
        app.put_contact(ContactRecord::contact(
            peer_fp.clone(),
            Role::Friend,
            vec![],
            true,
        ));
        // Материала доставки нет — конверт не построить, получатель пропущен.
        app.merge_link_contacts([social_link::LinkedContact {
            fp: peer_fp.clone(),
            pub_key: peer_pub,
            label: String::new(),
            x25519_pub: String::new(),
            pq_ek: String::new(),
            address: String::new(),
        }]);
        app.set_delivery_analytics(true);
        let post = app
            .publish_post(
                1_000,
                "Пост",
                PostAudience {
                    id: "friends".into(),
                    epoch: 1,
                    spec: Audience::Selected {
                        fps: vec![peer_fp.clone()],
                    },
                },
                vec![],
                1_000,
            )
            .unwrap();
        let post_id = social_app::PostId::from_post(&post.post).unwrap().to_hex();
        assert_eq!(app.delivery_report(&post_id).unwrap().skipped, 1);

        persistence::save_at(
            dir.path(),
            vec![],
            app.feed_snapshot(),
            &HashMap::new(),
            vec![],
            vec![],
            app.orders_snapshot(),
            None,
            None,
            vec![],
            app.staff_snapshot(),
            app.audit_snapshot(),
            app.receipts_snapshot(),
            app.require_receipt_enabled(),
            app.delivery_analytics_enabled(),
            app.delivery_snapshot(),
            app.auto_reply_rules(),
            app.payment_provider().map(|a| a.pub_key.as_str()),
            app.refunds_snapshot(),
        )
        .unwrap();

        let restored = SferaState::new(
            SferaApp::new(
                Identity::from_seed(SEED).unwrap(),
                Arc::new(LocalStore::new(dir.path().join("blobs")).unwrap()),
                RetryPolicy::default(),
                Quota::new(60, 10_000, 10, 0),
            ),
            None,
        )
        .with_keys_dir(dir.path().to_path_buf())
        .load_received_profiles()
        .unwrap();

        let report = restored
            .call(|app| Ok(app.delivery_report(&post_id)))
            .unwrap()
            .expect("отчёт должен переживать рестарт");
        assert_eq!((report.sealed, report.skipped), (0, 1));
        assert_eq!(report.recipients.len(), 1, "согласие было включено");
        assert_eq!(report.recipients[0].fp, peer_fp.as_str());
    }

    /// E2E платного видео (план, Task 5.3a): SKU → оффер-ссылка → заказ →
    /// авто-счёт → квитанция → авто-грант → доставка конвертом → импорт
    /// пакета получателем → play. Ни один шаг не подменён ручной выдачей:
    /// цепочка идёт тем же путём, что в приложении (без ffmpeg — запись-фикстура).
    #[test]
    fn paid_video_offer_order_auto_grant_delivery_import_play_end_to_end() {
        use video_manifest::{
            manifest_id, sign_manifest, VideoManifestV1, VideoRendition, MANIFEST_KIND, MANIFEST_VERSION,
        };
        use video_policy::{VideoCapabilities, VideoPolicy};
        use video_store::{save_locators, save_record, VideoRecord, STORE_VERSION};
        const BUYER_SEED: &str = "0200000000000000000000000000000000000000000000000000000000000002";
        const PROVIDER_SEED: &str = "0400000000000000000000000000000000000000000000000000000000000004";
        const NOW: u64 = 1_000;
        const PRICE: u64 = 14_900;
        const DAYS: u32 = 30;

        let author_dir = tempfile::tempdir().unwrap();
        let buyer_dir = tempfile::tempdir().unwrap();
        let author_enc = social_keys::EncryptionIdentity::generate([31u8; 32]).unwrap();
        let buyer_enc = social_keys::EncryptionIdentity::generate([41u8; 32]).unwrap();
        social_keys::save_at(&author_dir.path().join("keys"), &author_enc).unwrap();
        social_keys::save_at(&buyer_dir.path().join("keys"), &buyer_enc).unwrap();

        let author_state = SferaState::new(
            SferaApp::new(
                Identity::from_seed(SEED).unwrap(),
                Arc::new(LocalStore::new(author_dir.path().join("blobs")).unwrap()),
                RetryPolicy::default(),
                Quota::new(60, 200_000, 10, 0),
            ),
            None,
        )
        .with_keys_dir(author_dir.path().join("keys"));
        let buyer_state = SferaState::new(
            SferaApp::new(
                Identity::from_seed(BUYER_SEED).unwrap(),
                Arc::new(LocalStore::new(buyer_dir.path().join("blobs")).unwrap()),
                RetryPolicy::default(),
                Quota::new(60, 200_000, 10, 0),
            ),
            None,
        )
        .with_keys_dir(buyer_dir.path().join("keys"));
        let author_fp = author_state.call(|app| Ok(app.identity().fingerprint().clone())).unwrap();
        let buyer_fp = buyer_state.call(|app| Ok(app.identity().fingerprint().clone())).unwrap();
        let author_pub = social_model::post::public_key_hex(SEED).unwrap();
        author_state
            .call(|app| {
                app.set_encryption_identity(author_enc.sender_material());
                app.set_link_contacts(vec![social_link::LinkedContact {
                    fp: buyer_fp.clone(),
                    pub_key: String::new(),
                    label: String::new(),
                    x25519_pub: buyer_enc.x25519_public_hex().into(),
                    pq_ek: buyer_enc.pq_ek_b64().into(),
                    address: "buyer@example.org".into(),
                }]);
                Ok(())
            })
            .unwrap();
        buyer_state
            .call(|app| {
                app.set_encryption_identity(buyer_enc.sender_material());
                app.set_link_contacts(vec![social_link::LinkedContact {
                    fp: author_fp.clone(),
                    pub_key: author_pub.clone(),
                    label: String::new(),
                    x25519_pub: author_enc.x25519_public_hex().into(),
                    pq_ek: author_enc.pq_ek_b64().into(),
                    address: "author@example.org".into(),
                }]);
                Ok(())
            })
            .unwrap();

        // Владелец публикует платное видео (фикстура: тот же manifest/policy/record,
        // что у publish_at, но без запуска ffmpeg — формат проверяется подписью).
        let author_keys = author_state.keys_dir().to_path_buf();
        let blob_id = storage_api::BlobId::from_bytes([0xaa; 32]);
        let mut policy = VideoPolicy::private(author_fp.as_str(), NOW);
        policy.visibility = video_policy::VideoVisibility::Subscribers;
        policy.channel_id = Some("cafe".into());
        policy.capabilities = VideoCapabilities::public_read();
        policy.constraints.paid_required = true;
        let manifest = VideoManifestV1 {
            v: MANIFEST_VERSION,
            kind: MANIFEST_KIND.into(),
            author: social_model::Author::from_public_key_hex(&author_pub).unwrap(),
            ts: NOW,
            title: "Paid lesson".into(),
            description: String::new(),
            duration_ms: 1_000,
            width: 640,
            height: 360,
            renditions: vec![VideoRendition {
                name: "360p-mp4".into(),
                mime: "video/mp4".into(),
                blob_id: Some(blob_id),
                playlist_blob_id: None,
                init_blob_id: None,
                segments: Vec::new(),
                width: 640,
                height: 360,
                bitrate_bps: 600_000,
                size: 100,
            }],
            poster_blob_id: None,
            storyboard_blob_id: None,
            captions: Vec::new(),
            chapters: Vec::new(),
            policy_hash: policy.hash(),
        };
        let signed = sign_manifest(SEED, &manifest).unwrap();
        let video_id = manifest_id(&signed.manifest).unwrap();
        save_record(
            &author_keys,
            &VideoRecord {
                v: STORE_VERSION,
                video_id: video_id.clone(),
                manifest: signed,
                policy: policy.clone(),
                file_key_hex: "11".repeat(32),
                grants: Vec::new(),
                received: false,
                imported_at: NOW,
            },
        )
        .unwrap();
        save_locators(
            &author_keys,
            &video_id,
            &[storage_api::Locator {
                store_id: "local".into(),
                uri: "/tmp/not-used".into(),
                blob_id,
            }],
        )
        .unwrap();

        // Цена: владелец выставил SKU, витрина отдаёт оффер-ссылку.
        let sku = video::set_sku_at(
            &author_keys,
            SEED,
            author_fp.as_str(),
            video::VideoSkuSetRequest {
                v: API_VERSION,
                video_id: video_id.clone(),
                price_kopecks: PRICE,
                period_days: DAYS,
                now: NOW,
            },
        )
        .unwrap();
        assert!(sku.active);
        let offers = video::offers_at(&author_keys).unwrap();
        let offer = offers
            .iter()
            .find(|o| o.video_id == video_id)
            .expect("видео с ценой попало в витрину");
        let parsed = video::parse_offer_link(&offer.offer_link).unwrap();
        assert_eq!(parsed.video_id, video_id);
        assert_eq!(parsed.price_kopecks, PRICE);

        // Покупатель открывает оффер-ссылку и создаёт заказ; заказ уезжает почтой.
        let event = buyer_state
            .mutate(|app| {
                create_order_from_dto(
                    app,
                    OrderRequestDto {
                        v: API_VERSION,
                        ts: 1_100,
                        items: vec![social_orders::OrderItem {
                            sku: parsed.sku.clone(),
                            quantity: 1,
                        }],
                        slot: None,
                        note: Some(format!("video offer {}", parsed.video_id)),
                        to: Some(parsed.owner_fp.clone()),
                    },
                )
            })
            .unwrap();
        let order_id = event.order_id.clone();
        buyer_state
            .call(|app| {
                app.deliver_order(&order_id, 1_100)
                    .map(|_| ())
                    .map_err(CommandError::from)
            })
            .unwrap();
        let order_env: social_delivery::SealedEnvelope = buyer_state
            .call(|app| {
                let item = app
                    .outbox()
                    .due(1_150)
                    .into_iter()
                    .find(|item| item.to.as_deref() == Some("author@example.org"))
                    .ok_or_else(|| CommandError::backend("order envelope is not queued"))?;
                serde_json::from_str(item.envelope.as_deref().unwrap_or_default())
                    .map_err(|e| CommandError::backend(e.to_string()))
            })
            .unwrap();
        let received = author_state.receive_envelope_at(&order_env, 1_150).unwrap();
        assert_eq!(received.kind.as_deref(), Some("order"));

        // Фоновая обработка сама принимает заявку и выставляет счёт по SKU.
        let invoiced = auto_grant_video_orders(&author_state, 1_200).unwrap();
        assert_eq!(invoiced.invoiced, 1, "заявка получает счёт по цене SKU");

        // Платёж подтверждён квитанцией провайдера — заказ становится покупкой.
        let provider = Identity::from_seed(PROVIDER_SEED).unwrap().author().clone();
        let receipt = social_receipt::PaymentReceiptV1::new(
            order_id.clone(),
            author_fp.as_str(),
            "yk-video-e2e-1",
            PRICE,
            social_receipt::DEFAULT_CURRENCY,
            1_300,
            provider.clone(),
        )
        .unwrap()
        .sign(PROVIDER_SEED)
        .unwrap();
        author_state
            .call(|app| {
                app.set_payment_provider(provider.clone());
                app.attach_payment_proof(order_id.clone(), receipt, &provider, 1_310)
                    .map_err(CommandError::from)?;
                Ok(())
            })
            .unwrap();

        // Авто-грант выдаёт адресный грант и ставит пакет в исходящие.
        let granted = auto_grant_video_orders(&author_state, 1_400).unwrap();
        assert_eq!((granted.granted, granted.failed), (1, 0));
        let again = auto_grant_video_orders(&author_state, 1_410).unwrap();
        assert_eq!(
            (again.granted, again.already),
            (0, 1),
            "один платёж — одна выдача: повторный проход не плодит гранты"
        );

        // Пакет доступа едет тому, кто заплатил, и принимается как обычная почта.
        let access_env: social_delivery::SealedEnvelope = author_state
            .call(|app| {
                let item = app
                    .outbox()
                    .due(1_450)
                    .into_iter()
                    .find(|item| item.to.as_deref() == Some("buyer@example.org"))
                    .ok_or_else(|| CommandError::backend("video access envelope is not queued"))?;
                serde_json::from_str(item.envelope.as_deref().unwrap_or_default())
                    .map_err(|e| CommandError::backend(e.to_string()))
            })
            .unwrap();
        let accepted = buyer_state.receive_envelope_at(&access_env, 1_450).unwrap();
        assert_eq!(accepted.kind.as_deref(), Some("video_access"));

        // Получатель видит видео в inbox и открывает его плеером.
        let inbox = video::inbox_at(buyer_state.keys_dir()).unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].video_id, video_id);
        let play = video::inbox_play_at(
            buyer_state.keys_dir(),
            buyer_fp.as_str(),
            buyer_enc.x25519_private_hex(),
            buyer_enc.pq_seed_hex(),
            video::VideoInboxPlayRequest {
                v: API_VERSION,
                video_id: video_id.clone(),
                now: 1_500,
                password: None,
                link_secret: None,
            },
        )
        .unwrap();
        assert!(play.url.contains(&video_id));
        let saved = video_store::load_record(buyer_state.keys_dir(), &video_id)
            .unwrap()
            .expect("полученное видео материализовано в video-store");
        assert!(saved.received);
        assert_eq!(saved.grants.len(), 1);
        assert_eq!(saved.grants[0].grant.subject, order_id);
        assert_eq!(
            saved.grants[0].grant.expires_at,
            Some(1_400 + u64::from(DAYS) * 86_400),
            "срок доступа — дни из заказа от момента выдачи"
        );
    }
}


#[cfg(test)]
mod blocked_filter_tests {
    use super::visible_entries;
    use std::collections::BTreeSet;

    const ME: &str = "3300000000000000000000000000000000000000000000000000000000000000";
    const PEER: &str = "4400000000000000000000000000000000000000000000000000000000000000";
    const THIRD: &str = "5500000000000000000000000000000000000000000000000000000000000000";

    fn entry(seed: &str, ts: u64, body: &str) -> ::social_feed::FeedEntry {
        let post = ::social_post::compose(
            seed,
            ts,
            body.to_string(),
            ::social_post::PostAudience {
                id: "circle".into(),
                epoch: 1,
                spec: ::social_rights::Audience::Sphere { id: "circle".into() },
            },
            vec![],
        )
        .unwrap();
        ::social_feed::FeedEntry::new(post, ts).unwrap()
    }

    #[test]
    fn blocked_author_posts_are_hidden_and_others_stay() {
        let peer = entry(PEER, 1_800_000_000, "от пира");
        let third = entry(THIRD, 1_800_000_001, "от третьего");
        let mut blocked = BTreeSet::new();
        blocked.insert(peer.post.post.author.fp.as_str().to_string());

        let shown = visible_entries(vec![&peer, &third], &blocked);
        let bodies: Vec<&str> = shown.iter().map(|e| e.post.post.body.as_str()).collect();
        assert_eq!(bodies, vec!["от третьего"], "пост заблокированного не показывается, остальные — да");
    }

    /// Инструмент приёмки, а не проверка: печатает подписанный пост «чужого»
    /// автора, чтобы на устройстве прогнать жалобу и блокировку без второй
    /// установки и без почты.
    /// Запуск: cargo test --lib mint_foreign_post -- --ignored --nocapture
    #[test]
    #[ignore]
    fn mint_foreign_post() {
        let post = ::social_post::compose(
            PEER,
            1_800_000_500,
            "Пост чужого автора для приёмки блокировки".to_string(),
            ::social_post::PostAudience {
                id: "circle".into(),
                epoch: 1,
                spec: ::social_rights::Audience::Sphere { id: "circle".into() },
            },
            vec![],
        )
        .unwrap();
        println!("FOREIGN_POST_JSON={}", serde_json::to_string(&post).unwrap());
    }

    /// Требование магазина (UGC §3.5): блокировка действует после перезапуска.
    /// Проверяем именно последовательность «записали на диск → прочитали заново →
    /// лента по-прежнему скрывает», а не только полярность фильтра в памяти.
    #[test]
    fn block_survives_reload_and_keeps_hiding_posts() {
        let peer = entry(PEER, 1_800_000_000, "от пира");
        let third = entry(THIRD, 1_800_000_001, "от третьего");

        let dir = std::env::temp_dir().join(format!("sfera-blocked-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let mut blocked = BTreeSet::new();
        blocked.insert(peer.post.post.author.fp.as_str().to_string());
        super::blocked::save_at(&dir, &blocked).unwrap();

        // «Перезапуск»: состояние читается с диска заново.
        let restored = super::blocked::load_at(&dir).unwrap();
        assert_eq!(restored, blocked, "список блокировок пережил перезапуск");

        let shown = visible_entries(vec![&peer, &third], &restored);
        assert_eq!(shown.len(), 1, "виден только незаблокированный автор");
        assert_eq!(shown[0].post.post.body, "от третьего");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn empty_block_list_shows_everything() {
        let peer = entry(PEER, 1_800_000_000, "от пира");
        let mine = entry(ME, 1_800_000_002, "мой пост");
        let shown = visible_entries(vec![&peer, &mine], &BTreeSet::new());
        assert_eq!(shown.len(), 2);
    }

    #[test]
    fn blocking_everyone_empties_the_feed() {
        let peer = entry(PEER, 1_800_000_000, "от пира");
        let third = entry(THIRD, 1_800_000_001, "от третьего");
        let blocked: BTreeSet<String> = [&peer, &third]
            .iter()
            .map(|e| e.post.post.author.fp.as_str().to_string())
            .collect();
        assert!(visible_entries(vec![&peer, &third], &blocked).is_empty());
    }
}
