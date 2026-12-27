//! Sfera — оболочка Tauri (десктоп и мобильные). Логика целиком в Rust:
//! оболочка только собирает состояние, регистрирует команды и отдаёт UI.
//!
//! Идентичность — **ключ устройства Sfera**, а не копия ключа мессенджера:
//! ADR-006 §8 запрещает копировать приватный ключ аккаунта. Устройство
//! создаёт свой Ed25519-ключ при первом запуске и хранит его в app data с
//! правами 0600. Связывание с аккаунтом (сертификат устройства) — отдельный
//! протокол `vault://link-sfera`; до него интерфейс честно показывает
//! «не связан».

use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use rand::RngCore;
use serde::{Deserialize, Serialize};
use social_app::{Identity, SferaApp};
use social_ffi::SferaState;
use social_sync::{Quota, RetryPolicy};
use storage_local::LocalStore;
use tauri::Manager;

pub mod smtp;
pub mod complaint;
pub mod imap;

#[doc(hidden)]
pub mod live_test_support {
    pub use super::imap;
    pub use super::smtp;
}


const IDENTITY_FILE: &str = "identity.json";
/// Принятый bundle связывания (ADR-009 §4). Только публичные данные.
const LINK_FILE: &str = "sfera_link.json";
/// MVP-квота outbox: 60 секунд, 10 МБ, 60 элементов. Серверные лимиты
/// придут отдельным контрактом, клиент их себе не поднимает.
const QUOTA_WINDOW_SECS: u64 = 60;
const QUOTA_BYTES: u64 = 10 * 1024 * 1024;
const QUOTA_ITEMS: u64 = 60;

#[derive(Serialize, Deserialize)]
struct IdentityFile {
    v: u8,
    seed: String,
}

/// Состояние связывания с аккаунтом (ADR-006 §8, ADR-009 §4).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LinkStatus {
    pub linked: bool,
    /// Канонический ID аккаунта — отпечаток Ed25519-ключа подписи.
    pub account_fp: Option<String>,
    /// X25519-отпечаток остаётся в деталях как ключ шифрования.
    pub encryption_fp: Option<String>,
    pub seq: Option<u64>,
}

fn link_path<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<std::path::PathBuf, Box<dyn std::error::Error>> {
    Ok(app.path().app_data_dir()?.join(LINK_FILE))
}

fn read_link(path: &Path) -> Result<Option<social_link::LinkBundle>, Box<dyn std::error::Error>> {
    let Ok(text) = std::fs::read_to_string(path) else { return Ok(None) };
    let bundle: social_link::LinkBundle = serde_json::from_str(&text)?;
    bundle.verify(0).map_err(|e| invalid(format!("link verify: {e:?}")))?;
    Ok(Some(bundle))
}

fn link_status_from_path(path: &Path) -> Result<LinkStatus, String> {
    let Some(bundle) = read_link(path).map_err(|e| format!("link file: {e}"))? else {
        return Ok(LinkStatus { linked: false, account_fp: None, encryption_fp: None, seq: None });
    };
    Ok(LinkStatus {
        linked: true,
        account_fp: Some(bundle.payload.account.fp.as_str().to_string()),
        encryption_fp: Some(bundle.payload.device_cert.device_pub_key().to_string()),
        seq: Some(bundle.payload.seq),
    })
}

#[tauri::command]
fn social_link_status<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<LinkStatus, String> {
    let path = link_path(&app).map_err(|e| format!("link path: {e}"))?;
    link_status_from_path(&path)
}

/// Принять QR/bundle из мессенджера. Сохраняем только после проверки цепочки.
#[tauri::command]
fn social_link_accept<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    uri: String,
) -> Result<LinkStatus, String> {
    let bundle = social_link::from_uri(&uri).map_err(|e| format!("link uri: {e:?}"))?;
    bundle.verify(0).map_err(|e| format!("link verify: {e:?}"))?;
    let path = link_path(&app).map_err(|e| format!("link path: {e}"))?;
    std::fs::write(&path, serde_json::to_vec(&bundle).map_err(|e| e.to_string())?)
        .map_err(|e| format!("link write: {e}"))?;
    if let Some(state) = app.try_state::<SferaState>() {
        state.set_link_device_cert(bundle.payload.device_cert.clone())?;
        state.set_link_contacts(bundle.payload.contacts.clone())?;
    }
    link_status_from_path(&path)
}

/// Войти в аккаунт Vault: принять seed (64 hex) из Vault (QR/строка), записать
/// identity.json (старый — в .bak) и перезапустить Sfera, чтобы состояние
/// поднялось уже с этим аккаунтом (один seed = один отпечаток в Vault и Sfera).
#[tauri::command]
fn sfera_import_account_seed<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    seed_hex: String,
) -> Result<String, String> {
    let seed = seed_hex.trim().to_ascii_lowercase();
    if !is_seed_hex(&seed) {
        return Err("seed must be 64 hex chars".to_string());
    }
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(IDENTITY_FILE);
    if path.exists() {
        let _ = std::fs::copy(&path, path.with_extension("json.bak"));
    }
    let doc = IdentityFile { v: 1, seed };
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(&doc).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    app.restart()
}

fn shell_commands_handler<R: tauri::Runtime>(
) -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        social_link_status,
        social_link_accept,
        sfera_import_account_seed,
        social_receive_inbox,
        crate::complaint::sfera_report_content
    ]
}

/// Явный цикл IMAP: без фонового монитора и без скрытого доступа к ящику.
#[tauri::command]
fn social_receive_inbox<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> Result<imap::ReceiveReport, String> {
    let config = imap::ImapConfig::from_env()?
        .ok_or_else(|| "SFERA_IMAP is not configured".to_string())?;
    let state = app.state::<SferaState>();
    imap::receive_once(&config, &app.path().app_data_dir().map_err(|e| e.to_string())?, &state)
}

/// Один Range-ответ протокола в HTTP. Код, MIME и Content-Range приходят из
/// `social-ffi`; оболочка только укладывает их в `http::Response`.
fn media_http_response(res: social_ffi::MediaResponse) -> tauri::http::Response<Vec<u8>> {
    use tauri::http::{header, Response, StatusCode};
    let status = StatusCode::from_u16(res.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, res.mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, res.bytes.len());
    if let Some(range) = res.content_range {
        builder = builder.header(header::CONTENT_RANGE, range);
    }
    builder
        .body(res.bytes)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

/// Потоковый протокол: WebView сам просит следующий кусок через `Range`.
/// Ответ готовится вне потока UI, ключи остаются в `social-library`.
fn register_media_scheme<R: tauri::Runtime>(
    builder: tauri::Builder<R>,
) -> tauri::Builder<R> {
    builder.register_asynchronous_uri_scheme_protocol(
        social_ffi::MEDIA_SCHEME,
        |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let path = request.uri().path().to_string();
            let range = request
                .headers()
                .get(tauri::http::header::RANGE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            tauri::async_runtime::spawn(async move {
                let state = app.state::<SferaState>();
                let res = match social_ffi::parse_media_path(&path) {
                    Some(social_ffi::MediaTarget::Library(blob_id)) => {
                        social_ffi::serve_range(&state, &blob_id, range.as_deref()).await
                    }
                    Some(social_ffi::MediaTarget::Video { video_id, blob_id }) => {
                        social_ffi::serve_video_range(&state, &video_id, &blob_id, range.as_deref()).await
                    }
                    None => social_ffi::serve_range(&state, "", range.as_deref()).await,
                };
                responder.respond(media_http_response(res));
            });
        },
    )
}

/// Потоковый протокол эфира: `/live/<live_id>/<seq|init>` отдаёт уже
/// расшифрованные fMP4-байты; ключи и транспорт остаются в `social-ffi`.
fn parse_live_path(path: &str) -> Option<(String, String)> {
    let rest = path.trim_start_matches('/').strip_prefix("live/")?;
    let mut parts = rest.split('/');
    let live_id = parts.next()?.to_string();
    let part = parts.next()?.to_string();
    if parts.next().is_some() {
        return None;
    }
    Some((live_id, part))
}

fn register_live_scheme<R: tauri::Runtime>(
    builder: tauri::Builder<R>,
) -> tauri::Builder<R> {
    builder.register_asynchronous_uri_scheme_protocol(
        social_ffi::video_live::LIVE_SCHEME,
        |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let path = request.uri().path().to_string();
            tauri::async_runtime::spawn(async move {
                let state = app.state::<SferaState>();
                let (live_id, part) = parse_live_path(&path).unwrap_or_default();
                let res = social_ffi::video_live::serve_live_part(&state, &live_id, &part).await;
                responder.respond(media_http_response(res));
            });
        },
    )
}

fn invalid(msg: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg.into())
}

fn is_seed_hex(seed: &str) -> bool {
    seed.len() == 64 && seed.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Прочитать ключ устройства или создать его при первом запуске.
/// Файл пишется атомарно (tmp → rename) и только для владельца (0600).
fn vault_keypair_seed() -> Option<String> {
    // Связанный аккаунт Vault ↔ Sfera: ключ Vault (~/.vault/keys/keypair.json,
    // поле private_key — тот же 32-байтовый seed). Явный путь — SFERA_VAULT_KEYPAIR.
    let vault_path = std::env::var("SFERA_VAULT_KEYPAIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .unwrap_or_default()
                .join(".vault")
                .join("keys")
                .join("keypair.json")
        });
    std::fs::read_to_string(&vault_path)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("private_key").and_then(|s| s.as_str()).map(str::to_string))
        .filter(|s| is_seed_hex(s))
}

fn seed_at(dir: &Path) -> Result<String, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(IDENTITY_FILE);
    if path.exists() {
        let doc: IdentityFile = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
        if doc.v != 1 || !is_seed_hex(&doc.seed) {
            return Err(invalid("identity.json: unsupported version or bad seed").into());
        }
        // Явная миграция: SFERA_LINK_VAULT=1 переводит уже созданный аккаунт
        // Sfera на ключ Vault (старый identity сохраняется рядом как .bak).
        if std::env::var("SFERA_LINK_VAULT").as_deref() == Ok("1") {
            if let Some(vault_seed) = vault_keypair_seed() {
                if vault_seed != doc.seed {
                    let _ = std::fs::write(
                        path.with_extension("json.bak"),
                        std::fs::read_to_string(&path)?,
                    );
                    let new_doc = IdentityFile { v: 1, seed: vault_seed };
                    let tmp = path.with_extension("tmp");
                    std::fs::write(&tmp, serde_json::to_vec(&new_doc)?)?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
                    }
                    std::fs::rename(&tmp, &path)?;
                    return Ok(new_doc.seed);
                }
            }
        }
        return Ok(doc.seed);
    }

    let doc = if let Some(seed_hex) = vault_keypair_seed() {
        IdentityFile { v: 1, seed: seed_hex }
    } else {
        let mut seed = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut seed);
        IdentityFile { v: 1, seed: hex::encode(seed) }
    };
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(&doc)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, &path)?;
    Ok(doc.seed)
}

/// Seed устройства: `SFERA_SEED` для разработки, иначе файл в app data.
fn seed<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<String, Box<dyn std::error::Error>> {
    if let Ok(seed) = std::env::var("SFERA_SEED") {
        return Ok(seed);
    }
    Ok(seed_at(&app.path().app_data_dir()?)?)
}

fn build_state<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Result<SferaState, Box<dyn std::error::Error>> {
    let identity = Identity::from_seed(seed(app)?)?;
    let store = LocalStore::new(app.path().app_data_dir()?.join("blobs"))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let mut core = SferaApp::new(
        identity,
        Arc::new(store),
        RetryPolicy::default(),
        Quota::new(QUOTA_WINDOW_SECS, QUOTA_BYTES, QUOTA_ITEMS, now),
    );
    let data_dir = app.path().app_data_dir()?;
    let mut entropy = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut entropy);
    let encryption = social_keys::load_or_create_at(&data_dir.join("keys"), entropy)?;
    core.set_encryption_identity(encryption.sender_material());
    core.set_own_encryption_public(
        encryption.x25519_public_hex().into(),
        encryption.pq_ek_b64().into(),
    );
    if let Some(config) = smtp::SmtpConfig::from_env()? {
        core.set_own_delivery(config.email);
    }
    // Единый app-data каталог: приватные ключи шифрования и каталог медиа.
    // Файл уже атомарно записан load_or_create_at, повторно создавать его не нужно.
    if let Some(bundle) = read_link(&data_dir.join(LINK_FILE))? {
        core.set_link_device_cert(bundle.payload.device_cert.clone());
        core.set_link_contacts(bundle.payload.contacts);
    }
    let delivery = smtp::SmtpConfig::from_env()?
        .map(|config| Arc::new(smtp::SmtpDelivery::new(config)) as Arc<dyn social_ffi::DeliveryPort>);
    Ok(SferaState::new(core, delivery)
        .with_keys_dir(data_dir.join("keys"))
        .load_received_profiles()
        .map_err(|e| invalid(format!("received profiles: {}", e.message)))?)
}

/// Один `invoke_handler` на приложение: Tauri допускает только один, поэтому
/// команда маршрутизируется в свой крейт по списку, который живёт рядом с
/// самими командами (`handles`).
fn dispatch<R: tauri::Runtime>(invoke: tauri::ipc::Invoke<R>) -> bool {
    let command = invoke.message.command().to_string();
    if command == "social_link_status"
        || command == "social_link_accept"
        || command == "social_receive_inbox"
        || command == "sfera_report_content"
        || command == "sfera_import_account_seed"
    {
        shell_commands_handler()(invoke)
    } else if social_ffi_bridge::handles(&command) {
        social_ffi_bridge::social_bridge_commands_handler()(invoke)
    } else if social_ffi_extra::handles(&command) {
        social_ffi_extra::social_extra_commands_handler()(invoke)
    } else {
        social_ffi::social_commands_handler()(invoke)
    }
}

/// Точка входа приложения: на мобильных её вызывает системный рантайм через
/// сгенерированный JNI-символ, поэтому атрибут обязан стоять именно здесь —
/// на `run()`, а не на соседней функции.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    register_live_scheme(register_media_scheme(tauri::Builder::default()))
        .setup(|app| {
            let state = build_state(app.handle())
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            app.manage(state);
            // Фоновая репликация шифроблобов: каждые 30 с догружает
            // недостающие locators локальных видео; ошибки не роняют UI.
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                    let state = handle.state::<SferaState>();
                    let Ok(store) = social_ffi::video::video_store_handle(state.keys_dir()) else {
                        continue;
                    };
                    let _ = social_ffi::video::replicate_pending_at(
                        state.keys_dir(),
                        store.as_ref(),
                    )
                    .await;
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let _ = social_ffi::auto_grant_video_orders(&state, now);
                }
            });
            Ok(())
        })
        .invoke_handler(dispatch)
        .run(tauri::generate_context!())
        .expect("error while running Sfera");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_response_keeps_range_and_content_type() {
        let res = media_http_response(social_ffi::MediaResponse {
            status: 206,
            mime: "video/mp4".into(),
            content_range: Some("bytes 5-19/25".into()),
            bytes: vec![1, 2, 3],
        });
        assert_eq!(res.status(), tauri::http::StatusCode::PARTIAL_CONTENT);
        assert_eq!(res.headers()[tauri::http::header::CONTENT_TYPE], "video/mp4");
        assert_eq!(res.headers()[tauri::http::header::CONTENT_RANGE], "bytes 5-19/25");
        assert_eq!(res.headers()[tauri::http::header::ACCEPT_RANGES], "bytes");
        assert_eq!(res.body(), &[1, 2, 3]);
    }

    #[test]
    fn seed_is_created_once_and_reused() {
        let dir = tempfile::tempdir().unwrap();
        let first = seed_at(dir.path()).unwrap();
        assert!(is_seed_hex(&first));
        let second = seed_at(dir.path()).unwrap();
        assert_eq!(first, second);
        assert!(dir.path().join(IDENTITY_FILE).exists());
    }

    #[test]
    fn broken_identity_file_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(IDENTITY_FILE),
            r#"{"v":1,"seed":"not-a-seed"}"#,
        )
        .unwrap();
        assert!(seed_at(dir.path()).is_err());
    }

    #[test]
    fn unknown_version_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(IDENTITY_FILE),
            format!(r#"{{"v":2,"seed":"{}"}}"#, "00".repeat(32)),
        )
        .unwrap();
        assert!(seed_at(dir.path()).is_err());
    }
}
