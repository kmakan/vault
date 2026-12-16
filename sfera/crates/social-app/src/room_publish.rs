//! Рассылка анонсов голосовых комнат контактам тем же адресным конвертом.

use crate::{AppError, SferaApp};
use social_delivery::SenderKeyMaterial;
use social_model::room::{RoomMode, SignedRoom};

pub fn publish_room(
    app: &mut SferaApp,
    ts: u64,
    room_id: &str,
    title: &str,
    mode: RoomMode,
    max_peers: u16,
    now: u64,
    peers: &[social_link::LinkedContact],
    sender: Option<&SenderKeyMaterial>,
) -> Result<(SignedRoom, usize), AppError> {
    let signed = app.publish_my_room(ts, room_id, title, mode, max_peers)?;
    let mut sealed = 0usize;
    if let Some(sender) = sender {
        let json = serde_json::to_string(&signed).map_err(|e| AppError::Canonical(e.to_string()))?;
        let batch = social_bridge::seal_profile_for_contacts(&json, sender, peers);
        for (i, item) in batch.sealed.into_iter().enumerate() {
            let id = format!("room:{}:{}:{}", room_id, ts, i);
            let wire = serde_json::to_string(&item.envelope)
                .map_err(|e| AppError::Canonical(e.to_string()))?;
            app.outbox_mut().enqueue_envelope(id, item.address, wire, false, now)?;
            sealed += 1;
        }
    }
    Ok((signed, sealed))
}
