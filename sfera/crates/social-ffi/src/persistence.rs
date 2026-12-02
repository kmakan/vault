//! Сохранение принятой книги профилей и манифестов аватаров (ADR-006 §7.6).
//!
//! JSON содержит публичные профили и file keys из E2E-конвертов, поэтому файл
//! защищён 0600 и пишется атомарно. При чтении подписи и соответствие манифеста
//! проверяются повторно; битая версия не превращается в пустую книгу молча.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use social_app::{AppError, SferaApp, SignedPost};
use social_library::AvatarManifest;
use social_profile::SignedProfile;
use social_discussion::{SignedComment, SignedReaction};
use social_orders::SignedOrderEvent;
use social_staff::{SignedAuditEntry, SignedStaffGrant};

pub const FILE: &str = "received_profiles.json";

#[derive(serde::Serialize, serde::Deserialize)]
struct Stored {
    v: u8,
    profiles: Vec<SignedProfile>,
    #[serde(default)]
    posts: Vec<SignedPost>,
    #[serde(default)]
    avatars: HashMap<String, AvatarManifest>,
    #[serde(default)]
    comments: Vec<SignedComment>,
    #[serde(default)]
    reactions: Vec<SignedReaction>,
    #[serde(default)]
    orders: Vec<SignedOrderEvent>,
    #[serde(default)]
    license: Option<social_license::LicenseGrant>,
    #[serde(default)]
    business_card: Option<social_business::SignedBusinessCard>,
    /// Подписанные карточки контактов: чей каталог показать покупателю.
    #[serde(default)]
    peer_cards: Vec<social_business::SignedBusinessCard>,
    #[serde(default)]
    staff: Vec<SignedStaffGrant>,
    #[serde(default)]
    audit: Vec<SignedAuditEntry>,
    #[serde(default)]
    receipts: Vec<social_receipt::SignedPaymentReceipt>,
    #[serde(default)]
    require_receipt: bool,
    /// Согласие на поимённую аналитику доставки. Имена в снимке не хранятся.
    #[serde(default)]
    delivery_detailed: bool,
    /// Отчёты о доставке: счётчики всегда, отпечатки — только при согласии.
    #[serde(default)]
    delivery_reports: Vec<social_app::DeliveryReport>,
    /// Доверенный ключ платёжного провайдера (hex). Без него принятые
    /// квитанции не переживут рестарт — а с ним доверие не сбрасывается.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    payment_provider: Option<String>,
    /// Квитанции возврата: доказательство того, что деньги ушли обратно.
    #[serde(default)]
    refunds: Vec<social_receipt::SignedRefundReceipt>,
    /// Шаблоны автоответа CRM: правятся человеком, живут с книгой заказов.
    #[serde(default)]
    auto_replies: Vec<social_app::AutoReplyRule>,
}

fn path(keys_dir: &Path) -> PathBuf { keys_dir.join(FILE) }

fn read_at(keys_dir: &Path) -> Result<Option<Stored>, AppError> {
    let path = path(keys_dir);
    if !path.exists() { return Ok(None); }
    let stored: Stored = serde_json::from_str(
        &std::fs::read_to_string(&path).map_err(|e| AppError::Canonical(e.to_string()))?,
    ).map_err(|e| AppError::Canonical(format!("received profiles: {e}")))?;
    if stored.v != 1 {
        return Err(AppError::Canonical("received profiles: unsupported version".into()));
    }
    for profile in &stored.profiles {
        if !social_profile::verify_profile(profile) {
            return Err(AppError::Canonical("stored profile signature is invalid".into()));
        }
        let manifest = stored.avatars.get(&social_profile::profile_id(profile));
        if let (Some(avatar), Some(manifest)) = (profile.profile.avatar.as_ref(), manifest) {
            if avatar.blob_id.to_hex() != manifest.blob_id {
                return Err(AppError::Canonical("stored avatar manifest does not match profile".into()));
            }
        }
        // Ссылка без манифеста безопасна (аватар недоступен), но манифест
        // без подписанной ссылки нельзя оставлять как будто он принадлежит профилю.
        if profile.profile.avatar.is_none() && manifest.is_some() {
            return Err(AppError::Canonical("stored avatar manifest has no signed avatar".into()));
        }
    }
    for comment in &stored.comments {
        if !social_discussion::verify_comment(comment) {
            return Err(AppError::Canonical("stored comment signature is invalid".into()));
        }
    }
    for reaction in &stored.reactions {
        if !social_discussion::verify_reaction(reaction) {
            return Err(AppError::Canonical("stored reaction signature is invalid".into()));
        }
    }
    for order in &stored.orders {
        order.verify().map_err(|e| AppError::Canonical(format!("stored order: {e}")))?;
    }
    // Карточка контакта — не просто данные формы: подпись продавца обязана
    // пережить перезапись файла, иначе в книгу вернётся подменённый каталог.
    for card in &stored.peer_cards {
        card.verify().map_err(|e| AppError::Canonical(format!("stored peer business card: {e}")))?;
    }
    Ok(Some(stored))
}

/// Проверка перед заменой файла: повреждённая книга не затирается пустой.
pub fn validate_at(keys_dir: &Path) -> Result<(), AppError> {
    read_at(keys_dir).map(|_| ())
}

/// Восстановить книгу в app и вернуть манифесты в отдельное Rust-состояние.
/// Несоответствие манифеста подписанному аватару отклоняет весь файл.
pub fn load_at(
    keys_dir: &Path,
    app: &mut SferaApp,
) -> Result<HashMap<String, AvatarManifest>, AppError> {
    let Some(stored) = read_at(keys_dir)? else { return Ok(HashMap::new()); };
    for profile in stored.profiles {
        // Книга индексируется по fingerprint автора; profile_id — отдельный
        // ключ манифеста аватара, его нельзя использовать для поиска профиля.
        if app.profile_of(&profile.profile.author.fp).is_some() { continue; }
        app.receive_profile(profile)?;
    }
    Ok(stored.avatars)
}

pub fn load_discussion_at(keys_dir: &Path, app: &mut SferaApp) -> Result<(), AppError> {
    let Some(stored) = read_at(keys_dir)? else { return Ok(()); };
    // Сначала посты: комментарий без известной цели не считается принятым.
    app.restore_feed(stored.posts, 0)?;
    app.restore_discussion(stored.comments, stored.reactions)?;
    app.restore_orders(stored.orders)?;
    app.restore_license(stored.license);
    app.restore_business_card(stored.business_card);
    app.restore_peer_cards(stored.peer_cards)?;
    app.restore_staff(stored.staff)?;
    app.restore_audit(stored.audit);
    app.restore_receipts(stored.receipts)?;
    app.set_require_receipt(stored.require_receipt);
    app.set_delivery_analytics(stored.delivery_detailed);
    app.restore_delivery_reports(stored.delivery_reports);
    app.restore_refunds(stored.refunds)?;
    app.restore_auto_replies(stored.auto_replies);
    if let Some(hex) = stored.payment_provider.as_deref() {
        if let Ok(provider) = social_app::Author::from_public_key_hex(hex) {
            app.set_payment_provider(provider);
        }
    }
    Ok(())
}

/// Записать снимок книги и манифестов. Сначала tmp+sync, затем rename.
pub fn save_at(
    keys_dir: &Path,
    profiles: Vec<SignedProfile>,
    posts: Vec<SignedPost>,
    avatars: &HashMap<String, AvatarManifest>,
    comments: Vec<SignedComment>,
    reactions: Vec<SignedReaction>,
    orders: Vec<SignedOrderEvent>,
    license: Option<social_license::LicenseGrant>,
    business_card: Option<social_business::SignedBusinessCard>,
    peer_cards: Vec<social_business::SignedBusinessCard>,
    staff: Vec<SignedStaffGrant>,
    audit: Vec<SignedAuditEntry>,
    receipts: Vec<social_receipt::SignedPaymentReceipt>,
    require_receipt: bool,
    delivery_detailed: bool,
    delivery_reports: Vec<social_app::DeliveryReport>,
    auto_replies: &[social_app::AutoReplyRule],
    payment_provider: Option<&str>,
    refunds: Vec<social_receipt::SignedRefundReceipt>,
) -> Result<(), AppError> {
    std::fs::create_dir_all(keys_dir).map_err(|e| AppError::Canonical(e.to_string()))?;
    let path = path(keys_dir);
    // Уникальный tmp: два писателя (два окна, параллельные тесты) не должны
    // перетирать один файл — иначе rename после них падает с ENOENT.
    static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp.{}.{seq}", std::process::id()));
    let body = serde_json::to_vec(&Stored {
        v: 1,
        profiles,
        posts,
        avatars: avatars.clone(),
        comments,
        reactions,
        orders,
        license,
        business_card,
        peer_cards,
        staff,
        audit,
        receipts,
        require_receipt,
        delivery_detailed,
        delivery_reports,
        auto_replies: auto_replies.to_vec(),
        payment_provider: payment_provider.map(str::to_string),
        refunds,
    })
    .map_err(|e| AppError::Canonical(e.to_string()))?;
    let mut file = std::fs::File::create(&tmp).map_err(|e| AppError::Canonical(e.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|e| AppError::Canonical(e.to_string()))?;
    }
    file.write_all(&body).map_err(|e| AppError::Canonical(e.to_string()))?;
    file.sync_all().map_err(|e| AppError::Canonical(e.to_string()))?;
    drop(file);
    std::fs::rename(tmp, path).map_err(|e| AppError::Canonical(e.to_string()))?;
    Ok(())
}
