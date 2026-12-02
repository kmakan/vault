//! IMAP-приём Sfera: только свои социальные письма и только BODY.PEEK.
//!
//! Это транспортный адаптер, а не монитор всего ящика. Обычные письма не
//! скачиваются телом; UID и папка образуют локальный cursor дедупликации.
//! Криптография и правила профиля остаются в social-app/social-ffi.

use std::io::{BufRead, BufReader};
use std::net::TcpStream;
use std::path::{Path, PathBuf};

use native_tls::TlsConnector;
use social_ffi::SferaState;

/// Приём ранних dev-писем, уже оставшихся в тестовых ящиках. Новые письма
/// этот маркер не используют: классификация stealth идёт по телу.
pub const LEGACY_SUBJECT_PREFIX: &str = "sfera-profile:";
const CURSOR_FILE: &str = "imap-received.json";
const FETCH_LIMIT: usize = 50;

#[derive(Clone, Debug)]
pub struct ImapConfig {
    pub email: String,
    pub password: String,
    pub server: String,
    pub port: u16,
    pub allow_insecure: bool,
}

impl ImapConfig {
    pub fn from_env() -> Result<Option<Self>, String> {
        let Ok(email) = std::env::var("SFERA_IMAP_EMAIL") else { return Ok(None) };
        let password = std::env::var("SFERA_IMAP_PASSWORD")
            .map_err(|_| "SFERA_IMAP_PASSWORD is required with SFERA_IMAP_EMAIL".to_string())?;
        let server = std::env::var("SFERA_IMAP_SERVER")
            .map_err(|_| "SFERA_IMAP_SERVER is required with SFERA_IMAP_EMAIL".to_string())?;
        let port = std::env::var("SFERA_IMAP_PORT")
            .unwrap_or_else(|_| "993".into())
            .parse::<u16>()
            .map_err(|_| "SFERA_IMAP_PORT must be a valid TCP port".to_string())?;
        let allow_insecure = std::env::var("SFERA_IMAP_ALLOW_INSECURE").as_deref() == Ok("1");
        if allow_insecure && !matches!(server.as_str(), "127.0.0.1" | "localhost" | "::1") {
            return Err("plaintext IMAP is allowed only for a local test server".into());
        }
        if email.is_empty() || password.is_empty() || server.is_empty() {
            return Err("SFERA_IMAP_EMAIL/PASSWORD/SERVER must not be empty".into());
        }
        Ok(Some(Self { email, password, server, port, allow_insecure }))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct ReceiveReport {
    pub scanned: usize,
    pub candidates: usize,
    pub accepted: usize,
    pub duplicates: usize,
    pub rejected: usize,
    #[serde(default)]
    pub diagnostic: Vec<String>,
    pub profiles: usize,
    pub comments: usize,
    pub reactions: usize,
    #[serde(default)]
    pub delegates: usize,
    pub posts: usize,
    /// Принятые подписанные карточки организаций (каталог продавца).
    #[serde(default)]
    pub business_cards: usize,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Cursor {
    v: u8,
    ids: Vec<String>,
}

fn cursor_path(data_dir: &Path) -> PathBuf { data_dir.join(CURSOR_FILE) }

fn load_cursor(data_dir: &Path) -> Result<std::collections::HashSet<String>, String> {
    let path = cursor_path(data_dir);
    if !path.exists() { return Ok(Default::default()); }
    let cursor: Cursor = serde_json::from_str(
        &std::fs::read_to_string(path).map_err(|e| format!("read IMAP cursor: {e}"))?,
    ).map_err(|e| format!("parse IMAP cursor: {e}"))?;
    if cursor.v != 1 { return Err("unsupported IMAP cursor version".into()); }
    Ok(cursor.ids.into_iter().collect())
}

fn save_cursor(data_dir: &Path, ids: &std::collections::HashSet<String>) -> Result<(), String> {
    std::fs::create_dir_all(data_dir).map_err(|e| format!("create IMAP cursor dir: {e}"))?;
    let mut ids: Vec<_> = ids.iter().cloned().collect();
    ids.sort();
    let path = cursor_path(data_dir);
    let tmp = path.with_extension("tmp");
    let body = serde_json::to_vec(&Cursor { v: 1, ids }).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, body).map_err(|e| format!("write IMAP cursor: {e}"))?;
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("protect IMAP cursor: {e}"))?;
    }
    std::fs::rename(tmp, path).map_err(|e| format!("commit IMAP cursor: {e}"))
}

fn read_line<S: ReadWrite>(reader: &mut BufReader<S>, transcript: &mut String) -> Result<String, String> {
    let mut line = String::new();
    let count = reader.read_line(&mut line).map_err(|e| format!("IMAP read: {e}"))?;
    if count == 0 { return Err("IMAP connection closed".into()); }
    transcript.push_str(&line);
    Ok(line)
}

fn command<S: ReadWrite>(
    reader: &mut BufReader<S>,
    tag: &str,
    command: &str,
    transcript: &mut String,
) -> Result<Vec<String>, String> {
    reader.get_mut().write_all(format!("{tag} {command}\r\n").as_bytes())
        .map_err(|e| format!("IMAP write: {e}"))?;
    reader.get_mut().flush().map_err(|e| format!("IMAP flush: {e}"))?;
    let mut lines = Vec::new();
    loop {
        let line = read_line(reader, transcript)?;
        if line.starts_with(&format!("{tag} OK")) { return Ok(lines); }
        if line.starts_with(&format!("{tag} NO")) || line.starts_with(&format!("{tag} BAD")) {
            return Err("IMAP command rejected".into());
        }
        lines.push(line);
    }
}

fn parse_uids(lines: &[String]) -> Vec<u32> {
    let mut uids: Vec<u32> = lines.iter()
        .filter_map(|line| line.strip_prefix("* SEARCH "))
        .flat_map(|tail| tail.split_whitespace().filter_map(|s| s.parse().ok()))
        .collect();
    uids.sort_unstable_by(|a, b| b.cmp(a));
    uids.truncate(FETCH_LIMIT);
    uids
}

fn header_value(headers: &str, name: &str) -> String {
    let mut lines = headers.lines().peekable();
    let mut value = String::new();
    while let Some(line) = lines.next() {
        if line.is_empty() { break; }
        if !value.is_empty() && line.starts_with([' ', '\t']) {
            value.push(' ');
            value.push_str(line.trim());
        } else if let Some(rest) = line.strip_prefix(name) {
            value = rest.trim().to_string();
        }
    }
    value
}

/// Разобрать PEEK-ответ без раскрытия содержимого в логах.
/// JSON находится сразу после маркера `{length}` IMAP literal. Провайдер
/// может вернуть text/plain напрямую или полное MIME-письмо с base64/QP.
fn envelope_prefix_from_peek(response: &str) -> Result<String, String> {
    let (_, body) = response.split_once("}\r\n")
        .or_else(|| response.split_once("}\n"))
        .ok_or_else(|| "IMAP body prefix has no literal".to_string())?;
    Ok(body.lines()
        .take_while(|line| !line.starts_with(')'))
        .collect::<Vec<_>>().join("\n"))
}

pub fn envelope_from_peek(response: &str) -> Result<social_delivery::SealedEnvelope, String> {
    let body = envelope_prefix_from_peek(response)?;
    // RFC 5321: экранирование точки в начале строки относится к DATA SMTP,
    // а не к хранимому IMAP-сообщению; исходный JSON здесь не изменяем.
    envelope_from_message(body.trim_end_matches(['\r', '\n']))
}

fn envelope_from_message(message: &str) -> Result<social_delivery::SealedEnvelope, String> {
    if let Ok(envelope) = serde_json::from_str(message.trim()) {
        return Ok(envelope);
    }
    fn text_part(part: &mailparse::ParsedMail<'_>) -> Result<Option<Vec<u8>>, mailparse::MailParseError> {
        if part.subparts.is_empty() && part.ctype.mimetype.eq_ignore_ascii_case("text/plain") {
            return part.get_body_raw().map(Some);
        }
        for child in &part.subparts {
            if let Some(body) = text_part(child)? { return Ok(Some(body)); }
        }
        Ok(None)
    }
    let parsed = mailparse::parse_mail(message.as_bytes()).map_err(|e| format!("MIME: {e}"))?;
    let bytes = text_part(&parsed).map_err(|e| format!("MIME body: {e}"))?
        .ok_or_else(|| "MIME text/plain part is missing".to_string())?;
    let json = String::from_utf8(bytes).map_err(|_| "MIME text is not UTF-8".to_string())?;
    parse_sealed_json(&json)
}

/// Единственный JSON-объект в text/plain. Провайдеры могут разрезать
/// длинные hex-поля на строки по 76 байт; другие переносы не выбрасываем.
fn parse_sealed_json(text: &str) -> Result<social_delivery::SealedEnvelope, String> {
    let start = text.find("{\r\n\"v\":")
        .or_else(|| text.find("{\n\"v\":"))
        .or_else(|| text.trim_start().strip_prefix("{\"v\":").map(|_| text.len() - text.trim_start().len()))
        .ok_or_else(|| "sealed envelope object is missing".to_string())?;
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    let mut end = None;
    for (offset, c) in text[start..].char_indices() {
        if quoted {
            if escaped { escaped = false; }
            else if c == '\\' { escaped = true; }
            else if c == '"' { quoted = false; }
        } else {
            match c {
                '"' => quoted = true,
                '{' => depth += 1,
                '}' => {
                    depth = depth.checked_sub(1).ok_or_else(|| "invalid JSON object".to_string())?;
                    if depth == 0 { end = Some(start + offset + 1); break; }
                }
                _ => {}
            }
        }
    }
    let end = end.ok_or_else(|| "unterminated sealed envelope".to_string())?;
    let object = &text[start..end];
    if !text[end..].trim().is_empty() {
        return Err("trailing content after sealed envelope".into());
    }
    let unwrapped = object.replace("\r\n", "").replace('\n', "");
    serde_json::from_str(&unwrapped).map_err(|e| format!("sealed envelope JSON: {e}"))
}

/// Внешний формат конверта не раскрывает содержимое. Маркер используется
/// только как дешёвый предфильтр: дешифрование и проверка подписи остаются
/// обязательными в social-app. Обычные письма с непустой темой не скачиваем;
/// старый маркер допускаем лишь для совместимости с уже отправленными dev-письмами.
pub fn body_may_be_sfera(body: &str) -> bool {
    body.trim_start().starts_with("{\"v\":")
}

pub fn subject_is_legacy_sfera(subject: &str) -> bool {
    subject.starts_with(LEGACY_SUBJECT_PREFIX)
}

trait ReadWrite: std::io::Read + std::io::Write {}
impl<T: std::io::Read + std::io::Write> ReadWrite for T {}

fn fetch_with_stream<S: ReadWrite>(
    stream: S,
    config: &ImapConfig,
    data_dir: &Path,
    state: &SferaState,
) -> Result<ReceiveReport, String> {
    let mut transcript = String::new();
    let mut reader = BufReader::new(stream);
    read_line(&mut reader, &mut transcript)?;
    command(&mut reader, "a1", "CAPABILITY", &mut transcript)?;
    // LOGIN содержит пароль: команда не попадает ни в transcript, ни в ошибки.
    reader.get_mut().write_all(format!("a2 LOGIN \"{}\" \"{}\"\r\n", config.email.replace('"', ""), config.password.replace('"', "")).as_bytes())
        .map_err(|e| format!("IMAP login write: {e}"))?;
    reader.get_mut().flush().map_err(|e| format!("IMAP login flush: {e}"))?;
    loop {
        let line = read_line(&mut reader, &mut transcript)?;
        if line.starts_with("a2 OK") { break; }
        if line.starts_with("a2 NO") || line.starts_with("a2 BAD") {
            return Err("IMAP login rejected".into());
        }
    }
    command(&mut reader, "a3", "SELECT INBOX", &mut transcript)?;
    let search = std::env::var("SFERA_LIVE_STARTED").ok()
        .map(|date| format!("UID SEARCH SINCE {date}"))
        .unwrap_or_else(|| "UID SEARCH ALL".to_string());
    let found = command(&mut reader, "a4", &search, &mut transcript)?;
    let uids = parse_uids(&found);
    let mut seen = load_cursor(data_dir)?;
    let mut report = ReceiveReport { scanned: uids.len(), ..Default::default() };
    for (index, uid) in uids.into_iter().enumerate() {
        let id = format!("INBOX:{uid}");
        if seen.contains(&id) { continue; }
        let tag = format!("h{index}");
        let header_lines = command(
            &mut reader, &tag,
            &format!("UID FETCH {uid} (UID BODY.PEEK[HEADER.FIELDS (SUBJECT)])"),
            &mut transcript,
        )?;
        let subject = header_value(&header_lines.concat(), "Subject:");
        let legacy = subject_is_legacy_sfera(&subject);
        if !subject.trim().is_empty() && !legacy { continue; }
        if !legacy {
            let tag = format!("p{index}");
            let prefix_lines = command(
                &mut reader, &tag,
                &format!("UID FETCH {uid} (UID BODY.PEEK[TEXT]<0.32>)"),
                &mut transcript,
            )?;
            if !body_may_be_sfera(&envelope_prefix_from_peek(&prefix_lines.concat())?) {
                continue;
            }
        }
        report.candidates += 1;
        let tag = format!("b{index}");
        let body_lines = command(
            &mut reader, &tag,
            &format!("UID FETCH {uid} (UID BODY.PEEK[])"),
            &mut transcript,
        )?;
        let parsed = envelope_from_peek(&body_lines.concat())
            .map_err(|e| e.to_string())
            .and_then(|envelope| {
                if !state.is_envelope_recipient(&envelope) {
                    return Ok(Err("recipient fingerprint does not match".to_string()));
                }
                state.receive_envelope(&envelope).map(Ok).map_err(|e| {
                    if e.code == "retryable" { e.code } else { e.message }
                })
            });
        match parsed {
            Ok(Ok(outcome)) => {
                if outcome.outcome == "inserted" || outcome.outcome == "updated" {
                    match outcome.event.as_deref() {
                        Some("profile") => report.profiles += 1,
                        Some("comment") => report.comments += 1,
                        Some("reaction") => report.reactions += 1,
                        Some("delegate") => report.delegates += 1,
                        Some("post") => report.posts += 1,
                        Some("business_card") => report.business_cards += 1,
                        _ => {}
                    }
                }
                if seen.insert(id) {
                    report.accepted += 1;
                } else {
                    report.duplicates += 1;
                }
            }
            Err(error) | Ok(Err(error)) => {
                report.diagnostic.push(error.clone());
                // Неполный PQ-конверт оставляем на следующий проход; остальные
                // отказы необратимы для этого UID и не вызывают PQ бесконечно.
                if error == "retryable" {
                    report.rejected += 1;
                } else if seen.insert(id) {
                    report.rejected += 1;
                } else {
                    report.duplicates += 1;
                }
            }
        }
    }
    save_cursor(data_dir, &seen)?;
    let _ = command(&mut reader, "zz", "LOGOUT", &mut transcript);
    Ok(report)
}

/// Один явный цикл приёма. Планировщик и живой ящик не запускаются скрыто.
pub fn receive_once(
    config: &ImapConfig,
    data_dir: &Path,
    state: &SferaState,
) -> Result<ReceiveReport, String> {
    let stream = TcpStream::connect((config.server.as_str(), config.port))
        .map_err(|e| format!("IMAP connect: {e}"))?;
    if config.allow_insecure {
        return fetch_with_stream(stream, config, data_dir, state);
    }
    let tls = TlsConnector::builder().build().map_err(|e| format!("IMAP TLS: {e}"))?;
    let stream = tls.connect(&config.server, stream).map_err(|e| format!("IMAP TLS connect: {e}"))?;
    fetch_with_stream(stream, config, data_dir, state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use social_app::{Identity, SferaApp};
    use social_sync::{Quota, RetryPolicy};
    use storage_local::LocalStore;
    use std::sync::Arc;

    #[test]
    fn gmail_mime_and_wrapped_json_are_decoded_before_envelope() {
        let sender = social_keys::EncryptionIdentity::generate([11; 32]).unwrap();
        let recipient = social_keys::EncryptionIdentity::generate([22; 32]).unwrap();
        let envelope = social_delivery::seal_payload("test", &sender.sender_material(),
            &social_delivery::RecipientKeyMaterial {
                fp: recipient.fingerprint().unwrap(),
                x25519_public_hex: recipient.x25519_public_hex().into(),
                pq_ek_b64: recipient.pq_ek_b64().into(), address: "peer@example.org".into(),
            }).unwrap();
        let payload = serde_json::to_string(&envelope).unwrap();
        let encoded = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &payload);
        let wrapped = encoded.as_bytes().chunks(12)
            .map(|line| std::str::from_utf8(line).unwrap())
            .collect::<Vec<_>>().join("\r\n");
        let message = format!(
            "From: peer@example.org\r\nSubject: sfera-profile:id\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{wrapped}");
        let response = format!("* 1 FETCH (UID 1 BODY[] {{{}}}\r\n{message}\r\n)\r\n", message.len());
        let envelope = envelope_from_peek(&response).unwrap();
        assert_eq!(envelope.v, 1);

        // Gmail: 7bit text/plain, переносы прямо внутри длинной hex-строки.
        let wrapped_json = payload.as_bytes().chunks(76)
            .map(|line| std::str::from_utf8(line).unwrap())
            .collect::<Vec<_>>().join("\r\n");
        let message = format!(
            "From: peer@example.org\r\nSubject: sfera-profile:id\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{wrapped_json}");
        let response = format!("* 2 FETCH (UID 2 BODY[] {{{}}}\r\n{message}\r\n)\r\n", message.len());
        let envelope = envelope_from_peek(&response).unwrap();
        assert_eq!(envelope.v, 1);
        assert!(envelope_from_peek("* 1 FETCH (UID 1 BODY[] {9}\r\nnot json\r\n)\r\n").is_err());
    }

    #[test]
    fn stealth_uses_body_prefix_and_legacy_subject_is_read_only_for_old_mail() {
        assert!(body_may_be_sfera("{\"v\":1,\"mode\":\"pq1\"}"));
        assert!(body_may_be_sfera("\r\n{\"v\":"));
        assert!(!body_may_be_sfera("Обычное письмо"));
        assert!(subject_is_legacy_sfera("sfera-profile:abc"));
        assert!(!subject_is_legacy_sfera("hello"));
        assert!(!subject_is_legacy_sfera("Re: sfera-profile:abc"));
    }

    #[test]
    fn uid_search_is_sorted_and_limited() {
        let lines = vec!["* SEARCH 2 90 1 51\r\n".into()];
        assert_eq!(parse_uids(&lines), vec![90, 51, 2, 1]);
    }

    #[test]
    fn folded_subject_is_read() {
        assert_eq!(header_value("Subject: sfera-profile:\r\n abc\r\n\r\n", "Subject:"), "sfera-profile: abc");
    }

    #[test]
    fn cursor_rejects_unknown_version() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(cursor_path(dir.path()), r#"{"v":2,"ids":[]}"#).unwrap();
        assert!(load_cursor(dir.path()).is_err());
    }

    #[test]
    fn real_envelope_is_received_over_peek_and_foreign_body_is_not_fetched() {
        use std::io::Write;
        use std::net::TcpListener;

        const SEED: &str = "0100000000000000000000000000000000000000000000000000000000000000";
        let sender = social_keys::EncryptionIdentity::generate([11; 32]).unwrap();
        let recipient = social_keys::EncryptionIdentity::generate([22; 32]).unwrap();
        let signed = social_profile::compose(SEED, 100, "Аня", "", None, vec![]).unwrap();
        let plaintext = social_profile::envelope_json(&signed, None).unwrap();
        let author_seed = "0200000000000000000000000000000000000000000000000000000000000000";
        let post = social_post::compose(author_seed, 101, "Секретный пост", social_post::PostAudience {
            id: "imap-test".into(), epoch: 1, spec: social_rights::Audience::AllContacts,
        }, vec![]).unwrap();
        let post_plaintext = social_post::post_envelope_json(&post).unwrap();
        let post_envelope = social_delivery::seal_payload(
            &post_plaintext,
            &sender.sender_material(),
            &social_delivery::RecipientKeyMaterial {
                fp: recipient.fingerprint().unwrap(),
                x25519_public_hex: recipient.x25519_public_hex().into(),
                pq_ek_b64: recipient.pq_ek_b64().into(),
                address: "peer@example.org".into(),
            },
        ).unwrap();
        let post_payload = serde_json::to_string(&post_envelope).unwrap();
        let mut foreign_envelope = post_envelope.clone();
        foreign_envelope.to = social_keys::EncryptionIdentity::generate([33; 32]).unwrap().fingerprint().unwrap();
        let foreign_payload = serde_json::to_string(&foreign_envelope).unwrap();
        let envelope = social_delivery::seal_payload(
            &plaintext,
            &sender.sender_material(),
            &social_delivery::RecipientKeyMaterial {
                fp: recipient.fingerprint().unwrap(),
                x25519_public_hex: recipient.x25519_public_hex().into(),
                pq_ek_b64: recipient.pq_ek_b64().into(),
                address: "peer@example.org".into(),
            },
        ).unwrap();
        let payload = serde_json::to_string(&envelope).unwrap();
        assert!(envelope.to.same(&recipient.fingerprint().unwrap()));

        // Пятое письмо — подписанная карточка продавца. Проверяем, что общий
        // inbox отличил её от профиля и посчитал отдельно: иначе каталог
        // доехал бы, а отчёт приёма промолчал.
        let seller = social_app::Identity::from_seed("0300000000000000000000000000000000000000000000000000000000000000").unwrap();
        let card = social_business::BusinessCardV1::new(
            seller.author().clone(),
            1_000,
            social_business::BusinessCategory::Cafe,
            vec![],
            social_business::BusinessContacts { phone: None, email: None, address: None },
            vec![social_business::CatalogItem {
                sku: "tea-1".into(), title: "Чай".into(), price_kopecks: 15_000, in_stock: true,
            }],
            vec![],
            None,
        ).unwrap().sign(seller.signing_seed()).unwrap();
        let card_plaintext = social_business::BusinessCardEnvelope::new(card).to_json().unwrap();
        let card_envelope = social_delivery::seal_payload(
            &card_plaintext,
            &sender.sender_material(),
            &social_delivery::RecipientKeyMaterial {
                fp: recipient.fingerprint().unwrap(),
                x25519_public_hex: recipient.x25519_public_hex().into(),
                pq_ek_b64: recipient.pq_ek_b64().into(),
                address: "peer@example.org".into(),
            },
        ).unwrap();
        let card_payload = serde_json::to_string(&card_envelope).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let mut commands = Vec::new();
            for _ in 0..2 {
            let (mut socket, _) = listener.accept().unwrap();
            socket.write_all(b"* OK localhost IMAP4rev1\r\n").unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 { break; }
                let (tag, command) = line.split_once(' ').unwrap();
                commands.push(command.trim().to_string());
                let upper = command.to_ascii_uppercase();
                if upper.starts_with("CAPABILITY") {
                    socket.write_all(b"* CAPABILITY IMAP4rev1 UIDPLUS\r\n").unwrap();
                } else if upper.starts_with("LOGIN") {
                    // Пароль не сохраняем в transcript assertions.
                } else if upper.starts_with("SELECT") {
                    socket.write_all(b"* 5 EXISTS\r\n").unwrap();
                } else if upper.starts_with("UID SEARCH") {
                    socket.write_all(b"* SEARCH 1 2 3 4 5\r\n").unwrap();
                } else if upper.contains("HEADER.FIELDS") {
                    let subject = if command.contains(" 1 ") { "ordinary mail" } else { "" };
                    socket.write_all(format!("* 1 FETCH (UID 1 BODY[HEADER.FIELDS (SUBJECT)] {{{}}}\r\nSubject: {}\r\n\r\n)\r\n", subject.len() + 11, subject).as_bytes()).unwrap();
                } else if upper.contains("BODY.PEEK[TEXT]") {
                    let prefix = if command.contains(" 1 ") { "Обычный текст" } else { "{\"v\":1,\"mode\":\"pq1\"" };
                    socket.write_all(format!("* 1 FETCH (UID 1 BODY[TEXT]<0> {{{}}}\r\n{}\r\n)\r\n", prefix.len(), prefix).as_bytes()).unwrap();
                } else if upper.contains("BODY.PEEK[]") {
                    let (uid, body) = match () {
                        _ if command.contains(" 2 ") => (2, payload.as_str()),
                        _ if command.contains(" 3 ") => (3, post_payload.as_str()),
                        _ if command.contains(" 5 ") => (5, card_payload.as_str()),
                        _ => (4, foreign_payload.as_str()),
                    };
                    socket.write_all(format!("* {uid} FETCH (UID {uid} BODY[] {{{}}}\r\n{}\r\n)\r\n", body.len(), body).as_bytes()).unwrap();
                } else if upper.starts_with("LOGOUT") {
                    socket.write_all(b"* BYE\r\n").unwrap();
                }
                socket.write_all(format!("{tag} OK done\r\n").as_bytes()).unwrap();
                if upper.starts_with("LOGOUT") { break; }
            }
            }
            commands
        });

        let dir = tempfile::tempdir().unwrap();
        social_keys::save_at(&dir.path().join("keys"), &recipient).unwrap();
        let core = social_app::SferaApp::new(
            social_app::Identity::from_seed(SEED).unwrap(),
            std::sync::Arc::new(storage_local::LocalStore::new(dir.path().join("blobs")).unwrap()),
            social_sync::RetryPolicy::default(),
            social_sync::Quota::new(60, 1_000_000, 10, 0),
        );
        let state = SferaState::new(core, None).with_keys_dir(dir.path().join("keys"));
        let config = ImapConfig {
            email: "sfera@example.org".into(), password: "test-only".into(),
            server: "127.0.0.1".into(), port, allow_insecure: true,
        };
        let stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let report = fetch_with_stream(stream, &config, dir.path(), &state).unwrap();
        assert_eq!(report, ReceiveReport {
            scanned: 5, candidates: 4, accepted: 3, duplicates: 0, rejected: 1,
            profiles: 1, comments: 0, reactions: 0, delegates: 0, posts: 1,
            business_cards: 1,
            diagnostic: vec!["recipient fingerprint does not match".into()],
        });
        state.call(|app| {
            assert_eq!(app.feed_snapshot().len(), 1);
            assert_eq!(app.feed_snapshot()[0].post.body, "Секретный пост");
            Ok::<(), social_ffi::CommandError>(())
        }).unwrap();
        let repeated = fetch_with_stream(
            std::net::TcpStream::connect(("127.0.0.1", port)).unwrap(),
            &config, dir.path(), &state,
        ).unwrap();
        assert_eq!(repeated.accepted, 0);
        assert_eq!(
            repeated.profiles + repeated.comments + repeated.reactions + repeated.posts
                + repeated.business_cards,
            0
        );
        let reloaded = SferaApp::new(Identity::from_seed(SEED).unwrap(),
            Arc::new(LocalStore::new(dir.path().join("new-blobs")).unwrap()),
            RetryPolicy::default(), Quota::new(60, 1_000_000, 10, 0));
        let reloaded = SferaState::new(reloaded, None)
            .with_keys_dir(dir.path().join("keys")).load_received_profiles().unwrap();
        reloaded.call(|app| {
            assert_eq!(app.feed_snapshot().len(), 1);
            assert_eq!(app.feed_snapshot()[0].post.body, "Секретный пост");
            Ok::<(), social_ffi::CommandError>(())
        }).unwrap();
        let commands = server.join().unwrap();
        assert!(commands.iter().filter(|c| c.contains("BODY.PEEK[]")).count() == 4);
        assert!(commands.iter().all(|c| !c.contains("RFC822") && !c.to_ascii_uppercase().contains("STORE")));
        assert!(commands.iter().all(|c| c.contains("PEEK") || !c.contains("BODY")));
    }
}
