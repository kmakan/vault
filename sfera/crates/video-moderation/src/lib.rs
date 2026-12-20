//! Vault Sfera — модерация видео: локальный blocklist.
//! Решение «показывать или скрыть» принимается по отпечаткам; ключи и права
//! остаются в video-policy/video-store.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use social_model::Author;
use social_model::post as signing;

pub const BLOCKLIST_VERSION: u8 = 1;
pub const REPORT_VERSION: u8 = 1;
pub const REPORT_KIND: &str = "vault_video_report";
pub const REPORT_SIGN_DOMAIN: &[u8] = b"vault-video-report:v1\0";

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportReason {
    Spam,
    Abuse,
    Copyright,
    Minor,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoReportV1 {
    pub v: u8,
    #[serde(rename = "type")]
    pub kind: String,
    pub video_id: String,
    pub owner_fp: String,
    pub reporter: Author,
    pub reason: ReportReason,
    #[serde(default)]
    pub detail: String,
    pub created_at: u64,
    #[serde(default)]
    pub sig: String,
}

impl VideoReportV1 {
    pub fn unsigned(&self) -> Self {
        Self { sig: String::new(), ..self.clone() }
    }
}

pub fn sign_report(
    seed_hex: &str,
    video_id: &str,
    owner_fp: &str,
    reason: ReportReason,
    detail: &str,
    created_at: u64,
) -> Result<VideoReportV1, String> {
    let pub_key = signing::public_key_hex(seed_hex)?;
    let reporter = Author::from_public_key_hex(&pub_key)?;
    let mut report = VideoReportV1 {
        v: REPORT_VERSION,
        kind: REPORT_KIND.into(),
        video_id: video_id.trim().to_ascii_lowercase(),
        owner_fp: owner_fp.trim().to_string(),
        reporter,
        reason,
        detail: detail.trim().chars().take(1000).collect(),
        created_at,
        sig: String::new(),
    };
    if report.video_id.is_empty() || report.owner_fp.is_empty() {
        return Err("report video/owner is empty".into());
    }
    report.sig = signing::sign_with_domain(REPORT_SIGN_DOMAIN, seed_hex, &report.unsigned())?;
    Ok(report)
}

pub fn verify_report(report: &VideoReportV1) -> bool {
    report.v == REPORT_VERSION
        && report.kind == REPORT_KIND
        && !report.video_id.trim().is_empty()
        && !report.owner_fp.trim().is_empty()
        && !report.reporter.pub_key.trim().is_empty()
        && signing::verify_with_domain(
            REPORT_SIGN_DOMAIN,
            &report.unsigned(),
            &report.reporter,
            &report.sig,
        )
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

    #[test]
    fn signed_report_verifies_and_tamper_fails() {
        let seed = "0100000000000000000000000000000000000000000000000000000000000000";
        let report = sign_report(seed, "ab".repeat(32).as_str(), "aa:bb", ReportReason::Spam, "bad", 100).unwrap();
        assert!(verify_report(&report));
        let mut bad = report.clone();
        bad.reason = ReportReason::Other;
        assert!(!verify_report(&bad));
    }
}
