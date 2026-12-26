//! Vault Sfera: адаптер хранилища «релейный кеш видео» (Phase 6.1).
//!
//! Pro-кэш: шифрованные сегменты видео лежат на релее (`/relay/video/*`).
//! Правила границы те же, что у остальных адаптеров ADR-006 §6:
//! - секреты (read-токен подписки) живут в конфиге адаптера и НИКОГДА не
//!   попадают в `Locator`: `uri` — capability-путь вида
//!   `<base>/relay/video/chunk/<hex>`, его можно логировать;
//! - тикеты короткоживущие и в `Locator` не сохраняются: адаптер получает
//!   новый тикет на каждую операцию (`POST /relay/video/ticket`);
//! - Range обязателен: видео читается кусками;
//! - сервер видит только шифроблоб (адрес = SHA-256 шифротекста), ключа
//!   видео у релея нет.
//!
//! Адаптер проходит тот же `storage-conformance::run`, что и `storage-local`:
//! put → get → stat → Range → overwrite → delete → NotFound.

use async_trait::async_trait;
use reqwest::header::{HeaderValue, AUTHORIZATION, CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use storage_api::{
    AuthKind, BlobId, BlobStat, BlobStore, Locator, Range, StorageError, StoreCaps, StoreKind,
};

/// Схема авторизации релея: `Authorization: VaultRelay <read-токен>`.
const AUTH_SCHEME: &str = "VaultRelay ";

/// Настройки подключения. Токен — секрет и в `Locator` не сериализуется.
#[derive(Clone, Debug)]
pub struct RelayConfig {
    /// Базовый URL релея, например `https://vault-msg.tech`.
    pub base_url: String,
    /// Идентификатор пресета в `Locator` (`relay`).
    pub store_id: String,
    /// Read-токен подписки Pro (ADR-006 §5.2: секрет едет отдельно).
    pub token: String,
    /// Максимальный размер одного блоба (лимит сегмента релея 32 МиБ);
    /// 0 означает «без ограничения адаптера».
    pub max_file_bytes: u64,
}

impl RelayConfig {
    pub fn new(base_url: impl Into<String>, store_id: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            store_id: store_id.into(),
            token: String::new(),
            max_file_bytes: 0,
        }
    }

    /// Токен подписки Pro; в лог и `Locator` не попадает.
    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.token = token.into();
        self
    }

    /// Capability-URI блоба. Секретов внутри нет.
    pub fn locator_uri(&self, id: &BlobId) -> String {
        format!(
            "{}/relay/video/chunk/{}",
            self.base_url.trim_end_matches('/'),
            id.to_hex()
        )
    }

    fn ticket_url(&self) -> String {
        format!(
            "{}/relay/video/ticket",
            self.base_url.trim_end_matches('/')
        )
    }

    fn auth_header(&self) -> Result<HeaderValue, StorageError> {
        HeaderValue::from_str(&format!("{AUTH_SCHEME}{}", self.token))
            .map_err(|e| StorageError::Auth(e.to_string()))
    }
}

pub struct RelayStore {
    config: RelayConfig,
    client: reqwest::Client,
}

impl RelayStore {
    pub fn new(config: RelayConfig) -> Result<Self, StorageError> {
        let client = reqwest::Client::builder()
            .build()
            .map_err(|e| StorageError::Backend(e.to_string()))?;
        Ok(Self { config, client })
    }

    /// Проверить, что `uri` принадлежит этому пресету (ADR-006 §5.3: порядок
    /// локаций — не истина, подмена capability-пути из другого хранилища —
    /// ошибка, а не повод сходить по чужому адресу).
    fn resolve(&self, loc: &Locator) -> Result<String, StorageError> {
        if loc.store_id != self.config.store_id {
            return Err(StorageError::InvalidLocator(format!(
                "store_id {} != {}",
                loc.store_id, self.config.store_id
            )));
        }
        let expected = self.config.locator_uri(&loc.blob_id);
        if loc.uri != expected {
            return Err(StorageError::InvalidLocator(
                "uri does not match blob_id".into(),
            ));
        }
        Ok(loc.uri.clone())
    }

    fn status(err: reqwest::Error, ctx: &str) -> StorageError {
        match err.status() {
            Some(s) if s.as_u16() == 404 => StorageError::NotFound,
            Some(s) if s.as_u16() == 401 || s.as_u16() == 403 => StorageError::Unauthorized,
            Some(s) if s.as_u16() == 413 || s.as_u16() == 507 => StorageError::QuotaExceeded,
            _ => StorageError::Backend(format!("{ctx}: {err}")),
        }
    }

    fn status_code(code: reqwest::StatusCode, ctx: &str) -> StorageError {
        match code.as_u16() {
            404 => StorageError::NotFound,
            401 | 403 => StorageError::Unauthorized,
            413 | 507 => StorageError::QuotaExceeded,
            503 => StorageError::Backend(format!("{ctx}: relay video cache disabled")),
            other => StorageError::Backend(format!("{ctx}: unexpected status {other}")),
        }
    }

    /// Выписать короткоживущий тикет у релея (`put` | `get` | `delete`).
    /// Тикет привязан к blob_id и действию; в `Locator` не хранится.
    async fn ticket(&self, id: &BlobId, action: &str) -> Result<String, StorageError> {
        // reqwest собран без feature `json` (как в мессенджере): тело — байтами.
        let body = serde_json::json!({
            "blob_id": id.to_hex(),
            "action": action,
            "size": null,
        })
        .to_string();
        let resp = self
            .client
            .post(self.config.ticket_url())
            .header(AUTHORIZATION, self.config.auth_header()?)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .map_err(|e| StorageError::Backend(format!("ticket: {e}")))?;
        let code = resp.status();
        if !code.is_success() {
            return Err(Self::status_code(code, &format!("ticket {action}")));
        }
        let raw = resp
            .bytes()
            .await
            .map_err(|e| StorageError::Backend(format!("ticket body: {e}")))?;
        let body: serde_json::Value = serde_json::from_slice(&raw)
            .map_err(|e| StorageError::Backend(format!("ticket json: {e}")))?;
        body.get("ticket")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| StorageError::Backend("ticket response has no ticket".into()))
    }
}

#[async_trait]
impl BlobStore for RelayStore {
    fn caps(&self) -> StoreCaps {
        StoreCaps {
            kind: StoreKind::Vault,
            auth: AuthKind::Token,
            public_link: false,
            range: true,
            max_file_bytes: self.config.max_file_bytes,
        }
    }

    async fn put(
        &self,
        id: &BlobId,
        mut r: Box<dyn tokio::io::AsyncRead + Unpin + Send>,
        size: u64,
    ) -> Result<Locator, StorageError> {
        let mut bytes = Vec::with_capacity(size as usize);
        tokio::io::AsyncReadExt::read_to_end(&mut r, &mut bytes)
            .await
            .map_err(|e| StorageError::Io(e.to_string()))?;
        if bytes.len() as u64 != size {
            return Err(StorageError::ChecksumMismatch);
        }
        if self.config.max_file_bytes > 0 && size > self.config.max_file_bytes {
            return Err(StorageError::QuotaExceeded);
        }
        let ticket = self.ticket(id, "put").await?;
        let uri = self.config.locator_uri(id);
        let resp = self
            .client
            .put(format!("{uri}?ticket={ticket}"))
            .header(CONTENT_LENGTH, size)
            .body(bytes)
            .send()
            .await
            .map_err(|e| StorageError::Backend(format!("PUT: {e}")))?;
        let code = resp.status();
        if !code.is_success() {
            return Err(Self::status_code(code, "PUT"));
        }
        Ok(Locator {
            store_id: self.config.store_id.clone(),
            uri,
            blob_id: *id,
        })
    }

    async fn get(
        &self,
        loc: &Locator,
        range: Option<Range>,
    ) -> Result<Box<dyn tokio::io::AsyncRead + Unpin + Send>, StorageError> {
        let uri = self.resolve(loc)?;
        let ticket = self.ticket(&loc.blob_id, "get").await?;
        let mut req = self.client.get(format!("{uri}?ticket={ticket}"));
        if let Some(r) = range {
            let end = r
                .end
                .map(|e| e.saturating_sub(1).to_string())
                .unwrap_or_default();
            req = req.header(RANGE, format!("bytes={}-{}", r.start, end));
        }
        let resp = req
            .send()
            .await
            .map_err(|e| StorageError::Backend(format!("GET: {e}")))?;
        let code = resp.status();
        if !code.is_success() {
            return Err(Self::status_code(code, "GET"));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| StorageError::Backend(e.to_string()))?;
        Ok(Box::new(std::io::Cursor::new(bytes.to_vec())))
    }

    /// У релея нет HEAD: размер узнаём запросом `Range: bytes=0-0` —
    /// в `Content-Range` приходит общий размер блоба.
    async fn stat(&self, loc: &Locator) -> Result<BlobStat, StorageError> {
        let uri = self.resolve(loc)?;
        let ticket = self.ticket(&loc.blob_id, "get").await?;
        let resp = self
            .client
            .get(format!("{uri}?ticket={ticket}"))
            .header(RANGE, "bytes=0-0")
            .send()
            .await
            .map_err(|e| StorageError::Backend(format!("stat: {e}")))?;
        let code = resp.status();
        if !code.is_success() {
            return Err(Self::status_code(code, "stat"));
        }
        let headers = resp.headers().clone();
        let size = headers
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit('/').next())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .or_else(|| {
                headers
                    .get(CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
            })
            .ok_or_else(|| {
                StorageError::Backend("relay stat without Content-Range/Content-Length".into())
            })?;
        Ok(BlobStat {
            blob_id: loc.blob_id,
            size,
            modified_unix: None,
        })
    }

    async fn delete(&self, loc: &Locator) -> Result<(), StorageError> {
        let uri = self.resolve(loc)?;
        let ticket = self.ticket(&loc.blob_id, "delete").await?;
        let resp = self
            .client
            .delete(format!("{uri}?ticket={ticket}"))
            .send()
            .await
            .map_err(|e| StorageError::Backend(format!("DELETE: {e}")))?;
        let code = resp.status();
        if !code.is_success() {
            return Err(Self::status_code(code, "DELETE"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locator_has_no_secrets() {
        let cfg = RelayConfig::new("https://vault-msg.tech/", "relay").with_token("v2.secret-token");
        let id = BlobId::from_bytes([7u8; 32]);
        let uri = cfg.locator_uri(&id);
        assert!(!uri.contains("secret-token"));
        assert!(uri.starts_with("https://vault-msg.tech/relay/video/chunk/"));
        assert_eq!(cfg.ticket_url(), "https://vault-msg.tech/relay/video/ticket");
    }

    #[test]
    fn wrong_store_id_is_rejected() {
        let store =
            RelayStore::new(RelayConfig::new("https://vault-msg.tech/", "relay")).unwrap();
        let id = BlobId::from_bytes([7u8; 32]);
        let loc = Locator {
            store_id: "other".into(),
            uri: store.config.locator_uri(&id),
            blob_id: id,
        };
        assert!(matches!(
            store.resolve(&loc),
            Err(StorageError::InvalidLocator(_))
        ));
    }

    #[test]
    fn caps_are_honest() {
        let store =
            RelayStore::new(RelayConfig::new("https://vault-msg.tech/", "relay")).unwrap();
        let caps = store.caps();
        assert_eq!(caps.kind, StoreKind::Vault);
        assert_eq!(caps.auth, AuthKind::Token);
        assert!(caps.range, "Range — prerequisite стриминга");
        assert!(!caps.public_link, "секреты не в capability URL");
    }
}
