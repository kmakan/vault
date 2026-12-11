//! Заявка в контакты: сборка на стороне отправителя и приём на стороне
//! получателя — по ADR-008 (`sfera/docs/design/ADR-008-contact-request-signing.md`).
//!
//! Зачем отдельный модуль: раньше в мосте жил только приём неподписанной заявки
//! (`accept_request`), то есть подмена `from` проходила молча, а выданное
//! приглашение ни на что не влияло. Здесь обе половины правила сведены вместе и
//! меряются тестами: подпись автора, свежесть, привязка к выданному приглашению.
//!
//! Команды моста (`social_build_contact_request`, `social_accept_signed_request`)
//! остаются тонкими: они только читают состояние и передают данные сюда.

use social_contacts::{
    ContactBook, ContactError, ContactRequest, RequestOutcome, SignedContactRequest,
};
use social_invite::InviteBook;
use social_model::{Author, Fingerprint};

/// Собрать подписанную заявку от лица владельца устройства.
///
/// `seed_hex` — ключ устройства: публичный ключ и отпечаток выводятся из него,
/// а не принимаются из UI. `now` передаётся снаружи, чтобы тест мог зафиксировать
/// время (в ядре нет вызовов системных часов).
pub fn build_signed_request(
    seed_hex: &str,
    to: Fingerprint,
    now: u64,
    nonce: impl Into<String>,
    message: impl Into<String>,
    address: impl Into<String>,
    invite: impl Into<String>,
) -> Result<SignedContactRequest, String> {
    let pub_key = social_model::post::public_key_hex(seed_hex).map_err(|e| e.to_string())?;
    let me = Author::from_public_key_hex(&pub_key).map_err(|e| e.to_string())?;
    let request = ContactRequest::new(me.fp.clone(), to, now, nonce, message)
        .map_err(|e| format!("{e:?}"))?
        .with_address(address);
    SignedContactRequest::new(request, invite, seed_hex).map_err(|e| format!("{e:?}"))
}

/// Принять подписанную заявку: подпись → свежесть → приглашение → дедуп.
///
/// Приглашение проверяется по книге, которую ведёт вызывающая сторона: отозванное
/// или несуществующее приглашение — отказ, а не «на всякий случай примем».
pub fn accept_signed_request(
    book: &mut ContactBook,
    invites: &InviteBook,
    signed: &SignedContactRequest,
    now: u64,
) -> Result<RequestOutcome, String> {
    let outcome = book
        .accept_signed_request(signed, now, |code| {
            invites
                .valid_invite(code, now)
                .map(|_| ())
                .map_err(|e| format!("{e:?}"))
        })
        .map_err(|e| match e {
            ContactError::InviteRejected(reason) => format!("приглашение отклонено: {reason}"),
            other => format!("{other:?}"),
        })?;
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use social_invite::Invite;

    const ME_SEED: &str = "3300000000000000000000000000000000000000000000000000000000000000";
    const PEER_SEED: &str = "4400000000000000000000000000000000000000000000000000000000000000";
    const NOW: u64 = 1_800_000_000;

    fn fp(seed: &str) -> Fingerprint {
        Author::from_public_key_hex(&social_model::post::public_key_hex(seed).unwrap())
            .unwrap()
            .fp
    }

    fn invite_book(code_seed: &str, expires_at: u64) -> (InviteBook, String) {
        let invite = Invite::new(
            &hex::decode(code_seed).unwrap(),
            fp(ME_SEED),
            Author::from_public_key_hex(&social_model::post::public_key_hex(ME_SEED).unwrap())
                .unwrap()
                .pub_key,
            expires_at,
        )
        .unwrap();
        let code = invite.code.clone();
        let mut book = InviteBook::default();
        book.issue(invite);
        (book, code)
    }

    #[test]
    fn peer_builds_request_and_owner_accepts_it() {
        let (invites, code) = invite_book(&"aa".repeat(32), NOW + 86_400);
        let signed = build_signed_request(
            PEER_SEED,
            fp(ME_SEED),
            NOW,
            "nonce-1",
            "привет",
            "peer@example.org",
            code,
        )
        .unwrap();

        let mut book = ContactBook::new();
        let outcome = accept_signed_request(&mut book, &invites, &signed, NOW).unwrap();
        assert_eq!(outcome, RequestOutcome::Accepted);
        let record = book.get(&fp(PEER_SEED)).unwrap();
        assert_eq!(record.address, "peer@example.org");
    }

    #[test]
    fn unknown_invite_is_rejected_even_with_valid_signature() {
        let (invites, _) = invite_book(&"bb".repeat(32), NOW + 86_400);
        let signed = build_signed_request(
            PEER_SEED,
            fp(ME_SEED),
            NOW,
            "nonce-2",
            "привет",
            "peer@example.org",
            "чужой-код",
        )
        .unwrap();

        let mut book = ContactBook::new();
        let err = accept_signed_request(&mut book, &invites, &signed, NOW).unwrap_err();
        assert!(err.contains("приглашение отклонено"), "получили: {err}");
        assert!(book.get(&fp(PEER_SEED)).is_none());
    }

    #[test]
    fn revoked_invite_stops_late_request() {
        let (mut invites, code) = invite_book(&"cc".repeat(32), NOW + 86_400);
        let signed = build_signed_request(
            PEER_SEED,
            fp(ME_SEED),
            NOW,
            "nonce-3",
            "привет",
            "peer@example.org",
            code.clone(),
        )
        .unwrap();
        invites.revoke(&code);

        let mut book = ContactBook::new();
        let err = accept_signed_request(&mut book, &invites, &signed, NOW).unwrap_err();
        assert!(err.contains("приглашение отклонено"), "получили: {err}");
    }

    #[test]
    fn tampered_sender_is_rejected() {
        let (invites, code) = invite_book(&"dd".repeat(32), NOW + 86_400);
        let mut signed = build_signed_request(
            PEER_SEED,
            fp(ME_SEED),
            NOW,
            "nonce-4",
            "привет",
            "peer@example.org",
            code,
        )
        .unwrap();
        // Подменяем текст: подпись перестаёт сходиться.
        signed.request.message = "подменённый текст".into();

        let mut book = ContactBook::new();
        let err = accept_signed_request(&mut book, &invites, &signed, NOW).unwrap_err();
        assert!(err.contains("BadSignature"), "получили: {err}");
    }

    #[test]
    fn stale_request_is_rejected() {
        let (invites, code) = invite_book(&"ee".repeat(32), NOW + 86_400);
        let signed = build_signed_request(
            PEER_SEED,
            fp(ME_SEED),
            NOW,
            "nonce-5",
            "привет",
            "peer@example.org",
            code,
        )
        .unwrap();

        let mut book = ContactBook::new();
        let later = NOW + social_contacts::CONTACT_REQUEST_MAX_AGE + 1;
        let err = accept_signed_request(&mut book, &invites, &signed, later).unwrap_err();
        assert!(err.contains("StaleRequest"), "получили: {err}");
    }
}
