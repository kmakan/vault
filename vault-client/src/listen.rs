//! Headless listener (M2 bots-1, t_58dcac71) — `vault --listen`.
//!
//! Бот-режим без REPL: коннект к ящику, поллинг INBOX + relay-poll,
//! расшифровка входящих, выдача событий в stdout (NDJSON), чтение ответов
//! из stdin (NDJSON). Wire-формат идентичен Desktop/REPL (тот же AAD-конверт).
//!
//! События наружу (stdout, по строке JSON):
//!   {"type":"ready","email":"..."}
//!   {"type":"msg","id":"<env id>","from":"user@x","text":"...","ts":<ms>}
//! Команды внутрь (stdin, по строке JSON):
//!   {"action":"send","to":"user@x","text":"...","reply_to":"<env id>"}
//!   {"action":"quit"}
//!
//! Автоонбординг: первое письмо от человека несёт его pubkey/pq/tok внутри
//! конверта — бот молча сохраняет контакт (паттерн Desktop contact-merge /
//! repl.rs "Relay: peer token learned") и может отвечать гибридом без QR.

use std::collections::HashSet;
use std::io::Write;

use anyhow::Result;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::api::client::Config;
use crate::api::email::{EmailClient, EmailConfig};
use crate::cli::commands::provider_hosts;
use crate::crypto::CryptoClient;
use crate::vault::contacts::Contact;
use crate::vault::relay::{self, RelayState};
use crate::vault::ContactBook;

/// Тик поллинга: 15с — relay-дубль читается каждый тик (мгновенно), письма
/// — фолбэк (30-60с). Переопределяется --listen-interval.
const POLL_SECS: u64 = 15;

pub async fn run(config: Config, interval_secs: u64) -> Result<()> {
    let email = config
        .email
        .clone()
        .filter(|e| !e.is_empty())
        .ok_or_else(|| anyhow::anyhow!("--listen requires -e <email>"))?;
    let password = std::env::var("VAULT_PASSWORD").unwrap_or_default();
    if password.is_empty() {
        anyhow::bail!("--listen requires VAULT_PASSWORD env");
    }
    let (imap_host, smtp_host, smtp_port) = provider_hosts(&email);

    let mut crypto = CryptoClient::new();
    if !crypto.load_keypair() {
        anyhow::bail!("--listen requires existing keys (~/.vault/keys) — run the REPL once (login) first");
    }
    let mut contact_book = ContactBook::load_default().unwrap_or_default();

    let mut relay_state = RelayState::load();
    if relay_state.enabled && relay_state.my_token.is_empty() {
        match relay::register(&crypto.fingerprint()) {
            Ok(tok) => {
                relay_state.my_token = tok;
                let _ = relay_state.save();
            }
            Err(e) => tracing::warn!("relay register failed (email-only mode): {e}"),
        }
    }

    let mut client = EmailClient::new(EmailConfig {
        imap_server: config
            .server
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| imap_host.to_string()),
        smtp_server: smtp_host.to_string(),
        smtp_port,
        email: email.clone(),
        password,
        ..Default::default()
    });
    client.connect_imap().await?;

    // Durable dedup: переживает рестарты (аналог update-offset у Telegram-ботов)
    // — иначе после перезапуска бот перечитает весь UNSEEN-бэклог и ответит на
    // старые сообщения заново.
    let seen_file = dirs::home_dir()
        .map(|h| h.join(".vault/listen_seen.json"))
        .unwrap_or_else(|| std::path::PathBuf::from(".vault/listen_seen.json"));
    let mut seen: HashSet<String> = std::fs::read_to_string(&seen_file)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .collect();
    let mut seen_order: Vec<String> = seen.iter().cloned().collect();

    let mut out = std::io::stdout();
    emit(&mut out, &serde_json::json!({"type":"ready","email":email}));

    let (cmdtx, mut cmdrx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    tokio::spawn(async move {
        let mut lines = BufReader::new(tokio::io::stdin()).lines();
        loop {
            match lines.next_line().await {
                Ok(Some(line)) => {
                    tracing::debug!("stdin line: {} bytes", line.len());
                    let line = line.trim().to_string();
                    if line.is_empty() {
                        continue;
                    }
                    match serde_json::from_str::<Value>(&line) {
                        Ok(v) => {
                            if cmdtx.send(v).is_err() {
                                return;
                            }
                        }
                        Err(e) => tracing::warn!("bad stdin command: {e}"),
                    }
                }
                Ok(None) => {
                    // stdin закрыт (мост умер) — корректно завершаемся
                    let _ = cmdtx.send(serde_json::json!({"action":"quit"}));
                    return;
                }
                Err(e) => {
                    tracing::warn!("stdin read error: {e}");
                    return;
                }
            }
        }
    });

    let interval = tokio::time::Duration::from_secs(interval_secs.max(5));
    loop {
        tokio::select! {
            Some(cmd) = cmdrx.recv() => {
                if cmd.get("action").and_then(|v| v.as_str()) == Some("quit") {
                    return Ok(());
                }
                handle_command(&cmd, &mut crypto, &contact_book, &mut client, &mut relay_state, &mut out).await;
            }
            _ = tokio::time::sleep(interval) => {
                tick(&mut client, &mut crypto, &mut contact_book, &mut relay_state, &mut seen, &mut seen_order, &mut out, &email).await;
                // Дедуп на диске: переживаем рестарты без переотправки на бэклог.
                if let Some(dir) = seen_file.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(&seen_file, serde_json::to_string(&seen_order).unwrap_or_default());
            }
        }
    }
}

/// Папки входящих для --listen больше не хардкодятся: mail.ru кладёт
/// From==To в INBOX/ToMyself, и хардкод падал с NONEXISTENT. Реальные
/// имена ищет EmailClient::inbox_folders (логика — как у Desktop).

/// Один цикл: письма + relay-очередь → дедуп → декод → события msg.
async fn tick(
    client: &mut EmailClient,
    crypto: &mut CryptoClient,
    contact_book: &mut ContactBook,
    relay_state: &mut RelayState,
    seen: &mut HashSet<String>,
    seen_order: &mut Vec<String>,
    out: &mut std::io::Stdout,
    me: &str,
) {
    let mut messages = Vec::new();
    // Один «сейчас» на тик: срок read-токена сравниваем с ним (см. онбординг).
    let now_secs = std::time::UNIX_EPOCH
        .elapsed()
        .map(|d| d.as_secs() as u32)
        .unwrap_or(0);
    let mut folder_of: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let folders = client.inbox_folders().await;
    tracing::debug!("listen: scanning folders: {:?}", folders);
    for folder in &folders {
        // 512 байт мало: конверт с файлом длиннее, обрезался на середине и
        // «не расшифровывался» на приёме (проверено на файловом сценарии).
        let mut attempt = client.fetch_unseen_with_prefix(folder, 65536).await;
        // Провайдер рвёт TLS на живой сессии (Яндекс: «OpenSSL error», Gmail:
        // EOF при частых входах). Без переподключения слушатель остаётся
        // «живым», но получает 0 писем навсегда — со стороны это выглядит как
        // молчащий бот. Одна повторная попытка после реконнекта.
        if attempt.is_err() {
            tracing::warn!(
                "listen: {folder} fetch failed ({}), reconnecting IMAP",
                attempt.as_ref().err().map(|e| e.to_string()).unwrap_or_default()
            );
            match client.connect_imap().await {
                Ok(()) => attempt = client.fetch_unseen_with_prefix(folder, 65536).await,
                Err(e) => tracing::warn!("listen: IMAP reconnect failed: {e}"),
            }
        }
        match attempt {
            Ok(ms) => {
                tracing::debug!("listen: {folder} fetched {} msg(s)", ms.len());
                for m in &ms {
                    folder_of.insert(m.id.clone(), folder.to_string());
                }
                messages.extend(ms);
            }
            // Пустой ящик без Junk/ToMyself — не ошибка, просто тихо мимо;
            // отказ INBOX — видно (warn).
            Err(e) => {
                if folder == "INBOX" {
                    tracing::warn!("listen: INBOX fetch failed: {e}");
                } else {
                    tracing::debug!("listen: fetch {folder} skipped: {e}");
                }
            }
        }
    }
    // Relay — мгновенный канал (destructive-поллинг, как /inbox REPL).
    if relay_state.enabled && !relay_state.my_token.is_empty() {
        match relay::poll_checked(&relay_state.my_token) {
            relay::PollOutcome::Envelopes(envs) => {
                for env in envs {
                    messages.push(crate::api::email::EmailMessage {
                        id: relay::envelope_id(&env.id),
                        from: env.from,
                        to: me.to_string(),
                        subject: String::new(),
                        body: env.body,
                        date: String::new(),
                        is_read: false,
                    });
                }
            }
            // 402 = НАШ адрес мёртв: без перерегистрации очередь не доживёт
            // никогда (register выше вызывается только при пустом токене).
            relay::PollOutcome::Expired => match relay::register(&crypto.fingerprint()) {
                Ok(tok) => {
                    tracing::info!("relay: свой токен протух — выдан новый");
                    relay_state.my_token = tok;
                    let _ = relay_state.save();
                }
                Err(e) => tracing::warn!("relay re-register failed: {e}"),
            },
            relay::PollOutcome::Failed(e) => tracing::debug!("relay poll failed: {e}"),
        }
    }

    let mut contacts_dirty = false;
    // Peer-ключи хранятся в ДВУХ местах: книга контактов (`contacts.json`) и
    // хранилище ключей (`keys/peer_keys.json`), куда пишет Desktop. Живой
    // случай 31.10: настоящий ключ телефона был записан только во втором — под
    // адресом-алиасом `vault-msg@ya.ru`, — и слушатель, смотревший лишь в
    // контакты, не мог его даже попробовать.
    let stored_keys =
        vault_core::key_store::load_peer_keys_at(&crate::crypto::keys_dir()).unwrap_or_default();
    tracing::debug!(
        "listen: peer keys — {} из contacts.json, {} из keys/peer_keys.json",
        contact_book.all().len(),
        stored_keys.len()
    );
    tracing::debug!("listen: tick: {} message(s) to process", messages.len());
    for m in &messages {
        // Безусловный след каждого письма: ветки ошибок ниже логируются, а
        // успешный путь (Ok(Some) → dedup → emit) был молчаливым — из-за этого
        // «пропавшие» uid (напр. 674) выглядели как молча пропущенные.
        tracing::debug!(
            "listen-proc: uid={} from={} folder={} body_len={}",
            m.id,
            m.from,
            folder_of.get(&m.id).map(|s| s.as_str()).unwrap_or("-"),
            m.body.len()
        );
        if !crypto.is_encrypted(&m.body) {
            // Контактный handshake (invite/accept) — это НЕ шифрованный конверт,
            // а base64url(JSON) с публичным ключом отправителя (см.
            // vault-desktop/src/api.js sendContactInvite). Без этой ветки бот
            // не узнавал ключ нового собеседника: первое письмо человека
            // отбрасывалось как «not encrypted», а следующее — как «ретрай:
            // нет ключа». Ключ из handshake — единственный способ боту
            // ответить тому, кто пришёл из каталога.
            if let Some(hs) = parse_contact_handshake(&m.body) {
                if !crate::vault::identity::same_address(&hs.sender, me) {
                    let mut c = contact_book
                        .get(&hs.sender)
                        .cloned()
                        .unwrap_or_else(|| Contact::new(&hs.sender, "", &hs.public_key));
                    c.public_key = hs.public_key.clone();
                    if hs.pq_public_key.is_some() {
                        c.pq_public_key = hs.pq_public_key.clone();
                    }
                    contact_book.add(c);
                    contacts_dirty = true;
                    tracing::debug!(
                        "listen-handshake: uid={} kind={} from={} — ключ контакта выучен",
                        m.id,
                        hs.kind,
                        hs.sender
                    );
                    continue;
                }
            }
            // стелс: чужие/служебные письма молча мимо
            tracing::debug!(
                "listen-skip: uid={} from={} body_len={} (not encrypted)",
                m.id,
                m.from,
                m.body.len()
            );
            continue;
        }
        // peer-ключ отправителя — для PQ-ветки decrypt_vault (как /read).
        // Ключ берётся НЕ строго по строке `From`: у человека несколько ящиков,
        // и ТЕКУЩИЙ ключ его аккаунта может лежать за адресом-алиасом (31.10:
        // письма koanmak@ya.ru были зашифрованы ключом, записанным за
        // vault-msg@ya.ru, и молча отбраковывались как «AAD auth failed»).
        // Порядок перебора решает ядро, книга — `peer_book` (оба места записи).
        let book = peer_book(contact_book, &stored_keys);
        let mut decrypted = decrypt_with_candidates(crypto, &book, &m.from, &m.body);
        if decrypted.value.is_none() {
            // Полный фетч по uid (BODY.PEEK[TEXT]<0.512> режет PQ1 >1КБ).
            let folder = folder_of.get(&m.id).map(|s| s.as_str()).unwrap_or("INBOX");
            if let Ok(full) = client.fetch_message_body(&m.id, folder).await {
                decrypted = decrypt_with_candidates(crypto, &book, &m.from, &full);
            }
        }
        if let Some(addr) = &decrypted.foreign_key_address {
            tracing::warn!(
                "uid={} from={} расшифровано ключом, записанным за {addr} — в книге у этого человека два адреса (или ключ отправителя устарел)",
                m.id,
                m.from
            );
        }
        if decrypted.value.is_none() {
            if let Some(reason) = &decrypted.last_error {
                if relay::is_virtual_id(&m.id) {
                    // relay-конверты не ретраятся (destructive poll), поэтому
                    // единственный способ увидеть причину провала — залогировать.
                    tracing::warn!("rl-{} from={} decrypt failed: {}", m.id, m.from, reason);
                } else {
                    // retry каждый тик (контакт/ключ могли появиться позже) — debug,
                    // не warn: чужие письма давали бы шквал повторов.
                    tracing::debug!("uid={} from={} decrypt deferred: {}", m.id, m.from, reason);
                }
            }
        }
        let Some((id, value)) = decrypted.value else {
            tracing::debug!(
                "listen: uid={} from={} skipped after decrypt (no vault/text)",
                m.id,
                m.from
            );
            continue;
        };
        // Успешная расшифровка раньше не логировалась вообще — теперь видно
        // и env-id, и есть ли в конверте поле text (receipt'ы его не несут).
        tracing::debug!(
            "listen-decrypted: uid={} from={} env_id={} has_text={} keys={:?}",
            m.id,
            m.from,
            id,
            value.get("text").is_some(),
            value
                .as_object()
                .map(|o| o.keys().collect::<Vec<_>>())
                .unwrap_or_default()
        );
        // Автоонбординг: конверт несёт pubkey/pq/tok отправителя — сохраняем.
        // ДО дедупа: relay-токен получателя живёт 30 дней, а письмо с новым
        // токеном почти всегда уже в seen — после `continue` токен не
        // обновлялся никогда, и publish держал 402 (подписка истекла).
        if let Some(peer_key) = value.get("key").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
            let pq = value.get("pq").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
            let tok = value.get("tok").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
            let mut c = contact_book
                .get(&m.from)
                .cloned()
                .unwrap_or_else(|| Contact::new(&m.from, "", peer_key));
            c.public_key = peer_key.to_string();
            if pq.is_some() {
                c.pq_public_key = pq.map(|s| s.to_string());
            }
            contact_book.add(c);
            contacts_dirty = true;
            if let Some(tok) = tok {
                let lc = m.from.to_lowercase();
                // Мёртвый адрес не заучиваем: заучивание идёт ПОСЛЕ забытия на
                // 402, а почтовая история (последние 50 писем) каждый тик
                // возвращала бы тот же протухший токен — «забыть» не работало
                // бы никогда.
                if vault_core::relay::is_token_dead(tok, now_secs) {
                    tracing::debug!("relay: пропущен мёртвый адрес {lc}");
                } else if relay_state.peers.get(&lc) != Some(&tok.to_string()) {
                    relay_state.peers.insert(lc, tok.to_string());
                    let _ = relay_state.save();
                }
            }
        }
        // Дедуп кросс-канальный: env.id первичен (релей+почта = одно событие).
        let key = if id.is_empty() {
            format!("uid:{}", m.id)
        } else {
            format!("env:{id}")
        };
        if !seen.insert(key.clone()) {
            tracing::debug!(
                "listen-dedup: uid={} from={} key={} already seen — skip without emit",
                m.id,
                m.from,
                key
            );
            continue;
        }
        seen_order.push(key);
        if seen_order.len() > 5000 {
            let drop = seen_order.drain(..2500).collect::<Vec<_>>();
            for k in drop {
                seen.remove(&k);
            }
        }
        let text = match value.get("text").and_then(|v| v.as_str()) {
            Some(t) => t,
            None => {
                tracing::debug!(
                    "listen-skip: uid={} from={} env_id={} has no \"text\" field (service envelope)",
                    m.id,
                    m.from,
                    id
                );
                continue; // служебные (receipt/edit/react/call) боту в MVP не нужны
            }
        };
        // Self-копии (mail.ru складывает From==To в INBOX/ToMyself) —
        // это исходящий трафик самого аккаунта. Без фильтра бот отвечает
        // на свои же ответы → бесконечная петля. Форма адреса — ядро
        // (`vault::identity::same_address`): с ASCII-сравнением адрес с
        // обрамляющими пробелами не узнавался, и бот петлил сам с собой.
        if crate::vault::identity::same_address(&m.from, me) {
            tracing::debug!(
                "listen-skip: uid={} env_id={} self-copy from={} (ToMyself self-loop guard)",
                m.id,
                id,
                m.from
            );
            continue;
        }
        tracing::debug!(
            "listen-emit: uid={} env_id={} from={} chars={}",
            m.id,
            id,
            m.from,
            text.chars().count()
        );
        emit(
            out,
            &serde_json::json!({
                "type": "msg",
                "id": id,
                "from": m.from,
                "text": text,
                "ts": std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
                // Признак отправителя-бота из конверта (нет поля — значит
                // пишет человек). Мосту нужен, чтобы не отвечать боту на бота.
                "bot": value.get("bot").and_then(|v| v.as_u64()).unwrap_or(0) == 1,
                // Тип конверта (`bot_ui`, `bot_commands`, …): ключ называется
                // msg_type, потому что `type` занят типом события NDJSON.
                // Без него мост не отличит кнопки от обычного текста.
                "msg_type": value.get("type").and_then(|v| v.as_str()).unwrap_or(""),
            }),
        );
    }
    if contacts_dirty {
        let _ = contact_book.save_default();
    }
}

/// Контактный handshake из письма (invite/accept): base64url(JSON) без шифра.
///
/// Тело — `{"kind":"invite|accept","sender":"адрес","public_key":"<64 hex>",
/// "pq_public_key":null|"…"}` (vault-desktop `sendContactInvite`). Возвращаем
/// только то, что проверяемо: вид, адрес и 64-символьный hex-ключ. Чужой
/// формат (не base64url, не JSON, другой kind, битый ключ) — None, письмо
/// дальше идёт обычным «не наше» путём.
fn parse_contact_handshake(body: &str) -> Option<Handshake> {
    let text = crate::crypto::decode_url_safe_text(body.trim()).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let kind = v.get("kind").and_then(|x| x.as_str()).unwrap_or("");
    if kind != "invite" && kind != "accept" {
        return None;
    }
    let sender = v
        .get("sender")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| s.contains('@'))?
        .to_string();
    let public_key = v
        .get("public_key")
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_ascii_lowercase())?;
    if public_key.len() != 64 || !public_key.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let pq_public_key = v
        .get("pq_public_key")
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Some(Handshake {
        kind: kind.to_string(),
        sender,
        public_key,
        pq_public_key,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Handshake {
    kind: String,
    sender: String,
    public_key: String,
    pq_public_key: Option<String>,
}

/// Книга ключей для перебора: контакты **плюс** хранилище peer-ключей.
/// Записей два места (Desktop пишет в `keys/peer_keys.json`, онбординг бота —
/// в `contacts.json`), поэтому и чтений два: смотреть только контакты — значит
/// не видеть ключ, который лежит во втором. Дедуп по публичному ключу и порядок
/// делает ядро (`peer_key_candidates`), здесь только сборка.
fn peer_book<'a>(
    contact_book: &'a ContactBook,
    stored_keys: &'a [vault_core::StoredPeerKey],
) -> Vec<vault_core::identity::PeerKey<'a>> {
    let mut book: Vec<vault_core::identity::PeerKey> = contact_book
        .all()
        .iter()
        .map(|c| vault_core::identity::PeerKey {
            address: c.email.as_str(),
            public_key: c.public_key.as_str(),
            pq_ek: c.pq_public_key.as_deref(),
        })
        .collect();
    book.extend(stored_keys.iter().map(|k| vault_core::identity::PeerKey {
        address: k.email.as_str(),
        public_key: k.public_key.as_str(),
        pq_ek: k.pq_public_key.as_deref(),
    }));
    book
}

/// Результат расшифрования одного письма с перебором кандидатов.
struct Decrypted {
    /// Конверт, если он расшифровался и узнаваем.
    value: Option<(String, Value)>,
    /// Адрес, за которым в книге лежит подошедший ключ, — когда это НЕ адрес
    /// отправителя. Именно это и есть диагноз «у человека два ящика».
    foreign_key_address: Option<String>,
    /// Почему не вышло (последняя ошибка AEAD — её видно в deferred-логе).
    last_error: Option<String>,
}

/// Перебор ключей: письмо пробуют под каждым кандидатом ядра, пока AEAD не
/// сойдётся. Само решение (порядок, остановка, различимый отказ) — в
/// `vault_core::identity::decrypt_with_peer_keys`; здесь только применение:
/// состояние `crypto` остаётся на победившем ключе, поэтому последующий ответ
/// шифруется тем же ключом, которым пришло письмо.
fn decrypt_with_candidates(
    crypto: &mut CryptoClient,
    book: &[vault_core::identity::PeerKey<'_>],
    sender: &str,
    body: &str,
) -> Decrypted {
    let opened = vault_core::identity::decrypt_with_peer_keys(sender, book, |k| {
        let _ = crypto.set_peer_key_pq(k.public_key, k.pq_ek);
        decrypt_envelope(crypto, body)
    });
    match opened {
        vault_core::identity::PeerLetter::Opened {
            value,
            key_address,
            from_own_address,
            ..
        } => Decrypted {
            value: Some(value),
            foreign_key_address: (!from_own_address).then_some(key_address),
            last_error: None,
        },
        // Открылось верным ключом, но это не vault-конверт: искать дальше
        // бессмысленно, а вину вешать на перебор — нельзя.
        vault_core::identity::PeerLetter::NotOurLetter { .. } => Decrypted {
            value: None,
            foreign_key_address: None,
            last_error: None,
        },
        vault_core::identity::PeerLetter::NoKey { last_error, .. } => Decrypted {
            value: None,
            foreign_key_address: None,
            last_error,
        },
        // Книги нет вовсе — прежний путь: одна попытка текущим ключом, иначе
        // первому contact-инвайту неоткуда будет расшифроваться.
        vault_core::identity::PeerLetter::EmptyBook => Decrypted {
            value: match decrypt_envelope(crypto, body) {
                Ok(v) => v,
                Err(e) => {
                    return Decrypted {
                        value: None,
                        foreign_key_address: None,
                        last_error: Some(format!("{e:#}")),
                    }
                }
            },
            foreign_key_address: None,
            last_error: None,
        },
    }
}

/// Расшифровать vault-конверт и разобрать JSON. Ok(None) — не наш/битый
/// (чужое письмо); Err — почему не расшифровалось (для deferred-диагностики).
fn decrypt_envelope(crypto: &CryptoClient, body: &str) -> anyhow::Result<Option<(String, Value)>> {
    let plain = match crypto.decrypt_vault(body) {
        Ok(p) => p,
        Err(e) => {
            let kind = if body.trim_start().starts_with("PQ1:") { "pq1" } else { "legacy" };
            anyhow::bail!("{kind}: {e:#}");
        }
    };
    let value: Option<Value> = serde_json::from_str(&plain).ok();
    match value {
        Some(value) if value.get("vault").and_then(|v| v.as_i64()) == Some(1) => {
            let id = value.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            Ok(Some((id, value)))
        }
        _ => {
            tracing::debug!(
                "listen: envelope decrypted but unrecognized: {}",
                plain.chars().take(120).collect::<String>()
            );
            Ok(None)
        }
    }
}

/// Команда send из stdin: E2E на pubkey контакта (гибрид PQ если есть) +
/// письмо (stealth, пустая тема) + relay-дубль.
///
/// Исход — всегда ack-событие в stdout (`{"type":"ack","corr":…}`): без него
/// мост отвечает «ok» сразу после постановки команды в пайп и сводка учёта
/// считалась отправленной, даже когда письмо не уходило никогда.
async fn handle_command(
    cmd: &Value,
    crypto: &mut CryptoClient,
    contact_book: &ContactBook,
    client: &mut EmailClient,
    relay_state: &mut RelayState,
    out: &mut std::io::Stdout,
) {
    let corr = cmd
        .get("corr")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let to = cmd.get("to").and_then(|v| v.as_str()).unwrap_or("").to_string();
    match send_command(cmd, crypto, contact_book, client, relay_state).await {
        Ok((env_id, relay)) => {
            tracing::info!("send accepted: to={to} env={env_id} relay={relay}");
            emit(
                out,
                &serde_json::json!({"type":"ack","corr":corr,"ok":true,"env":env_id,"relay":relay}),
            );
        }
        Err(e) => {
            tracing::warn!("send failed: to={to}: {e}");
            emit(
                out,
                &serde_json::json!({"type":"ack","corr":corr,"ok":false,"error":e}),
            );
        }
    }
}

/// Один шаг отправки: контакт → E2E → письмо → relay-дубль. Ошибка — строка
/// для ack; relay-отказ ошибкой НЕ считается (email — источник истины).
async fn send_command(
    cmd: &Value,
    crypto: &mut CryptoClient,
    contact_book: &ContactBook,
    client: &mut EmailClient,
    relay_state: &mut RelayState,
) -> Result<(String, String), String> {
    let to = cmd
        .get("to")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "send without to".to_string())?;
    let raw_text = cmd.get("text").and_then(|v| v.as_str()).unwrap_or("");
    // B6: вложение. Meta собирает ЯДРО, а не мост: иначе каждый мост придумает
    // свои правила имени/типа/размера, и один пропустит «../../.ssh/id_rsa».
    let file_path = cmd.get("file").and_then(|v| v.as_str()).unwrap_or("");
    let owned_payload;
    let text: &str = if file_path.is_empty() {
        raw_text
    } else {
        let bytes = std::fs::read(file_path).map_err(|e| format!("bot.file_read|{e}"))?;
        let name = cmd
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| {
                std::path::Path::new(file_path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("file")
                    .to_string()
            });
        // `mime` — отдельное поле: `type` занято типом конверта. Старые мосты
        // присылали MIME в `type`; поддерживаем это, только если значение
        // похоже на MIME, а не на ботовый тип.
        let mime = cmd
            .get("mime")
            .and_then(|v| v.as_str())
            .or_else(|| {
                cmd.get("type")
                    .and_then(|v| v.as_str())
                    .filter(|t| t.contains('/') && !crate::vault::bot_ui::is_bot_message(t))
            })
            .unwrap_or("");
        owned_payload = crate::vault::bot_files::build_meta(&name, mime, &bytes)?;
        owned_payload.as_str()
    };
    if text.is_empty() {
        return Err("send without text or file".to_string());
    }
    let contact = contact_book
        .get(to)
        .ok_or_else(|| format!("unknown contact {to}"))?;
    if contact.public_key.is_empty() {
        return Err(format!("no pubkey for {to}"));
    }
    crypto
        .set_peer_key_pq(&contact.public_key, contact.pq_public_key.as_deref())
        .map_err(|e| format!("set peer key failed: {e}"))?;
    // Тип конверта: приложение распознаёт кнопки и список команд по полю `type`.
    // Без него бот физически не мог прислать `bot_ui`/`bot_commands` — текст
    // приходил, но рисовался как обычное сообщение с JSON.
    let msg_type = cmd.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if !crate::vault::bot_ui::is_sendable_type(msg_type) {
        return Err(format!("bot.invalid_type|{msg_type}"));
    }
    // Имя отправителя: при отправке файла `name` — это имя файла, поэтому
    // подпись берём из `sender_name`, иначе имя файла подменяло бы имя бота.
    let sender_name = if file_path.is_empty() {
        cmd.get("name").and_then(|v| v.as_str()).unwrap_or("")
    } else {
        cmd.get("sender_name").and_then(|v| v.as_str()).unwrap_or("")
    };
    let envelope = serde_json::json!({
        "vault": 1,
        "id": uuid::Uuid::new_v4().to_string(),
        "text": text,
        "reply_to": cmd.get("reply_to").and_then(|v| v.as_str()).unwrap_or(""),
        "name": sender_name,
        "avatar": "",
        "key": crypto.public_key_hex().unwrap_or_default(),
        "pq": crypto.pq_ek_b64.clone().unwrap_or_default(),
        "tok": relay_state.my_token.clone(),
        // Бот представляется в самом конверте: поле необязательное, поэтому
        // старые клиенты его просто игнорируют, а новые могут показать
        // пометку «бот» и не путать его с человеком. Список полей конверта
        // расширяется только так — добавлением, никогда переименованием.
        "bot": 1,
        // Необязательный тип: пусто — обычное сообщение. Старые клиенты поле
        // игнорируют (в ядре нет deny_unknown_fields).
        "type": if msg_type.is_empty() { serde_json::Value::Null } else { serde_json::Value::String(msg_type.to_string()) },
        "ts": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0),
    });
    let encrypted = crypto
        .encrypt_vault(&envelope.to_string())
        .map_err(|e| format!("encrypt failed: {e}"))?;
    // Без таймаутов lettre зависает на SMTP навсегда, а вместе с ней и весь
    // цикл слушателя: select! не доходит ни до команды, ни до тика.
    // 90 с не хватало: на этом канале SMTP Gmail отвечает 12 с на простом
    // письме и до 90+ с на конверте Vault (замерено), и отправка обрывалась
    // ровно на финише — «smtp timeout after 90s» при живом ящике.
    let smtp = std::time::Duration::from_secs(240);
    match tokio::time::timeout(smtp, client.send_email(to, "", &encrypted)).await {
        Err(_) => return Err(format!("smtp timeout after {}s", smtp.as_secs())),
        Ok(Err(e)) => return Err(format!("smtp to {to} failed: {e}")),
        Ok(Ok(())) => {}
    }
    let env_id = envelope
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let from = cmd
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let relay = relay::publish_async(
        relay_state, to, &env_id, &encrypted, &from, &crypto.fingerprint(),
        std::time::Duration::from_secs(20),
    )
    .await;
    if let relay::PubOutcome::Error(e) = &relay {
        tracing::warn!("relay publish failed for {to}: {e}");
    }
    Ok((env_id, format!("{relay:?}")))
}

fn emit(out: &mut std::io::Stdout, v: &Value) {
    // stdout — пайп в bridge.py. Раньше ошибки записи глотались (`let _ =`),
    // а ключ дедупа уже лежал в seen: сломанный/закрытый пайп = безвозвратная
    // потеря события, без единой строки в логе.
    if writeln!(out, "{v}").is_err() {
        tracing::warn!(
            "emit: stdout write failed (bridge pipe closed?) — event lost: {:?}",
            v.get("type")
        );
        return;
    }
    if out.flush().is_err() {
        tracing::warn!(
            "emit: stdout flush failed (bridge pipe broken?) — event lost: {:?}",
            v.get("type")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vault_core::identity::PeerKey;

    fn key<'a>(address: &'a str, public_key: &'a str) -> PeerKey<'a> {
        PeerKey {
            address,
            public_key,
            pq_ek: None,
        }
    }

    /// Живой случай 31.10: письмо пришло с `koanmak@ya.ru`, а настоящий ключ
    /// его автора бот записал за `vault-msg@ya.ru` (второй ящик того же
    /// аккаунта). Под устаревшим ключом AEAD отказывает, и слушатель молча
    /// отбрасывал письмо — вместе с relay-токеном внутри.
    #[test]
    fn letter_is_decrypted_by_the_key_stored_under_another_mailbox() {
        let mut bot = CryptoClient::new();
        let (bot_pub, bot_priv) = bot.generate_keypair();
        let mut stale_phone = CryptoClient::new();
        let (stale_pub, _) = stale_phone.generate_keypair();
        let mut real_phone = CryptoClient::new();
        let (real_pub, real_priv) = real_phone.generate_keypair();

        let mut sender = CryptoClient::new();
        sender.import_private_key(&real_priv).unwrap();
        sender.set_peer_key(&bot_pub).unwrap();
        let body = sender
            .encrypt_vault(r#"{"vault":1,"id":"fp-real","text":"привет"}"#)
            .unwrap();

        let book = [key("koanmak@ya.ru", &stale_pub), key("vault-msg@ya.ru", &real_pub)];

        let mut reader = CryptoClient::new();
        reader.import_private_key(&bot_priv).unwrap();
        let got = decrypt_with_candidates(&mut reader, &book, "koanmak@ya.ru", &body);
        assert!(got.value.is_some(), "письмо расшифровалось под вторым ключом");
        assert_eq!(
            got.foreign_key_address.as_deref(),
            Some("vault-msg@ya.ru"),
            "диагноз — чей ключ подошёл"
        );
    }

    /// Подошёл ключ самого отправителя — диагноз «ключ из-под другого адреса»
    /// обязан молчать, иначе предупреждение будет на каждое обычное письмо.
    #[test]
    fn own_key_success_is_not_reported_as_foreign() {
        let mut bot = CryptoClient::new();
        let (bot_pub, bot_priv) = bot.generate_keypair();
        let mut phone = CryptoClient::new();
        let (phone_pub, phone_priv) = phone.generate_keypair();
        let mut other = CryptoClient::new();
        let (other_pub, _) = other.generate_keypair();

        let mut sender = CryptoClient::new();
        sender.import_private_key(&phone_priv).unwrap();
        sender.set_peer_key(&bot_pub).unwrap();
        let body = sender.encrypt_vault(r#"{"vault":1,"id":"x","text":"а"}"#).unwrap();

        let book = [key("koanmak@ya.ru", &phone_pub), key("other@ya.ru", &other_pub)];
        let mut reader = CryptoClient::new();
        reader.import_private_key(&bot_priv).unwrap();
        let got = decrypt_with_candidates(&mut reader, &book, "koanmak@ya.ru", &body);
        assert!(got.value.is_some());
        assert_eq!(got.foreign_key_address, None, "свой ключ — не повод шуметь");
    }

    /// Тело расшифровалось, но это НЕ vault-конверт: ключ верный, искать дальше
    /// нечем. Если перебор не остановлен, лог показал бы «AAD auth failed»
    /// вместо честного «не наш формат» — мутация `Ok(None) => {}` ловится здесь.
    #[test]
    fn non_vault_body_stops_the_search_without_a_stale_error() {
        let mut bot = CryptoClient::new();
        let (bot_pub, bot_priv) = bot.generate_keypair();
        let mut phone = CryptoClient::new();
        let (phone_pub, phone_priv) = phone.generate_keypair();
        let mut stranger = CryptoClient::new();
        let (stranger_pub, _) = stranger.generate_keypair();

        let mut sender = CryptoClient::new();
        sender.import_private_key(&phone_priv).unwrap();
        sender.set_peer_key(&bot_pub).unwrap();
        let body = sender.encrypt_vault("просто письмо, не конверт").unwrap();

        let book = [key("koanmak@ya.ru", &phone_pub), key("zoho@ya.ru", &stranger_pub)];
        let mut reader = CryptoClient::new();
        reader.import_private_key(&bot_priv).unwrap();
        let got = decrypt_with_candidates(&mut reader, &book, "koanmak@ya.ru", &body);
        assert!(got.value.is_none(), "не конверт — не событие");
        assert_eq!(
            got.last_error, None,
            "верный ключ уже найден: вину вешать на следующий перебор нельзя"
        );
    }

    /// Кандидатов нет — письма от человека, которого ещё нет в книге. Прежний
    /// путь обязан остаться: одна попытка текущим ключом, иначе первому
    ///(contact-инвайту) неоткуда будет расшифроваться.
    #[test]
    fn empty_book_falls_back_to_the_current_key() {
        let mut bot = CryptoClient::new();
        let (bot_pub, bot_priv) = bot.generate_keypair();
        let mut phone = CryptoClient::new();
        let (_phone_pub, phone_priv) = phone.generate_keypair();

        let mut sender = CryptoClient::new();
        sender.import_private_key(&phone_priv).unwrap();
        sender.set_peer_key(&bot_pub).unwrap();
        let body = sender.encrypt_vault(r#"{"vault":1,"id":"x","text":"а"}"#).unwrap();

        let mut reader = CryptoClient::new();
        reader.import_private_key(&bot_priv).unwrap();
        reader
            .set_peer_key(&hex_public_of(&phone_priv))
            .expect("ключ собеседника известен из заголовка конверта");
        let got = decrypt_with_candidates(&mut reader, &[], "novice@ya.ru", &body);
        assert!(got.value.is_some(), "пустая книга не отменяет прежнюю попытку");
    }

    /// Публичный ключ из приватного — то, что делает получатель PQ-конверта,
    /// читая `sender_ek` из заголовка.
    fn hex_public_of(private_hex: &str) -> String {
        let mut tmp = CryptoClient::new();
        tmp.import_private_key(private_hex).unwrap();
        tmp.public_key_hex().expect("ключ импортирован")
    }

    /// Тот же набор без второго ключа в книге — прежний отказ, а не тихий
    /// пропуск: причину обязан видеть deferred-лог.
    #[test]
    fn wrong_key_alone_still_refuses_to_decrypt() {
        let mut bot = CryptoClient::new();
        let (bot_pub, bot_priv) = bot.generate_keypair();
        let mut real_phone = CryptoClient::new();
        let (_real_pub, real_priv) = real_phone.generate_keypair();
        let mut stale_phone = CryptoClient::new();
        let (stale_pub, _) = stale_phone.generate_keypair();

        let mut sender = CryptoClient::new();
        sender.import_private_key(&real_priv).unwrap();
        sender.set_peer_key(&bot_pub).unwrap();
        let body = sender.encrypt_vault(r#"{"vault":1,"id":"x","text":"а"}"#).unwrap();

        let book = [key("koanmak@ya.ru", &stale_pub)];
        let mut reader = CryptoClient::new();
        reader.import_private_key(&bot_priv).unwrap();
        let got = decrypt_with_candidates(&mut reader, &book, "koanmak@ya.ru", &body);
        assert!(got.value.is_none());
        assert!(got.last_error.is_some(), "причина отказа остаётся видимой");
        assert_eq!(got.foreign_key_address, None);
    }

    /// Книга слушателя собирается из ДВУХ мест записи: `contacts.json` и
    /// `keys/peer_keys.json` (туда пишет Desktop). Записей два — чтений тоже
    /// должно быть два, иначе ключ, записанный не в контакты, недостижим.
    #[test]
    fn peer_book_merges_the_contact_book_with_the_key_store() {
        let mut book = ContactBook::new();
        book.add(Contact::new("koanmak@ya.ru", "Анна", "aaaa"));
        let stored = [vault_core::StoredPeerKey {
            email: "vault-msg@ya.ru".to_string(),
            public_key: "bbbb".to_string(),
            label: None,
            added_at: String::new(),
            pq_public_key: Some("pq-ek".to_string()),
        }];

        let merged = peer_book(&book, &stored);
        assert_eq!(merged.len(), 2, "оба места записи");
        assert_eq!(merged[0].address, "koanmak@ya.ru");
        assert_eq!(merged[1].address, "vault-msg@ya.ru");
        assert_eq!(
            merged[1].pq_ek.as_deref(),
            Some("pq-ek"),
            "PQ-ключ из хранилища не теряется"
        );
    }

    /// Живое состояние 31.10: настоящий ключ телефона лежал ТОЛЬКО в
    /// `keys/peer_keys.json` под адресом-алиасом, а `contacts.json` держал
    /// устаревший. Пока слушатель читал одну книгу, письмо умирало на AEAD.
    #[test]
    fn letter_is_decrypted_by_a_key_that_lives_only_in_the_key_store() {
        let mut bot = CryptoClient::new();
        let (bot_pub, bot_priv) = bot.generate_keypair();
        let mut stale_phone = CryptoClient::new();
        let (stale_pub, _) = stale_phone.generate_keypair();
        let mut real_phone = CryptoClient::new();
        let (real_pub, real_priv) = real_phone.generate_keypair();

        let mut sender = CryptoClient::new();
        sender.import_private_key(&real_priv).unwrap();
        sender.set_peer_key(&bot_pub).unwrap();
        let body = sender
            .encrypt_vault(r#"{"vault":1,"id":"fp-real","text":"привет"}"#)
            .unwrap();

        let mut book = ContactBook::new();
        book.add(Contact::new("koanmak@ya.ru", "Анна", &stale_pub));
        let stored = [vault_core::StoredPeerKey {
            email: "vault-msg@ya.ru".to_string(),
            public_key: real_pub,
            label: None,
            added_at: String::new(),
            pq_public_key: None,
        }];

        let mut reader = CryptoClient::new();
        reader.import_private_key(&bot_priv).unwrap();
        let got = decrypt_with_candidates(
            &mut reader,
            &peer_book(&book, &stored),
            "koanmak@ya.ru",
            &body,
        );
        assert!(got.value.is_some(), "ключ из хранилища тоже пробуется");
        assert_eq!(
            got.foreign_key_address.as_deref(),
            Some("vault-msg@ya.ru"),
            "и это видно в логе как диагноз"
        );
    }

    /// Бот узнаёт ключ нового собеседника из контактного handshake (invite):
    /// без этого первое письмо человека из каталога отбрасывалось как «not
    /// encrypted», а второе — как «нет ключа».
    #[test]
    fn handshake_invite_learns_sender_key() {
        use base64::Engine as _;
        let key = "ab".repeat(32);
        let payload = serde_json::json!({
            "kind": "invite",
            "sender": "user@example.org",
            "sender_name": "Человек",
            "public_key": key,
            "pq_public_key": null
        });
        let body = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(payload.to_string().as_bytes());
        let hs = parse_contact_handshake(&body).expect("invite разобран");
        assert_eq!(hs.kind, "invite");
        assert_eq!(hs.sender, "user@example.org");
        assert_eq!(hs.public_key, key);
        assert_eq!(hs.pq_public_key, None);

        // accept с PQ-ключом
        let payload2 = serde_json::json!({
            "kind": "accept",
            "sender": "peer@example.org",
            "public_key": "CD".repeat(32),
            "pq_public_key": "AAAA"
        });
        let body2 = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(payload2.to_string().as_bytes());
        let hs2 = parse_contact_handshake(&body2).expect("accept разобран");
        assert_eq!(hs2.public_key, "cd".repeat(32));
        assert_eq!(hs2.pq_public_key.as_deref(), Some("AAAA"));

        // не handshake — None (обычное письмо/чужой формат)
        assert!(parse_contact_handshake("просто текст").is_none());
        let bad_key = serde_json::json!({"kind": "invite", "sender": "x@y.z", "public_key": "xyz"});
        let bad = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bad_key.to_string());
        assert!(parse_contact_handshake(&bad).is_none(), "битый ключ отвергается");
        let other_kind = serde_json::json!({"kind": "group-invite", "sender": "x@y.z", "public_key": key});
        let ob = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(other_kind.to_string());
        assert!(parse_contact_handshake(&ob).is_none(), "не контактный вид — мимо");
    }
}

