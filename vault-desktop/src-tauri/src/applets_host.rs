//! M3.1: host-часть мини-приложений.
//!
//! Здесь всё, что связывает `applets` (разбор пакета) с Tauri:
//!  * протокол `applet://<id>/<файл>` — отдача файлов пакета, ничего из ФС вне каталога;
//!  * мост `POST applet://<id>/__vault/send` — сообщение из апплета в чат (в сеть не уходит);
//!  * окно `applet-<id>` с capability без прав и строгой CSP;
//!  * доставка данных из чата в апплет через `window.__vaultDeliver`.
//!
//! Правило, которое здесь нельзя нарушать: апплет не получает ни одной команды
//! Tauri. Единственный канал — этот протокол, и он же единственная точка, где
//! мы валидируем то, что пришло «изнутри» апплета.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::http::{Request, Response, StatusCode};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::applets;


/// Рантайм моста, который протокол отдаёт как `/__vault/runtime.js`.
///
/// Почему файлом, а не `initialization_script` окна: рантайм должен приезжать
/// ВМЕСТЕ С ДОКУМЕНТОМ. Иначе он есть только в том WebView, который создало
/// приложение, и пропадает, когда апплет показывают в iframe (отдельный origin
/// на 127.0.0.1 — единственный способ изолировать апплет на Android).
///
/// Подключается синхронно и сразу после `<head>`: апплет проверяет мост при
/// загрузке, и с `defer` рантайм появлялся позже его скрипта — проверка
/// показывала «vaultSend не определён», хотя мост рабочий.
///
/// CSP `script-src 'self'` разрешает этот файл: он отдаётся тем же origin, что и
/// сам апплет, а инлайновый скрипт запрещён намеренно.
pub const APPLET_RUNTIME_JS: &str = r#"(function () {
  'use strict';
  var meta = document.querySelector('meta[name="vault-context"]');
  var ctx = {};
  try { ctx = meta && meta.content ? JSON.parse(meta.content) : {}; } catch (e) { ctx = {}; }
  window.vaultContext = ctx;
  window.vaultPaid = !!ctx.paid;
  window.__vaultQueue = [];

  // Мост «апплет → чат». Нагрузка идёт в query (base64url от UTF-8 JSON):
  // тело POST на Android не доносится до обработчика протокола.
  var base = (window.vaultContext && window.vaultContext.base) || '/';

  window.vaultSend = function (payload) {
    var bytes = new TextEncoder().encode(JSON.stringify(payload));
    var bin = '';
    for (var i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    var b64 = btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
    return fetch(new URL(base + '__vault/send?p=' + b64, location.origin).href, { method: 'POST' });
  };

  // Доставка из Vault в апплет в iframe: родитель не может звать функции
  // чужого origin, поэтому данные приходят сообщением. Принимаем ТОЛЬКО от
  // своего приложения (origin из контекста) и только наш формат — иначе любая
  // страница, встроившая апплет, могла бы подсунуть ему данные.
  var hostOrigin = (window.vaultContext && window.vaultContext.hostOrigin) || '';
  window.addEventListener('message', function (e) {
    if (!hostOrigin || e.origin !== hostOrigin) return;
    var d = e.data;
    if (!d || d.source !== 'vault') return;
    window.__vaultDeliver(d.payload);
  });

  // Доставка из Vault в апплет: очередь + колбэк.
  window.__vaultDeliver = function (m) {
    window.__vaultQueue.push(m);
    if (typeof window.onVaultMessage === 'function') {
      try { window.onVaultMessage(m); } catch (e) { }
    }
  };

  // IPC приложения апплету не нужен: гасим канал, даже если он есть.
  function shade(name) {
    try {
      Object.defineProperty(window, name, {
        configurable: false, enumerable: false,
        get: function () { return undefined; },
        set: function () { }
      });
    } catch (e) {}
  }
  shade('__TAURI_INTERNALS__');
  shade('__TAURI__');
  shade('ipc');
  shade('webkit');
})();"#;

/// Строгая CSP для апплетных окон: ни одного внешнего хоста.
/// `connect-src 'self'` оставляет рабочим только `applet://` — то есть мост.
pub const APPLET_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
img-src 'self' data:; font-src 'self'; connect-src 'self'; media-src 'self'; object-src 'none'; \
base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Максимальный размер сообщения из апплета в чат.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;

/// Состояние хоста: какой апплет к какому чату привязан.
#[derive(Default)]
pub struct AppletsHostState {
    /// applet_id -> chat_id (для маршрутизации `__vault/send`).
    pub chat_of: Mutex<HashMap<String, String>>,
    /// Апплеты, открытые в демо-режиме (платные без квитанции). Мост им закрыт:
    /// демо показывает интерфейс, но не пишет в чат от имени человека.
    pub demo: Mutex<std::collections::HashSet<String>>,
    /// Язык интерфейса приложения (`ru`/`en`/`zh`). Ставит фронтенд; отсюда его
    /// берут локализованные имена апплетов и контекст `window.vaultContext`.
    pub ui_locale: Mutex<String>,
    /// Локальные серверы открытых апплетов (мобильный путь: отдельный origin).
    /// Держим здесь, чтобы порт жил ровно столько, сколько открыт апплет.
    pub servers: Mutex<HashMap<String, crate::applet_server::AppletServer>>,
}

pub(crate) fn root() -> Result<PathBuf, String> {
    // Тестовый шов: тесты протокола направляют каталог во временную папку и
    // не зависят от того, что установлено у пользователя в ~/.vault/applets.
    if let Ok(p) = std::env::var("VAULT_APPLETS_ROOT") {
        let dir = PathBuf::from(p);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("не создать тестовый каталог апплетов: {e}"))?;
        return Ok(dir);
    }
    let home = dirs::home_dir().ok_or_else(|| "не определить домашний каталог".to_string())?;
    let dir = home.join(".vault").join("applets");
    std::fs::create_dir_all(&dir).map_err(|e| format!("не создать каталог апплетов: {e}"))?;
    Ok(dir)
}

/// Вставляет в HTML то, что документ обязан нести сам: CSP, мету контекста и
/// подключение рантайма моста.
///
/// Почему правится документ, а не окно: CSP нужен свой (Tauri держит
/// глобальный, и его могут ослабить), а рантайм обязан приезжать с документом —
/// иначе он пропадает, когда апплет открыт в iframe чужого origin.
fn inject_head(html: &[u8], ctx: &serde_json::Value) -> Vec<u8> {
    let text = String::from_utf8_lossy(html).to_string();
    // База нужна, когда апплет отдаётся локальным сервером: путь там начинается
    // с одноразового токена (`/{token}/`), и абсолютный `/__vault/...` попал бы
    // под проверку токена и получил 403. У протокола база — корень.
    let base = ctx.get("base").and_then(|v| v.as_str()).unwrap_or("/");
    // JSON кладём в атрибут: кавычки внутри него экранируем в &quot;, иначе
    // мета развалится на первом значении с кавычками.
    let ctx_attr = ctx.to_string().replace('"', "&quot;");
    let meta = format!(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"{APPLET_CSP}\">\n\
<meta name=\"referrer\" content=\"no-referrer\">\n\
<meta name=\"vault-context\" content=\"{ctx_attr}\">\n\
<script src=\"{base}__vault/runtime.js\"></script>\n"
    );
    let lower = text.to_ascii_lowercase();
    if let Some(pos) = lower.find("<head") {
        // Вставляем сразу после открывающего тега <head ...>
        if let Some(gt) = text[pos..].find('>') {
            let at = pos + gt + 1;
            let mut out = String::with_capacity(text.len() + meta.len());
            out.push_str(&text[..at]);
            out.push('\n');
            out.push_str(&meta);
            out.push_str(&text[at..]);
            return out.into_bytes();
        }
    }
    // Нет <head> — ставим перед документом (браузер всё равно применит).
    let mut out = meta.into_bytes();
    out.extend_from_slice(html);
    out
}

fn plain(status: StatusCode, body: &str) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header("content-type", "text/plain; charset=utf-8")
        .body(Cow::Owned(body.as_bytes().to_vec()))
        .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())))
}

/// Обработчик протокола `applet://`.
///
/// URL: `applet://<id>/<путь>`; id — это host. Спецпуть `/__vault/send` — мост.
/// Идентификатор апплета из хоста запроса.
///
/// На десктопе кастомный протокол приходит как `applet://<id>/...`, и id — это
/// хост целиком. На Android Tauri отдаёт тот же протокол как
/// `http://applet.<id>/...`, поэтому там хост несёт служебный префикс
/// «applet.», который надо снять — иначе апплет не найдётся.
///
/// Снимаем префикс ТОЛЬКО на mobile: на десктопе id и сам может начинаться с
/// «applet.» (`applet.polls` — законный обратный домен), и безусловная
/// обрезка склеила бы два разных апплета в один.
pub fn applet_id_from_host(host: &str, mobile: bool) -> String {
    match (mobile, host.strip_prefix("applet.")) {
        (true, Some(rest)) if !rest.is_empty() => rest.to_string(),
        _ => host.to_string(),
    }
}

/// Полезная нагрузка моста из query-параметра `p` (base64url без padding).
///
/// `None` — параметра нет или он битый; тогда вызывающий берёт тело запроса.
fn query_payload(uri: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let query = uri.split_once('?')?.1;
    let value = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("p="))?;
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(value)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(value))
        .ok()?;
    Some(decoded)
}

pub fn handle_uri<R: tauri::Runtime>(
    app: &AppHandle<R>,
    request: Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    let uri = request.uri().to_string();
    let id = applet_id_from_host(&request.uri().host().unwrap_or("").to_ascii_lowercase(), cfg!(mobile));
    if id.is_empty() || applets::validate_id(&id).is_err() {
        return plain(StatusCode::BAD_REQUEST, "некорректный id апплета");
    }
    let path = request.uri().path().to_string();

    // ---- мост: апплет -> чат ----
    if path == "/__vault/send" {
        if request.method() != "POST" {
            return plain(StatusCode::METHOD_NOT_ALLOWED, "только POST");
        }
        // Полезная нагрузка берётся из query (`?p=<base64url>`), а тело
        // принимается только как запасной путь для десктопа. Причина: на
        // Android кастомный протокол обслуживается через shouldInterceptRequest,
        // который НЕ отдаёт тело POST — запрос приходит с пустым body, и мост
        // отвечал «тело должно быть JSON» (найдено на эмуляторе). Query есть на
        // обеих платформах.
        let raw: Vec<u8> = match query_payload(&uri) {
            Some(bytes) => bytes,
            None => request.body().clone(),
        };
        if raw.len() > MAX_MESSAGE_BYTES {
            return plain(StatusCode::PAYLOAD_TOO_LARGE, "сообщение больше 64 КиБ");
        }
        let payload: serde_json::Value = match serde_json::from_slice(&raw) {
            Ok(v) => v,
            Err(_) => return plain(StatusCode::BAD_REQUEST, "тело должно быть JSON"),
        };
        let chat_id = app
            .try_state::<AppletsHostState>()
            .and_then(|s| s.chat_of.lock().ok().and_then(|m| m.get(&id).cloned()));
        let Some(chat_id) = chat_id else {
            return plain(StatusCode::CONFLICT, "апплет не привязан к чату");
        };
        // Демо-режим: платный апплет без квитанции не пишет в чат вовсе —
        // сначала оплата, потом разговор о правах.
        let in_demo = app
            .try_state::<AppletsHostState>()
            .and_then(|s| s.demo.lock().ok().map(|d| d.contains(&id)))
            .unwrap_or(false);
        if in_demo {
            return plain(StatusCode::FORBIDDEN, "апплет не оплачен: демо-режим без записи в чат");
        }
        // Мост в чат — не данность, а выданное право: без него апплет остаётся
        // в песочнице и не может писать от имени пользователя. Проверяем после
        // привязки к чату, чтобы 409 не подменялся отказом по правам.
        if !crate::applet_grants::is_allowed(
            &id,
            vault_client::vault::applet_permissions::Permission::ChatSend,
        ) {
            if let Ok(base) = root() {
                crate::applet_grants::note_bridge_denied(&base, &id);
            }
            return plain(StatusCode::FORBIDDEN, "мост в чат не разрешён для этого апплета");
        }
        #[derive(Serialize, Clone)]
        struct Out<'a> {
            applet_id: &'a str,
            chat_id: &'a str,
            payload: &'a serde_json::Value,
        }
        let _ = app.emit(
            "applet-message",
            Out {
                applet_id: &id,
                chat_id: &chat_id,
                payload: &payload,
            },
        );
        return Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header("access-control-allow-origin", format!("applet://{id}"))
            .body(Cow::Owned(Vec::new()))
            .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())));
    }

    // ---- рантайм моста ----
    // Отдаётся вместе с документом, чтобы мост был и в iframe чужого origin.
    if path == "/__vault/runtime.js" {
        return Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "application/javascript; charset=utf-8")
            .header("content-security-policy", APPLET_CSP)
            .header("x-content-type-options", "nosniff")
            .body(Cow::Owned(APPLET_RUNTIME_JS.as_bytes().to_vec()))
            .unwrap_or_else(|_| plain(StatusCode::INTERNAL_SERVER_ERROR, "не собрать ответ"));
    }

    // ---- отдача файлов пакета ----
    let base = match root() {
        Ok(p) => p,
        Err(e) => return plain(StatusCode::INTERNAL_SERVER_ERROR, &e),
    };
    let version = match latest_version(&base, &id) {
        Some(v) => v,
        None => return plain(StatusCode::NOT_FOUND, "апплет не установлен"),
    };
    let dir = applets::applet_dir(&base, &id, &version);
    match applets::read_applet_file(&dir, &path) {
        Some((mime, mut data)) => {
            if mime.starts_with("text/html") {
                let chat_id = app
                    .try_state::<AppletsHostState>()
                    .and_then(|s| s.chat_of.lock().ok().and_then(|m| m.get(&id).cloned()))
                    .unwrap_or_default();
                let buyer = crate::key_store::load_keypair()
                    .ok()
                    .flatten()
                    .map(|k| k.public_key);
                let paid = is_paid_with_buyer(&base, &id, &version, buyer.as_deref());
                // Базу задаёт тот, кто отдал документ: сервер на петле —
                // `/{token}/`, протокол — корень.
                let base = request
                    .headers()
                    .get("x-vault-base")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("/")
                    .to_string();
                // Origin приложения: по нему рантайм отличает сообщение от
                // своего хоста от сообщения любой встроившей апплет страницы.
                let host_origin = if cfg!(mobile) {
                    "http://tauri.localhost"
                } else {
                    "tauri://localhost"
                };
                let ctx = serde_json::json!({
                    "appletId": id,
                    "version": version,
                    "chatId": chat_id,
                    "paid": paid,
                    "base": base,
                    "hostOrigin": host_origin,
                    // Язык интерфейса приложения: по нему апплет выбирает свою
                    // локализацию сам. Платформа текст апплета не переводит.
                    "locale": ui_locale_of(app),
                });
                data = inject_head(&data, &ctx);
            }
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", mime)
                .header("content-security-policy", APPLET_CSP)
                .header("x-content-type-options", "nosniff")
                // Разрешаем только своему origin (для fetch к мосту).
                .header("access-control-allow-origin", format!("applet://{id}"))
                .body(Cow::Owned(data))
                .unwrap_or_else(|_| plain(StatusCode::INTERNAL_SERVER_ERROR, "не собрать ответ"))
        }
        None => {
            let _ = uri;
            plain(StatusCode::NOT_FOUND, "файл не найден")
        }
    }
}

/// Последняя установленная версия апплета (по числовому сравнению частей).
pub(crate) fn latest_version(base: &std::path::Path, id: &str) -> Option<String> {
    let dir = base.join(id);
    let mut versions: Vec<String> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|v| applets::validate_version(v).is_ok())
        .collect();
    versions.sort_by_key(|v| {
        let mut parts = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
        (
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
        )
    });
    versions.pop()
}

#[derive(Serialize)]
pub struct InstalledApplet {
    pub id: String,
    pub name: String,
    pub version: String,
    pub entry: String,
}

/// Список установленных апплетов (последняя версия каждого).
#[tauri::command]
pub fn applets_list(app: AppHandle) -> Result<Vec<InstalledApplet>, String> {
    let locale = ui_locale_of(&app);
    let base = root()?;
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(&base) else {
        return Ok(out);
    };
    for e in entries.flatten() {
        let id = match e.file_name().into_string() {
            Ok(s) => s,
            Err(_) => continue,
        };
        if applets::validate_id(&id).is_err() {
            continue;
        }
        let Some(version) = latest_version(&base, &id) else {
            continue;
        };
        let dir = applets::applet_dir(&base, &id, &version);
        let Ok(raw) = std::fs::read(dir.join("manifest.json")) else {
            continue;
        };
        let Ok(m) = serde_json::from_slice::<applets::Manifest>(&raw) else {
            continue;
        };
        out.push(InstalledApplet {
            id,
            name: localized_name(&m, &locale),
            version,
            entry: m.entry,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Устанавливает апплет из ZIP, переданного как base64 (файл приходит вложением чата).
#[tauri::command]
pub fn applets_install(
    data_b64: String,
    expected_sha256: Option<String>,
    expected_size: Option<u64>,
    expected_price: Option<u64>,
) -> Result<serde_json::Value, String> {
    // `expected_price` — цена, которую обещал каталог (M3.5). Сверяется с
    // манифестом ДО распаковки: каталог и пакет должны говорить одно и то же,
    // иначе человек увидит одну цену, а заплатит другую.
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_b64.as_bytes())
        .map_err(|e| format!("не декодируется base64: {e}"))?;

    // Сверка с ожидаемым отпечатком: при установке из каталога доверять
    // «внутренней согласованности» пакета нельзя — подменить нужно ровно тот
    // архив, который каталог обещал.
    if let Some(expected) = expected_sha256.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let actual = applets::sha256_hex(&bytes);
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(format!(
                "applet.invalid_package|отпечаток архива не совпадает с каталогом: ожидался {expected}, получен {actual}"
            ));
        }
    }
    if let Some(expected) = expected_size.filter(|s| *s > 0) {
        if bytes.len() as u64 != expected {
            return Err(format!(
                "applet.invalid_package|размер архива не совпадает с каталогом: ожидался {expected}, получен {}",
                bytes.len()
            ));
        }
    }

    // Цену сверяем до распаковки: пакет, расходящийся с каталогом в цене,
    // не должен осесть на диске.
    if let Some(expected) = expected_price {
        let pkg = applets::read_package(&bytes)?;
        if pkg.manifest.price != expected {
            return Err(format!(
                "applet.invalid_package|цена в пакете ({}) не совпадает с каталогом ({expected})",
                pkg.manifest.price
            ));
        }
    }

    let base = root()?;
    let manifest = applets::install(&bytes, &base)?;
    // Удалённые пакеты не должны оставлять за собой выдачи: переиспользованный
    // id иначе получил бы чужие права без вопроса.
    let _ = crate::applet_grants::prune_to_installed();
    serde_json::to_value(manifest).map_err(|e| e.to_string())
}

/// Собирает ZIP из установленного апплета (для отправки в чат).
///
/// Нужен, потому что после установки от исходного файла остаётся только
/// распакованный каталог: без этой команды «Отправить в чат» работало бы лишь
/// сразу после выбора файла, а после перезапуска — нет.
#[tauri::command]
pub fn applets_export_zip(id: String, version: String) -> Result<String, String> {
    use base64::Engine as _;
    applets::validate_id(&id)?;
    applets::validate_version(&version)?;
    let base = root()?;
    let dir = applets::applet_dir(&base, &id, &version);
    if !dir.is_dir() {
        return Err(format!("applet.not_installed|апплет {id} {version} не установлен"));
    }
    let bytes = applets::pack_dir(&dir)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// Метаданные пакета из ZIP: id, name, version, entry, sha256, size.
///
/// Нужны, чтобы отправить апплет в чат конвертом `miniapp` (M3.2): отпечаток и
/// размер считает Rust, а не JS — иначе отправитель мог бы заявить одно, а
/// положить в архив другое.
#[tauri::command]
pub fn applets_meta_of_zip(data_b64: String) -> Result<serde_json::Value, String> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_b64.as_bytes())
        .map_err(|e| format!("не декодируется base64: {e}"))?;
    let pkg = applets::read_package(&bytes)?;
    Ok(serde_json::json!({
        "id": pkg.manifest.id,
        "name": pkg.manifest.name,
        "version": pkg.manifest.version,
        "entry": pkg.manifest.entry,
        "sha256": applets::sha256_hex(&bytes),
        "size": bytes.len(),
    }))
}

/// Открывает апплет в отдельном окне `applet-<id>` (без прав Tauri).
#[tauri::command]
pub async fn applet_open(
    app: AppHandle,
    id: String,
    chat_id: String,
    state: tauri::State<'_, AppletsHostState>,
) -> Result<(), String> {
    if let Ok(mut m) = state.chat_of.lock() {
        m.insert(id.clone(), chat_id.clone());
    }
    open_window(&app, &id, &chat_id)
}

/// Оплачен ли запуск этого апплета.
///
/// Бесплатный апплет оплачен всегда. Платный — только если на ключ покупателя
/// есть квитанция, покрывающая этот major. Ошибки чтения трактуем как «не
/// оплачено»: при сомнении демо, а не полный доступ.
pub(crate) fn is_paid_with_buyer(
    base: &std::path::Path,
    id: &str,
    version: &str,
    buyer_pubkey: Option<&str>,
) -> bool {
    let Ok(version_dir) = manifest_price(base, id, version) else {
        return false;
    };
    if version_dir == 0 {
        return true;
    }
    let Some(buyer) = buyer_pubkey.filter(|b| !b.is_empty()) else {
        return false;
    };
    crate::applet_receipts_store::has_purchase_at(base, id, version, buyer)
}

/// Файл входа апплета из манифеста установленной версии.
fn entry_of(base: &std::path::Path, id: &str, version: &str) -> Result<String, String> {
    let dir = applets::applet_dir(base, id, version);
    let raw = std::fs::read(dir.join("manifest.json"))
        .map_err(|e| format!("не прочитать манифест «{id}»: {e}"))?;
    let manifest: applets::Manifest =
        serde_json::from_slice(&raw).map_err(|e| format!("манифест «{id}» не разбирается: {e}"))?;
    if manifest.entry.trim().is_empty() {
        return Err(format!("applet.invalid_package|манифест «{id}»: пустой entry"));
    }
    Ok(manifest.entry)
}

/// Цена из манифеста установленной версии (копейки). `0` — бесплатно.
fn manifest_price(base: &std::path::Path, id: &str, version: &str) -> Result<u64, String> {
    let dir = applets::applet_dir(base, id, version);
    let raw = std::fs::read(dir.join("manifest.json"))
        .map_err(|e| format!("не прочитать манифест «{id}»: {e}"))?;
    let manifest: applets::Manifest =
        serde_json::from_slice(&raw).map_err(|e| format!("манифест «{id}» не разбирается: {e}"))?;
    Ok(manifest.price)
}

/// Имя окна апплета.
///
/// Tauri разрешает в label только alphanumeric, `-`, `/`, `:` и `_`, а валидный
/// id апплета — обратный домен с точкой (`vault.polls`). Поэтому точку кодируем
/// в `_`: в id подчёркивание запрещено, значит соответствие однозначное и
/// коллизий между `vault.polls` и `vault-polls` не возникает.
pub fn window_label(id: &str) -> String {
    format!("applet-{}", id.replace('.', "_"))
}

/// Открывает окно апплета. Вынесено из команды, чтобы тот же путь могли звать
/// отладочные смоуки (по образцу `key_escrow_smoke`/`body_decode_smoke`).
pub fn open_window(app: &AppHandle, id: &str, chat_id: &str) -> Result<(), String> {
    let id = id.to_string();
    let chat_id = chat_id.to_string();
    applets::validate_id(&id)?;

    // ---- мобильный путь: свой origin на петле, апплет в iframe ----
    // Второй WebView на Android голодит IPC главного окна (t_85b4bfa2), а
    // навигация главного WebView отдаёт апплету IPC приложения — песочница
    // пробита. Поэтому апплет живёт на 127.0.0.1 со своим портом и токеном.
    #[cfg(mobile)]
    {
        if let Some(st) = app.try_state::<AppletsHostState>() {
            if let Ok(mut m) = st.chat_of.lock() {
                m.insert(id.clone(), chat_id.clone());
            }
        }
        let base = root()?;
        let version =
            latest_version(&base, &id).ok_or_else(|| format!("апплет «{id}» не установлен"))?;
        let entry = entry_of(&base, &id, &version)?;
        let server = crate::applet_server::start(app, &id)?;
        let url = server.url(&entry);
        // Старый сервер этого же апплета (повторное открытие) гасим: иначе
        // копились бы живые порты с прежними токенами.
        if let Some(st) = app.try_state::<AppletsHostState>() {
            if let Ok(mut servers) = st.servers.lock() {
                if let Some(old) = servers.insert(id.clone(), server) {
                    old.stop();
                }
            }
        }
        let buyer = crate::key_store::load_keypair()
            .ok()
            .flatten()
            .map(|k| k.public_key);
        let paid = is_paid_with_buyer(&base, &id, &version, buyer.as_deref());
        if let Some(st) = app.try_state::<AppletsHostState>() {
            if let Ok(mut demo) = st.demo.lock() {
                if paid {
                    demo.remove(&id);
                } else {
                    demo.insert(id.clone());
                }
            }
        }
        let payload = serde_json::json!({
            "id": id,
            "url": url,
            "version": version,
            "paid": paid,
            "chatId": chat_id,
        });
        let _ = tauri::Emitter::emit_to(app, "main", "applet-open", payload);
        return Ok(());
    }

    #[allow(unreachable_code)]
    // Привязка к чату живёт здесь, а не в команде: иначе путь «открыть окно
    // напрямую» (смоуки, будущие сценарии) даёт мост, который отвечает 409.
    if let Some(st) = app.try_state::<AppletsHostState>() {
        if let Ok(mut m) = st.chat_of.lock() {
            m.insert(id.clone(), chat_id.clone());
        }
    }
    let base = root()?;
    let version = latest_version(&base, &id).ok_or_else(|| "апплет не установлен".to_string())?;
    let dir = applets::applet_dir(&base, &id, &version);
    let raw = std::fs::read(dir.join("manifest.json")).map_err(|e| e.to_string())?;
    let manifest: applets::Manifest = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;

    let label = window_label(&id);
    if let Some(existing) = app.get_webview_window(&label) {
        existing.set_focus().ok();
        return Ok(());
    }

    let url = tauri::Url::parse(&format!("applet://{id}/{}", manifest.entry))
        .map_err(|e| format!("не собрать URL апплета: {e}"))?;

    // Платный апплет без квитанции открывается в демо: интерфейс виден,
    // мост закрыт. Ключ покупателя берём из хранилища ключей устройства —
    // спрашивать его у фронтенда нельзя, это решение о правах.
    let buyer = crate::key_store::load_keypair()
        .ok()
        .flatten()
        .map(|k| k.public_key);
    let paid = is_paid_with_buyer(&base, &id, &version, buyer.as_deref());
    if let Some(st) = app.try_state::<AppletsHostState>() {
        if let Ok(mut demo) = st.demo.lock() {
            if paid {
                demo.remove(&id);
            } else {
                demo.insert(id.clone());
            }
        }
    }

    // Контекст — только то, что апплету действительно нужно знать.
    let ctx = serde_json::json!({
        "appletId": id,
        "version": version,
        "chatId": chat_id,
        "paid": paid,
    });
    let init = format!(
        r#"
// Апплет не должен иметь IPC: убираем мост Tauri из его окна. Пустой capability
// закрывает плагины и core, но СВОИ команды приложения Tauri 2 по умолчанию не
// гейтит — поэтому мост убираем ещё и здесь. CSP `connect-src 'self'` не даёт
// ходить на ipc://, но window.ipc.postMessage — обычный DOM-объект, его гасим
// отдельно. Это не «защита от дурака», а фактическое закрытие канала.
(function () {{
  // Наши init-скрипты выполняются ДО инъекции моста Tauri, поэтому `delete`
  // бесполезен: мост создаётся после нас. Ставим ловушки-свойства: чтение даёт
  // undefined, запись проглатывается, переопределить нельзя (configurable:
  // false). Апплету IPC не нужен вовсе — весь его канал идёт через applet://.
  function shade(name) {{
    try {{
      Object.defineProperty(window, name, {{
        configurable: false,
        enumerable: false,
        get: function () {{ return undefined; }},
        set: function () {{ /* мост не появится */ }}
      }});
    }} catch (e) {{}}
  }}
  shade('__TAURI_INTERNALS__');
  shade('__TAURI__');
  shade('ipc');
  shade('webkit');
}})();
window.vaultContext = {ctx};
// Демо-режим: апплет видит флаг и может честно показать ограничение сам.
window.vaultPaid = !!({ctx}).paid;
window.__vaultQueue = [];
window.__vaultDeliver = function (m) {{
  window.__vaultQueue.push(m);
  if (typeof window.onVaultMessage === 'function') {{
    try {{ window.onVaultMessage(m); }} catch (e) {{}}
  }}
}};
// Адрес моста строится ОТ ТЕКУЩЕГО origin, а не из жёсткой схемы: на десктопе
// origin апплета — applet://<id>, на Android Tauri отдаёт кастомные протоколы
// как http://applet.<id>. Жёсткий 'applet://' + location.host на Android даёт
// неизвестную схему, fetch падает («Failed to fetch») и мост мёртв.
window.vaultSend = function (payload) {{
  // Полезная нагрузка идёт в query (base64url от UTF-8 JSON), а не в теле:
  // на Android кастомный протокол не доносит тело POST. Тело оставлено как
  // запасной путь для старых сборок хоста.
  const bytes = new TextEncoder().encode(JSON.stringify(payload));
  let bin = '';
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  const b64 = btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  return fetch(new URL('/__vault/send?p=' + b64, location.origin).href, {{ method: 'POST' }});
}};
"#,
        ctx = ctx
    );

    WebviewWindowBuilder::new(app, &label, WebviewUrl::CustomProtocol(url))
        .title(manifest.name.clone())
        .inner_size(480.0, 640.0)
        .min_inner_size(320.0, 400.0)
        .initialization_script(&init)
        .build()
        .map_err(|e| format!("не открыть окно апплета: {e}"))?;
    Ok(())
}

/// Оплачен ли запуск апплета: нужен панели, чтобы показать демо до открытия.
#[tauri::command]
pub fn applet_is_paid(id: String) -> Result<bool, String> {
    let base = root()?;
    let version = latest_version(&base, &id).ok_or_else(|| format!("апплет «{id}» не установлен"))?;
    let buyer = crate::key_store::load_keypair()
        .ok()
        .flatten()
        .map(|k| k.public_key);
    Ok(is_paid_with_buyer(&base, &id, &version, buyer.as_deref()))
}

/// Доставляет данные из чата в открытый апплет.
#[tauri::command]
pub fn applet_deliver(
    app: AppHandle,
    id: String,
    payload: serde_json::Value,
) -> Result<(), String> {
    applets::validate_id(&id)?;

    // На мобильном окна нет: апплет в iframe, данные ему передаёт фронтенд.
    #[cfg(mobile)]
    {
        let payload = serde_json::json!({ "id": id, "payload": payload });
        let _ = tauri::Emitter::emit_to(&app, "main", "applet-deliver", payload);
        return Ok(());
    }

    #[cfg(desktop)]
    {
        let label = window_label(&id);
        let win = app
            .get_webview_window(&label)
            .ok_or_else(|| "окно апплета не открыто".to_string())?;
        let json = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
        let script = format!("window.__vaultDeliver({json});");
        win.eval(&script)
            .map_err(|e| format!("не доставить данные: {e}"))?;
    }
    #[allow(unreachable_code)]
    Ok(())
}

/// Язык интерфейса приложения. Закрытый список: значение подставляется в HTML
/// контекста апплета и в выбор имени, произвольную строку туда пускать нельзя.
#[tauri::command]
pub fn set_ui_locale(locale: String, state: tauri::State<'_, AppletsHostState>) -> Result<(), String> {
    let lang = locale.trim().to_ascii_lowercase();
    if !applets::is_known_locale(&lang) {
        return Err(format!("applet.bad_locale|неизвестная локаль «{locale}»"));
    }
    if let Ok(mut current) = state.ui_locale.lock() {
        *current = lang;
    }
    Ok(())
}

/// Язык интерфейса из состояния (по умолчанию `en` — как и в приложении).
/// Язык интерфейса для команд, которым нужно выбрать локализованный текст.
pub fn current_ui_locale<R: tauri::Runtime>(app: &AppHandle<R>) -> String {
    ui_locale_of(app)
}

fn ui_locale_of<R: tauri::Runtime>(app: &AppHandle<R>) -> String {
    app.try_state::<AppletsHostState>()
        .and_then(|s| s.ui_locale.lock().ok().map(|l| l.clone()))
        .filter(|l| applets::is_known_locale(l))
        .unwrap_or_else(|| "en".to_string())
}

/// Имя апплета на языке интерфейса; `name` — запасной вариант.
fn localized_name(m: &applets::Manifest, locale: &str) -> String {
    m.names
        .get(locale)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| m.name.clone())
}

/// Удаляет установленный апплет: все его версии, выдачи прав и подсказку моста.
///
/// Квитанции НЕ удаляются: покупка принадлежит человеку, а не установленной
/// версии — переустановка оплаченного major не должна требовать новой оплаты.
///
/// Почему отдельная проверка пути, если `validate_id` уже запрещает слэши: id
/// приходит из интерфейса, и цена ошибки здесь — `remove_dir_all` по чужому
/// каталогу. Поэтому каталог обязан существовать, лежать внутри корня апплетов
/// и не совпадать с самим корнем.
#[tauri::command]
pub fn applets_uninstall(
    id: String,
    state: tauri::State<'_, AppletsHostState>,
) -> Result<(), String> {
    applets::validate_id(&id)?;
    let base = root()?;
    let dir = base.join(&id);
    if !dir.is_dir() {
        return Err(format!("applet.not_installed|апплет «{id}» не установлен"));
    }
    let canon_root = base
        .canonicalize()
        .map_err(|e| format!("не определить каталог апплетов: {e}"))?;
    let canon = dir
        .canonicalize()
        .map_err(|e| format!("не определить каталог апплета «{id}»: {e}"))?;
    if canon == canon_root || !canon.starts_with(&canon_root) {
        return Err(format!("applet.not_installed|путь апплета «{id}» вне каталога апплетов"));
    }

    // Сначала гасим сервер и привязку (иначе удалённый апплет продолжит
    // отвечать по живой ссылке), затем снимаем права, затем удаляем файлы.
    #[cfg(mobile)]
    {
        if let Ok(mut servers) = state.servers.lock() {
            if let Some(server) = servers.remove(&id) {
                server.stop();
            }
        }
    }
    if let Ok(mut chat_of) = state.chat_of.lock() {
        chat_of.remove(&id);
    }
    crate::applet_grants::applet_permissions_revoke(id.clone())?;
    std::fs::remove_dir_all(&canon).map_err(|e| format!("не удалить апплет «{id}»: {e}"))?;
    Ok(())
}

/// Закрывает окно апплета и снимает привязку к чату.
#[tauri::command]
pub fn applet_close(
    app: AppHandle,
    id: String,
    state: tauri::State<'_, AppletsHostState>,
) -> Result<(), String> {
    // Мобильный путь: сервер живёт ровно столько же, сколько апплет. Порт и
    // токен после закрытия бесполезны — и не должны оставаться слушающими.
    #[cfg(mobile)]
    {
        if let Ok(mut servers) = state.servers.lock() {
            if let Some(server) = servers.remove(&id) {
                server.stop();
            }
        }
    }
    #[cfg(desktop)]
    let _ = &app;
    let label = window_label(&id);
    if let Some(win) = app.get_webview_window(&label) {
        win.close().ok();
    }
    if let Ok(mut m) = state.chat_of.lock() {
        m.remove(&id);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Собирает ZIP в памяти — тот же формат, что упаковывает scripts/pack-applet.sh.
    fn make_zip(files: &[(&str, &str)]) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default();
            for (name, body) in files {
                w.start_file(*name, opts).unwrap();
                w.write_all(body.as_bytes()).unwrap();
            }
            w.finish().unwrap();
        }
        buf
    }

    /// Протокол целиком, без GUI: отдача файла с CSP, отказ на обход пути,
    /// отказ мосту без привязки к чату. Это ровно тот код, который работает
    /// в приложении; в тесте он крутится на mock-приложении Tauri.
    #[test]
    fn protocol_serves_files_and_rejects_escape() {
        use tauri::Manager;

        let tmp = std::env::temp_dir().join(format!("applets-host-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        // Тестовый шов: не трогаем настоящий ~/.vault/applets.
        // Замок держим ВЕСЬ тест, а не только на запись переменной: иначе
        // параллельный тест успевает перевести редирект на свой каталог, и
        // оба видят чужие файлы (правило test-isolation-gate).
        let _env = crate::env_test_guard();
        crate::set_env_safe("VAULT_APPLETS_ROOT", &tmp);

        let zip = make_zip(&[
            (
                "manifest.json",
                r#"{"id":"vault.polls","name":"Голосовалка","version":"1.0.0","entry":"index.html"}"#,
            ),
            ("index.html", "<!doctype html><html><head><title>t</title></head><body>ok</body></html>"),
        ]);
        applets::install(&zip, &tmp).expect("пакет должен установиться");

        let app = tauri::test::mock_app();
        app.manage(AppletsHostState::default());

        // 1. Файл отдаётся, CSP вставлена, тип правильный.
        let req = Request::builder()
            .uri("applet://vault.polls/index.html")
            .body(Vec::new())
            .unwrap();
        let resp = handle_uri(app.handle(), req);
        assert_eq!(resp.status(), StatusCode::OK, "файл должен отдаваться");
        let ctype = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        assert!(ctype.starts_with("text/html"), "content-type: {ctype}");
        let body = String::from_utf8_lossy(resp.body()).to_string();
        assert!(
            body.contains("Content-Security-Policy"),
            "в HTML должна быть вставлена CSP"
        );
        assert!(body.contains("connect-src 'self'"), "CSP должна запирать сеть");

        // 2. Обход каталога — отказ.
        let req = Request::builder()
            .uri("applet://vault.polls/../../../etc/passwd")
            .body(Vec::new())
            .unwrap();
        let resp = handle_uri(app.handle(), req);
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "обход пути должен быть отклонён");

        // 3. Мост без привязки к чату — отказ, а не «тихо приняли».
        let req = Request::builder()
            .method("POST")
            .uri("applet://vault.polls/__vault/send")
            .body(br#"{"type":"x"}"#.to_vec())
            .unwrap();
        let resp = handle_uri(app.handle(), req);
        assert_eq!(
            resp.status(),
            StatusCode::CONFLICT,
            "мост без chat_id должен отвечать 409"
        );

        // 4. Несуществующий апплет — 404.
        let req = Request::builder()
            .uri("applet://vault.nothere/index.html")
            .body(Vec::new())
            .unwrap();
        let resp = handle_uri(app.handle(), req);
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);

        crate::clear_env_safe("VAULT_APPLETS_ROOT");
        drop(_env);
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// Мост — выданное право, а не свойство песочницы.
    ///
    /// Без `chat.send` апплет не должен писать в чат: 403 и маркер-подсказка
    /// для интерфейса. После выдачи права тот же запрос проходит (204).
    #[test]
    fn bridge_requires_chat_send_permission() {
        use tauri::Manager;

        let tmp = std::env::temp_dir().join(format!("applets-bridge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let _env = crate::env_test_guard();
        crate::set_env_safe("VAULT_APPLETS_ROOT", &tmp);

        let zip = make_zip(&[
            (
                "manifest.json",
                r#"{"id":"vault.probe","name":"Проба","version":"1.0.0","entry":"index.html","permissions":["chat.send"]}"#,
            ),
            ("index.html", "<!doctype html><html><body>ok</body></html>"),
        ]);
        applets::install(&zip, &tmp).expect("пакет должен установиться");

        let app = tauri::test::mock_app();
        app.manage(AppletsHostState::default());
        {
            let state = app.state::<AppletsHostState>();
            state
                .chat_of
                .lock()
                .unwrap()
                .insert("vault.probe".to_string(), "chat-1".to_string());
        }

        let post = || {
            let req = Request::builder()
                .method("POST")
                .uri("applet://vault.probe/__vault/send")
                .body(br#"{"type":"x"}"#.to_vec())
                .unwrap();
            handle_uri(app.handle(), req)
        };

        // Без права — отказ и подсказка интерфейсу.
        assert_eq!(post().status(), StatusCode::FORBIDDEN, "без права мост должен отказывать");
        assert!(
            tmp.join("vault.probe.bridge-denied").exists(),
            "отказ должен оставлять подсказку для интерфейса"
        );

        // Выдали право — тот же запрос проходит.
        std::fs::write(
            tmp.join("permissions.json"),
            r#"{"version":1,"applets":{"vault.probe":["chat.send"]}}"#,
        )
        .unwrap();
        assert_eq!(post().status(), StatusCode::NO_CONTENT, "с выданным правом мост работает");

        // Мобильный транспорт: полезная нагрузка в query, тело пустое — именно
        // так приходит запрос на Android (тело POST не доносится).
        {
            use base64::Engine as _;
            let p = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(br#"{"type":"x"}"#);
            let req = Request::builder()
                .method("POST")
                .uri(format!("applet://vault.probe/__vault/send?p={p}"))
                .body(Vec::new())
                .unwrap();
            assert_eq!(
                handle_uri(app.handle(), req).status(),
                StatusCode::NO_CONTENT,
                "нагрузка из query должна приниматься при пустом теле"
            );
        }

        // Ни query, ни тела — по-прежнему отказ, а не «пустое сообщение в чат».
        let empty = Request::builder()
            .method("POST")
            .uri("applet://vault.probe/__vault/send")
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            handle_uri(app.handle(), empty).status(),
            StatusCode::BAD_REQUEST,
            "без нагрузки мост не должен ничего отправлять"
        );

        // Android-форма адреса разбирается отдельной функцией: на десктопе
        // cfg!(mobile) == false, поэтому проверяем оба режима явно, а не через
        // handle_uri (иначе тест доказывал бы не то, что работает на телефоне).
        assert_eq!(applet_id_from_host("applet.vault.probe", true), "vault.probe");
        assert_eq!(applet_id_from_host("vault.probe", true), "vault.probe");
        assert_eq!(applet_id_from_host("applet.", true), "applet.");
        assert_eq!(
            applet_id_from_host("applet.vault.probe", false),
            "applet.vault.probe",
            "на десктопе префикс не снимается: applet.polls — законный id"
        );

        // Хост, которого нет среди привязанных апплетов, не получает доступа:
        // формат id у «evil.example» законный (обратный домен), но привязки к
        // чату нет — 409, а не запись в чат.
        let alien = Request::builder()
            .method("POST")
            .uri("http://applet.evil.example/__vault/send")
            .body(br#"{"type":"x"}"#.to_vec())
            .unwrap();
        assert_eq!(
            handle_uri(app.handle(), alien).status(),
            StatusCode::CONFLICT,
            "неизвестный апплет не должен писать в чат"
        );

        crate::clear_env_safe("VAULT_APPLETS_ROOT");
        drop(_env);
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// Цена в каталоге и в пакете должна совпадать: иначе человек видит одну
    /// цену, а платит другую. Сверка идёт ДО установки — расходящийся пакет не
    /// должен осесть на диске.
    #[test]
    fn install_rejects_price_mismatch() {
        use base64::Engine as _;

        let tmp = std::env::temp_dir().join(format!("applets-price-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let _env = crate::env_test_guard();
        crate::set_env_safe("VAULT_APPLETS_ROOT", &tmp);

        let zip = make_zip(&[
            (
                "manifest.json",
                r#"{"id":"vault.paid","name":"Платный","version":"1.0.0","entry":"index.html","price":19900}"#,
            ),
            ("index.html", "<!doctype html><html><body>ok</body></html>"),
        ]);
        let b64 = base64::engine::general_purpose::STANDARD.encode(&zip);

        let err = applets_install(b64.clone(), None, None, Some(0)).unwrap_err();
        assert!(err.contains("не совпадает с каталогом"), "{err}");
        assert!(
            !tmp.join("vault.paid").exists(),
            "пакет с расходящейся ценой не должен установиться"
        );

        // Совпадающая цена — установка проходит.
        applets_install(b64, None, None, Some(19900)).expect("совпадающая цена должна приниматься");

        crate::clear_env_safe("VAULT_APPLETS_ROOT");
        drop(_env);
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// Демо-режим: платный апплет без квитанции не должен писать в чат.
    /// Бесплатный — должен, как и раньше.
    #[test]
    fn bridge_is_closed_in_demo_mode() {
        use tauri::Manager;

        let tmp = std::env::temp_dir().join(format!("applets-demo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let _env = crate::env_test_guard();
        crate::set_env_safe("VAULT_APPLETS_ROOT", &tmp);

        let free = make_zip(&[
            (
                "manifest.json",
                r#"{"id":"vault.free","name":"Бесплатный","version":"1.0.0","entry":"index.html","permissions":["chat.send"]}"#,
            ),
            ("index.html", "<!doctype html><html><body>ok</body></html>"),
        ]);
        applets::install(&free, &tmp).unwrap();
        let paid_zip = make_zip(&[
            (
                "manifest.json",
                r#"{"id":"vault.paid","name":"Платный","version":"1.0.0","entry":"index.html","permissions":["chat.send"],"price":19900}"#,
            ),
            ("index.html", "<!doctype html><html><body>ok</body></html>"),
        ]);
        applets::install(&paid_zip, &tmp).unwrap();

        // Предикат оплаты: цена из манифеста, а не из головы вызывающего.
        assert!(
            is_paid_with_buyer(&tmp, "vault.free", "1.0.0", None),
            "бесплатный апплет оплачен всегда"
        );
        assert!(
            !is_paid_with_buyer(&tmp, "vault.paid", "1.0.0", Some(&"a".repeat(64))),
            "без квитанции платный апплет не оплачен"
        );
        assert!(
            !is_paid_with_buyer(&tmp, "vault.paid", "1.0.0", None),
            "без ключа покупателя покупку проверить нечем"
        );

        let app = tauri::test::mock_app();
        app.manage(AppletsHostState::default());
        {
            let state = app.state::<AppletsHostState>();
            let mut chats = state.chat_of.lock().unwrap();
            chats.insert("vault.paid".to_string(), "chat-1".to_string());
            chats.insert("vault.free".to_string(), "chat-1".to_string());
            // Право выдано обоим — значит отказ ниже вызван именно демо-режимом.
            drop(chats);
            state.demo.lock().unwrap().insert("vault.paid".to_string());
        }
        std::fs::write(
            tmp.join("permissions.json"),
            r#"{"version":1,"applets":{"vault.paid":["chat.send"],"vault.free":["chat.send"]}}"#,
        )
        .unwrap();

        let send = |id: &str| {
            let req = Request::builder()
                .method("POST")
                .uri(format!("applet://{id}/__vault/send"))
                .body(br#"{"type":"x"}"#.to_vec())
                .unwrap();
            handle_uri(app.handle(), req)
        };

        let resp = send("vault.paid");
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "демо не пишет в чат");
        let body = String::from_utf8_lossy(resp.body()).to_string();
        assert!(body.contains("не оплачен"), "отказ должен объяснять причину: {body}");
        assert_eq!(send("vault.free").status(), StatusCode::NO_CONTENT, "бесплатный работает");

        crate::clear_env_safe("VAULT_APPLETS_ROOT");
        drop(_env);
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// Сквозная проверка платного пути без реальных денег: квитанция,
    /// подписанная доверенным ключом издателя, снимает демо-режим и открывает
    /// мост. Это единственное место, где сходятся четыре разные проверки:
    /// доверие ключу, подпись квитанции, совпадение покупателя и вердикт оплаты.
    #[test]
    fn receipt_from_trusted_publisher_unlocks_bridge() {
        use base64::Engine as _;
        use ed25519_dalek::{Signer, SigningKey};
        use tauri::Manager;

        let tmp = std::env::temp_dir().join(format!("applets-paid-{}", std::process::id()));
        let trust = tmp.join("trusted_keys.json");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let _env = crate::env_test_guard();
        crate::set_env_safe("VAULT_APPLETS_ROOT", &tmp);
        crate::set_env_safe("VAULT_APPLET_TRUST_FILE", &trust);

        // Издатель каталога и покупатель — два разных ключа: квитанция
        // выписана на покупателя, подписана издателем, и подменить любого нельзя.
        let publisher = SigningKey::from_bytes(&[21u8; 32]);
        let buyer = SigningKey::from_bytes(&[22u8; 32]);
        let publisher_hex = hex::encode(publisher.verifying_key().to_bytes());
        let buyer_hex = hex::encode(buyer.verifying_key().to_bytes());
        crate::applet_trust::add(&publisher_hex, "издатель (тест)", "catalog", 1).expect("ключ издателя должен добавиться");

        let zip = make_zip(&[
            (
                "manifest.json",
                r#"{"id":"vault.paid","name":"Платный","version":"1.0.0","entry":"index.html","permissions":["chat.send"],"price":19900}"#,
            ),
            ("index.html", "<!doctype html><html><body>ok</body></html>"),
        ]);
        applets::install(&zip, &tmp).unwrap();

        // 1. До покупки апплет в демо и мост закрыт.
        assert!(
            !is_paid_with_buyer(&tmp, "vault.paid", "1.0.0", Some(&buyer_hex)),
            "без квитанции оплаты быть не может"
        );

        // 2. Квитанцию подписывает издатель — тот же, кому доверяет каталог.
        let mut receipt = vault_client::vault::applet_receipts::Receipt {
            applet_id: "vault.paid".into(),
            major: 1,
            payment_id: "pay-test-0001".into(),
            buyer_pubkey: buyer_hex.clone(),
            sig: String::new(),
        };
        let sig = publisher.sign(receipt.signing_input().as_bytes());
        receipt.sig = base64::engine::general_purpose::STANDARD.encode(sig.to_bytes());
        let json = serde_json::to_string(&receipt).unwrap();
        crate::applet_receipts_store::add_at(&tmp, "vault.paid", &json)
            .expect("квитанция доверенного издателя должна приниматься");

        // 3. После покупки демо снято, и мост работает при выданном праве.
        assert!(
            is_paid_with_buyer(&tmp, "vault.paid", "1.0.0", Some(&buyer_hex)),
            "оплаченный major должен открываться"
        );
        assert!(
            !is_paid_with_buyer(&tmp, "vault.paid", "2.0.0", Some(&buyer_hex)),
            "смена major — новая покупка"
        );
        let stranger = hex::encode(SigningKey::from_bytes(&[23u8; 32]).verifying_key().to_bytes());
        assert!(
            !is_paid_with_buyer(&tmp, "vault.paid", "1.0.0", Some(&stranger)),
            "квитанция не открывает апплет постороннему"
        );

        let app = tauri::test::mock_app();
        app.manage(AppletsHostState::default());
        {
            let state = app.state::<AppletsHostState>();
            state
                .chat_of
                .lock()
                .unwrap()
                .insert("vault.paid".to_string(), "chat-1".to_string());
        }
        // Демо-флаг ставится при открытии окна; здесь проверяем путь «уже оплачен»:
        // флага нет, право есть → мост принимает.
        std::fs::write(
            tmp.join("permissions.json"),
            r#"{"version":1,"applets":{"vault.paid":["chat.send"]}}"#,
        )
        .unwrap();
        let req = Request::builder()
            .method("POST")
            .uri("applet://vault.paid/__vault/send")
            .body(br#"{"type":"x"}"#.to_vec())
            .unwrap();
        assert_eq!(
            handle_uri(app.handle(), req).status(),
            StatusCode::NO_CONTENT,
            "оплаченный апплет с выданным правом должен писать в чат"
        );

        crate::clear_env_safe("VAULT_APPLET_TRUST_FILE");
        crate::clear_env_safe("VAULT_APPLETS_ROOT");
        drop(_env);
        std::fs::remove_dir_all(&tmp).ok();
    }

    /// Регрессия живой приёмки 05.12: окно апплета не открывалось, потому что
    /// Tauri запрещает точки в label, а id апплета — всегда домен с точкой.
    /// Тест держит инвариант: label состоит только из разрешённых символов и
    /// однозначно соответствует id.
    #[test]
    fn window_label_is_allowed_by_tauri_and_reversible() {
        let id = "vault.polls";
        let label = window_label(id);
        assert!(
            label.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '/' | ':' | '_')),
            "label содержит недопустимый символ: {label}"
        );
        assert_eq!(label, "applet-vault_polls");
        // Разные id не должны давать одинаковый label.
        assert_ne!(window_label("vault.polls"), window_label("vault-polls"));
        assert_ne!(window_label("vault.polls"), window_label("vault.polls.dev"));
    }

    #[test]
    fn name_follows_ui_locale_with_fallback() {
        // hygiene:cjk-begin — тест выбора имени по языку интерфейса: китайский — ДАННЫЕ теста
        let manifest_json = r#"{"id":"vault.probe","name":"Проба","version":"1.0.0","entry":"index.html","names":{"en":"Probe","zh":"探针"}}"#;
        // hygiene:cjk-end
        let mut m: applets::Manifest = serde_json::from_slice(manifest_json.as_bytes()).unwrap();
        assert_eq!(localized_name(&m, "en"), "Probe");
        // hygiene:cjk-begin — тест выбора имени по языку интерфейса: китайский — ДАННЫЕ теста
        assert_eq!(localized_name(&m, "zh"), "探针");
        // hygiene:cjk-end
        // Перевода нет — показываем имя из пакета, а не пустоту.
        assert_eq!(localized_name(&m, "ru"), "Проба");
        // Пустой перевод не должен «съедать» имя.
        m.names.insert("ru".into(), "   ".into());
        assert_eq!(localized_name(&m, "ru"), "Проба");
    }

    #[test]
    fn ui_locale_rejects_unknown_language() {
        let app = tauri::test::mock_app();
        app.manage(AppletsHostState::default());
        let state = app.state::<AppletsHostState>();
        assert!(set_ui_locale("ru".into(), state).is_ok());
        assert!(set_ui_locale("ZH".into(), app.state::<AppletsHostState>()).is_ok(), "регистр не важен");
        assert!(set_ui_locale("klingon".into(), app.state::<AppletsHostState>()).is_err());
        assert!(
            set_ui_locale("ru&#34; onload=&#34;x".into(), app.state::<AppletsHostState>()).is_err(),
            "в контекст апплета нельзя пропихнуть разметку"
        );
    }

    #[test]
    fn uninstall_removes_versions_grants_and_marker() {
        use tauri::Manager;
        let tmp = std::env::temp_dir().join(format!("applets-uninst-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let _env = crate::env_test_guard();
        crate::set_env_safe("VAULT_APPLETS_ROOT", &tmp);

        let zip = make_zip(&[
            (
                "manifest.json",
                r#"{"id":"vault.probe","name":"Проба","version":"1.0.0","entry":"index.html","permissions":["chat.send"]}"#,
            ),
            ("index.html", "<!doctype html><html><body>ok</body></html>"),
        ]);
        applets::install(&zip, &tmp).unwrap();
        assert!(tmp.join("vault.probe").is_dir(), "апплет должен установиться");
        std::fs::write(
            tmp.join("permissions.json"),
            r#"{"version":1,"applets":{"vault.probe":["chat.send"]}}"#,
        )
        .unwrap();
        std::fs::write(tmp.join("vault.probe.bridge-denied"), b"").unwrap();

        let app = tauri::test::mock_app();
        app.manage(AppletsHostState::default());

        applets_uninstall("vault.probe".to_string(), app.state::<AppletsHostState>())
            .expect("удаление должно пройти");

        assert!(!tmp.join("vault.probe").exists(), "каталог версий должен исчезнуть");
        assert!(
            !tmp.join("vault.probe.bridge-denied").exists(),
            "подсказка моста не должна оставаться"
        );
        let grants = std::fs::read_to_string(tmp.join("permissions.json")).unwrap();
        assert!(
            !grants.contains("vault.probe"),
            "выдачи удалённого апплета должны быть сняты: {grants}"
        );

        // Повторное удаление — понятная ошибка, а не паника и не успех.
        assert!(applets_uninstall("vault.probe".to_string(), app.state::<AppletsHostState>()).is_err());
        // Мусорный id отсекается до любых операций с файлами.
        assert!(applets_uninstall("../../etc".to_string(), app.state::<AppletsHostState>()).is_err());

        crate::clear_env_safe("VAULT_APPLETS_ROOT");
        drop(_env);
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn runtime_accepts_messages_only_from_the_app() {
        // Доставка в iframe идёт сообщением, и без проверки origin любая
        // страница, встроившая апплет, могла бы подсунуть ему данные.
        assert!(APPLET_RUNTIME_JS.contains("addEventListener('message'"));
        assert!(APPLET_RUNTIME_JS.contains("e.origin !== hostOrigin"));
        assert!(APPLET_RUNTIME_JS.contains("d.source !== 'vault'"));
    }

    #[test]
    fn runtime_script_is_served_by_route() {
        let app = tauri::test::mock_app();
        app.manage(AppletsHostState::default());
        let req = Request::builder()
            .method("GET")
            .uri("applet://vault.probe/__vault/runtime.js")
            .body(Vec::new())
            .unwrap();
        let resp = handle_uri(app.handle(), req);
        assert_eq!(resp.status(), StatusCode::OK);
        let ct = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(ct.starts_with("application/javascript"), "не тот тип: {ct}");
        let body = String::from_utf8_lossy(resp.body()).to_string();
        assert!(body.contains("window.vaultSend"), "рантайм без моста бесполезен");
        assert!(body.contains("'__vault/send?p='"), "мост должен ходить через query");
    }

    #[test]
    fn csp_meta_is_injected_into_head() {
        let html = b"<!doctype html><html><head><title>x</title></head><body>hi</body></html>";
        let ctx = serde_json::json!({"appletId": "vault.probe"});
        let out = String::from_utf8(inject_head(html, &ctx)).unwrap();
        assert!(out.contains("Content-Security-Policy"), "meta не вставлена");
        // Мета должна стоять внутри head, до </head>
        let head_end = out.find("</head>").unwrap();
        let meta_pos = out.find("Content-Security-Policy").unwrap();
        assert!(meta_pos < head_end, "meta попала вне head");
        // CSP не должна разрешать внешние хосты
        assert!(APPLET_CSP.contains("connect-src 'self'"));
        assert!(!APPLET_CSP.contains("https://"));
    }

    #[test]
    fn csp_is_prepended_when_no_head() {
        let out = String::from_utf8(inject_head(b"<p>hi</p>", &serde_json::json!({}))).unwrap();
        assert!(out.starts_with("<meta http-equiv=\"Content-Security-Policy\""));
    }
}
