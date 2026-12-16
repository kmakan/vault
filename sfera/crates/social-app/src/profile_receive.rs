//! Приём адресного профиля: конверт → подпись → книга и манифест аватара.

use crate::{AppError, ProfileUpsertOutcome, SferaApp};
use social_delivery::{open_payload, SealedEnvelope};

/// Открыть конверт приватными ключами получателя и принять подписанный профиль.
/// Возвращает исход книги, стабильный ID автора и манифест только внутри Rust.
#[derive(Debug)]
pub struct ReceivedProfile {
    pub outcome: ProfileUpsertOutcome,
    pub profile_id: String,
    pub avatar_manifest: Option<social_library::AvatarManifest>,
}

pub fn receive_profile_envelope(
    app: &mut SferaApp,
    envelope: &SealedEnvelope,
    recipient_x25519_private_hex: &str,
    recipient_pq_seed_hex: &str,
) -> Result<ReceivedProfile, AppError> {
    let plaintext = open_payload(
        envelope,
        recipient_x25519_private_hex,
        &envelope.from_x25519,
        recipient_pq_seed_hex,
    )
    .map_err(|e| AppError::Canonical(e.to_string()))?;
    let (signed, manifest) = social_profile::parse_envelope_json(&plaintext)?;
    let profile_id = social_profile::profile_id(&signed);
    let outcome = app.receive_profile(signed)?;
    Ok(ReceivedProfile { outcome, profile_id, avatar_manifest: manifest })
}

/// Что пришло в адресном конверте: профиль или presence (heartbeat).
pub enum ReceivedEnvelope {
    Profile(ReceivedProfile),
    Presence { accepted: bool },
    Story { accepted: bool },
    Room { accepted: bool },
}

/// Открыть конверт и разобрать полезную нагрузку по виду: профиль — как
/// раньше; если это не профиль, пробуем presence (подпись проверяет
/// `social_model::presence`). Неизвестное содержимое — ошибка.
pub fn receive_any_envelope(
    app: &mut SferaApp,
    envelope: &SealedEnvelope,
    recipient_x25519_private_hex: &str,
    recipient_pq_seed_hex: &str,
    now_ms: u64,
) -> Result<ReceivedEnvelope, AppError> {
    let plaintext = open_payload(
        envelope,
        recipient_x25519_private_hex,
        &envelope.from_x25519,
        recipient_pq_seed_hex,
    )
    .map_err(|e| AppError::Canonical(e.to_string()))?;
    if let Ok((signed, manifest)) = social_profile::parse_envelope_json(&plaintext) {
        let profile_id = social_profile::profile_id(&signed);
        let outcome = app.receive_profile(signed)?;
        return Ok(ReceivedEnvelope::Profile(ReceivedProfile {
            outcome,
            profile_id,
            avatar_manifest: manifest,
        }));
    }
    if let Ok(p) = serde_json::from_str::<social_model::presence::SignedPresence>(&plaintext) {
        let accepted = app.receive_presence(p)?;
        return Ok(ReceivedEnvelope::Presence { accepted });
    }
    if let Ok(s) = serde_json::from_str::<social_model::story::SignedStory>(&plaintext) {
        let accepted = app.receive_story(s, now_ms)?;
        return Ok(ReceivedEnvelope::Story { accepted });
    }
    if let Ok(r) = serde_json::from_str::<social_model::room::SignedRoom>(&plaintext) {
        let accepted = app.receive_room(r, now_ms)?;
        return Ok(ReceivedEnvelope::Room { accepted });
    }
    Err(AppError::Canonical("unknown envelope payload".into()))
}
