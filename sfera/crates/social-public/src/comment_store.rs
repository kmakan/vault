//! Хранение проверенных публичных комментариев канала.
//! Файл отдельный от авторской витрины: чужой клиент не переписывает посты.

use std::path::{Path, PathBuf};
use social_discussion::SignedComment;
use social_paid::PublicFeed;
use crate::comment::{verify_for_feed, CommentError};

pub const MAX_PUBLIC_COMMENTS: usize = 2000;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct CommentBook {
    pub v: u8,
    pub comments: Vec<SignedComment>,
}

impl Default for CommentBook {
    fn default() -> Self {
        Self { v: 1, comments: Vec::new() }
    }
}

#[derive(Debug)]
pub enum StoreError {
    Comment(CommentError),
    WrongChannel,
    WrongParent,
    Duplicate,
    TooMany,
    Io(String),
    Invalid(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Comment(error) => write!(f, "{error}"),
            Self::WrongChannel => f.write_str("comment book belongs to another channel"),
            Self::WrongParent => f.write_str("comment parent is not in this post"),
            Self::Duplicate => f.write_str("public comment already exists"),
            Self::TooMany => f.write_str("public comment book is full"),
            Self::Io(error) => write!(f, "comment store io: {error}"),
            Self::Invalid(error) => write!(f, "comment store invalid: {error}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<CommentError> for StoreError {
    fn from(error: CommentError) -> Self { Self::Comment(error) }
}

impl CommentBook {
    pub fn load(root: &Path, channel_id: &str) -> Result<Self, StoreError> {
        let path = path_for(root, channel_id);
        if !path.exists() { return Ok(Self { v: 1, comments: Vec::new() }); }
        let book: Self = serde_json::from_slice(&std::fs::read(path).map_err(|e| StoreError::Io(e.to_string()))?)
            .map_err(|e| StoreError::Invalid(e.to_string()))?;
        if book.v != 1 { return Err(StoreError::Invalid("unsupported comment book version".into())); }
        Ok(book)
    }

    pub fn insert(&mut self, feed: &PublicFeed, comment: SignedComment) -> Result<bool, StoreError> {
        if self.comments.iter().any(|known| known.comment.id == comment.comment.id) {
            if self.comments.iter().any(|known| known == &comment) { return Ok(false); }
            return Err(StoreError::Duplicate);
        }
        if self.comments.len() >= MAX_PUBLIC_COMMENTS { return Err(StoreError::TooMany); }
        verify_for_feed(feed, &comment)?;
        if let Some(parent) = comment.comment.parent_id.as_deref() {
            let valid_parent = self.comments.iter().any(|known| {
                known.comment.id == parent && known.comment.target.post_id == comment.comment.target.post_id
            });
            if !valid_parent { return Err(StoreError::WrongParent); }
        }
        self.comments.push(comment);
        Ok(true)
    }

    pub fn for_post(&self, post_id: &str) -> Vec<SignedComment> {
        let mut comments: Vec<_> = self.comments.iter()
            .filter(|comment| comment.comment.target.post_id.to_hex() == post_id)
            .cloned().collect();
        comments.sort_by_key(|comment| (comment.comment.ts, comment.comment.id.clone()));
        comments
    }

    pub fn save(&self, root: &Path, channel_id: &str) -> Result<(), StoreError> {
        let dir = root.join("comments");
        std::fs::create_dir_all(&dir).map_err(|e| StoreError::Io(e.to_string()))?;
        let path = path_for(root, channel_id);
        let tmp = dir.join(format!(".{channel_id}.tmp"));
        let bytes = serde_json::to_vec(self).map_err(|e| StoreError::Invalid(e.to_string()))?;
        std::fs::write(&tmp, bytes).map_err(|e| StoreError::Io(e.to_string()))?;
        std::fs::rename(tmp, path).map_err(|e| StoreError::Io(e.to_string()))
    }
}

fn path_for(root: &Path, channel_id: &str) -> PathBuf {
    root.join("comments").join(format!("{channel_id}.json"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use social_discussion::{compose_comment, DiscussionTarget};
    use social_paid::{PublicChannel, PublicFeed};
    use social_post::PostAudience;
    use social_rights::Audience;
    use crate::comment::post_ref;

    const AUTHOR: &str = "0100000000000000000000000000000000000000000000000000000000000001";
    const READER: &str = "0200000000000000000000000000000000000000000000000000000000000002";

    #[test]
    fn book_saves_verified_comment_and_rejects_bad_parent() {
        let dir = tempfile::tempdir().unwrap();
        let channel = PublicChannel::create("news", AUTHOR, "Новости", "", 1).unwrap();
        let post = social_post::compose(AUTHOR, 1, "Пост", PostAudience {
            id: "news".into(), epoch: 1, spec: Audience::Public,
        }, vec![]).unwrap();
        let mut feed = PublicFeed::new(channel).unwrap();
        feed.publish(post.clone()).unwrap();
        let target = DiscussionTarget {
            post_id: post_ref(&post).unwrap(), post_author: feed.channel.creator.fp.clone(), audience: post.post.audience.clone(),
        };
        let comment = compose_comment(READER, &social_discussion::new_comment_id().unwrap(), target.clone(), None, 2, "Комментарий", vec![]).unwrap();
        let mut book = CommentBook::default();
        assert!(book.insert(&feed, comment.clone()).unwrap());
        assert!(!book.insert(&feed, comment.clone()).unwrap());
        let reply = compose_comment(READER, &social_discussion::new_comment_id().unwrap(), target, Some("00".repeat(32)), 3, "Ответ", vec![]).unwrap();
        assert!(matches!(book.insert(&feed, reply), Err(StoreError::WrongParent)));
        book.save(dir.path(), "news").unwrap();
        let loaded = CommentBook::load(dir.path(), "news").unwrap();
        assert_eq!(loaded.for_post(&post_ref(&post).unwrap().to_hex()).len(), 1);
    }
}
