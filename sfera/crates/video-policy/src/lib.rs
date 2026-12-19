//! Vault Sfera — чистые правила доступа к видео (ADR-013).
//!
//! Никакого состояния, ввода-вывода и ключей: `evaluate` принимает политику
//! владельца и контекст зрителя и возвращает решение. JS только показывает
//! результат, а криптографическая часть (выдача ключа) — в `video-grant`.

use serde::{Deserialize, Serialize};
use sha2::Digest;
use social_rights::RelationState;

/// Видимость видео. Пароль, оплата и срок — отдельные ограничения, а не
/// значения видимости: владелец может захотеть «публично, но по паролю».
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoVisibility {
    Public,
    Unlisted,
    Contacts,
    Spheres,
    Selected,
    Subscribers,
    Private,
}

/// Что зритель хочет сделать с видео.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoAction {
    View,
    Download,
    Embed,
    Comment,
    React,
    ShareLink,
    ManageGrants,
    Edit,
    Delete,
    ViewStats,
}

/// Роль зрителя относительно видео. Владелец и редактор — доверенные роли,
/// остальные проверяются политикой.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoRole {
    Owner,
    Editor,
    Viewer,
}

/// Возможности, выданные политикой. По умолчанию ничего: «private» не даёт
/// скачивания или комментариев само по себе.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoCapabilities {
    pub view: bool,
    pub download: bool,
    pub embed: bool,
    pub comment: bool,
    pub react: bool,
    pub share_link: bool,
}

impl VideoCapabilities {
    pub const fn none() -> Self {
        Self {
            view: false,
            download: false,
            embed: false,
            comment: false,
            react: false,
            share_link: false,
        }
    }

    /// Публичный просмотр: только чтение. Реакции/комментарии/скачивание
    /// включаются владельцем явно.
    pub const fn public_read() -> Self {
        Self {
            view: true,
            download: false,
            embed: false,
            comment: false,
            react: false,
            share_link: true,
        }
    }

    pub const fn owner_all() -> Self {
        Self {
            view: true,
            download: true,
            embed: true,
            comment: true,
            react: true,
            share_link: true,
        }
    }

    /// Редактор помогает с контентом, но не распоряжается грантами и не удаляет
    /// видео: это остаётся владельцу.
    pub const fn editor() -> Self {
        Self {
            view: true,
            download: true,
            embed: true,
            comment: true,
            react: true,
            share_link: true,
        }
    }

    pub const fn has(&self, action: VideoAction) -> bool {
        match action {
            VideoAction::View => self.view,
            VideoAction::Download => self.download,
            VideoAction::Embed => self.embed,
            VideoAction::Comment => self.comment,
            VideoAction::React => self.react,
            VideoAction::ShareLink => self.share_link,
            VideoAction::ManageGrants | VideoAction::Edit => false,
            VideoAction::Delete | VideoAction::ViewStats => false,
        }
    }
}

/// Ограничения политики. `expires_at` — Unix-время (секунды), включительно:
/// в момент `now >= expires_at` доступ уже закрыт.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoConstraints {
    #[serde(default)]
    pub expires_at: Option<u64>,
    #[serde(default)]
    pub allowed_origins: Vec<String>,
    #[serde(default)]
    pub password_required: bool,
    #[serde(default)]
    pub paid_required: bool,
}

/// Политика владельца. `owner_fp` — отпечаток ключа владельца; `spheres` и
/// `selected_fps` имеют смысл только для соответствующей видимости.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoPolicy {
    pub owner_fp: String,
    pub visibility: VideoVisibility,
    #[serde(default)]
    pub spheres: Vec<String>,
    #[serde(default)]
    pub selected_fps: Vec<String>,
    /// Канал, подписчики которого видны при `visibility = subscribers`.
    #[serde(default)]
    pub channel_id: Option<String>,
    pub capabilities: VideoCapabilities,
    #[serde(default)]
    pub constraints: VideoConstraints,
    pub updated_at: u64,
    #[serde(default)]
    pub previous_policy_hash: Option<String>,
}

impl VideoPolicy {
    /// Канонический SHA-256 политики (hex). Им подписываются манифест и
    /// гранты; изменение видимости/прав/ограничений меняет хеш и инвалидирует
    /// старые гранты. Форма — детерминированная JSON-сериализация полей.
    pub fn hash(&self) -> String {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        hex::encode(sha2::Sha256::digest(&bytes))
    }

    /// Новая политика «только владелец»: ничего лишнего по умолчанию.
    pub fn private(owner_fp: impl Into<String>, now: u64) -> Self {
        Self {
            owner_fp: owner_fp.into(),
            visibility: VideoVisibility::Private,
            spheres: Vec::new(),
            selected_fps: Vec::new(),
            channel_id: None,
            capabilities: VideoCapabilities::none(),
            constraints: VideoConstraints::default(),
            updated_at: now,
            previous_policy_hash: None,
        }
    }
}

/// Контекст зрителя. `link_access`/`password_unlocked`/`paid_entitlement`
/// подготовлены слоем грантов: политика не проверяет секреты сама.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewerContext {
    pub viewer_fp: Option<String>,
    pub role: VideoRole,
    pub relation: RelationState,
    pub spheres: Vec<String>,
    #[serde(default)]
    pub subscribed_channels: Vec<String>,
    pub link_access: bool,
    pub password_unlocked: bool,
    pub paid_entitlement: bool,
    pub now: u64,
}

impl ViewerContext {
    /// Анонимный зритель без ссылки/пароля/оплаты.
    pub fn anonymous(now: u64) -> Self {
        Self {
            viewer_fp: None,
            role: VideoRole::Viewer,
            relation: RelationState::None,
            spheres: Vec::new(),
                        subscribed_channels: Vec::new(),
            link_access: false,
            password_unlocked: false,
            paid_entitlement: false,
            now,
        }
    }

    /// Принятый контакт с отпечатком и (опционально) сферами.
    pub fn contact(fp: impl Into<String>, spheres: Vec<String>, now: u64) -> Self {
        Self {
            viewer_fp: Some(fp.into()),
            role: VideoRole::Viewer,
            relation: RelationState::Contact,
            spheres,
            subscribed_channels: Vec::new(),
            link_access: false,
            password_unlocked: false,
            paid_entitlement: false,
            now,
        }
    }
}

/// Причина отказа. Она нужна UI, чтобы сказать «нужна ссылка», «нужен пароль»
/// или «доступ истёк», а не просто «нельзя».
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoDenyReason {
    Blocked,
    NotOwner,
    NotContact,
    NotInSpheres,
    NotSelected,
    NotSubscriber,
    LinkRequired,
    PasswordRequired,
    PaymentRequired,
    Expired,
    Private,
    ActionDisabled,
    EmbedDisabled,
    OriginNotAllowed,
}

/// Решение по просмотру: можно ли и какие возможности доступны.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoAccess {
    pub granted: bool,
    pub role: VideoRole,
    pub capabilities: VideoCapabilities,
    pub deny: Option<VideoDenyReason>,
}

impl VideoAccess {
    pub fn deny(reason: VideoDenyReason) -> Self {
        Self {
            granted: false,
            role: VideoRole::Viewer,
            capabilities: VideoCapabilities::none(),
            deny: Some(reason),
        }
    }

    pub fn allow(capabilities: VideoCapabilities, role: VideoRole) -> Self {
        Self {
            granted: true,
            role,
            capabilities,
            deny: None,
        }
    }

    pub fn allows(&self, action: VideoAction) -> bool {
        if !self.granted {
            return false;
        }
        match action {
            VideoAction::ManageGrants | VideoAction::Delete => self.role == VideoRole::Owner,
            VideoAction::Edit | VideoAction::ViewStats => {
                matches!(self.role, VideoRole::Owner | VideoRole::Editor)
            }
            _ => self.capabilities.has(action),
        }
    }
}

/// Единственная функция решения о просмотре.
///
/// Порядок важен:
/// 1) владелец — всегда всё;
/// 2) заблокированный не видит даже публичное (как в `social-rights`);
/// 3) редактор — доверенная роль контента;
/// 4) видимость (public/unlisted/contacts/spheres/selected/private);
/// 5) ограничения (пароль, оплата, срок);
/// 6) возможность `view` в политике.
pub fn evaluate(policy: &VideoPolicy, viewer: &ViewerContext) -> VideoAccess {
    if viewer.role == VideoRole::Owner {
        return VideoAccess::allow(VideoCapabilities::owner_all(), VideoRole::Owner);
    }
    if matches!(viewer.relation, RelationState::Blocked) {
        return VideoAccess::deny(VideoDenyReason::Blocked);
    }
    if viewer.role == VideoRole::Editor {
        return VideoAccess::allow(VideoCapabilities::editor(), VideoRole::Editor);
    }

    let visible = match policy.visibility {
        VideoVisibility::Public => true,
        VideoVisibility::Unlisted => {
            if !viewer.link_access {
                return VideoAccess::deny(VideoDenyReason::LinkRequired);
            }
            true
        }
        VideoVisibility::Contacts => {
            if viewer.relation != RelationState::Contact {
                return VideoAccess::deny(VideoDenyReason::NotContact);
            }
            true
        }
        VideoVisibility::Spheres => {
            if viewer.relation != RelationState::Contact {
                return VideoAccess::deny(VideoDenyReason::NotContact);
            }
            let in_sphere = policy
                .spheres
                .iter()
                .any(|s| viewer.spheres.iter().any(|v| v == s));
            if !in_sphere {
                return VideoAccess::deny(VideoDenyReason::NotInSpheres);
            }
            true
        }
        VideoVisibility::Selected => {
            let selected = match &viewer.viewer_fp {
                Some(fp) => policy.selected_fps.iter().any(|s| s == fp),
                None => false,
            };
            if !selected {
                return VideoAccess::deny(VideoDenyReason::NotSelected);
            }
            true
        }
        VideoVisibility::Subscribers => {
            let channel = policy.channel_id.as_deref().unwrap_or("");
            if channel.is_empty()
                || !viewer.subscribed_channels.iter().any(|c| c == channel)
            {
                return VideoAccess::deny(VideoDenyReason::NotSubscriber);
            }
            true
        }
        VideoVisibility::Private => {
            return VideoAccess::deny(VideoDenyReason::Private);
        }
    };
    debug_assert!(visible);

    if policy.constraints.password_required && !viewer.password_unlocked {
        return VideoAccess::deny(VideoDenyReason::PasswordRequired);
    }
    if policy.constraints.paid_required && !viewer.paid_entitlement {
        return VideoAccess::deny(VideoDenyReason::PaymentRequired);
    }
    if let Some(expires_at) = policy.constraints.expires_at {
        if viewer.now >= expires_at {
            return VideoAccess::deny(VideoDenyReason::Expired);
        }
    }
    if !policy.capabilities.view {
        return VideoAccess::deny(VideoDenyReason::ActionDisabled);
    }
    VideoAccess::allow(policy.capabilities, VideoRole::Viewer)
}

/// Можно ли встроить видео на страницу с данным Origin.
///
/// `origin` — как его пришлёт браузер (`https://example.com:443`/`https://sub.example.com`).
/// Разрешённая запись в политике — домен (`example.com`); точное совпадение
/// хоста или его поддомен. Это UX-ограничение веб-плеера, не крипто-защита.
pub fn evaluate_embed(
    policy: &VideoPolicy,
    viewer: &ViewerContext,
    origin: &str,
) -> Result<(), VideoDenyReason> {
    let access = evaluate(policy, viewer);
    if !access.granted {
        return Err(access.deny.unwrap_or(VideoDenyReason::ActionDisabled));
    }
    if !access.allows(VideoAction::Embed) {
        return Err(VideoDenyReason::EmbedDisabled);
    }
    if !policy.constraints.allowed_origins.is_empty()
        && !policy
            .constraints
            .allowed_origins
            .iter()
            .any(|allowed| origin_matches(origin, allowed))
    {
        return Err(VideoDenyReason::OriginNotAllowed);
    }
    Ok(())
}

/// Совпадает ли Origin с разрешённым доменом (точный хост или поддомен).
fn origin_matches(origin: &str, allowed: &str) -> bool {
    let host = origin
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let allowed = allowed
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    if host.is_empty() || allowed.is_empty() {
        return false;
    }
    host == allowed || host.ends_with(&format!(".{allowed}"))
}
