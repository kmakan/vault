//! Рассылка presence (heartbeat) контактам: та же упаковка конверта, что у
//! профиля (seal_profile_for_contacts), поэтому транспорт менять не нужно —
//! получатель отличает presence от профиля по виду полезной нагрузки.

use crate::{AppError, SferaApp};
use social_delivery::SenderKeyMaterial;
use social_model::presence::SignedPresence;

pub fn publish_presence(
    app: &mut SferaApp,
    ts: u64,
    ttl_ms: u64,
    now: u64,
    peers: &[social_link::LinkedContact],
    sender: Option<&SenderKeyMaterial>,
) -> Result<(SignedPresence, usize), AppError> {
    let signed = app.publish_my_presence(ts, ttl_ms)?;
    let mut sealed = 0usize;
    if let Some(sender) = sender {
        let json = serde_json::to_string(&signed)
            .map_err(|e| AppError::Canonical(e.to_string()))?;
        let batch = social_bridge::seal_profile_for_contacts(&json, sender, peers);
        for (i, item) in batch.sealed.into_iter().enumerate() {
            let id = format!("presence:{}:{}:{}", signed.presence.author.fp.as_str(), ts, i);
            let wire = serde_json::to_string(&item.envelope)
                .map_err(|e| AppError::Canonical(e.to_string()))?;
            app.outbox_mut().enqueue_envelope(id, item.address, wire, false, now)?;
            sealed += 1;
        }
    }
    Ok((signed, sealed))
}
