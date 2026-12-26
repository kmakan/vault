//! Прогон provider-conformance на in-process заглушке релейного кеша видео.
//! Проверяет именно сетевой адаптер: тикеты put/get/delete, PUT/GET/DELETE
//! чанков, Range, 409 на повторный одноразовый тикет.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use storage_api::BlobStore as _;
use storage_relay::{RelayConfig, RelayStore};

#[derive(Default)]
struct State {
    blobs: HashMap<String, Vec<u8>>,
    tickets: HashMap<String, (String, String, bool)>, // ticket -> (blob, action, used)
}

type Shared = Arc<Mutex<State>>;

async fn spawn_relay(token: &'static str) -> (String, Shared) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state: Shared = Arc::new(Mutex::new(State::default()));
    let st = state.clone();
    let counter = Arc::new(AtomicU64::new(0));

    tokio::spawn(async move {
        loop {
            let (mut sock, _) = match listener.accept().await {
                Ok(v) => v,
                Err(_) => break,
            };
            let st = st.clone();
            let counter = counter.clone();
            tokio::spawn(async move {
                // Читаем заголовки, затем тело ровно по Content-Length.
                let mut raw: Vec<u8> = Vec::new();
                let mut buf = [0u8; 4096];
                let head_end = loop {
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        break None;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        break Some(pos + 4);
                    }
                };
                let Some(head_end) = head_end else { return };
                let head = String::from_utf8_lossy(&raw[..head_end]).to_string();
                let content_len: usize = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        if k.eq_ignore_ascii_case("content-length") {
                            v.trim().parse().ok()
                        } else {
                            None
                        }
                    })
                    .unwrap_or(0);
                while raw.len() < head_end + content_len {
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                }
                let body = raw[head_end..raw.len().min(head_end + content_len)].to_vec();
                let first = head.lines().next().unwrap_or("").to_string();
                let method = first.split_whitespace().next().unwrap_or("").to_string();
                let target = first.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (path, query) = match target.split_once('?') {
                    Some((p, q)) => (p.to_string(), q.to_string()),
                    None => (target.clone(), String::new()),
                };
                let ticket_q = query
                    .split('&')
                    .find_map(|kv| kv.strip_prefix("ticket="))
                    .unwrap_or("")
                    .to_string();
                let auth = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("authorization").then(|| v.trim().to_string())
                    })
                    .unwrap_or_default();
                let range_hdr = head.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("range").then(|| v.trim().to_string())
                });

                let (status, extra, payload): (&str, String, Vec<u8>) = if method == "POST"
                    && path == "/relay/video/ticket"
                {
                    if auth != format!("VaultRelay {token}") {
                        ("401 Unauthorized", String::new(), b"{}".to_vec())
                    } else {
                        let j: serde_json::Value =
                            serde_json::from_slice(&body).unwrap_or(serde_json::json!({}));
                        let blob = j["blob_id"].as_str().unwrap_or("").to_string();
                        let action = j["action"].as_str().unwrap_or("").to_string();
                        if blob.len() != 64 || !["put", "get", "delete"].contains(&action.as_str()) {
                            ("400 Bad Request", String::new(), b"{}".to_vec())
                        } else {
                            let n = counter.fetch_add(1, Ordering::SeqCst);
                            let ticket = format!("t{n:016x}");
                            let mut s = st.lock().unwrap();
                            s.tickets
                                .insert(ticket.clone(), (blob.clone(), action.clone(), false));
                            (
                                "200 OK",
                                String::new(),
                                serde_json::json!({
                                    "ok": true, "ticket": ticket, "blob_id": blob,
                                    "action": action
                                })
                                .to_string()
                                .into_bytes(),
                            )
                        }
                    }
                } else if path.starts_with("/relay/video/chunk/") {
                    let blob = path.trim_start_matches("/relay/video/chunk/").to_string();
                    let mut s = st.lock().unwrap();
                    let ticket_ok = match s.tickets.get_mut(&ticket_q) {
                        Some((b, a, used)) => {
                            let want = match method.as_str() {
                                "PUT" => "put",
                                "GET" => "get",
                                "DELETE" => "delete",
                                _ => "",
                            };
                            if *b != blob || a != want {
                                Err("403 Forbidden")
                            } else if method != "GET" && *used {
                                Err("409 Conflict")
                            } else {
                                if method != "GET" {
                                    *used = true;
                                }
                                Ok(())
                            }
                        }
                        None => Err("403 Forbidden"),
                    };
                    if let Err(code) = ticket_ok {
                        (code, String::new(), b"{}".to_vec())
                    } else if method == "PUT" {
                        s.blobs.insert(blob, body.clone());
                        (
                            "200 OK",
                            String::new(),
                            br#"{"ok":true}"#.to_vec(),
                        )
                    } else if method == "DELETE" {
                        match s.blobs.remove(&blob) {
                            Some(v) => (
                                "200 OK",
                                String::new(),
                                serde_json::json!({"ok": true, "freed": v.len()})
                                    .to_string()
                                    .into_bytes(),
                            ),
                            None => ("404 Not Found", String::new(), b"{}".to_vec()),
                        }
                    } else {
                        match s.blobs.get(&blob) {
                            None => ("404 Not Found", String::new(), b"{}".to_vec()),
                            Some(v) => {
                                let total = v.len();
                                match range_hdr.as_deref().and_then(parse_range) {
                                    Some((start, end)) => {
                                        let end = end.min(total.saturating_sub(1));
                                        let slice = if start <= end && total > 0 {
                                            v[start..=end].to_vec()
                                        } else {
                                            vec![]
                                        };
                                        (
                                            "206 Partial Content",
                                            format!(
                                                "Content-Range: bytes {}-{}/{}\r\n",
                                                start, end, total
                                            ),
                                            slice,
                                        )
                                    }
                                    None => (
                                        "200 OK",
                                        String::new(),
                                        if total == 0 { vec![] } else { v.clone() },
                                    ),
                                }
                            }
                        }
                    }
                } else {
                    ("404 Not Found", String::new(), b"{}".to_vec())
                };

                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\n{extra}Connection: close\r\n\r\n",
                    payload.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.write_all(&payload).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), state)
}

fn parse_range(spec: &str) -> Option<(usize, usize)> {
    let spec = spec.strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    let start: usize = a.parse().ok()?;
    let end: usize = if b.is_empty() {
        usize::MAX
    } else {
        b.parse().ok()?
    };
    Some((start, end))
}

#[tokio::test]
async fn relay_store_passes_storage_conformance() {
    let (base, _state) = spawn_relay("test-token").await;
    let store = RelayStore::new(RelayConfig::new(base, "relay").with_token("test-token")).unwrap();
    if let Err(e) = storage_conformance::run(&store).await {
        panic!("conformance failed: {e}");
    }
}

#[tokio::test]
async fn relay_store_maps_wrong_token_to_unauthorized() {
    let (base, _state) = spawn_relay("test-token").await;
    let store =
        RelayStore::new(RelayConfig::new(base, "relay").with_token("wrong-token")).unwrap();
    let id = storage_api::BlobId::from_bytes([9u8; 32]);
    let err = store
        .put(
            &id,
            Box::new(std::io::Cursor::new(b"payload".to_vec())),
            7,
        )
        .await
        .err()
        .expect("must fail");
    assert!(
        matches!(err, storage_api::StorageError::Unauthorized),
        "got {err:?}"
    );
}
