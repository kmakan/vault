//! Vault Sfera — модерация видео: локальный blocklist.
//! Решение «показывать или скрыть» принимается по отпечаткам; ключи и права
//! остаются в video-policy/video-store.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

pub const BLOCKLIST_VERSION: u8 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockList {
    #[serde(default = "default_version")]
    pub v: u8,
    #[serde(default)]
    pub authors: BTreeSet<String>,
    #[serde(default)]
    pub videos: BTreeSet<String>,
}

fn default_version() -> u8 {
    BLOCKLIST_VERSION
}

impl BlockList {
    pub fn new() -> Self {
        Self { v: BLOCKLIST_VERSION, authors: BTreeSet::new(), videos: BTreeSet::new() }
    }

    pub fn block_author(&mut self, fp: &str) -> bool {
        let fp = fp.trim();
        if fp.is_empty() {
            return false;
        }
        self.authors.insert(fp.to_string())
    }

    pub fn unblock_author(&mut self, fp: &str) -> bool {
        self.authors.remove(fp.trim())
    }

    pub fn is_author_blocked(&self, fp: &str) -> bool {
        self.authors.contains(fp.trim())
    }

    pub fn block_video(&mut self, video_id: &str) -> bool {
        let id = video_id.trim().to_ascii_lowercase();
        if id.is_empty() {
            return false;
        }
        self.videos.insert(id)
    }

    pub fn unblock_video(&mut self, video_id: &str) -> bool {
        self.videos.remove(&video_id.trim().to_ascii_lowercase())
    }

    pub fn is_video_blocked(&self, video_id: &str) -> bool {
        self.videos.contains(&video_id.trim().to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_and_unblock_author_and_video() {
        let mut b = BlockList::new();
        assert!(b.block_author("aa:bb"));
        assert!(b.is_author_blocked("aa:bb"));
        assert!(!b.block_author("  "));
        assert!(b.unblock_author("aa:bb"));
        assert!(!b.is_author_blocked("aa:bb"));
        assert!(b.block_video("ABCDEF"));
        assert!(b.is_video_blocked("abcdef"));
        assert!(b.unblock_video("abcdef"));
        assert!(!b.is_video_blocked("ABCDEF"));
    }
}
