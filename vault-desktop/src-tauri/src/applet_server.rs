//! Локальный HTTP-сервер одного апплета.
//!
//! Зачем он нужен. На Android кастомный протокол Tauri отдаётся только тому
//! WebView, для которого зарегистрирован, поэтому апплет нельзя показать
//! iframe'ом в главном окне. Навигация же главного WebView ломает песочницу:
//! там всегда есть IPC приложения, и проверка песочницы честно показывает
//! «invoke сработал — песочница пробита». Отдельный origin — единственный
//! способ изолировать апплет, и он же даёт то, чего у `applet://<id>` не было:
//! у каждого апплета свой порт, а значит и свой origin.
//!
//! Что здесь важно с точки зрения безопасности:
//!   * слушаем ТОЛЬКО петлю (`127.0.0.1`), наружу порт не виден;
//!   * порт выдаёт система (`:0`), он случаен и живёт столько же, сколько
//!     открытый апплет;
//!   * путь обязан начинаться с одноразового токена сессии: без него 403,
//!     чтобы чужой процесс на устройстве не прочитал файлы апплета;
//!   * никакой своей логики отдачи: запрос превращается в тот же
//!     `applets_host::handle_uri`, что и у протокола. Один код — одни проверки
//!     (выход из каталога, лимиты, мост), никакого второго «немного другого»
//!     поведения;
//!   * CSP подменяется на «встраивать может только само приложение»
//!     (`frame-ancestors` с origin главного окна), потому что встраивание —
//!     единственная причина существования сервера.
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tauri::http::Request;
use tauri::AppHandle;

use crate::applets_host;

/// Больше запроса от апплета не бывает: мост ограничен 64 КиБ, тела у файлов нет.
const MAX_REQUEST_BYTES: usize = 128 * 1024;
const CONN_TIMEOUT: Duration = Duration::from_secs(5);

/// CSP для отдачи через локальный сервер: то же, что у протокола, но встраивать
/// разрешено ровно главному окну приложения — и никому больше.
pub fn frameable_csp() -> String {
    format!(
        "{}; frame-ancestors http://tauri.localhost tauri://localhost",
        applets_host::APPLET_CSP.trim_end_matches("; frame-ancestors 'none'")
    )
}

/// Живой сервер одного апплета. Пока структура жива, порт слушается.
pub struct AppletServer {
    pub id: String,
    pub port: u16,
    pub token: String,
    stop: Arc<AtomicBool>,
}

impl AppletServer {
    /// URL файла апплета на локальном сервере (токен уже внутри пути).
    pub fn url(&self, entry: &str) -> String {
        // Именно `localhost`, а не `127.0.0.1`: политика сетевой безопасности
        // Android сопоставляет правила cleartext по ИМЕНИ хоста, IP-литералы в
        // `<domain>` не работают — с `127.0.0.1` WebView молча не грузил iframe.
        format!(
            "http://localhost:{}/{}/{}",
            self.port,
            self.token,
            entry.trim_start_matches('/')
        )
    }

    /// Останавливает сервер. Соединение к самому себе нужно, чтобы `accept`
    /// проснулся: иначе поток висит до следующего запроса и порт живёт дольше,
    /// чем апплет.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

impl Drop for AppletServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Поднимает сервер для апплета: случайный порт и одноразовый токен.
pub fn start<R: tauri::Runtime>(app: &AppHandle<R>, id: &str) -> Result<AppletServer, String> {
    use rand::RngCore;

    let listener = TcpListener::bind(("127.0.0.1", 0u16))
        .map_err(|e| format!("не занять локальный порт: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("не узнать порт: {e}"))?
        .port();
    // `localhost` в WebView может разрешиться и в ::1, и в 127.0.0.1. Слушаем
    // обе петли на одном порту, иначе часть попыток падает в «connection
    // refused» — а это выглядит как пустой iframe, а не как ошибка сети.
    let listener_v6 = TcpListener::bind(("::1", port)).ok();

    let mut raw = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut raw);
    let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();

    let stop = Arc::new(AtomicBool::new(false));
    let app_cloned = app.clone();
    let id_owned = id.to_string();
    let token_owned = token.clone();
    let stop_cloned = Arc::clone(&stop);

    // Вторая петля (::1) обслуживается своим потоком с тем же набором проверок.
    if let Some(v6) = listener_v6 {
        let app6 = app.clone();
        let id6 = id.to_string();
        let token6 = token.clone();
        let stop6 = Arc::clone(&stop);
        std::thread::Builder::new()
            .name(format!("applet-http6-{id}"))
            .spawn(move || serve(v6, app6, id6, token6, stop6))
            .map_err(|e| format!("не запустить поток сервера апплета (::1): {e}"))?;
    }

    std::thread::Builder::new()
        .name(format!("applet-http-{id}"))
        .spawn(move || serve(listener, app_cloned, id_owned, token_owned, stop_cloned))
        .map_err(|e| format!("не запустить поток сервера апплета: {e}"))?;

    Ok(AppletServer {
        id: id.to_string(),
        port,
        token,
        stop,
    })
}

fn serve<R: tauri::Runtime>(
    listener: TcpListener,
    app: AppHandle<R>,
    id: String,
    token: String,
    stop: Arc<AtomicBool>,
) {
    for conn in listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let Ok(stream) = conn else { continue };
        // Соединение обслуживается целиком здесь же: апплет делает один запрос
        // за раз, а параллельность дала бы гонки в чтении состояния.
        let _ = handle_conn(stream, &app, &id, &token);
    }
}

fn handle_conn<R: tauri::Runtime>(
    mut stream: TcpStream,
    app: &AppHandle<R>,
    id: &str,
    token: &str,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(CONN_TIMEOUT))?;
    stream.set_write_timeout(Some(CONN_TIMEOUT))?;

    let (head, body) = match read_request(&mut stream) {
        Ok(v) => v,
        Err(_) => return respond(&mut stream, 400, "application/json", b"{\"error\":\"bad request\"}", false),
    };
    let Some((method, target)) = parse_request_line(&head) else {
        return respond(&mut stream, 400, "text/plain; charset=utf-8", "плохая строка запроса".as_bytes(), false);
    };

    // Токен — первая часть пути. Без него не отдаём ничего: иначе файлы
    // апплета прочитает любой процесс на устройстве.
    let prefix = format!("/{token}/");
    let Some(rest) = target.strip_prefix(&prefix) else {
        return respond(&mut stream, 403, "text/plain; charset=utf-8", "нет доступа".as_bytes(), false);
    };
    let rest = if rest.is_empty() { "index.html" } else { rest };

    // Дальше — тот же обработчик, что и у протокола: одна реализация проверок.
    let uri = format!("applet://{id}/{rest}");
    let req = match Request::builder()
        .method(method.as_str())
        .uri(uri)
        // База для относительных путей в документе: `/{token}/`. Без неё
        // абсолютный `/__vault/runtime.js` идёт мимо токена и получает 403.
        .header("x-vault-base", format!("/{token}/"))
        .body(body)
    {
        Ok(r) => r,
        Err(_) => {
            return respond(&mut stream, 400, "text/plain; charset=utf-8", "плохой запрос".as_bytes(), false)
        }
    };
    let resp = applets_host::handle_uri(app, req);
    let status = resp.status().as_u16();
    let mime = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let is_html = mime.starts_with("text/html");
    let bytes = resp.body().to_vec();
    respond(&mut stream, status, &mime, &bytes, is_html)
}

/// Отправляет ответ. CSP подменяется только для HTML: это единственное, что
/// сервер меняет по сравнению с протоколом, — разрешает встраивание приложению.
fn respond(
    stream: &mut TcpStream,
    status: u16,
    mime: &str,
    body: &[u8],
    is_html: bool,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        _ => "OK",
    };
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n\
X-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    if is_html {
        head.push_str(&format!("Content-Security-Policy: {}\r\n", frameable_csp()));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

/// Читает запрос: заголовки и тело ровно по `Content-Length`.
fn read_request(stream: &mut TcpStream) -> Result<(String, Vec<u8>), String> {
    let mut buf = Vec::with_capacity(8192);
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("соединение закрыто до конца заголовков".into());
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_REQUEST_BYTES {
            return Err("запрос больше лимита".into());
        }
        if let Some(pos) = find_header_end(&buf) {
            header_end = pos;
            break;
        }
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let want = content_length(&head);
    let mut body = buf[header_end + 4..].to_vec();
    while body.len() < want {
        let n = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
        if body.len() > MAX_REQUEST_BYTES {
            return Err("тело больше лимита".into());
        }
    }
    body.truncate(want);
    Ok((head, body))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn content_length(head: &str) -> usize {
    for line in head.lines() {
        let Some((name, value)) = line.split_once(':') else { continue };
        if name.eq_ignore_ascii_case("content-length") {
            return value.trim().parse().unwrap_or(0);
        }
    }
    0
}

fn parse_request_line(head: &str) -> Option<(String, String)> {
    let line = head.lines().next()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    if !target.starts_with('/') {
        return None;
    }
    Some((method, target))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csp_allows_only_the_app_to_frame() {
        let csp = frameable_csp();
        assert!(csp.contains("frame-ancestors http://tauri.localhost"), "{csp}");
        assert!(csp.contains("tauri://localhost"), "десктопный origin тоже должен быть в списке");
        assert!(!csp.contains("frame-ancestors 'none'"), "встраивание нужно для iframe");
        assert!(!csp.contains("frame-ancestors *"), "любое встраивание — это clickjacking");
        assert!(csp.contains("default-src 'self'"), "остальная политика не должна меняться");
    }

    #[test]
    fn url_uses_hostname_not_ip_literal() {
        // Политика сетевой безопасности Android сопоставляет cleartext по ИМЕНИ
        // хоста; IP-литерал в URL правило не находит и запрос молча блокируется.
        let s = AppletServer {
            id: "vault.probe".into(),
            port: 4321,
            token: "tok".into(),
            stop: Arc::new(AtomicBool::new(false)),
        };
        let u = s.url("/index.html");
        assert_eq!(u, "http://localhost:4321/tok/index.html");
        assert!(!u.contains("127.0.0.1"), "IP в URL обходит правила cleartext");
    }

    #[test]
    fn request_line_is_parsed_strictly() {
        assert_eq!(
            parse_request_line("GET /tok/index.html HTTP/1.1\r\n"),
            Some(("GET".into(), "/tok/index.html".into()))
        );
        assert_eq!(parse_request_line("GET index.html HTTP/1.1"), None, "путь обязан быть абсолютным");
        assert_eq!(parse_request_line(""), None);
    }

    #[test]
    fn content_length_is_read_case_insensitively() {
        let head = "POST /x HTTP/1.1\r\nHost: 127.0.0.1\r\nCONTENT-LENGTH: 42\r\n";
        assert_eq!(content_length(head), 42);
        assert_eq!(content_length("GET /x HTTP/1.1\r\n"), 0);
    }

    // ---- проверки на живом сокете ----
    use std::io::Read as _;

    fn raw_request(port: u16, request: &str) -> (u16, String) {
        let mut s = TcpStream::connect(("127.0.0.1", port)).expect("сервер должен слушать");
        s.set_read_timeout(Some(Duration::from_secs(5))).ok();
        s.write_all(request.as_bytes()).unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).ok();
        let text = String::from_utf8_lossy(&out).to_string();
        let status = text
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        (status, text)
    }

    fn make_zip(files: &[(&str, &str)]) -> Vec<u8> {
        use std::io::Write as _;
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

    fn with_applet<R>(f: impl FnOnce(&tauri::AppHandle<tauri::test::MockRuntime>) -> R) -> R {
        use tauri::Manager;
        let tmp = std::env::temp_dir().join(format!("applet-server-{}", rand::random::<u32>()));
        std::fs::create_dir_all(&tmp).unwrap();
        let _env = crate::env_test_guard();
        crate::set_env_safe("VAULT_APPLETS_ROOT", &tmp);
        let zip = make_zip(&[
            (
                "manifest.json",
                r#"{"id":"vault.probe","name":"Проба","version":"1.0.0","entry":"index.html","permissions":["chat.send"]}"#,
            ),
            ("index.html", "<!doctype html><html><head></head><body>ok</body></html>"),
        ]);
        crate::applets::install(&zip, &tmp).unwrap();
        let app = tauri::test::mock_app();
        app.manage(crate::applets_host::AppletsHostState::default());
        let out = f(app.handle());
        crate::clear_env_safe("VAULT_APPLETS_ROOT");
        drop(_env);
        std::fs::remove_dir_all(&tmp).ok();
        out
    }

    #[test]
    fn files_need_token_and_runtime_is_served() {
        with_applet(|app| {
            let server = start(app, "vault.probe").unwrap();
            // Без токена — отказ: иначе файлы апплета прочитает любой процесс.
            let (status, _) = raw_request(
                server.port,
                "GET /index.html HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            );
            assert_eq!(status, 403, "без токена отдавать файлы нельзя");

            let (status, body) = raw_request(
                server.port,
                &format!("GET /{}/index.html HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", server.token),
            );
            assert_eq!(status, 200, "с токеном файл должен отдаваться");
            assert!(body.contains("vault-context"), "контекст обязан приезжать с документом");
            assert!(
                body.contains("frame-ancestors http://tauri.localhost"),
                "приложение должно иметь право встроить апплет"
            );

            let (status, js) = raw_request(
                server.port,
                &format!("GET /{}/__vault/runtime.js HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", server.token),
            );
            assert_eq!(status, 200);
            assert!(js.contains("window.vaultSend"), "рантайм без моста бесполезен");
        });
    }

    #[test]
    fn stop_closes_the_port() {
        with_applet(|app| {
            let server = start(app, "vault.probe").unwrap();
            let port = server.port;
            assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
            server.stop();
            std::thread::sleep(Duration::from_millis(300));
            assert!(
                TcpStream::connect(("127.0.0.1", port)).is_err(),
                "после закрытия апплета порт не должен слушать"
            );
        });
    }
}

