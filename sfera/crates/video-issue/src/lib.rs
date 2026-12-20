//! Vault Sfera — выдача грантов доступа к видео (ADR-013, Phase 5).
//!
//! Никаких решений «кому можно» вне `video-policy`: функции проверяют
//! политику и контекст зрителя, затем заворачивают ключ файла в грант:
//! public — открытым ключом, unlisted — ссылкой, пароль — Argon2id, адресные
//! режимы — PQ-hybrid конвертом получателя. Ключ файла не покидает Rust.

use std::fmt;

use social_delivery::{RecipientKeyMaterial, SenderKeyMaterial};
use video_grant::{
    compose_grant, generate_file_key_hex, generate_link_secret, link_id, wrap_key_link,
    wrap_key_password, wrap_key_pq, wrap_key_public, GrantError, GrantSubjectKind, SignedGrant,
    GRANT_VERSION,
};
use video_policy::{
    evaluate, VideoCapabilities, VideoDenyReason, VideoPolicy, VideoVisibility, ViewerContext,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IssueError {
    WrongVisibility(VideoVisibility),
    ConstraintConflict(&'static str),
    PasswordNotRequired,
    PrivateNotPasswordAccessible,
    ViewDisabled,
    PolicyExpired,
    NotEligible(VideoDenyReason),
    RecipientNotReady,
    Grant(GrantError),
}

impl fmt::Display for IssueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongVisibility(v) => write!(f, "policy visibility does not allow this grant: {v:?}"),
            Self::ConstraintConflict(m) => write!(f, "policy constraints conflict with this grant: {m}"),
            Self::PasswordNotRequired => f.write_str("policy does not require a password"),
            Self::PrivateNotPasswordAccessible => f.write_str("private video is not accessible by password"),
            Self::ViewDisabled => f.write_str("policy disables viewing"),
            Self::PolicyExpired => f.write_str("policy has already expired"),
            Self::NotEligible(r) => write!(f, "viewer is not eligible: {r:?}"),
            Self::RecipientNotReady => f.write_str("recipient has no X25519/PQ public keys"),
            Self::Grant(e) => write!(f, "grant error: {e}"),
        }
    }
}

impl std::error::Error for IssueError {}

impl From<GrantError> for IssueError {
    fn from(value: GrantError) -> Self {
        Self::Grant(value)
    }
}

/// Ссылка с секретом: секрет нужен владельцу, чтобы передать URL с
/// `#fragment`; в грант попадает только `link_id`.
#[derive(Clone)]
pub struct LinkGrant {
    pub grant: SignedGrant,
    pub link_secret_hex: String,
    pub link_id: String,
}

impl fmt::Debug for LinkGrant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkGrant")
            .field("grant", &self.grant.grant.grant_id)
            .field("link_secret_hex", &"<redacted>")
            .field("link_id", &self.link_id)
            .finish()
    }
}

fn policy_hash(policy: &VideoPolicy) -> String {
    policy.hash()
}

fn check_view(policy: &VideoPolicy) -> Result<(), IssueError> {
    if !policy.capabilities.view {
        return Err(IssueError::ViewDisabled);
    }
    Ok(())
}

fn check_public_constraints(policy: &VideoPolicy) -> Result<(), IssueError> {
    if policy.constraints.password_required {
        return Err(IssueError::ConstraintConflict(
            "password_required needs a password grant",
        ));
    }
    if policy.constraints.paid_required {
        return Err(IssueError::ConstraintConflict(
            "paid_required needs an addressed/entitlement grant",
        ));
    }
    Ok(())
}

fn effective_expiry(policy: &VideoPolicy, issued_at: u64) -> Result<Option<u64>, IssueError> {
    match policy.constraints.expires_at {
        Some(exp) if exp <= issued_at => Err(IssueError::PolicyExpired),
        Some(exp) => Ok(Some(exp)),
        None => Ok(None),
    }
}

/// Грант «всем»: только для политики `public` без пароля/оплаты. Ключ
/// открыт — это осознанное решение владельца, а не утечка.
pub fn issue_public(
    seed_hex: &str,
    grant_id: impl Into<String>,
    video_id: &str,
    policy: &VideoPolicy,
    file_key_hex: &str,
    issued_at: u64,
) -> Result<SignedGrant, IssueError> {
    if policy.visibility != VideoVisibility::Public {
        return Err(IssueError::WrongVisibility(policy.visibility));
    }
    check_public_constraints(policy)?;
    check_view(policy)?;
    let expires_at = effective_expiry(policy, issued_at)?;
    let wrap = wrap_key_public(file_key_hex)?;
    compose_grant(
        seed_hex,
        grant_id,
        video_id,
        policy_hash(policy),
        GrantSubjectKind::Public,
        "",
        policy.capabilities,
        issued_at,
        expires_at,
        wrap,
    )
    .map_err(IssueError::from)
}

/// Грант по unlisted-ссылке. Секрет ссылки не попадает в грант/логи;
/// возвращается владельцу отдельно.
pub fn issue_link(
    seed_hex: &str,
    grant_id: impl Into<String>,
    video_id: &str,
    policy: &VideoPolicy,
    file_key_hex: &str,
    link_secret_hex: &str,
    issued_at: u64,
) -> Result<LinkGrant, IssueError> {
    if policy.visibility != VideoVisibility::Unlisted {
        return Err(IssueError::WrongVisibility(policy.visibility));
    }
    check_public_constraints(policy)?;
    check_view(policy)?;
    let expires_at = effective_expiry(policy, issued_at)?;
    let link_id = link_id(link_secret_hex)?;
    let policy_hash = policy_hash(policy);
    let wrap = wrap_key_link(file_key_hex, link_secret_hex, video_id, &policy_hash)?;
    let grant = compose_grant(
        seed_hex,
        grant_id,
        video_id,
        policy_hash,
        GrantSubjectKind::Link,
        link_id.clone(),
        policy.capabilities,
        issued_at,
        expires_at,
        wrap,
    )?;
    Ok(LinkGrant {
        grant,
        link_secret_hex: link_secret_hex.to_string(),
        link_id,
    })
}

/// Сгенерировать свежую unlisted-ссылку и грант к ней.
pub fn generate_link_grant(
    seed_hex: &str,
    grant_id: impl Into<String>,
    video_id: &str,
    policy: &VideoPolicy,
    file_key_hex: &str,
    issued_at: u64,
) -> Result<LinkGrant, IssueError> {
    let secret = generate_link_secret();
    issue_link(seed_hex, grant_id, video_id, policy, file_key_hex, &secret, issued_at)
}

/// Грант под пароль: политика обязана требовать пароль, а не быть private.
/// Пароль не сохраняется в гранте — только Argon2id-обёртка ключа.
pub fn issue_password(
    seed_hex: &str,
    grant_id: impl Into<String>,
    video_id: &str,
    policy: &VideoPolicy,
    file_key_hex: &str,
    password: &str,
    issued_at: u64,
) -> Result<SignedGrant, IssueError> {
    if !policy.constraints.password_required {
        return Err(IssueError::PasswordNotRequired);
    }
    if policy.visibility == VideoVisibility::Private {
        return Err(IssueError::PrivateNotPasswordAccessible);
    }
    if policy.constraints.paid_required {
        return Err(IssueError::ConstraintConflict(
            "paid_required needs an addressed/entitlement grant",
        ));
    }
    check_view(policy)?;
    let expires_at = effective_expiry(policy, issued_at)?;
    let policy_hash = policy_hash(policy);
    let wrap = wrap_key_password(file_key_hex, password, video_id, &policy_hash)?;
    compose_grant(
        seed_hex,
        grant_id,
        video_id,
        policy_hash,
        GrantSubjectKind::Password,
        "",
        policy.capabilities,
        issued_at,
        expires_at,
        wrap,
    )
    .map_err(IssueError::from)
}

/// Адресный грант: ключ заворачивается в PQ-hybrid конверт получателя.
/// Доступ проверяется той же `video_policy::evaluate`, что и у зрителя.
#[allow(clippy::too_many_arguments)]
pub fn issue_addressed(
    seed_hex: &str,
    grant_id: impl Into<String>,
    video_id: &str,
    policy: &VideoPolicy,
    file_key_hex: &str,
    subject_kind: GrantSubjectKind,
    subject: impl Into<String>,
    recipient: &RecipientKeyMaterial,
    sender: &SenderKeyMaterial,
    viewer: &ViewerContext,
    issued_at: u64,
) -> Result<SignedGrant, IssueError> {
    issue_addressed_with_expiry(
        seed_hex, grant_id, video_id, policy, file_key_hex, subject_kind, subject,
        recipient, sender, viewer, issued_at, None,
    )
}

/// Адресный грант с дополнительным сроком (аренда/подписка): срок гранта —
/// минимум из ограничения политики и переданного `expires_at`.
#[allow(clippy::too_many_arguments)]
pub fn issue_addressed_with_expiry(
    seed_hex: &str,
    grant_id: impl Into<String>,
    video_id: &str,
    policy: &VideoPolicy,
    file_key_hex: &str,
    subject_kind: GrantSubjectKind,
    subject: impl Into<String>,
    recipient: &RecipientKeyMaterial,
    sender: &SenderKeyMaterial,
    viewer: &ViewerContext,
    issued_at: u64,
    expires_at_override: Option<u64>,
) -> Result<SignedGrant, IssueError> {
    if !matches!(
        subject_kind,
        GrantSubjectKind::Fingerprint | GrantSubjectKind::Entitlement
    ) {
        return Err(IssueError::ConstraintConflict(
            "addressed grant must be fingerprint or entitlement",
        ));
    }
    if !policy.capabilities.view {
        return Err(IssueError::ViewDisabled);
    }
    let access = evaluate(policy, viewer);
    if !access.granted {
        return Err(IssueError::NotEligible(
            access.deny.unwrap_or(VideoDenyReason::ActionDisabled),
        ));
    }
    if !recipient.can_seal() {
        return Err(IssueError::RecipientNotReady);
    }
    let mut expires_at = effective_expiry(policy, issued_at)?;
    if let Some(extra) = expires_at_override {
        if extra <= issued_at {
            return Err(IssueError::PolicyExpired);
        }
        expires_at = Some(match expires_at {
            Some(policy_exp) => policy_exp.min(extra),
            None => extra,
        });
    }
    let policy_hash = policy_hash(policy);
    let wrap = wrap_key_pq(file_key_hex, sender, recipient, video_id, &policy_hash)?;
    compose_grant(
        seed_hex,
        grant_id,
        video_id,
        policy_hash,
        subject_kind,
        subject,
        policy.capabilities,
        issued_at,
        expires_at,
        wrap,
    )
    .map_err(IssueError::from)
}

/// Адресный грант конкретному fingerprint (contacts/spheres/selected/subscribers).
#[allow(clippy::too_many_arguments)]
pub fn issue_recipient(
    seed_hex: &str,
    grant_id: impl Into<String>,
    video_id: &str,
    policy: &VideoPolicy,
    file_key_hex: &str,
    recipient_fp: impl Into<String>,
    recipient: &RecipientKeyMaterial,
    sender: &SenderKeyMaterial,
    viewer: &ViewerContext,
    issued_at: u64,
) -> Result<SignedGrant, IssueError> {
    issue_addressed(
        seed_hex,
        grant_id,
        video_id,
        policy,
        file_key_hex,
        GrantSubjectKind::Fingerprint,
        recipient_fp,
        recipient,
        sender,
        viewer,
        issued_at,
    )
}

/// Грант под право/подписку (paid entitlement): тот же адресный конверт,
/// но subject — идентификатор права.
#[allow(clippy::too_many_arguments)]
pub fn issue_entitlement(
    seed_hex: &str,
    grant_id: impl Into<String>,
    video_id: &str,
    policy: &VideoPolicy,
    file_key_hex: &str,
    entitlement_id: impl Into<String>,
    recipient: &RecipientKeyMaterial,
    sender: &SenderKeyMaterial,
    viewer: &ViewerContext,
    issued_at: u64,
) -> Result<SignedGrant, IssueError> {
    issue_addressed(
        seed_hex,
        grant_id,
        video_id,
        policy,
        file_key_hex,
        GrantSubjectKind::Entitlement,
        entitlement_id,
        recipient,
        sender,
        viewer,
        issued_at,
    )
}

/// Грант по праву с дополнительным сроком (аренда/подписка).
#[allow(clippy::too_many_arguments)]
pub fn issue_entitlement_with_expiry(
    seed_hex: &str,
    grant_id: impl Into<String>,
    video_id: &str,
    policy: &VideoPolicy,
    file_key_hex: &str,
    entitlement_id: impl Into<String>,
    recipient: &RecipientKeyMaterial,
    sender: &SenderKeyMaterial,
    viewer: &ViewerContext,
    issued_at: u64,
    expires_at: Option<u64>,
) -> Result<SignedGrant, IssueError> {
    issue_addressed_with_expiry(
        seed_hex,
        grant_id,
        video_id,
        policy,
        file_key_hex,
        GrantSubjectKind::Entitlement,
        entitlement_id,
        recipient,
        sender,
        viewer,
        issued_at,
        expires_at,
    )
}

/// Права гранта совпадают с правами политики (для тестов/UI).
pub fn policy_capabilities(policy: &VideoPolicy) -> VideoCapabilities {
    policy.capabilities
}

/// Идентификатор гранта, уникальный без секретов: случайные hex-байты.
pub fn fresh_grant_id(prefix: &str) -> String {
    format!("{prefix}:{}", &generate_file_key_hex()[..32])
}

#[allow(dead_code)]
fn _version_anchor() -> u8 {
    GRANT_VERSION
}
