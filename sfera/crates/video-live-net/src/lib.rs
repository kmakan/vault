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

use std::time::Duration;

use reqwest::header::{HeaderValue, AUTHORIZATION, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use serde::{Deserialize, Serialize};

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
