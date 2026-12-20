//! Vault Sfera — подписанный SKU платного видео (цена/срок).
//! Формат не содержит секретов; подпись владельца не даёт подменить цену.

use serde::{Deserialize, Serialize};
use social_model::Author;
use social_model::post as signing;

pub const SKU_VERSION: u8 = 1;
pub const SKU_KIND: &str = "vault_video_sku";
pub const SKU_SIGN_DOMAIN: &[u8] = b"vault-video-sku:v1\0";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoSkuV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub owner: Author,
    pub video_id: String,
    /// Цена в копейках (без плавающей точки).
    pub price_kopecks: u64,
    pub currency: String,
    /// Срок доступа в днях; 0 — навсегда.
    pub period_days: u32,
    pub created_at: u64,
    pub active: bool,
    #[serde(default)]
    pub sig: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkuError {
    InvalidVersion(u8),
    InvalidKind(String),
    EmptyVideoId,
    EmptyCurrency,
    ZeroPrice,
    BadAuthor,
    Sign(String),
}

impl std::fmt::Display for SkuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidVersion(v) => write!(f, "unsupported sku version: {v}"),
            Self::InvalidKind(k) => write!(f, "invalid sku kind: {k}"),
            Self::EmptyVideoId => f.write_str("video id is empty"),
            Self::EmptyCurrency => f.write_str("currency is empty"),
            Self::ZeroPrice => f.write_str("price must be positive"),
            Self::BadAuthor => f.write_str("bad owner author"),
            Self::Sign(m) => write!(f, "sign: {m}"),
        }
    }
}

impl VideoSkuV1 {
    pub fn validate(&self) -> Result<(), SkuError> {
        if self.v != SKU_VERSION {
            return Err(SkuError::InvalidVersion(self.v));
        }
        if self.kind != SKU_KIND {
            return Err(SkuError::InvalidKind(self.kind.clone()));
        }
        if self.video_id.trim().is_empty() {
            return Err(SkuError::EmptyVideoId);
        }
        if self.currency.trim().is_empty() {
            return Err(SkuError::EmptyCurrency);
        }
        if self.price_kopecks == 0 {
            return Err(SkuError::ZeroPrice);
        }
        if self.owner.pub_key.trim().is_empty() {
            return Err(SkuError::BadAuthor);
        }
        Ok(())
    }

    pub fn unsigned(&self) -> Self {
        Self { sig: String::new(), ..self.clone() }
    }
}

pub fn sign_sku(seed_hex: &str, mut sku: VideoSkuV1) -> Result<VideoSkuV1, SkuError> {
    let pub_key = signing::public_key_hex(seed_hex).map_err(|_| SkuError::BadAuthor)?;
    let owner = Author::from_public_key_hex(&pub_key).map_err(|_| SkuError::BadAuthor)?;
    sku.owner = owner;
    sku.validate()?;
    sku.sig = signing::sign_with_domain(SKU_SIGN_DOMAIN, seed_hex, &sku.unsigned())
        .map_err(|e| SkuError::Sign(e))?;
    Ok(sku)
}

pub fn verify_sku(sku: &VideoSkuV1) -> bool {
    sku.validate().is_ok()
        && signing::verify_with_domain(SKU_SIGN_DOMAIN, &sku.unsigned(), &sku.owner, &sku.sig)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";

    fn sku() -> VideoSkuV1 {
        VideoSkuV1 {
            v: SKU_VERSION,
            kind: SKU_KIND.into(),
            owner: Author::from_public_key_hex(&signing::public_key_hex(SEED).unwrap()).unwrap(),
            video_id: "ab".repeat(32),
            price_kopecks: 14900,
            currency: "RUB".into(),
            period_days: 30,
            created_at: 1_800_000_000,
            active: true,
            sig: String::new(),
        }
    }

    #[test]
    fn signed_sku_verifies_and_tamper_fails() {
        let signed = sign_sku(SEED, sku()).unwrap();
        assert!(verify_sku(&signed));
        let mut tampered = signed.clone();
        tampered.price_kopecks = 1;
        assert!(!verify_sku(&tampered));
    }

    #[test]
    fn invalid_sku_is_rejected() {
        let mut s = sku();
        s.price_kopecks = 0;
        assert!(matches!(sign_sku(SEED, s.clone()), Err(SkuError::ZeroPrice)));
        s.price_kopecks = 100;
        s.currency.clear();
        assert!(matches!(sign_sku(SEED, s.clone()), Err(SkuError::EmptyCurrency)));
        s.currency = "RUB".into();
        s.v = 9;
        assert!(matches!(sign_sku(SEED, s), Err(SkuError::InvalidVersion(9))));
    }
}
