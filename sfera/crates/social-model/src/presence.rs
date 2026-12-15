//! Presence v1 — подписанный «я в сети» для распределённого аккаунта.
//!
//! Зачем: у Sfera контент владельца может лежать только на его устройстве
//! (storage: device). Читатель должен отличать «аккаунт офлайн» от «аккаунт
//! пуст» и показывать сообщение «контент аккаунта недоступен» вместо пустоты.
//!
//! Правила:
//!  * heartbeat подписывает автор (тем же ключом, что и профиль/посты, но в
//!    собственном домене `sfera-presence:v1\0` — подпись невзаимозаменяема);
//!  * TTL ограничен сверху (MAX_TTL_MS): «вечно в сети» объявить нельзя;
//!  * online = подпись верна И сейчас < ts + ttl_ms.
//!
//! Модуль самодостаточен: не зависит от профиля/постов и не меняет их форму.

use crate::post as signing;
use crate::Author;
use serde::{Deserialize, Serialize};

/// Домен подписи presence — не пересекается с профилем (`sfera-profile:v1`) и постами.
pub const PRESENCE_DOMAIN: &[u8] = b"sfera-presence:v1\0";
/// TTL по умолчанию: heartbeat каждые 60 с, TTL 180 с (3 пропуска подряд → офлайн).
pub const DEFAULT_TTL_MS: u64 = 180_000;
/// Потолок TTL — 10 минут: «я в сети навсегда» объявить нельзя.
pub const MAX_TTL_MS: u64 = 600_000;

fn valid_storage(s: &str) -> bool {
    matches!(s, "device" | "cloud" | "mixed")
}

/// Тело presence: кто, когда, на сколько и где лежит контент.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceV1 {
    pub author: Author,
    /// Время объявления, мс Unix.
    pub ts: u64,
    /// Сколько мс объявление действительно (≤ MAX_TTL_MS).
    pub ttl_ms: u64,
    /// Где лежит контент аккаунта: device | cloud | mixed.
    pub storage: String,
}

/// Presence вместе с подписью (подпись не входит в подписываемые байты).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedPresence {
    pub presence: PresenceV1,
    pub sig: String,
}

impl PresenceV1 {
    pub fn validate(&self) -> Result<(), String> {
        if self.ttl_ms == 0 || self.ttl_ms > MAX_TTL_MS {
            return Err(format!("presence ttl out of range: {}", self.ttl_ms));
        }
        if !valid_storage(&self.storage) {
            return Err(format!("presence unknown storage: {}", self.storage));
        }
        if self.author.pub_key.is_empty() {
            return Err("presence author has no key".to_string());
        }
        Ok(())
    }
}

/// Собрать и подписать presence автора.
pub fn compose_presence(
    seed_hex: &str,
    ts: u64,
    ttl_ms: u64,
    storage: &str,
) -> Result<SignedPresence, String> {
    let pub_hex = signing::public_key_hex(seed_hex)?;
    let author = Author::from_public_key_hex(&pub_hex)?;
    let presence = PresenceV1 {
        author,
        ts,
        ttl_ms,
        storage: storage.to_string(),
    };
    presence.validate()?;
    let sig = signing::sign_with_domain(PRESENCE_DOMAIN, seed_hex, &presence)?;
    Ok(SignedPresence { presence, sig })
}

/// Подпись + форма. Подпись из чужого домена не пройдёт.
pub fn verify_presence(signed: &SignedPresence) -> bool {
    signed.presence.validate().is_ok()
        && signing::verify_with_domain(
            PRESENCE_DOMAIN,
            &signed.presence,
            &signed.presence.author,
            &signed.sig,
        )
}

/// Узел в сети в момент `now_ms`: подпись верна и TTL не истёк.
pub fn is_online(signed: &SignedPresence, now_ms: u64) -> bool {
    verify_presence(signed)
        && now_ms < signed.presence.ts.saturating_add(signed.presence.ttl_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed() -> String {
        "77".repeat(32)
    }

    #[test]
    fn signed_presence_verifies_and_is_online_within_ttl() {
        let s = compose_presence(&seed(), 1_000, DEFAULT_TTL_MS, "device").unwrap();
        assert!(verify_presence(&s));
        assert!(is_online(&s, 1_000));
        assert!(is_online(&s, 1_000 + DEFAULT_TTL_MS - 1));
        // Ровно на границе TTL — уже офлайн.
        assert!(!is_online(&s, 1_000 + DEFAULT_TTL_MS));
    }

    #[test]
    fn ttl_is_capped_and_zero_is_rejected() {
        assert!(compose_presence(&seed(), 1_000, 0, "device").is_err());
        assert!(compose_presence(&seed(), 1_000, MAX_TTL_MS + 1, "device").is_err());
        assert!(compose_presence(&seed(), 1_000, MAX_TTL_MS, "device").is_ok());
    }

    #[test]
    fn unknown_storage_and_tampering_are_rejected() {
        assert!(compose_presence(&seed(), 1_000, DEFAULT_TTL_MS, "usb").is_err());
        let mut s = compose_presence(&seed(), 1_000, DEFAULT_TTL_MS, "device").unwrap();
        s.presence.storage = "cloud".into();
        assert!(!verify_presence(&s), "подмена storage обязана ломать подпись");
        assert!(!is_online(&s, 1_000));
    }

    #[test]
    fn foreign_domain_signature_does_not_pass() {
        // Подпись сделана в домене поста — presence её не принимает.
        let pub_hex = signing::public_key_hex(&seed()).unwrap();
        let author = Author::from_public_key_hex(&pub_hex).unwrap();
        let p = PresenceV1 { author, ts: 1_000, ttl_ms: DEFAULT_TTL_MS, storage: "device".into() };
        let sig = signing::sign_with_domain(b"sfera-post:v1\0", &seed(), &p).unwrap();
        let s = SignedPresence { presence: p, sig };
        assert!(!verify_presence(&s));
    }
}
