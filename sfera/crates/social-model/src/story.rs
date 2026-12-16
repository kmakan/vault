//! История 24 ч (`story_v1`): подписанная запись с жёстким сроком жизни.
//!
//! Распределённая модель: история — обычная подписанная запись автора
//! (домен `sfera-story:v1\0`, не пересекается с постом/профилем/presence).
//! Сервер ничего не хранит: запись ходит адресными конвертами получателям,
//! медиа лежит в blob-хранилище устройства автора или в платном облаке.
//! «Жива» история ровно до `expires_at`; после — клиенты её не показывают и
//! витрина её не отдаёт. Закрепление навсегда — отдельное платное свойство
//! (сюда не входит: тут ТОЛЬКО 24 часа).

use serde::{Deserialize, Serialize};

use crate::post as signing;
use crate::Author;

/// Домен подписи истории.
pub const STORY_DOMAIN: &[u8] = b"sfera-story:v1\0";
/// Срок жизни истории по умолчанию: 24 часа (мс).
pub const STORY_TTL_MS: u64 = 24 * 60 * 60 * 1000;
/// Текст истории — короткий (это подпись к кадру, а не статья).
pub const MAX_STORY_TEXT_CHARS: usize = 300;

/// Тело истории.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoryV1 {
    pub author: Author,
    /// Когда опубликована (мс Unix).
    pub ts: u64,
    /// Когда история исчезает (мс Unix): `ts + STORY_TTL_MS`.
    pub expires_at: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Медиа истории — id зашифрованного блоба (hex), ключ — в E2E-конверте.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
}

/// Подписанная история (+ список получателей-подписчиков не входит в подпись:
/// это адресация доставки, а не свойство записи).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedStory {
    pub story: StoryV1,
    pub sig: String,
}

impl StoryV1 {
    /// Форма записи: сроки согласованы (жизнь не длиннее 24 ч), текст не пуст
    /// сверх предела, у автора есть ключ.
    pub fn validate(&self) -> Result<(), String> {
        if self.expires_at <= self.ts {
            return Err("story expires_at must be after ts".to_string());
        }
        if self.expires_at - self.ts > STORY_TTL_MS {
            return Err("story lifetime exceeds 24h".to_string());
        }
        if self.text.chars().count() > MAX_STORY_TEXT_CHARS {
            return Err(format!("story text exceeds {MAX_STORY_TEXT_CHARS} chars"));
        }
        if self.text.trim().is_empty() && self.media.is_none() {
            return Err("story must have text or media".to_string());
        }
        if self.author.pub_key.is_empty() {
            return Err("story author has no key".to_string());
        }
        Ok(())
    }
}

/// Собрать и подписать историю. `now_ms` — момент публикации.
pub fn compose_story(
    seed_hex: &str,
    now_ms: u64,
    text: &str,
    media: Option<&str>,
) -> Result<SignedStory, String> {
    let pub_hex = signing::public_key_hex(seed_hex)?;
    let author = Author::from_public_key_hex(&pub_hex)?;
    let story = StoryV1 {
        author,
        ts: now_ms,
        expires_at: now_ms.saturating_add(STORY_TTL_MS),
        text: text.to_string(),
        media: media.map(str::to_string),
    };
    story.validate()?;
    let sig = signing::sign_with_domain(STORY_DOMAIN, seed_hex, &story)?;
    Ok(SignedStory { story, sig })
}

/// Подпись и форма.
pub fn verify_story(signed: &SignedStory) -> bool {
    signed.story.validate().is_ok()
        && signing::verify_with_domain(
            STORY_DOMAIN,
            &signed.story,
            &signed.story.author,
            &signed.sig,
        )
}

/// История видна в момент `now_ms`: подпись верна и срок не вышел.
pub fn is_story_alive(signed: &SignedStory, now_ms: u64) -> bool {
    verify_story(signed) && now_ms < signed.story.expires_at
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed() -> String {
        "88".repeat(32)
    }

    #[test]
    fn story_is_alive_for_24h_and_then_disappears() {
        let s = compose_story(&seed(), 1_000_000, "привет", Some("blob123")).unwrap();
        assert!(verify_story(&s));
        assert_eq!(s.story.expires_at, 1_000_000 + STORY_TTL_MS);
        assert!(is_story_alive(&s, 1_000_000));
        assert!(is_story_alive(&s, s.story.expires_at - 1));
        assert!(!is_story_alive(&s, s.story.expires_at), "ровно в expires_at история уже исчезла");
    }

    #[test]
    fn story_cannot_live_longer_than_24h() {
        let mut s = compose_story(&seed(), 1_000, "x", None).unwrap();
        s.story.expires_at = s.story.ts + STORY_TTL_MS + 1;
        assert!(s.story.validate().is_err());
    }

    #[test]
    fn empty_story_and_oversized_text_are_rejected() {
        assert!(compose_story(&seed(), 1_000, "   ", None).is_err());
        assert!(compose_story(&seed(), 1_000, &"я".repeat(MAX_STORY_TEXT_CHARS + 1), None).is_err());
        assert!(compose_story(&seed(), 1_000, "", Some("blob")).is_ok(), "медиа без текста — нормально");
    }

    #[test]
    fn tampering_and_foreign_domain_fail() {
        let mut s = compose_story(&seed(), 1_000, "текст", None).unwrap();
        s.story.text = "другой".into();
        assert!(!verify_story(&s));
        assert!(!is_story_alive(&s, 1_000));

        let pub_hex = signing::public_key_hex(&seed()).unwrap();
        let author = Author::from_public_key_hex(&pub_hex).unwrap();
        let st = StoryV1 { author, ts: 1, expires_at: 2, text: "x".into(), media: None };
        let sig = signing::sign_with_domain(b"sfera-post:v1\0", &seed(), &st).unwrap();
        assert!(!verify_story(&SignedStory { story: st, sig }));
    }
}
