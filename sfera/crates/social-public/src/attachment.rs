//! Явно публичные вложения канала (не E2E-манифесты личных постов).
//!
//! Пост продолжает ссылаться на обычный `MediaRef`: blob_id и size описывают
//! публичный файл, а не VAULTBLOB1. Ключ шифрования сюда не входит. На сайте
//! содержимое доступно только через доверенную витрину, а не локальный
//! `sfera-media://` и не URI локального провайдера.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use storage_api::BlobId;

pub const MAX_PUBLIC_MEDIA_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_PUBLIC_MEDIA_PER_POST: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicAttachment {
    pub blob_id: String,
    pub mime: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttachmentError {
    TooLarge,
    EmptyMime,
    TooMany,
    BadBlobId,
    SizeMismatch,
    HashMismatch,
    Duplicate,
}

impl std::fmt::Display for AttachmentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::TooLarge => "public attachment exceeds the size limit",
            Self::EmptyMime => "public attachment MIME is empty",
            Self::TooMany => "too many public attachments in one post",
            Self::BadBlobId => "public attachment blob id is invalid",
            Self::SizeMismatch => "public attachment size does not match its contents",
            Self::HashMismatch => "public attachment hash does not match its contents",
            Self::Duplicate => "public attachment is duplicated in one post",
        })
    }
}

impl std::error::Error for AttachmentError {}

impl PublicAttachment {
    /// Rust рассчитывает адрес по фактическим байтам: UI не назначает id.
    pub fn from_plaintext(mime: impl Into<String>, bytes: &[u8]) -> Result<Self, AttachmentError> {
        let mime = mime.into();
        if mime.trim().is_empty() || mime.len() > 127 || mime.bytes().any(|b| b.is_ascii_control())
            || mime.starts_with("text/html") || mime.starts_with("application/xhtml")
            || mime.starts_with("image/svg") {
            return Err(AttachmentError::EmptyMime);
        }
        if bytes.len() as u64 > MAX_PUBLIC_MEDIA_BYTES {
            return Err(AttachmentError::TooLarge);
        }
        Ok(Self {
            blob_id: hex::encode(Sha256::digest(bytes)),
            mime,
            size: bytes.len() as u64,
        })
    }

    pub fn blob_id(&self) -> Result<BlobId, AttachmentError> {
        let bytes: [u8; 32] = hex::decode(&self.blob_id)
            .map_err(|_| AttachmentError::BadBlobId)?
            .try_into()
            .map_err(|_| AttachmentError::BadBlobId)?;
        Ok(BlobId::from_bytes(bytes))
    }

    pub fn verify(&self, bytes: &[u8]) -> Result<(), AttachmentError> {
        if self.size != bytes.len() as u64 {
            return Err(AttachmentError::SizeMismatch);
        }
        if hex::encode(Sha256::digest(bytes)) != self.blob_id {
            return Err(AttachmentError::HashMismatch);
        }
        self.blob_id()?;
        Ok(())
    }
}

pub fn validate_post_media(media: &[social_post::MediaRef]) -> Result<Vec<PublicAttachment>, AttachmentError> {
    if media.len() > MAX_PUBLIC_MEDIA_PER_POST {
        return Err(AttachmentError::TooMany);
    }
    let mut attachments = Vec::with_capacity(media.len());
    for item in media {
        if item.size > MAX_PUBLIC_MEDIA_BYTES {
            return Err(AttachmentError::TooLarge);
        }
        let attachment = PublicAttachment {
            blob_id: item.blob_id.to_hex(),
            mime: item.mime.clone(),
            size: item.size,
        };
        if attachment.mime.trim().is_empty() || attachment.mime.len() > 127
            || attachment.mime.bytes().any(|b| b.is_ascii_control())
            || attachment.mime.starts_with("text/html") || attachment.mime.starts_with("application/xhtml")
            || attachment.mime.starts_with("image/svg") {
            return Err(AttachmentError::EmptyMime);
        }
        if attachments.iter().any(|known: &PublicAttachment| known.blob_id == attachment.blob_id) {
            return Err(AttachmentError::Duplicate);
        }
        attachments.push(attachment);
    }
    Ok(attachments)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_attachment_is_content_addressed_without_key_material() {
        let attachment = PublicAttachment::from_plaintext("image/png", b"public image").unwrap();
        assert_eq!(attachment.blob_id.len(), 64);
        assert_eq!(attachment.size, 12);
        attachment.verify(b"public image").unwrap();
        assert_eq!(attachment.verify(b"changed"), Err(AttachmentError::SizeMismatch));
        assert_eq!(attachment.verify(b"public imagf"), Err(AttachmentError::HashMismatch));
        let json = serde_json::to_string(&attachment).unwrap();
        assert!(!json.contains("key") && !json.contains("nonce"));
    }

    #[test]
    fn limits_and_duplicate_media_are_rejected() {
        assert_eq!(
            PublicAttachment::from_plaintext("image/png", &vec![0; MAX_PUBLIC_MEDIA_BYTES as usize + 1]),
            Err(AttachmentError::TooLarge)
        );
        assert_eq!(PublicAttachment::from_plaintext("", b"x"), Err(AttachmentError::EmptyMime));
        let item = social_post::MediaRef {
            blob_id: BlobId::from_bytes([1; 32]),
            thumb_blob_id: None,
            mime: "image/png".into(),
            size: 1,
        };
        assert_eq!(validate_post_media(&[item.clone(), item]), Err(AttachmentError::Duplicate));
    }
}
