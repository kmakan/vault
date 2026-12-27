//! Vault Sfera — HTTP-клиент релея для видео-эфиров (`/relay/live/*`, план
//! `docs/design/video-streaming.md`, этап L3).
//!
//! Только транспорт: тикеты `put`/`watch`, загрузка сегментов, листинг
//! `session`, чтение сегментов (полностью и Range), ретраи и таймауты.
//! Ключей, подписей и прав клиент не знает: на вход — read-токен и `live_id`,
//! на выход — байты зашифрованных контейнеров `VAULTLIVE1`. Расшифровка и
//! проверка подписи живут в `video-live`.
//!
//! Ретраи: повторяются только транспортные ошибки и 5xx (500/502/503/504);
//! 4xx (403/404/409/410/413/416/507) — окончательный ответ. Тикет `put`
//! одноразовый, поэтому `put_segment` на каждой попытке выписывает новый тикет
//! (повтор того же `(seq, blob)` на релее идемпотентен).

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{HeaderValue, AUTHORIZATION, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const AUTH_SCHEME: &str = "VaultRelay ";
const RETRYABLE_STATUSES: [u16; 4] = [500, 502, 503, 504];
/// Служебный `seq` init-сегмента эфира (совпадает с релеем).
pub const LIVE_INIT_SEQ: u64 = u64::MAX;

/// Настройки подключения к релею. Токен — секрет: в логи и адреса не попадает.
#[derive(Clone, Debug)]
pub struct LiveNetConfig {
    /// Базовый URL релея, например `https://vault-msg.tech`.
    pub base_url: String,
    /// Read-токен подписки (`VaultRelay ...`).
    pub token: String,
    /// Идентификатор эфира (64 hex).
    pub live_id: String,
    /// Сколько повторов делать при транспортной ошибке/5xx (по умолчанию 2).
    pub retries: u32,
    /// Таймаут одного HTTP-запроса, мс (по умолчанию 10 000).
    pub timeout_ms: u64,
    /// Пауза между повторами, мс (по умолчанию 250; 0 — без паузы, для тестов).
    pub retry_delay_ms: u64,
}

impl LiveNetConfig {
    pub fn new(
        base_url: impl Into<String>,
        token: impl Into<String>,
        live_id: impl Into<String>,
    ) -> Self {
        Self {
            base_url: base_url.into(),
            token: token.into(),
            live_id: live_id.into(),
            retries: 2,
            timeout_ms: 10_000,
            retry_delay_ms: 250,
        }
    }

    pub fn with_retries(mut self, retries: u32) -> Self {
        self.retries = retries;
        self
    }

    pub fn with_timeout_ms(mut self, timeout_ms: u64) -> Self {
        self.timeout_ms = timeout_ms;
        self
    }

    pub fn with_retry_delay_ms(mut self, retry_delay_ms: u64) -> Self {
        self.retry_delay_ms = retry_delay_ms;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveNetError {
    InvalidConfig(String),
    InvalidId(String),
    Network(String),
    Unauthorized,
    Forbidden,
    NotFound,
    /// 409: тикет уже использован или seq занят другим блобом.
    Conflict,
    /// 410: тикет просрочен.
    TicketExpired,
    TooLarge,
    RangeNotSatisfiable,
    QuotaExceeded,
    BadRequest(String),
    /// 503: кеш эфиров на релее выключен (или все повторы исчерпаны).
    Disabled,
    ServerError(u16),
    BadResponse(String),
    LiveMismatch {
        expected: String,
        got: String,
    },
}

impl std::fmt::Display for LiveNetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidConfig(m) => write!(f, "invalid config: {m}"),
            Self::InvalidId(m) => write!(f, "invalid id: {m}"),
            Self::Network(m) => write!(f, "network: {m}"),
            Self::Unauthorized => f.write_str("unauthorized"),
            Self::Forbidden => f.write_str("forbidden"),
            Self::NotFound => f.write_str("not found"),
            Self::Conflict => f.write_str("conflict"),
            Self::TicketExpired => f.write_str("ticket expired"),
            Self::TooLarge => f.write_str("segment too large"),
            Self::RangeNotSatisfiable => f.write_str("range not satisfiable"),
            Self::QuotaExceeded => f.write_str("quota exceeded"),
            Self::BadRequest(m) => write!(f, "bad request: {m}"),
            Self::Disabled => f.write_str("live cache disabled"),
            Self::ServerError(c) => write!(f, "server error {c}"),
            Self::BadResponse(m) => write!(f, "bad response: {m}"),
            Self::LiveMismatch { expected, got } => {
                write!(f, "live_id mismatch: expected {expected}, got {got}")
            }
        }
    }
}

impl std::error::Error for LiveNetError {}

/// Метаданные сегмента в ответе `session` (без контента и ключей).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSegment {
    pub seq: u64,
    pub blob_id: String,
    pub size: u64,
    pub uploaded_at_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub live_id: String,
    /// Init-сегмент эфира (`init.blob`), если уже загружен.
    #[serde(default)]
    pub init: Option<RemoteSegment>,
    pub segments: Vec<RemoteSegment>,
    pub latest_seq: Option<u64>,
    pub ttl_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutTicket {
    pub ticket: String,
    pub expires_at_ms: u64,
    pub ttl_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchTicket {
    pub ticket: String,
    pub expires_at_ms: u64,
    pub ttl_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PutReceipt {
    pub live_id: String,
    pub seq: u64,
    pub blob_id: String,
    pub size: u64,
    #[serde(default)]
    pub idempotent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentChunk {
    pub bytes: Vec<u8>,
    pub total: u64,
    pub start: u64,
    pub end: u64,
    pub partial: bool,
}

pub fn is_hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn validate_hex64(id: &str, what: &str) -> Result<(), LiveNetError> {
    if is_hex64(id) {
        Ok(())
    } else {
        Err(LiveNetError::InvalidId(format!("{what}: {id:?}")))
    }
}

fn map_http_error(code: u16, text: &str) -> LiveNetError {
    let msg: String = text.chars().take(200).collect();
    match code {
        400 => LiveNetError::BadRequest(msg),
        401 | 402 => LiveNetError::Unauthorized,
        403 => LiveNetError::Forbidden,
        404 => LiveNetError::NotFound,
        409 => LiveNetError::Conflict,
        410 => LiveNetError::TicketExpired,
        413 => LiveNetError::TooLarge,
        416 => LiveNetError::RangeNotSatisfiable,
        503 => LiveNetError::Disabled,
        507 => LiveNetError::QuotaExceeded,
        500..=599 => LiveNetError::ServerError(code),
        other => LiveNetError::BadRequest(format!("unexpected status {other}: {msg}")),
    }
}

fn parse_content_range(header: Option<&str>) -> Result<(u64, u64, u64), LiveNetError> {
    let h = header.ok_or_else(|| LiveNetError::BadResponse("missing Content-Range".into()))?;
    let spec = h
        .trim()
        .strip_prefix("bytes ")
        .ok_or_else(|| LiveNetError::BadResponse(format!("bad Content-Range: {h}")))?;
    let (range, total) = spec
        .split_once('/')
        .ok_or_else(|| LiveNetError::BadResponse(format!("bad Content-Range: {h}")))?;
    let (start, end) = range
        .split_once('-')
        .ok_or_else(|| LiveNetError::BadResponse(format!("bad Content-Range: {h}")))?;
    let start: u64 = start
        .trim()
        .parse()
        .map_err(|_| LiveNetError::BadResponse(format!("bad Content-Range: {h}")))?;
    let end: u64 = end
        .trim()
        .parse()
        .map_err(|_| LiveNetError::BadResponse(format!("bad Content-Range: {h}")))?;
    let total: u64 = total
        .trim()
        .parse()
        .map_err(|_| LiveNetError::BadResponse(format!("bad Content-Range: {h}")))?;
    if end < start || end >= total {
        return Err(LiveNetError::BadResponse(format!("bad Content-Range: {h}")));
    }
    Ok((start, end, total))
}

pub struct LiveNet {
    config: LiveNetConfig,
    client: reqwest::Client,
}

impl LiveNet {
    pub fn new(mut config: LiveNetConfig) -> Result<Self, LiveNetError> {
        config.base_url = config.base_url.trim().trim_end_matches('/').to_string();
        if !(config.base_url.starts_with("http://") || config.base_url.starts_with("https://")) {
            return Err(LiveNetError::InvalidConfig(format!(
                "base_url must be http(s): {:?}",
                config.base_url
            )));
        }
        if config.token.trim().is_empty() {
            return Err(LiveNetError::InvalidConfig("token is empty".into()));
        }
        if config.timeout_ms == 0 {
            return Err(LiveNetError::InvalidConfig("timeout_ms must be > 0".into()));
        }
        validate_hex64(&config.live_id, "live_id")?;
        let client = reqwest::Client::builder()
            .timeout(Duration::from_millis(config.timeout_ms))
            .build()
            .map_err(|e| LiveNetError::InvalidConfig(e.to_string()))?;
        Ok(Self { config, client })
    }

    pub fn base_url(&self) -> &str {
        &self.config.base_url
    }

    pub fn live_id(&self) -> &str {
        &self.config.live_id
    }

    fn url(&self, path: &str) -> String {
        format!(
            "{}/{}",
            self.config.base_url.trim_end_matches('/'),
            path.trim_start_matches('/')
        )
    }

    fn auth(&self) -> Result<HeaderValue, LiveNetError> {
        HeaderValue::from_str(&format!("{AUTH_SCHEME}{}", self.config.token))
            .map_err(|e| LiveNetError::InvalidConfig(format!("token: {e}")))
    }

    async fn delay(&self) {
        if self.config.retry_delay_ms > 0 {
            tokio::time::sleep(Duration::from_millis(self.config.retry_delay_ms)).await;
        }
    }

    async fn send_retry<F>(&self, make: F) -> Result<reqwest::Response, LiveNetError>
    where
        F: Fn() -> reqwest::RequestBuilder,
    {
        let mut attempt = 0u32;
        loop {
            match make().send().await {
                Ok(resp) => {
                    let code = resp.status().as_u16();
                    if RETRYABLE_STATUSES.contains(&code) && attempt < self.config.retries {
                        attempt += 1;
                        self.delay().await;
                        continue;
                    }
                    return Ok(resp);
                }
                Err(e) => {
                    if attempt < self.config.retries {
                        attempt += 1;
                        self.delay().await;
                        continue;
                    }
                    return Err(LiveNetError::Network(e.to_string()));
                }
            }
        }
    }

    async fn ensure_ok(resp: reqwest::Response) -> Result<reqwest::Response, LiveNetError> {
        if resp.status().is_success() {
            return Ok(resp);
        }
        let code = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        Err(map_http_error(code, &text))
    }

    fn parse_ticket(
        &self,
        j: &serde_json::Value,
        expected_action: &str,
    ) -> Result<(String, u64, u64), LiveNetError> {
        let ticket = j
            .get("ticket")
            .and_then(|v| v.as_str())
            .filter(|t| !t.is_empty())
            .ok_or_else(|| LiveNetError::BadResponse("missing ticket".into()))?
            .to_string();
        let expires_at_ms = j
            .get("expires_at_ms")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| LiveNetError::BadResponse("missing expires_at_ms".into()))?;
        let ttl_secs = j.get("ttl_secs").and_then(|v| v.as_u64()).unwrap_or(0);
        let live_id = j
            .get("live_id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| LiveNetError::BadResponse("missing live_id".into()))?;
        if live_id != self.config.live_id {
            return Err(LiveNetError::LiveMismatch {
                expected: self.config.live_id.clone(),
                got: live_id.to_string(),
            });
        }
        if let Some(action) = j.get("action").and_then(|v| v.as_str()) {
            if action != expected_action {
                return Err(LiveNetError::BadResponse(format!(
                    "ticket action {action:?} != {expected_action:?}"
                )));
            }
        }
        Ok((ticket, expires_at_ms, ttl_secs))
    }

    async fn post_ticket(
        &self,
        body: serde_json::Value,
        expected_action: &str,
    ) -> Result<(String, u64, u64), LiveNetError> {
        let url = self.url("/relay/live/ticket");
        let auth = self.auth()?;
        let text = body.to_string();
        let resp = self
            .send_retry(|| {
                self.client
                    .post(&url)
                    .header(AUTHORIZATION, auth.clone())
                    .header(CONTENT_TYPE, "application/json")
                    .body(text.clone())
            })
            .await?;
        let resp = Self::ensure_ok(resp).await?;
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| LiveNetError::Network(e.to_string()))?;
        let j: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|e| LiveNetError::BadResponse(format!("ticket json: {e}")))?;
        self.parse_ticket(&j, expected_action)
    }

    /// Выписать `put`-тикет на сегмент `(live_id, blob_id, seq)`.
    pub async fn ticket_put(
        &self,
        blob_id: &str,
        seq: u64,
        size: Option<u64>,
    ) -> Result<PutTicket, LiveNetError> {
        validate_hex64(blob_id, "blob_id")?;
        let body = serde_json::json!({
            "action": "put",
            "live_id": self.config.live_id,
            "blob_id": blob_id,
            "seq": seq,
            "size": size,
        });
        let (ticket, expires_at_ms, ttl_secs) = self.post_ticket(body, "put").await?;
        Ok(PutTicket {
            ticket,
            expires_at_ms,
            ttl_secs,
        })
    }

    /// Выписать `watch`-тикет на чтение и листинг эфира.
    pub async fn ticket_watch(&self) -> Result<WatchTicket, LiveNetError> {
        let body = serde_json::json!({
            "action": "watch",
            "live_id": self.config.live_id,
        });
        let (ticket, expires_at_ms, ttl_secs) = self.post_ticket(body, "watch").await?;
        Ok(WatchTicket {
            ticket,
            expires_at_ms,
            ttl_secs,
        })
    }

    /// Загрузить зашифрованный сегмент. Одноразовый `put`-тикет выписывается
    /// на каждую попытку; транспортные сбои и 5xx повторяются до `retries`.
    pub async fn put_segment(
        &self,
        blob_id: &str,
        seq: u64,
        bytes: &[u8],
    ) -> Result<PutReceipt, LiveNetError> {
        validate_hex64(blob_id, "blob_id")?;
        let attempts = self.config.retries.saturating_add(1);
        let mut last: Option<LiveNetError> = None;
        for attempt in 0..attempts {
            let ticket = self
                .ticket_put(blob_id, seq, Some(bytes.len() as u64))
                .await?;
            let url = format!(
                "{}?ticket={}",
                self.url(&format!("/relay/live/chunk/{blob_id}")),
                ticket.ticket
            );
            match self.client.put(&url).body(bytes.to_vec()).send().await {
                Ok(resp) if resp.status().is_success() => {
                    let body = resp
                        .bytes()
                        .await
                        .map_err(|e| LiveNetError::Network(e.to_string()))?;
                    let receipt: PutReceipt = serde_json::from_slice(&body)
                        .map_err(|e| LiveNetError::BadResponse(format!("put json: {e}")))?;
                    if receipt.live_id != self.config.live_id {
                        return Err(LiveNetError::LiveMismatch {
                            expected: self.config.live_id.clone(),
                            got: receipt.live_id,
                        });
                    }
                    if receipt.blob_id != blob_id || receipt.seq != seq {
                        return Err(LiveNetError::BadResponse(
                            "put receipt does not match request".into(),
                        ));
                    }
                    return Ok(receipt);
                }
                Ok(resp) => {
                    let code = resp.status().as_u16();
                    let text = resp.text().await.unwrap_or_default();
                    let err = map_http_error(code, &text);
                    if RETRYABLE_STATUSES.contains(&code) && attempt + 1 < attempts {
                        last = Some(err);
                        self.delay().await;
                        continue;
                    }
                    return Err(err);
                }
                Err(e) => {
                    let err = LiveNetError::Network(e.to_string());
                    if attempt + 1 < attempts {
                        last = Some(err);
                        self.delay().await;
                        continue;
                    }
                    return Err(err);
                }
            }
        }
        Err(last.unwrap_or_else(|| LiveNetError::Network("retries exhausted".into())))
    }

    /// Загрузить init-сегмент эфира (`seq = LIVE_INIT_SEQ`). Повтор того же
    /// блоба идемпотентен на релее.
    pub async fn put_init(
        &self,
        blob_id: &str,
        bytes: &[u8],
    ) -> Result<PutReceipt, LiveNetError> {
        self.put_segment(blob_id, LIVE_INIT_SEQ, bytes).await
    }

    /// Метаданные эфира: список сегментов, `latest_seq`, `ttl_ms`.
    pub async fn session(&self, watch: &WatchTicket) -> Result<SessionInfo, LiveNetError> {
        if watch.ticket.is_empty() {
            return Err(LiveNetError::InvalidConfig("watch ticket is empty".into()));
        }
        let url = format!(
            "{}?ticket={}",
            self.url(&format!("/relay/live/session/{}", self.config.live_id)),
            watch.ticket
        );
        let resp = self.send_retry(|| self.client.get(&url)).await?;
        let resp = Self::ensure_ok(resp).await?;
        let body = resp
            .bytes()
            .await
            .map_err(|e| LiveNetError::Network(e.to_string()))?;
        let info: SessionInfo = serde_json::from_slice(&body)
            .map_err(|e| LiveNetError::BadResponse(format!("session json: {e}")))?;
        if info.live_id != self.config.live_id {
            return Err(LiveNetError::LiveMismatch {
                expected: self.config.live_id.clone(),
                got: info.live_id,
            });
        }
        Ok(info)
    }

    /// Прочитать сегмент целиком по `watch`-тикету.
    pub async fn get_segment(
        &self,
        watch: &WatchTicket,
        blob_id: &str,
    ) -> Result<SegmentChunk, LiveNetError> {
        self.get_segment_with_range(watch, blob_id, None).await
    }

    /// Прочитать фрагмент сегмента `bytes=start-end` (оба конца включительно).
    pub async fn get_segment_range(
        &self,
        watch: &WatchTicket,
        blob_id: &str,
        start: u64,
        end: u64,
    ) -> Result<SegmentChunk, LiveNetError> {
        if start > end {
            return Err(LiveNetError::InvalidConfig(format!(
                "range {start}-{end}: start > end"
            )));
        }
        self.get_segment_with_range(watch, blob_id, Some((start, end)))
            .await
    }

    async fn get_segment_with_range(
        &self,
        watch: &WatchTicket,
        blob_id: &str,
        range: Option<(u64, u64)>,
    ) -> Result<SegmentChunk, LiveNetError> {
        validate_hex64(blob_id, "blob_id")?;
        if watch.ticket.is_empty() {
            return Err(LiveNetError::InvalidConfig("watch ticket is empty".into()));
        }
        let url = format!(
            "{}?ticket={}",
            self.url(&format!("/relay/live/chunk/{blob_id}")),
            watch.ticket
        );
        let range_header = range.map(|(s, e)| format!("bytes={s}-{e}"));
        let resp = self
            .send_retry(|| {
                let mut rb = self.client.get(&url);
                if let Some(h) = &range_header {
                    rb = rb.header(RANGE, h.clone());
                }
                rb
            })
            .await?;
        let resp = Self::ensure_ok(resp).await?;
        let status = resp.status().as_u16();
        let content_range = resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| LiveNetError::Network(e.to_string()))?
            .to_vec();
        if status == 206 {
            let (start, end, total) = parse_content_range(content_range.as_deref())?;
            return Ok(SegmentChunk {
                bytes,
                total,
                start,
                end,
                partial: true,
            });
        }
        let total = bytes.len() as u64;
        let (start, end) = if total == 0 { (0, 0) } else { (0, total - 1) };
        Ok(SegmentChunk {
            bytes,
            total,
            start,
            end,
            partial: false,
        })
    }
}

// ───────────────────── L6: локальный кеш-мост (реплики шифротекста) ─────────────────────

/// Заголовок с общим секретом моста (capability, не ключ расшифровки).
pub const BRIDGE_AUTH_HEADER: &str = "x-vault-live-bridge";
/// Путь раздачи: `/live-replica/<live_id>/<blob_id>`.
pub const BRIDGE_PATH_PREFIX: &str = "/live-replica/";
/// Потолок одного блоба (как у сегмента эфира).
pub const MAX_BRIDGE_BLOB_BYTES: u64 = 8 * 1024 * 1024;
const MAX_BRIDGE_REQUEST_BYTES: usize = 8 * 1024;
const MIN_BRIDGE_TOKEN_LEN: usize = 16;
const MAX_BRIDGE_TOKEN_LEN: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeError {
    InvalidConfig(String),
    InvalidId(String),
    Unauthorized,
    NotFound,
    InvalidBlob(String),
    TooLarge,
    Network(String),
}

impl std::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BridgeError::InvalidConfig(m) => write!(f, "bridge config: {m}"),
            BridgeError::InvalidId(m) => write!(f, "bridge id: {m}"),
            BridgeError::Unauthorized => write!(f, "bridge unauthorized"),
            BridgeError::NotFound => write!(f, "bridge blob not found"),
            BridgeError::InvalidBlob(m) => write!(f, "bridge blob: {m}"),
            BridgeError::TooLarge => write!(f, "bridge blob too large"),
            BridgeError::Network(m) => write!(f, "bridge network: {m}"),
        }
    }
}

/// `live_id`/`blob_id` — ровно 64 hex-символа.
pub fn valid_bridge_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Секрет моста: 16..=128 символов без пробелов (не ключ, но и не пустой).
pub fn valid_bridge_token(token: &str) -> bool {
    (MIN_BRIDGE_TOKEN_LEN..=MAX_BRIDGE_TOKEN_LEN).contains(&token.len())
        && !token.chars().any(|c| c.is_whitespace())
}

/// SHA-256 блоба в hex (имя блоба в релее и кеше).
pub fn replica_blob_id(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Проверка шифрованного блоба: не пуст, ≤ 8 МиБ, SHA-256 == blob_id.
/// Ключи не нужны: мост раздаёт только шифротекст.
pub fn check_replica_bytes(blob_id: &str, bytes: &[u8]) -> Result<(), BridgeError> {
    if !valid_bridge_id(blob_id) {
        return Err(BridgeError::InvalidId("blob_id".into()));
    }
    if bytes.is_empty() {
        return Err(BridgeError::InvalidBlob("empty blob".into()));
    }
    if bytes.len() as u64 > MAX_BRIDGE_BLOB_BYTES {
        return Err(BridgeError::TooLarge);
    }
    if !replica_blob_id(bytes).eq_ignore_ascii_case(blob_id) {
        return Err(BridgeError::InvalidBlob("sha256 mismatch".into()));
    }
    Ok(())
}

/// Разобрать путь моста `/live-replica/<live_id>/<blob_id>` (с ?query допустим).
pub fn parse_bridge_path(path: &str) -> Option<(String, String)> {
    let path = path.split('?').next().unwrap_or("");
    let rest = path.strip_prefix(BRIDGE_PATH_PREFIX)?;
    let (live, blob) = rest.split_once('/')?;
    if !valid_bridge_id(live) || !valid_bridge_id(blob) {
        return None;
    }
    Some((live.to_ascii_lowercase(), blob.to_ascii_lowercase()))
}

type BlobSource = Arc<dyn Fn(&str, &str) -> Option<Vec<u8>> + Send + Sync + 'static>;

/// Запущенный локальный мост: раздаёт только уже закешированный шифротекст.
pub struct BridgeServer {
    pub addr: SocketAddr,
    pub url: String,
    task: tokio::task::JoinHandle<()>,
}

impl BridgeServer {
    /// Остановить мост (задачи соединений завершатся сами).
    pub fn stop(self) {
        self.task.abort();
    }
}

/// Поднять HTTP-мост на `bind` (например `127.0.0.1:0` или `0.0.0.0:7391`).
/// Каждый запрос: заголовок `x-vault-live-bridge: <token>`, GET
/// `/live-replica/<live_id>/<blob_id>`; ответ — байты шифротекста.
pub async fn start_bridge_server(
    bind: &str,
    token: String,
    source: impl Fn(&str, &str) -> Option<Vec<u8>> + Send + Sync + 'static,
) -> Result<BridgeServer, BridgeError> {
    if !valid_bridge_token(&token) {
        return Err(BridgeError::InvalidConfig(
            "bridge token must be 16..=128 chars without spaces".into(),
        ));
    }
    let listener = TcpListener::bind(bind)
        .await
        .map_err(|e| BridgeError::Network(format!("bind {bind}: {e}")))?;
    let addr = listener
        .local_addr()
        .map_err(|e| BridgeError::Network(e.to_string()))?;
    let token = Arc::new(token);
    let source: BlobSource = Arc::new(source);
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let token = token.clone();
            let source = source.clone();
            tokio::spawn(async move {
                let _ = serve_bridge_conn(&mut stream, &token, &source).await;
            });
        }
    });
    Ok(BridgeServer {
        addr,
        url: format!("http://{addr}"),
        task,
    })
}

async fn serve_bridge_conn(
    stream: &mut TcpStream,
    token: &str,
    source: &BlobSource,
) -> Result<(), BridgeError> {
    let mut buf = vec![0u8; MAX_BRIDGE_REQUEST_BYTES];
    let mut used = 0usize;
    loop {
        if used == buf.len() {
            break;
        }
        let n = stream
            .read(&mut buf[used..])
            .await
            .map_err(|e| BridgeError::Network(e.to_string()))?;
        if n == 0 {
            break;
        }
        used += n;
        if buf[..used].windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let req = String::from_utf8_lossy(&buf[..used]);
    let mut lines = req.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    let mut auth: Option<String> = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case(BRIDGE_AUTH_HEADER) {
                auth = Some(v.trim().to_string());
            }
        }
    }
    let (code, reason, body): (u16, &str, Vec<u8>) = if method != "GET" {
        (405, "Method Not Allowed", Vec::new())
    } else if auth.as_deref() != Some(token) {
        (401, "Unauthorized", Vec::new())
    } else if let Some((live_id, blob_id)) = parse_bridge_path(path) {
        match source(&live_id, &blob_id) {
            Some(bytes) if check_replica_bytes(&blob_id, &bytes).is_ok() => (200, "OK", bytes),
            _ => (404, "Not Found", Vec::new()),
        }
    } else {
        (404, "Not Found", Vec::new())
    };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|e| BridgeError::Network(e.to_string()))?;
    if !body.is_empty() {
        stream
            .write_all(&body)
            .await
            .map_err(|e| BridgeError::Network(e.to_string()))?;
    }
    let _ = stream.shutdown().await;
    Ok(())
}

/// Адрес пира-моста (секрет — общий capability, в логи не пишется).
#[derive(Clone, Debug)]
pub struct PeerEndpoint {
    pub base_url: String,
    pub token: String,
}

impl PeerEndpoint {
    pub fn new(base_url: impl Into<String>, token: impl Into<String>) -> Self {
        let mut base = base_url.into();
        while base.ends_with('/') {
            base.pop();
        }
        Self {
            base_url: base,
            token: token.into(),
        }
    }
}

/// URL блоба на мосту пира.
pub fn bridge_blob_url(
    peer: &PeerEndpoint,
    live_id: &str,
    blob_id: &str,
) -> Result<String, BridgeError> {
    if !valid_bridge_id(live_id) {
        return Err(BridgeError::InvalidId("live_id".into()));
    }
    if !valid_bridge_id(blob_id) {
        return Err(BridgeError::InvalidId("blob_id".into()));
    }
    Ok(format!(
        "{}{}{}/{}",
        peer.base_url,
        BRIDGE_PATH_PREFIX,
        live_id.to_ascii_lowercase(),
        blob_id.to_ascii_lowercase()
    ))
}

/// Скачать шифротекст с моста пира и проверить SHA-256 == blob_id.
pub async fn fetch_from_bridge(
    peer: &PeerEndpoint,
    live_id: &str,
    blob_id: &str,
    timeout_ms: u64,
) -> Result<Vec<u8>, BridgeError> {
    let url = bridge_blob_url(peer, live_id, blob_id)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(timeout_ms.max(1)))
        .build()
        .map_err(|e| BridgeError::Network(e.to_string()))?;
    let resp = client
        .get(&url)
        .header(BRIDGE_AUTH_HEADER, &peer.token)
        .send()
        .await
        .map_err(|e| BridgeError::Network(e.to_string()))?;
    match resp.status().as_u16() {
        200 => {
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| BridgeError::Network(e.to_string()))?;
            if bytes.len() as u64 > MAX_BRIDGE_BLOB_BYTES {
                return Err(BridgeError::TooLarge);
            }
            check_replica_bytes(blob_id, &bytes)?;
            Ok(bytes.to_vec())
        }
        401 | 403 => Err(BridgeError::Unauthorized),
        404 => Err(BridgeError::NotFound),
        code => Err(BridgeError::Network(format!("peer status {code}"))),
    }
}

/// Попробовать пиров по порядку; возвращает первый проверенный блоб.
pub async fn fetch_from_peers(
    peers: &[PeerEndpoint],
    live_id: &str,
    blob_id: &str,
    timeout_ms: u64,
) -> Result<Vec<u8>, BridgeError> {
    if peers.is_empty() {
        return Err(BridgeError::NotFound);
    }
    let mut last = BridgeError::NotFound;
    for peer in peers {
        match fetch_from_bridge(peer, live_id, blob_id, timeout_ms).await {
            Ok(bytes) => return Ok(bytes),
            Err(e) => last = e,
        }
    }
    Err(last)
}
