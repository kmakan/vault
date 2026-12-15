//! Книга широких профилей (v2): хранит подписанные `SignedProfileV2` по
//! отпечатку автора, «новее побеждает» по `profile.ts`.
//!
//! Отдельная от `ProfileBook` (v1): книга v1 и её формат не меняются, поэтому
//! добавление широкого профиля не ломает старые записи и старых читателей.
//! Подпись проверяется при приёме — неподписанный/чужой профиль в книгу не
//! попадает.

use std::collections::BTreeMap;

use social_model::Fingerprint;

use crate::v2::{verify_profile_v2, ProfileV2Error, SignedProfileV2};

/// Исход приёма профиля v2 в книгу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpsertOutcomeV2 {
    /// Первый профиль этого автора.
    Inserted,
    /// Профиль новее (по `ts`) — заменил прежний.
    Updated,
    /// Профиль не новее уже записанного — оставлен прежний.
    Stale,
}

#[derive(Clone, Debug, Default)]
pub struct ProfileBookV2 {
    entries: BTreeMap<String, SignedProfileV2>,
}

impl ProfileBookV2 {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Принять профиль. Подпись и форма обязательны; без них — ошибка.
    pub fn upsert(&mut self, signed: SignedProfileV2) -> Result<UpsertOutcomeV2, ProfileV2Error> {
        if !verify_profile_v2(&signed) {
            return Err(ProfileV2Error::InvalidSignature);
        }
        let fp = signed.profile.author.fp.as_str().to_string();
        match self.entries.get(&fp) {
            None => {
                self.entries.insert(fp, signed);
                Ok(UpsertOutcomeV2::Inserted)
            }
            Some(old) if signed.profile.ts > old.profile.ts => {
                self.entries.insert(fp, signed);
                Ok(UpsertOutcomeV2::Updated)
            }
            Some(_) => Ok(UpsertOutcomeV2::Stale),
        }
    }

    pub fn get(&self, fp: &Fingerprint) -> Option<&SignedProfileV2> {
        self.entries.get(fp.as_str())
    }

    pub fn remove(&mut self, fp: &Fingerprint) -> Option<SignedProfileV2> {
        self.entries.remove(fp.as_str())
    }

    pub fn snapshot(&self) -> Vec<SignedProfileV2> {
        self.entries.values().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v2::{sign_profile_v2, ProfileV2, Storage, Visibility};
    use crate::PROFILE_KIND;
    use social_model::post as signing;
    use social_model::Author;

    fn signed(seed: &str, ts: u64, name: &str) -> SignedProfileV2 {
        let pub_hex = signing::public_key_hex(seed).unwrap();
        let author = Author::from_public_key_hex(&pub_hex).unwrap();
        let p = ProfileV2 {
            v: 2,
            kind: PROFILE_KIND.to_string(),
            author,
            ts,
            display_name: name.into(),
            bio: String::new(),
            avatar: None,
            links: vec![],
            username: None,
            status: None,
            cover: None,
            location: None,
            birth_date: None,
            occupation: None,
            interests: vec![],
            pronouns: None,
            languages: vec![],
            visibility: Visibility::Contacts,
            storage: Storage::Device,
        };
        sign_profile_v2(seed, &p).unwrap()
    }

    #[test]
    fn newer_profile_wins_and_older_is_stale() {
        let seed = "22".repeat(32);
        let mut book = ProfileBookV2::new();
        let a = signed(&seed, 100, "Анна");
        let fp = a.profile.author.fp.clone();
        assert_eq!(book.upsert(a.clone()).unwrap(), UpsertOutcomeV2::Inserted);

        let b = signed(&seed, 200, "Анна Новая");
        assert_eq!(book.upsert(b.clone()).unwrap(), UpsertOutcomeV2::Updated);
        assert_eq!(book.get(&fp).unwrap().profile.display_name, "Анна Новая");

        // Старый профиль (меньший ts) не должен перетирать новый.
        assert_eq!(book.upsert(a).unwrap(), UpsertOutcomeV2::Stale);
        assert_eq!(book.get(&fp).unwrap().profile.display_name, "Анна Новая");
    }

    #[test]
    fn tampered_profile_is_refused() {
        let seed = "33".repeat(32);
        let mut book = ProfileBookV2::new();
        let mut s = signed(&seed, 100, "Анна");
        s.profile.display_name = "Подмена".into();
        assert!(matches!(book.upsert(s), Err(ProfileV2Error::InvalidSignature)));
        assert!(book.is_empty());
    }

    #[test]
    fn different_authors_live_side_by_side() {
        let mut book = ProfileBookV2::new();
        let a = signed(&"44".repeat(32), 100, "A");
        let b = signed(&"55".repeat(32), 100, "B");
        book.upsert(a).unwrap();
        book.upsert(b).unwrap();
        assert_eq!(book.len(), 2);
        let snap = book.snapshot();
        assert_eq!(snap.len(), 2);
    }
}
