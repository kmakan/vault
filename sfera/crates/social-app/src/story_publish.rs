//! Рассылка историй 24ч контактам тем же конвертом, что профиль/presence.

use crate::{AppError, SferaApp};
use social_delivery::SenderKeyMaterial;
use social_model::story::SignedStory;

pub fn publish_story(
    app: &mut SferaApp,
    now_ms: u64,
    text: &str,
    now: u64,
    peers: &[social_link::LinkedContact],
    sender: Option<&SenderKeyMaterial>,
) -> Result<(SignedStory, usize), AppError> {
    let signed = app.publish_my_story(now_ms, text)?;
    let mut sealed = 0usize;
    if let Some(sender) = sender {
        let json = serde_json::to_string(&signed)
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        let batch = social_bridge::seal_profile_for_contacts(&json, sender, peers);
        for (i, item) in batch.sealed.into_iter().enumerate() {
            let id = format!("story:{}:{}:{}", signed.story.author.fp.as_str(), now_ms, i);
            let wire = serde_json::to_string(&item.envelope)
                .map_err(|e| AppError::Canonical(e.to_string()))?;
            app.outbox_mut().enqueue_envelope(id, item.address, wire, false, now)?;
            sealed += 1;
        }
    }
    Ok((signed, sealed))
}
