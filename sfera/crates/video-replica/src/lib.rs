//! Vault Sfera — разрешение владельца на реплики шифроблобов (6.3).
//! Реплика получает только шифротекст; ключи и права остаются у video-grant.

use serde::{Deserialize, Serialize};
use social_model::Author;
use social_model::post as signing;

pub const REPLICA_VERSION: u8 = 1;
pub const REPLICA_KIND: &str = "vault_video_replica";
pub const REPLICA_SIGN_DOMAIN: &[u8] = b"vault-video-replica:v1\0";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplicaPermissionV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub owner: Author,
    pub video_id: String,
    /// Отпечатки контактов/устройств или `sfera-storage`; пусто — запрет реплик.
    pub allowed: Vec<String>,
    pub created_at: u64,
    pub active: bool,
    #[serde(default)]
    pub sig: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplicaError {
    InvalidVersion(u8),
    InvalidKind(String),
    EmptyVideoId,
    BadAuthor,
    Sign(String),
}

impl std::fmt::Display for ReplicaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidVersion(v) => write!(f, "unsupported replica version: {v}"),
            Self::InvalidKind(k) => write!(f, "invalid replica kind: {k}"),
            Self::EmptyVideoId => f.write_str("video id is empty"),
            Self::BadAuthor => f.write_str("bad owner author"),
            Self::Sign(m) => write!(f, "sign: {m}"),
        }
    }
}

impl ReplicaPermissionV1 {
    pub fn validate(&self) -> Result<(), ReplicaError> {
        if self.v != REPLICA_VERSION {
            return Err(ReplicaError::InvalidVersion(self.v));
        }
        if self.kind != REPLICA_KIND {
            return Err(ReplicaError::InvalidKind(self.kind.clone()));
        }
        if self.video_id.trim().is_empty() {
            return Err(ReplicaError::EmptyVideoId);
        }
        if self.owner.pub_key.trim().is_empty() {
            return Err(ReplicaError::BadAuthor);
        }
        Ok(())
    }

    pub fn unsigned(&self) -> Self {
        Self { sig: String::new(), ..self.clone() }
    }
}

pub fn sign_replica(
    seed_hex: &str,
    video_id: &str,
    allowed: &[String],
    created_at: u64,
    active: bool,
) -> Result<ReplicaPermissionV1, ReplicaError> {
    let pub_key = signing::public_key_hex(seed_hex).map_err(|_| ReplicaError::BadAuthor)?;
    let owner = Author::from_public_key_hex(&pub_key).map_err(|_| ReplicaError::BadAuthor)?;
    let mut doc = ReplicaPermissionV1 {
        v: REPLICA_VERSION,
        kind: REPLICA_KIND.into(),
        owner,
        video_id: video_id.trim().to_ascii_lowercase(),
        allowed: allowed
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        created_at,
        active,
        sig: String::new(),
    };
    doc.validate()?;
    doc.sig = signing::sign_with_domain(REPLICA_SIGN_DOMAIN, seed_hex, &doc.unsigned())
        .map_err(ReplicaError::Sign)?;
    Ok(doc)
}

pub fn verify_replica(doc: &ReplicaPermissionV1) -> bool {
    doc.validate().is_ok()
        && signing::verify_with_domain(REPLICA_SIGN_DOMAIN, &doc.unsigned(), &doc.owner, &doc.sig)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";

    #[test]
    fn replica_permission_signs_and_tamper_fails() {
        let doc = sign_replica(
            SEED,
            &"ab".repeat(32),
            &["aa:bb".into(), " sfera-storage ".into()],
            100,
            true,
        )
        .unwrap();
        assert_eq!(doc.allowed, vec!["aa:bb".to_string(), "sfera-storage".to_string()]);
        assert!(verify_replica(&doc));
        let mut bad = doc.clone();
        bad.allowed.push("evil".into());
        assert!(!verify_replica(&bad));
    }
}
