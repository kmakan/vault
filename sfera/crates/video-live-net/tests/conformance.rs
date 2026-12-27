//! Прогон `video-live-net` на in-process заглушке релея `/relay/live/*`:
//! тикеты put/watch, PUT/GET чанков, Range, листинг, коды 403/404/409/410/503,
//! ретраи (транспорт/5xx), привязка тикета к live_id и разбор ответов.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use video_live_net::{
    bridge_blob_url, check_replica_bytes, fetch_from_bridge, fetch_from_peers, parse_bridge_path,
    replica_blob_id, start_bridge_server, valid_bridge_id, valid_bridge_token, BridgeError,
    LiveNet, LiveNetConfig, LiveNetError, PeerEndpoint, PutTicket, WatchTicket,
};

#[derive(Clone)]
struct Ticket {
    live_id: String,
    action: String,
    blob_id: Option<String>,
    seq: Option<u64>,
    used: bool,
}

#[derive(Default)]
struct Stub {
    token: String,
    /// live_id -> seq -> (blob_id, bytes)
    lives: HashMap<String, HashMap<u64, (String, Vec<u8>)>>,
    tickets: HashMap<String, Ticket>,
    counter: u64,
    // поведение и счётчики для проверок
    fail_ticket_503: bool,
    ticket_bad_live: bool,
    fail_put_503: u32,
    fail_put_409: bool,
    fail_put_507: bool,
    bad_content_range: bool,
    fail_session_503: u32,
    expire_tickets: bool,
    drop_next: u32,
    drops: u32,
    session_bad_live: bool,
    ticket_attempts: u32,
    put_attempts: u32,
    get_attempts: u32,
    session_attempts: u32,
}

type Shared = Arc<Mutex<Stub>>;

fn html(status: &str, extra: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

fn json_response(status: &str, value: &serde_json::Value) -> Vec<u8> {
    html(
        status,
        "Content-Type: application/json\r\n",
        value.to_string().as_bytes(),
    )
}

fn parse_range(h: &str, total: usize) -> Option<(usize, usize)> {
    let spec = h.trim().strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    let start: usize = a.trim().parse().ok()?;
    let end = if b.trim().is_empty() {
        total.checked_sub(1)?
    } else {
        b.trim().parse().ok()?
    };
    if total == 0 || start >= total || end < start || end >= total {
        return None;
    }
    Some((start, end))
}

async fn spawn_stub(token: &'static str) -> (String, Shared) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state: Shared = Arc::new(Mutex::new(Stub {
        token: token.to_string(),
        ..Default::default()
    }));
    let st = state.clone();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = match listener.accept().await {
                Ok(v) => v,
                Err(_) => break,
            };
            let st = st.clone();
            tokio::spawn(async move {
                let Some((method, path, query, headers, body)) = read_request(&mut sock).await
                else {
                    return;
                };
                let ticket_q = query
                    .split('&')
                    .find_map(|kv| kv.strip_prefix("ticket="))
                    .unwrap_or("")
                    .to_string();
                let auth = headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
                    .map(|(_, v)| v.clone())
                    .unwrap_or_default();
                let range_hdr = headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("range"))
                    .map(|(_, v)| v.clone());

                let response = {
                    let mut s = st.lock().unwrap();
                    if s.drop_next > 0 {
                        s.drop_next -= 1;
                        s.drops += 1;
                        return; // обрыв соединения без ответа — транспортная ошибка
                    }

                    if method == "POST" && path == "/relay/live/ticket" {
                        s.ticket_attempts += 1;
                        if s.fail_ticket_503 {
                            html("503 Service Unavailable", "", b"video live cache disabled")
                        } else if auth != format!("VaultRelay {}", s.token) {
                            html("401 Unauthorized", "", b"{\"error\":\"token required\"}")
                        } else {
                            let j: serde_json::Value =
                                serde_json::from_slice(&body).unwrap_or(serde_json::json!({}));
                            let action = j["action"].as_str().unwrap_or("").to_string();
                            let live_id = j["live_id"].as_str().unwrap_or("").to_string();
                            let ok_live = live_id.len() == 64;
                            let ok = ok_live
                                && match action.as_str() {
                                    "put" => {
                                        j["blob_id"]
                                            .as_str()
                                            .map(|b| b.len() == 64)
                                            .unwrap_or(false)
                                            && j.get("seq").and_then(|v| v.as_u64()).is_some()
                                    }
                                    "watch" => true,
                                    _ => false,
                                };
                            if !ok {
                                html("400 Bad Request", "", b"bad request")
                            } else {
                                s.counter += 1;
                                let ticket = format!("t{:016x}", s.counter);
                                let blob_id = j["blob_id"].as_str().map(str::to_string);
                                let seq = j.get("seq").and_then(|v| v.as_u64());
                                s.tickets.insert(
                                    ticket.clone(),
                                    Ticket {
                                        live_id: live_id.clone(),
                                        action: action.clone(),
                                        blob_id: blob_id.clone(),
                                        seq,
                                        used: false,
                                    },
                                );
                                let ttl = if action == "put" { 120 } else { 300 };
                                let resp_live = if s.ticket_bad_live {
                                    "b".repeat(64)
                                } else {
                                    live_id.clone()
                                };
                                let mut resp = serde_json::json!({
                                    "ok": true, "ticket": ticket, "action": action,
                                    "live_id": resp_live, "expires_at_ms": 1_800_120_000u64,
                                    "ttl_secs": ttl,
                                });
                                if let Some(b) = blob_id {
                                    resp["blob_id"] = serde_json::json!(b);
                                }
                                if let Some(q) = seq {
                                    resp["seq"] = serde_json::json!(q);
                                }
                                json_response("200 OK", &resp)
                            }
                        }
                    } else if path.starts_with("/relay/live/chunk/") && method == "PUT" {
                        s.put_attempts += 1;
                        let blob = path.trim_start_matches("/relay/live/chunk/").to_string();
                        let expire = s.expire_tickets;
                        let verdict = {
                            let t = s.tickets.get_mut(&ticket_q);
                            match t {
                                None => Err("403 Forbidden"),
                                Some(t) if t.action != "put" => Err("403 Forbidden"),
                                Some(t) if t.blob_id.as_deref() != Some(blob.as_str()) => {
                                    Err("403 Forbidden")
                                }
                                Some(t) if t.used => Err("409 Conflict"),
                                Some(_) if expire => Err("410 Gone"),
                                Some(t) => {
                                    t.used = true;
                                    Ok((t.live_id.clone(), t.seq.unwrap_or(0)))
                                }
                            }
                        };
                        match verdict {
                            Err(code) => html(code, "", b"{}"),
                            Ok(_) if s.fail_put_409 => html("409 Conflict", "", b"seq conflict"),
                            Ok(_) if s.fail_put_507 => {
                                html("507 Insufficient Storage", "", b"quota exceeded")
                            }
                            Ok(_) if s.fail_put_503 > 0 => {
                                s.fail_put_503 -= 1;
                                html("503 Service Unavailable", "", b"busy")
                            }
                            Ok((live_id, seq)) => {
                                let entry = s
                                    .lives
                                    .entry(live_id.clone())
                                    .or_default()
                                    .get(&seq)
                                    .cloned();
                                let idempotent =
                                    entry.as_ref().map(|(b, _)| b == &blob).unwrap_or(false);
                                s.lives
                                    .entry(live_id.clone())
                                    .or_default()
                                    .insert(seq, (blob.clone(), body.clone()));
                                json_response(
                                    "200 OK",
                                    &serde_json::json!({
                                        "ok": true, "live_id": live_id, "seq": seq,
                                        "blob_id": blob, "size": body.len(), "idempotent": idempotent,
                                    }),
                                )
                            }
                        }
                    } else if path.starts_with("/relay/live/chunk/") && method == "GET" {
                        s.get_attempts += 1;
                        let blob = path.trim_start_matches("/relay/live/chunk/").to_string();
                        let (live_id, expired, wrong_action) = match s.tickets.get(&ticket_q) {
                            None => (None, false, true),
                            Some(t) if t.action != "watch" => (None, false, true),
                            Some(t) => (Some(t.live_id.clone()), s.expire_tickets, false),
                        };
                        if expired {
                            html("410 Gone", "", b"ticket expired")
                        } else if wrong_action {
                            html("403 Forbidden", "", b"wrong ticket")
                        } else {
                            let live_id = live_id.unwrap();
                            let found = s
                                .lives
                                .get(&live_id)
                                .and_then(|m| m.values().find(|(b, _)| b == &blob))
                                .map(|(_, data)| data.clone());
                            if let Some(data) = found {
                                let total = data.len();
                                match range_hdr.as_deref().and_then(|h| parse_range(h, total)) {
                                    Some((start, end)) => {
                                        let slice = data[start..=end].to_vec();
                                        let cr = if s.bad_content_range {
                                            "bytes 5-2/8".to_string()
                                        } else {
                                            format!("bytes {start}-{end}/{total}")
                                        };
                                        html(
                                            "206 Partial Content",
                                            &format!(
                                                "Content-Type: application/octet-stream\r\nContent-Range: {cr}\r\n"
                                            ),
                                            &slice,
                                        )
                                    }
                                    None => html(
                                        "200 OK",
                                        "Content-Type: application/octet-stream\r\n",
                                        &data,
                                    ),
                                }
                            } else {
                                let other = s.lives.iter().any(|(lid, m)| {
                                    lid != &live_id && m.values().any(|(b, _)| b == &blob)
                                });
                                if other {
                                    html("403 Forbidden", "", b"another live")
                                } else {
                                    html("404 Not Found", "", b"blob not found")
                                }
                            }
                        }
                    } else if path.starts_with("/relay/live/session/") && method == "GET" {
                        s.session_attempts += 1;
                        let live = path.trim_start_matches("/relay/live/session/").to_string();
                        let check = match s.tickets.get(&ticket_q) {
                            None => Err("403 Forbidden"),
                            Some(t) if t.action != "watch" => Err("403 Forbidden"),
                            Some(t) if t.live_id != live => Err("403 Forbidden"),
                            Some(_) if s.expire_tickets => Err("410 Gone"),
                            Some(_) => Ok(()),
                        };
                        match check {
                            Err(code) => html(code, "", b"{}"),
                            Ok(()) if s.fail_session_503 > 0 => {
                                s.fail_session_503 -= 1;
                                html("503 Service Unavailable", "", b"busy")
                            }
                            Ok(()) => {
                                if s.session_bad_live {
                                    let mut bad = serde_json::json!({
                                        "live_id": "b".repeat(64),
                                        "segments": [], "latest_seq": null, "ttl_ms": 120000,
                                    });
                                    bad["live_id"] = serde_json::json!("b".repeat(64));
                                    json_response("200 OK", &bad)
                                } else {
                                    let segs = s.lives.get(&live).cloned().unwrap_or_default();
                                    let init_json = segs
                                        .get(&video_live_net::LIVE_INIT_SEQ)
                                        .map(|(b, d)| {
                                            serde_json::json!({
                                                "seq": video_live_net::LIVE_INIT_SEQ,
                                                "blob_id": b, "size": d.len(),
                                                "uploaded_at_ms": 1000,
                                            })
                                        });
                                    let mut list: Vec<(u64, String, usize)> = segs
                                        .iter()
                                        .filter(|(seq, _)| **seq != video_live_net::LIVE_INIT_SEQ)
                                        .map(|(seq, (b, d))| (*seq, b.clone(), d.len()))
                                        .collect();
                                    list.sort_by_key(|(seq, _, _)| *seq);
                                    let segments: Vec<serde_json::Value> = list
                                        .iter()
                                        .map(|(seq, b, size)| {
                                            serde_json::json!({
                                                "seq": seq, "blob_id": b, "size": size,
                                                "uploaded_at_ms": 1000 + seq,
                                            })
                                        })
                                        .collect();
                                    let latest_seq = list.iter().map(|(seq, _, _)| *seq).max();
                                    let mut body = serde_json::json!({
                                        "live_id": live,
                                        "segments": segments,
                                        "latest_seq": latest_seq,
                                        "ttl_ms": 120000,
                                    });
                                    if let Some(init) = init_json {
                                        body["init"] = init;
                                    }
                                    json_response("200 OK", &body)
                                }
                            }
                        }
                    } else {
                        html("404 Not Found", "", b"no route")
                    }
                };
                let _ = sock.write_all(&response).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), state)
}

async fn read_request(
    sock: &mut tokio::net::TcpStream,
) -> Option<(String, String, String, Vec<(String, String)>, Vec<u8>)> {
    let mut raw: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    let head_end = loop {
        let n = sock.read(&mut buf).await.unwrap_or(0);
        if n == 0 {
            return None;
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let head = String::from_utf8_lossy(&raw[..head_end]).to_string();
    let content_len: usize = head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse().ok())
                .flatten()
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
    let mut lines = head.lines();
    let first = lines.next()?.to_string();
    let method = first.split_whitespace().next()?.to_string();
    let target = first.split_whitespace().nth(1).unwrap_or("/").to_string();
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target, String::new()),
    };
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect();
    Some((method, path, query, headers, body))
}

fn live(byte: char) -> String {
    byte.to_string().repeat(64)
}

fn blob(n: u8) -> String {
    format!("{:064x}", n)
}

fn net(base: &str, token: &str, live_id: &str) -> LiveNet {
    LiveNet::new(
        LiveNetConfig::new(base, token, live_id)
            .with_retries(2)
            .with_retry_delay_ms(0),
    )
    .expect("client")
}

#[tokio::test]
async fn put_init_is_listed_separately_and_readable() {
    let (base, _st) = spawn_stub("good-token").await;
    let live_id = live('c');
    let net = net(&base, "good-token", &live_id);
    let r_init = net.put_init(&blob(9), b"init-01").await.expect("put init");
    assert_eq!(r_init.seq, video_live_net::LIVE_INIT_SEQ);
    assert_eq!(r_init.blob_id, blob(9));
    let r0 = net.put_segment(&blob(1), 0, b"seg-zero").await.expect("put seg");
    assert_eq!(r0.seq, 0);
    let watch = net.ticket_watch().await.expect("watch ticket");
    let session = net.session(&watch).await.expect("session");
    let init = session.init.expect("init in session");
    assert_eq!(init.blob_id, blob(9));
    assert_eq!(init.seq, video_live_net::LIVE_INIT_SEQ);
    assert_eq!(session.segments.len(), 1);
    assert_eq!(session.segments[0].seq, 0);
    assert_eq!(session.latest_seq, Some(0));
    let chunk = net
        .get_segment(&watch, &init.blob_id)
        .await
        .expect("init bytes");
    assert_eq!(chunk.bytes, b"init-01");
}

#[tokio::test]
async fn put_watch_session_and_range_roundtrip() {
    let (base, st) = spawn_stub("good-token").await;
    let live_id = live('a');
    let net = net(&base, "good-token", &live_id);
    assert_eq!(net.live_id(), live_id);
    assert_eq!(net.base_url(), base);

    let r0 = net
        .put_segment(&blob(1), 0, b"seg-zero")
        .await
        .expect("put 0");
    assert_eq!(r0.live_id, live_id);
    assert_eq!(r0.seq, 0);
    assert_eq!(r0.blob_id, blob(1));
    assert_eq!(r0.size, 8);
    assert!(!r0.idempotent);

    let r1 = net
        .put_segment(&blob(2), 1, b"seg-one!")
        .await
        .expect("put 1");
    assert_eq!(r1.seq, 1);
    // повтор того же (seq, blob) идемпотентен
    let r1b = net
        .put_segment(&blob(2), 1, b"seg-one!")
        .await
        .expect("put idem");
    assert!(r1b.idempotent);
    assert_eq!(r1b.size, 8);

    let watch: WatchTicket = net.ticket_watch().await.expect("watch ticket");
    assert_eq!(watch.ttl_secs, 300);
    assert!(watch.expires_at_ms > 0);
    let put_ticket: PutTicket = net
        .ticket_put(&blob(3), 2, Some(5))
        .await
        .expect("put ticket");
    assert_eq!(put_ticket.ttl_secs, 120);

    let session = net.session(&watch).await.expect("session");
    assert_eq!(session.live_id, live_id);
    assert_eq!(session.ttl_ms, 120_000);
    assert_eq!(session.latest_seq, Some(1));
    assert_eq!(session.segments.len(), 2);
    assert_eq!(session.segments[0].seq, 0);
    assert_eq!(session.segments[0].blob_id, blob(1));
    assert_eq!(session.segments[0].size, 8);
    assert_eq!(session.segments[0].uploaded_at_ms, 1000);
    assert_eq!(session.segments[1].blob_id, blob(2));
    assert_eq!(session.segments[1].uploaded_at_ms, 1001);

    let full = net.get_segment(&watch, &blob(2)).await.expect("get");
    assert_eq!(full.bytes, b"seg-one!");
    assert!(!full.partial);
    assert_eq!((full.start, full.end, full.total), (0, 7, 8));

    let part = net
        .get_segment_range(&watch, &blob(2), 2, 4)
        .await
        .expect("range");
    assert!(part.partial);
    assert_eq!(part.bytes, b"g-o");
    assert_eq!((part.start, part.end, part.total), (2, 4, 8));

    let s = st.lock().unwrap();
    assert_eq!(s.put_attempts, 3, "два put + идемпотентный повтор");
    assert_eq!(s.get_attempts, 2);
    assert_eq!(s.session_attempts, 1);
}

#[tokio::test]
async fn invalid_config_and_ids_are_rejected_locally() {
    let err = |cfg: LiveNetConfig| LiveNet::new(cfg).err();
    assert!(matches!(
        err(LiveNetConfig::new("ftp://relay", "tok", &live('a'))),
        Some(LiveNetError::InvalidConfig(_))
    ));
    assert!(matches!(
        err(LiveNetConfig::new("https://relay", "  ", &live('a'))),
        Some(LiveNetError::InvalidConfig(_))
    ));
    assert!(matches!(
        err(LiveNetConfig::new("https://relay", "tok", &live('a')).with_timeout_ms(0)),
        Some(LiveNetError::InvalidConfig(_))
    ));
    assert_eq!(
        err(LiveNetConfig::new("https://relay", "tok", "abc")),
        Some(LiveNetError::InvalidId("live_id: \"abc\"".into()))
    );
    let net = LiveNet::new(LiveNetConfig::new("https://relay/", "tok", &live('a'))).unwrap();
    assert_eq!(net.base_url(), "https://relay");
    assert!(matches!(
        net.ticket_put("ZZ", 0, None).await,
        Err(LiveNetError::InvalidId(_))
    ));
    assert!(matches!(
        net.put_segment(&"A".repeat(64), 0, b"x").await,
        Err(LiveNetError::InvalidId(_))
    ));
    let watch = WatchTicket {
        ticket: String::new(),
        expires_at_ms: 0,
        ttl_secs: 0,
    };
    assert!(matches!(
        net.session(&watch).await,
        Err(LiveNetError::InvalidConfig(_))
    ));
    assert!(matches!(
        net.get_segment(&watch, &blob(1)).await,
        Err(LiveNetError::InvalidConfig(_))
    ));
    assert!(matches!(
        net.get_segment_range(
            &WatchTicket {
                ticket: "t1".into(),
                expires_at_ms: 0,
                ttl_secs: 0
            },
            &blob(1),
            5,
            2
        )
        .await,
        Err(LiveNetError::InvalidConfig(_))
    ));
}

#[tokio::test]
async fn forbidden_not_found_and_live_mismatch_are_mapped() {
    let (base, _st) = spawn_stub("good-token").await;
    let live_a = live('a');
    let live_b = live('b');
    let net_a = net(&base, "good-token", &live_a);
    let net_b = net(&base, "good-token", &live_b);
    net_a
        .put_segment(&blob(7), 0, b"in-live-a")
        .await
        .expect("put");

    // python-тикет на A, но запрос блоба с конфигом B → чужой live → 403
    let watch_a = net_a.ticket_watch().await.expect("watch A");
    // тикет выписан для A, но клиент B шлёт его на A — получит live_id A в ответе → Forbidden по блобу
    let watch_b = net_b.ticket_watch().await.expect("watch B");
    assert_eq!(
        net_b.get_segment(&watch_b, &blob(7)).await,
        Err(LiveNetError::Forbidden),
        "блоб живёт в другом эфире"
    );
    assert_eq!(
        net_a.get_segment(&watch_b, &blob(7)).await,
        Err(LiveNetError::Forbidden),
        "watch-тикет B не отдаёт блоб A"
    );
    // несуществующий блоб → 404
    assert_eq!(
        net_a.get_segment(&watch_a, &blob(9)).await,
        Err(LiveNetError::NotFound)
    );
    // чужой live в session-ответе → LiveMismatch
    {
        let mut s = _st.lock().unwrap();
        s.session_bad_live = true;
    }
    assert!(matches!(
        net_a.session(&watch_a).await,
        Err(LiveNetError::LiveMismatch { .. })
    ));
}

#[tokio::test]
async fn auth_errors_and_disabled_are_mapped_with_retry_budget() {
    let (base, st) = spawn_stub("good-token").await;
    let live_id = live('a');
    // неверный токен: 401 без ретраев
    let bad = net(&base, "wrong-token", &live_id);
    assert_eq!(bad.ticket_watch().await, Err(LiveNetError::Unauthorized));
    assert_eq!(st.lock().unwrap().ticket_attempts, 1);

    // 503 на тикеты: все попытки (1 + retries = 3) → Disabled
    {
        let mut s = st.lock().unwrap();
        s.ticket_attempts = 0;
        s.fail_ticket_503 = true;
    }
    assert_eq!(
        bad_or_ok(&base, &live_id).await,
        Err(LiveNetError::Disabled)
    );
    assert_eq!(st.lock().unwrap().ticket_attempts, 3);
}

async fn bad_or_ok(base: &str, live_id: &str) -> Result<WatchTicket, LiveNetError> {
    let net = net(base, "good-token", live_id);
    net.ticket_watch().await
}

#[tokio::test]
async fn conflict_and_expired_are_final_and_not_retried() {
    // 409 на PUT: не повторяется (put_attempts == 1)
    let (base, st) = spawn_stub("good-token").await;
    let live_id = live('c');
    {
        let mut s = st.lock().unwrap();
        s.fail_put_409 = true;
    }
    let n = net(&base, "good-token", &live_id);
    assert_eq!(
        n.put_segment(&blob(1), 0, b"seg").await,
        Err(LiveNetError::Conflict)
    );
    assert_eq!(st.lock().unwrap().put_attempts, 1);
    assert_eq!(st.lock().unwrap().ticket_attempts, 1);

    // 410 на чтении и листинге: тикет просрочен, ретраев нет
    let (base2, st2) = spawn_stub("good-token").await;
    let n2 = net(&base2, "good-token", &live_id);
    n2.put_segment(&blob(2), 0, b"seg2").await.expect("put");
    let watch = n2.ticket_watch().await.expect("watch");
    {
        let mut s = st2.lock().unwrap();
        s.expire_tickets = true;
        s.session_attempts = 0;
        s.get_attempts = 0;
    }
    assert_eq!(n2.session(&watch).await, Err(LiveNetError::TicketExpired));
    assert_eq!(st2.lock().unwrap().session_attempts, 1, "410 не ретраится");
    assert_eq!(
        n2.get_segment(&watch, &blob(2)).await,
        Err(LiveNetError::TicketExpired)
    );
    assert_eq!(st2.lock().unwrap().get_attempts, 1);
    let put_expired = n2.put_segment(&blob(3), 1, b"seg3").await;
    assert_eq!(put_expired, Err(LiveNetError::TicketExpired));
}

#[tokio::test]
async fn quota_bad_content_range_and_ticket_live_mismatch_are_mapped() {
    let (base, st) = spawn_stub("good-token").await;
    let live_id = live('e');
    let n = net(&base, "good-token", &live_id);

    // 507 на PUT → QuotaExceeded, без ретраев
    {
        let mut s = st.lock().unwrap();
        s.fail_put_507 = true;
        s.put_attempts = 0;
    }
    assert_eq!(
        n.put_segment(&blob(5), 0, b"quota-seg").await,
        Err(LiveNetError::QuotaExceeded)
    );
    assert_eq!(st.lock().unwrap().put_attempts, 1);

    // нормальный put и range с битым Content-Range → BadResponse
    {
        let mut s = st.lock().unwrap();
        s.fail_put_507 = false;
    }
    n.put_segment(&blob(6), 0, b"range-seg").await.expect("put");
    let watch = n.ticket_watch().await.expect("watch");
    {
        let mut s = st.lock().unwrap();
        s.bad_content_range = true;
    }
    let err = n.get_segment_range(&watch, &blob(6), 1, 3).await;
    assert!(
        matches!(err, Err(LiveNetError::BadResponse(ref m)) if m.contains("Content-Range")),
        "ожидалась ошибка разбора Content-Range, получено {err:?}"
    );

    // тикет, выписанный на другой live_id → LiveMismatch
    {
        let mut s = st.lock().unwrap();
        s.ticket_bad_live = true;
    }
    assert!(matches!(
        n.ticket_watch().await,
        Err(LiveNetError::LiveMismatch { .. })
    ));
}

#[tokio::test]
async fn retries_recover_from_transient_503_and_transport_drop() {
    let (base, st) = spawn_stub("good-token").await;
    let live_id = live('d');
    let n = net(&base, "good-token", &live_id);
    {
        let mut s = st.lock().unwrap();
        s.fail_put_503 = 1; // первый PUT — 503, второй должен пройти с новым тикетом
    }
    let r = n
        .put_segment(&blob(4), 0, b"retry-seg")
        .await
        .expect("put after 503");
    assert_eq!(r.seq, 0);
    {
        let s = st.lock().unwrap();
        assert_eq!(s.put_attempts, 2);
        assert_eq!(s.ticket_attempts, 2, "на каждую попытку — свежий put-тикет");
    }

    // session: два 503 подряд, третий ответ — ok (1 + retries = 3 попытки)
    let watch = n.ticket_watch().await.expect("watch");
    {
        let mut s = st.lock().unwrap();
        s.fail_session_503 = 2;
        s.session_attempts = 0;
    }
    let session = n.session(&watch).await.expect("session after 503");
    assert_eq!(session.latest_seq, Some(0));
    assert_eq!(st.lock().unwrap().session_attempts, 3);

    // 503 больше, чем ретраев → Disabled и ровно 3 попытки
    {
        let mut s = st.lock().unwrap();
        s.fail_session_503 = 9;
        s.session_attempts = 0;
    }
    assert_eq!(n.session(&watch).await, Err(LiveNetError::Disabled));
    assert_eq!(st.lock().unwrap().session_attempts, 3);

    // обрыв соединения (транспортная ошибка) тоже ретраится
    {
        let mut s = st.lock().unwrap();
        s.fail_session_503 = 0;
        s.drop_next = 1;
        s.session_attempts = 0;
    }
    let session = n.session(&watch).await.expect("session after drop");
    assert_eq!(session.live_id, live_id);
    let s = st.lock().unwrap();
    assert_eq!(s.drops, 1, "первая попытка оборвана");
    assert_eq!(s.session_attempts, 1, "вторая попытка дошла до сервера");
}

#[test]
fn bridge_ids_tokens_and_blob_checks() {
    assert!(valid_bridge_id(&"a".repeat(64)));
    assert!(valid_bridge_id(&"A".repeat(64)));
    assert!(!valid_bridge_id(&"a".repeat(63)));
    assert!(!valid_bridge_id(&"g".repeat(64)));
    assert!(!valid_bridge_id(""));
    assert!(valid_bridge_token("bridge-secret-0123456789"));
    assert!(!valid_bridge_token("short"));
    assert!(!valid_bridge_token(&"x".repeat(129)));
    assert!(!valid_bridge_token("has space in the token 123"));

    let bytes = b"cipher-blob";
    let id = replica_blob_id(bytes);
    assert_eq!(id.len(), 64);
    assert!(check_replica_bytes(&id, bytes).is_ok());
    assert!(check_replica_bytes(&id.to_uppercase(), bytes).is_ok());
    assert_eq!(
        check_replica_bytes(&"b".repeat(64), bytes),
        Err(BridgeError::InvalidBlob("sha256 mismatch".into()))
    );
    assert_eq!(
        check_replica_bytes(&id, b""),
        Err(BridgeError::InvalidBlob("empty blob".into()))
    );
    assert_eq!(
        check_replica_bytes(&"z".repeat(64), bytes),
        Err(BridgeError::InvalidId("blob_id".into()))
    );
    let huge = vec![0u8; 8 * 1024 * 1024 + 1];
    assert_eq!(
        check_replica_bytes(&replica_blob_id(&huge), &huge),
        Err(BridgeError::TooLarge)
    );

    let live = "a".repeat(64);
    let blob = "B".repeat(64);
    let peer = PeerEndpoint::new("http://127.0.0.1:7391/", "bridge-secret-0123456789");
    assert_eq!(
        bridge_blob_url(&peer, &live, &blob).unwrap(),
        format!("http://127.0.0.1:7391/live-replica/{live}/{}", blob.to_lowercase())
    );
    assert_eq!(
        parse_bridge_path(&format!("/live-replica/{live}/{blob}?x=1")),
        Some((live.clone(), blob.to_lowercase()))
    );
    assert_eq!(parse_bridge_path(&format!("/live-replica/{live}/short")), None);
    assert_eq!(parse_bridge_path("/wrong"), None);
    assert!(bridge_blob_url(&peer, "bad", &blob).is_err());
}

#[tokio::test]
async fn bridge_serves_ciphertext_with_token_and_verifies_hash() {
    let blob = b"cipher-payload-0001".to_vec();
    let blob_id = replica_blob_id(&blob);
    let live_id = live('a');
    let key = format!("{live_id}:{blob_id}");
    let store: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
    store.lock().unwrap().insert(key.clone(), blob.clone());
    let store2 = store.clone();
    let token = "bridge-secret-0123456789".to_string();
    let server = start_bridge_server("127.0.0.1:0", token.clone(), move |live, id| {
        store2
            .lock()
            .unwrap()
            .get(&format!("{live}:{id}"))
            .cloned()
    })
    .await
    .unwrap();
    assert!(server.url.starts_with("http://127.0.0.1:"));
    let peer = PeerEndpoint::new(&server.url, token.clone());
    let got = fetch_from_bridge(&peer, &live_id, &blob_id, 3000)
        .await
        .unwrap();
    assert_eq!(got, blob, "мост отдаёт шифротекст байт-в-байт");

    // без/с неверным секретом — 401
    let bad_peer = PeerEndpoint::new(&server.url, "wrong-secret-0123456789");
    assert_eq!(
        fetch_from_bridge(&bad_peer, &live_id, &blob_id, 3000).await,
        Err(BridgeError::Unauthorized)
    );

    // нет такого блоба — 404
    let missing = replica_blob_id(b"other-blob");
    assert_eq!(
        fetch_from_bridge(&peer, &live_id, &missing, 3000).await,
        Err(BridgeError::NotFound)
    );

    // сервер отдаёт только блоб с верным SHA-256: подмена → 404
    store
        .lock()
        .unwrap()
        .insert(format!("{live_id}:{missing}"), b"poison".to_vec());
    assert_eq!(
        fetch_from_bridge(&peer, &live_id, &missing, 3000).await,
        Err(BridgeError::NotFound)
    );

    // пиры по порядку: мёртвый первый не мешает второму
    let dead = PeerEndpoint::new("http://127.0.0.1:1", token.clone());
    let ok = fetch_from_peers(&[dead, peer.clone()], &live_id, &blob_id, 3000)
        .await
        .unwrap();
    assert_eq!(ok, blob);
    assert_eq!(
        fetch_from_peers(&[], &live_id, &blob_id, 100).await,
        Err(BridgeError::NotFound)
    );

    // слабый секрет сервер не принимает
    let weak = start_bridge_server("127.0.0.1:0", "short".into(), |_, _| None).await;
    assert!(matches!(weak, Err(BridgeError::InvalidConfig(_))));

    server.stop();
    let after = fetch_from_bridge(&peer, &live_id, &blob_id, 1500).await;
    assert!(matches!(after, Err(BridgeError::Network(_))), "{after:?}");
}

#[tokio::test]
async fn bridge_client_rejects_tampered_peer_bytes() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let rogue = tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 4096];
        let _ = s.read(&mut buf).await;
        let body = b"tampered-body";
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        s.write_all(head.as_bytes()).await.unwrap();
        s.write_all(body).await.unwrap();
    });
    let live_id = live('b');
    let blob_id = replica_blob_id(b"expected-body");
    let peer = PeerEndpoint::new(format!("http://{addr}"), "bridge-secret-0123456789");
    let res = fetch_from_bridge(&peer, &live_id, &blob_id, 3000).await;
    assert!(
        matches!(res, Err(BridgeError::InvalidBlob(_))),
        "клиент сам сверяет SHA-256: {res:?}"
    );
    rogue.await.unwrap();
}
