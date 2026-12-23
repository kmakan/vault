// Email transport (IMAP/SMTP) for the serverless Vault desktop client.
//
// Desktop talks to the mailbox directly over IMAP/SMTP instead of going through
// the backend API (localhost:9443).
//
// Format rules are NOT mirrored from vault-client any more — they are imported
// from it (ADR-005 §W4, 23.10). Two copies of the same rule (here and in
// api/email.rs) drifted apart and each kept its own bug: the CLI listener lost
// base64 padding when decoding quoted-printable, and folder classification
// never matched Cyrillic names. What stays in this file is I/O only: sessions,
// sockets, `UID SEARCH`/`UID FETCH`, clocks and Tauri command wrappers.
//   1. mail_codec::fold_lines() — fold long lines to ≤76 columns before
//      sending, otherwise Gmail's spam filter flags the message.
//   2. mail_codec::quoted_printable() — SMTP relays (Gmail included) may
//      re-encode the Vault encrypted base64 block as quoted-printable; decode
//      it on read so the base64 block doesn't break on provider line wraps.
//
// Only transport lives here — crypto (X25519/XChaCha20) is handled by the
// already-registered Tauri crypto commands.

use anyhow::{Context, Result};
use imap::Session;
use lettre::message::header::ContentType;
use lettre::message::Mailbox;
use lettre::message::Message;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use native_tls::{TlsConnector, TlsStream};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::net::Shutdown;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};
use vault_client::vault::body_absence;
use vault_client::vault::{backoff, imap_dialect, mail_codec, mail_headers, mailbox_names, relay};

/// Кастомные атрибуты LIST-записи — строками. Чистый транспорт: ядро
/// (`vault::mailbox_names`) не знает тип `imap::NameAttribute`, только текст.
fn custom_attrs(attrs: &[imap::types::NameAttribute]) -> Vec<String> {
    attrs
        .iter()
        .filter_map(|a| match a {
            imap::types::NameAttribute::Custom(s) => Some(s.to_ascii_lowercase()),
            _ => None,
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmailConfig {
    pub email: String,
    pub password: String,
    pub imap_server: String,
    pub imap_port: u16,
    pub smtp_server: String,
    pub smtp_port: u16,
}

/// Привести хост IMAP/SMTP к виду «имя хоста»: без схемы, пути и порта.
/// Пользователь часто вставляет адрес из панели хостинга целиком
/// (`https://mail.example.com/` или `imap.example.com:993`), а клиент ждёт
/// только имя хоста — иначе DNS не находит такой адрес.
pub fn normalize_host(raw: &str) -> String {
    let mut s = raw.trim().to_ascii_lowercase();
    if let Some(pos) = s.find("://") {
        s = s[pos + 3..].to_string();
    }
    if let Some(pos) = s.find(|c| c == '/' || c == '?' || c == '#') {
        s = s[..pos].to_string();
    }
    if let Some(pos) = s.rfind(':') {
        if pos + 1 < s.len() && s[pos + 1..].chars().all(|c| c.is_ascii_digit()) {
            s.truncate(pos);
        }
    }
    s.trim().trim_end_matches('.').to_string()
}

/// Хост пригоден для подключения: непустой, без пробелов, схемы, пути и
/// учётных данных.
pub fn host_is_valid(host: &str) -> bool {
    !host.is_empty()
        && !host.contains(char::is_whitespace)
        && !host.contains('/')
        && !host.contains('@')
        && !host.contains(':')
}

impl EmailConfig {
    /// Нормализовать хосты IMAP/SMTP и отвергнуть заведомо непригодные,
    /// показывая, что вводить нужно только имя хоста.
    pub fn normalized(mut self) -> Result<Self> {
        self.imap_server = normalize_host(&self.imap_server);
        self.smtp_server = normalize_host(&self.smtp_server);
        for (label, host) in [("IMAP", &self.imap_server), ("SMTP", &self.smtp_server)] {
            if !host_is_valid(host) {
                return Err(anyhow::anyhow!(
                    "Bad {label} server: enter only the host name, e.g. imap.example.com"
                ));
            }
        }
        Ok(self)
    }
}

impl Default for EmailConfig {
    fn default() -> Self {
        Self {
            imap_server: "imap.gmail.com".to_string(),
            imap_port: 993,
            smtp_server: "smtp.gmail.com".to_string(),
            smtp_port: 587,
            email: String::new(),
            password: String::new(),
        }
    }
}

/// A message summary. Body is intentionally NOT included in the list — it is
/// heavy. Fetch it on demand via `fetch_message_body(uid, folder)`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmailMessage {
    pub id: String,
    pub from: String,
    pub to: String,
    pub subject: String,
    pub date: String,
    pub is_read: bool,
    /// Mailbox the message lives in ("INBOX" or the Junk folder name) — needed
    /// because UIDs are per-folder, so fetching the body requires re-selecting
    /// the same folder. Gmail's spam filter routes Vault's encrypted mails to
    /// Junk; without this the desktop would silently miss them (CLI already
    /// searches Junk — see vault-client email.rs).
    #[serde(default = "default_inbox")]
    pub folder: String,
    /// RFC 5322 Message-ID — для дедупликации одного и того же письма из
    /// разных папок (у Gmail письмо лежит и в INBOX/Junk, и в All Mail под
    /// разными UID). Пусто, если заголовок отсутствует.
    #[serde(default)]
    pub message_id: String,
    /// Размер письма в байтах (RFC822.SIZE из IMAP-заголовочного фетча).
    /// 0 = неизвестно. Download-on-demand: письма крупнее порога не
    /// фетчатся телом автоматически — пользователь качает по требованию.
    #[serde(default)]
    pub size: u32,
}

fn default_inbox() -> String {
    "INBOX".to_string()
}

/// Результат IMAP IDLE: в папке появилось письмо или истёк таймаут.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleOutcome {
    /// Сервер прислал EXISTS/EXISTS-уведомление — в выбранной папке новое письмо.
    Changed,
    /// Таймаут истёк, новых писем нет.
    TimedOut,
}

pub struct EmailClient {
    config: EmailConfig,
    imap_session: Option<Session<TlsStream<TcpStream>>>,
    /// Незашифрованная сторона ТОГО ЖЕ TCP-соединения, что под `imap_session`.
    ///
    /// Зачем: `fetch_messages_with_timeout` гоняет полный скан (LIST + SELECT +
    /// UID SEARCH + UID FETCH по папкам) в `spawn_blocking` на owned-сессии и
    /// оборачивает JoinHandle в `tokio::time::timeout`. Но весь wire-обмен
    /// imap-крейта — СИНХРОННЫЙ блокирующий read_until: один зависший/заторможённый
    /// ответ сервера (троттлинг Gmail, drip) блокирует ОС-поток навсегда, и tokio-
    /// таймаут такой future сам по себе НЕ прерывает — он просто бросает будущее,
    /// а поток продолжает висеть на read. Чтобы таймаут стал реальным, нужно
    /// разорвать само соединение: `shutdown(Both)` на этой копии закрывает TCP, и
    /// заблокированный `read_until` немедленно возвращает ошибку (ConnectionLost),
    /// поток выходит из spawn_blocking.
    ///
    /// Клон сделан через `TcpStream::try_clone()` ДО TLS-оборачивания — он разделяет
    /// тот же underlying socket (тот же fd), поэтому shutdown виден TLS-читателю.
    /// Используется ТОЛЬКО для отмены; отладку/сырой доступ не ведём. Жизненный цикл
    /// жёстко связан с `imap_session`: клон создаётся и хранится ТОЛЬКО при успешном
    /// login вместе с сессией и убирается там же, где снимается сессия — иначе клон
    /// удержал бы закрытую TCP-соединение (fd leak / stale connection).
    imap_socket: Option<TcpStream>,
    /// Папка, выбранная в текущей сессии (использует только IDLE-путь:
    /// select делается один раз и переиспользуется, пока папка не сменилась).
    selected_folder: Option<String>,
    /// Серия неудач IDLE/соединения подряд — основа backoff (2с→5с→15с→30с→60с).
    fail_streak: u32,
    /// Счётчик переподключений: попадает в лог, чтобы шторм реконнектов был
    /// виден без разбора каждой строки «imap: connected».
    reconnects: u32,
    /// До какого момента новые CONNECT-попытки отбрасываются (серия неудач).
    connect_retry_after: Option<Instant>,
}

/// Вычислить дедлайн следующей CONNECT-попытки и остаток паузы.
///
/// Только ЧАСЫ: ступени лестницы и правило «активную паузу не продлевать»
/// живут в `vault_client::vault::backoff` и проверяются мутациями
/// (`rust-backoff`). Здесь `Instant` превращается в `Duration` обратно — без
/// этого мост не смог бы хранить момент времени.
///
/// Ключевое свойство, которое регрессионно проверяют тесты ниже: пока пауза
/// не истекла, возвращается ТОТ ЖЕ момент (livelock, телефон X50, 04.10.2026,
/// 0.1.210: серия неудач каждые ~3мс передвигала дедлайн, пауза не истекала
/// никогда, сессия не строилась).
///
/// `(fail_streak, deadline, now) -> (новый deadline, остаток)`
fn next_connect_deadline(
    fail_streak: u32,
    deadline: Option<Instant>,
    now: Instant,
) -> (Option<Instant>, Duration) {
    let active = deadline.filter(|t| *t > now).map(|t| t - now);
    let pause = backoff::plan_pause(fail_streak, active);
    match active {
        Some(_) => (deadline, pause),
        None => (Some(now + pause), pause),
    }
}

impl EmailClient {
    pub fn new(config: EmailConfig) -> Self {
        Self {
            config,
            imap_session: None,
            imap_socket: None,
            selected_folder: None,
            fail_streak: 0,
            reconnects: 0,
            connect_retry_after: None,
        }
    }

    /// Есть ли живая IMAP-сессия.
    pub fn is_connected(&self) -> bool {
        self.imap_session.is_some()
    }

    /// Текущая серия неудач (для диагностических логов).
    pub fn fail_streak(&self) -> u32 {
        self.fail_streak
    }

    /// Пауза для ТЕКУЩЕЙ серии неудач (без изменения счётчика).
    pub fn backoff_delay(&self) -> Duration {
        backoff::delay_for_streak(self.fail_streak)
    }

    // Папка-псевдоним виртуальных писем релея и форма их uid (`rl-<envId>`) —
    // правило живёт в `vault_client::vault::relay` и проверяется мутациями
    // (`rust-relay-shape`), отсюда вызывается напрямую. Смысл правила на
    // границе IMAP: таких писем на сервере НЕТ, тело доставлено релеем и лежит
    // в кэше фронта. Раньше по «папке RELAY» шёл реальный SELECT («No such
    // folder»), ошибка считалась сбоем сессии -> reconnect-шторм, рассыпалась
    // общая сессия и висела отправка (маркер оставался красным, хотя письмо
    // дошло релеем). Пустой FETCH по uid `rl-…` вызывающий принимал за
    // рассинхрон. Фронт это правило ветвлением не дублирует.

    /// Разделение «нет такой папки» и сетевого сбоя. Папки берутся из
    /// настроек и могут отсутствовать на сервере (`select RELAY failed:
    /// [CLIENTBUG] SELECT No such folder`). Это НЕ сетевая неудача: TCP жив,
    /// TLS жив, авторизация прошла — просто ящик не создан/удалён.
    ///
    /// Зачем отдельная проверка (живой тест, телефон X50, 0.1.211, 04.10.2026):
    /// клиент считал такую ошибку полноценным сетевым сбоем, звал
    /// `note_failure()`, растил streak и уходил в backoff на 60с. За 110с
    /// наблюдения — 59 записей «imap: reconnect deferred» при streak≈60 и
    /// всего 8 ФАКТИЧЕСКИХ переподключений. То есть на отсутствующую папку
    /// тратилось столько же ресурсов, сколько на реальный сетевой обрыв:
    /// лестница backoff не отличала «сеть упала» от «папки нет».
    ///
    /// Проверяется ВЕСЬ цепочка источников (`source()`), а не только верхний
    /// контекст: ошибка SELECT оборачивается в `anyhow::Context` («select
    /// {folder} failed: …»), и верхний слой сам по себе не содержит признака.
    /// Регистр не важен — провайдеры пишут по-разному.
    pub fn is_missing_folder_error(err: &anyhow::Error) -> bool {
        // Только вывод цепочки в строки: anyhow-обёртки ядро не знает, а
        // решение (таблица формулировок + правило «считается ЛЮБОЕ звено») —
        // в `vault_client::vault::imap_dialect`, мутации `rust-imap-dialect`.
        let whole = format!("{err:?}");
        let mut sources = Vec::new();
        let mut src: Option<&(dyn std::error::Error + 'static)> = err.source();
        while let Some(e) = src {
            sources.push(e.to_string());
            src = e.source();
        }
        imap_dialect::failure_of(&whole, &sources) == imap_dialect::ImapFailure::MailboxAbsent
    }

    /// Засчитать неудачу в лестнице backoff; вернуть паузу до следующей попытки.
    pub fn note_failure(&mut self) -> Duration {
        self.fail_streak = self.fail_streak.saturating_add(1);
        // ДЕДЛАЙН МОНОТОННЫЙ: новая неудача НЕ передвигает его вперёд.
        //
        // Зачем: прежний код писал `connect_retry_after = now + delay` на КАЖДОЙ
        // неудаче. При активном фаст-пути (тик каждые ~3мс, пока сессии нет)
        // дедлайн непрерывно сдвигался вперёд, поэтому пауза НИКОГДА не
        // истекала: ensure_connected() вечно возвращал «IMAP connect backoff
        // active», а reconnect_imap_rate_limited() вечно писал «deferred».
        // На живом тесте (телефон X50, 04.10, 0.1.210) это выглядело как
        // 32 «reconnect deferred» за 40с при streak=492 и НУЛЕ успешных
        // подключений — livelock номер два, уже без шторма TCP, но с тем же
        // корнем: сессия никогда не строилась.
        //
        // Теперь: активная (ещё не истёкшая) пауза НЕ продлевается — новые
        // неудачи лишь считаются в streak, но дедлайн остаётся тем, что был
        // назначен ПЕРВОЙ неудачей серии. Иначе серия снова уводит дедлайн
        // вперёд и он не истекает никогда (ровно тот же livelock).
        // Когда паузы нет (первая неудача серии / предыдущая истекла) —
        // назначаем now + delay. Успех через note_success() сбрасывает всё.
        let now = Instant::now();
        let (deadline, remaining) =
            next_connect_deadline(self.fail_streak, self.connect_retry_after, now);
        self.connect_retry_after = deadline;
        remaining
    }

    /// Успех — лестница backoff сброшена, следующий сбой снова начнётся с 2с.
    pub fn note_success(&mut self) {
        self.fail_streak = 0;
        self.connect_retry_after = None;
    }

    /// Подключиться ТОЛЬКО если сессии ещё нет.
    ///
    /// Зачем: IDLE-мониторы зовут это каждый тик (7с). Раньше они вызывали
    /// connect_imap() безусловно — то есть КАЖДЫЕ 7 секунд создавали новое
    /// TCP+TLS+login-соединение и печатали «imap: connected», даже когда
    /// старое было живо. Это и есть постоянный шторм подключений в logcat
    /// (батарея/трафик/риск троттлинга провайдера). Теперь соединение
    /// переиспользуется, а пересоздаётся только при реальном обрыве.
    pub async fn ensure_connected(&mut self) -> Result<()> {
        if self.imap_session.is_some() {
            return Ok(());
        }
        // Активная пауза после серии неудач: не идём к провайдеру раньше времени.
        if let Some(t) = self.connect_retry_after {
            if Instant::now() < t {
                return Err(anyhow::anyhow!("IMAP connect backoff active"));
            }
        }
        match self.connect_imap().await {
            Ok(()) => {
                self.note_success();
                Ok(())
            }
            Err(e) => {
                // Ошибка «нет такой папки» — не сетевая: не засчитываем её в
                // лестницу backoff (streak остаётся, дедлайн не продлевается).
                // Иначе удалённый/несуществующий ящик из настроек папок
                // выжигал бы streak до плато 60с и ронял реальные обновления.
                if Self::is_missing_folder_error(&e) {
                    log::info!(
                        "imap: connect attempt reported missing folder \
                         (no streak, no backoff): {e}"
                    );
                    return Err(e);
                }
                let delay = self.note_failure();
                log::warn!(
                    "imap: connect failed (streak={}, next attempt in {}s): {e}",
                    self.fail_streak,
                    delay.as_secs()
                );
                Err(e)
            }
        }
    }

    /// Establish a TLS IMAP connection and log in. The session is kept alive in
    /// state so subsequent commands reuse it.
    pub async fn connect_imap(&mut self) -> Result<()> {
        let tls = TlsConnector::builder()
            .build()
            .context("Failed to create TLS connector")?;
        self.connect_imap_with_tls(&tls)
    }

    fn connect_imap_with_tls(&mut self, tls: &TlsConnector) -> Result<()> {
        // Ручное соединение вместо imap::connect(): imap::connect() внутри себя
        // делает TcpStream::connect + TLS handshake, но НЕ ставит таймаут на
        // чтение/запись. BufStream-обёртка imap-крейта читает блокирующим
        // read() — при зависшем/заторможенном сервере (троттлинг Gmail,
        // рассинхрон сессии) вызов висит ВЕЧНО, окно перестаёт отвечать на
        // всё. Таймаут read/write 30 с даёт
        // Err, который существующий reconnect-путь уже умеет обрабатывать.
        // Сам TcpStream::connect без таймаута висит по системному TCP-таймауту
        // (минуты) — кнопка входа показывает «…» и «вход не проходит».
        //
        // HAPPY EYEBALLS (обязательно): getaddrinfo отдаёт AAAA (IPv6) ПЕРВЫМ,
        // а многие сети (российские провайдеры, корпоративные/гостевые Wi-Fi)
        // раздают IPv6-адрес БЕЗ рабочего маршрута наружу. Взять `.next()` —
        // значит уйти в чёрную дыру IPv6 и упасть по таймауту, хотя IPv4 в той
        // же сети работает (реальный кейс: телефон X50, imap.yandex.com — IPv6
        // 100% потерь, IPv4 9мс). Поэтому перебираем ВСЕ адреса: сначала IPv4,
        // затем IPv6, каждый с коротким таймаутом 5с.
        let host = self.config.imap_server.clone();
        let port = self.config.imap_port;
        let mut addrs: Vec<std::net::SocketAddr> = (host.as_str(), port)
            .to_socket_addrs()
            .context("Failed to resolve IMAP host")?
            .collect();
        if addrs.is_empty() {
            anyhow::bail!("No addresses for IMAP host");
        }
        addrs.sort_by_key(|a| u8::from(a.is_ipv6()));
        let mut tcp: Option<TcpStream> = None;
        let mut last_err = String::new();
        for a in &addrs {
            match TcpStream::connect_timeout(a, std::time::Duration::from_secs(5)) {
                Ok(s) => {
                    log::info!("imap: connected to {a}");
                    tcp = Some(s);
                    break;
                }
                Err(e) => {
                    log::warn!("imap: connect to {a} failed: {e}");
                    last_err = format!("{a}: {e}");
                }
            }
        }
        let tcp = tcp.ok_or_else(|| {
            anyhow::anyhow!(
                "Failed to connect to IMAP server (tried {} address(es); last: {})",
                addrs.len(),
                last_err
            )
        })?;
        let timeout = std::time::Duration::from_secs(30);
        tcp.set_read_timeout(Some(timeout))
            .context("Failed to set read timeout")?;
        tcp.set_write_timeout(Some(timeout))
            .context("Failed to set write timeout")?;
        // Клон TCP ДО TLS-оборачивания: разделяет тот же underlying fd, поэтому
        // shutdown(Both) на клоне разрывает соединение, заблокированное внутри
        // TLS-читателя (нужно для реального таймаута полного скана, см. imap_socket).
        // Fail-closed: если клон не сделан — не держим сессию без ручки отмены,
        // иначе зависший read снова стал бы неотменяемым.
        let cancel_socket = tcp
            .try_clone()
            .context("Failed to clone IMAP TCP handle for cancellation")?;
        let ssl_stream = tls
            .connect(&self.config.imap_server, tcp)
            .context("Failed TLS handshake")?;

        let client = imap::Client::new(ssl_stream);
        // Как представлять ящик при LOGIN — решение провайдера, оно в ядре
        // (`vault_client::vault::imap_dialect::imap_login_for`, мутации
        // `rust-imap-dialect`): Яндекс режет логин с доменом-алиасом
        // (koanmak@ya.com -> AUTHENTICATIONFAILED), хотя тот же ящик
        // принимается как «koanmak».
        let imap_login = imap_dialect::imap_login_for(&self.config.email);
        let session = client
            .login(&imap_login, &self.config.password)
            .map_err(|e| anyhow::anyhow!("IMAP login failed: {}", e.0))?;

        // Ручку отмены храним ТОЛЬКО при живых сессии И сокете — пара синхронна.
        self.imap_session = Some(session);
        self.imap_socket = Some(cancel_socket);
        self.selected_folder = None;
        Ok(())
    }

    /// Один LIST-запрос вместо трёх: находим специальные папки за один
    /// round-trip. Что считать спамом/«письмами себе»/служебной папкой решает
    /// ядро (`vault_client::vault::mailbox_names`, мутации
    /// `rust-mailbox-names`): тот же классификатор видят полный скан,
    /// инкрементальный путь и слушатель CLI — иначе они расходятся молча
    /// (в CLI, например, не было «letters to myself»).
    fn find_special_folders(&mut self) -> mailbox_names::MailboxMap {
        let mut out = mailbox_names::MailboxMap::default();
        let session = match self.imap_session.as_mut() {
            Some(s) => s,
            None => return out,
        };
        let list = match session.list(None, Some("*")) {
            Ok(l) => l,
            Err(_) => return out,
        };
        for item in list.iter() {
            if item.name().is_empty() {
                continue;
            }
            out.absorb(&custom_attrs(item.attributes()), item.name());
        }
        out
    }

    /// Переустановить IMAP-соединение (сервер оборвал его — idle-таймаут,
    /// сетевой сбой). Конфиг уже хранится в клиенте, поэтому можно просто
    /// заново подключиться без участия UI.
    pub async fn reconnect_imap(&mut self) -> Result<()> {
        self.reconnects = self.reconnects.saturating_add(1);
        // Лог ровно ОДИН раз на реальное переподключение, с номером и причиной:
        // при шторме видно «imap: reconnect #N (streak=…)», а не сотни
        // безликих «imap: connected». Успех/провал самого коннекта пишет
        // connect_imap (connected / connect to … failed).
        log::info!(
            "imap: reconnect #{} (streak={})",
            self.reconnects,
            self.fail_streak
        );
        if let Some(mut session) = self.imap_session.take() {
            let _ = session.logout();
        }
        // Ручку отмены убираем вместе с сессией (см. imap_socket): иначе клон
        // удержал бы закрытое TCP-соединение.
        self.imap_socket = None;
        self.connect_imap().await
    }

    /// Fetch recent messages. Folder strategy: ONLY
    /// INBOX + Junk. Sent is NEVER read: the sender's copies are found in
    /// Junk/INBOX (Gmail self-BCC behaviour) or not needed (outgoing messages
    ///
    /// Прод-обёртка с боевым бюджетом 30с. Вся логика — в `fetch_messages_with_timeout`.
    pub async fn fetch_messages(&mut self) -> Result<Vec<EmailMessage>> {
        self.ensure_connected().await?;
        self.fetch_messages_with_timeout(Duration::from_secs(30))
            .await
    }

    /// Полный скан с РЕАЛЬНЫМ дедлайном (budget).
    ///
    /// Проблема, которую это чинит: весь wire-обмен imap-крейта — синхронный
    /// блокирующий `read_until`. Прежний `fetch_messages` был `async`, но его тело
    /// (LIST → SELECT → UID SEARCH → UID FETCH по папкам → SELECT INBOX) не содержало
    /// ни одного `.await`, т.е. целиком блокировало ОС-поток рантайма. Обёртка
    /// `tokio::time::timeout(30s, future)` на такой future бессмысленна: по истечении
    /// таймер не может опроситься, пока поток заблокирован. Per-read timeout не
    /// ограничивает общий бюджет при drip-ответах. Это воспроизводимо на локальном
    /// TLS-IMAP; причинность исторического эпизода Gmail не установлена.
    ///
    /// Решение: весь скан выполняется в `spawn_blocking` на ЗАХВАЧЕННОЙ (owned) сессии,
    /// а JoinHandle оборачивается в `timeout(budget)`. По истечении вызываем
    /// `imap_socket.shutdown(Both)` — это закрывает настоящий TCP и немедленно
    /// будит заблокированный `read_until` (ConnectionLost), воркер завершается.
    /// Только тогда таймаут настоящий и прерывает реальный I/O.
    ///
    /// Возврат сессии: на успех — восстанавливаем сессию и клон сокета; на ошибке
    /// (в т.ч. таймаут) — сессия/клон сброшены БЕЗ logout (logout битого пира —
    /// ещё одна запись, которая сама может зависнуть). Повторное использование
    /// слота после дропа возможно: следующий вызов ensure_connected построит новую.
    pub async fn fetch_messages_with_timeout(
        &mut self,
        budget: Duration,
    ) -> Result<Vec<EmailMessage>> {
        self.selected_folder = None;
        // Ручку отмены и сессию забираем ДО старта воркера: shutdown и restore
        // делаем на &mut self вне blocking-потока. Сессия без сокета — не отменяема,
        // поэтому такой скан честно отказываемся запускать (fail-closed).
        let session = self
            .imap_session
            .take()
            .context("Not connected to IMAP server")?;
        let mut cancellation = ImapScanCancellation(Some(
            self.imap_socket
                .take()
                .context("IMAP session missing cancellation handle (imap_socket)")?,
        ));

        // Сам full-scan целиком — в blocking-потоке на owned-сессии. LIST тоже
        // внутри: дедлайн покрывает весь путь, не только UID FETCH. Воркер ВСЕГДА
        // возвращает (session, Result): на успех вызывающий восстановит сессию в
        // паре с сокетом, на провал/таймаут — выбросит (сессия уже None). Тест ловит
        // именно факт завершения воркера после shutdown.
        let mut worker = tokio::task::spawn_blocking(move || {
            let (session, result) = full_scan_on_session(session);
            (session, result)
        });

        // deadline = spawn_blocking + реальный сокет: по истечении shutdown рвёт
        // настоящий blocked read, воркер гарантированно завершается (не detached).
        match tokio::time::timeout(budget, &mut worker).await {
            // Воркер успел: результат валиден.
            Ok(Ok((session, result))) => match result {
                Ok(messages) => {
                    // Успех — восстанавливаем и сессию, и сокет в паре.
                    self.imap_session = Some(session);
                    self.imap_socket = cancellation.0.take();
                    self.selected_folder = Some("INBOX".to_string());
                    Ok(messages)
                }
                Err(e) => {
                    // Реальная ошибка I/O/парсинга — не partial-success. Сессию и
                    // сокет выбрасываем БЕЗ logout (битый пир). Воркер вернул
                    // session по значению — он дропнется здесь, TCP закроется.
                    drop(session);
                    Err(e)
                }
            },
            Ok(Err(join_err)) => {
                // Паника воркера — соединение в неизвестном состоянии. Рвём сокет
                // (страховка) и бросаем.
                Err(anyhow::anyhow!("full scan worker panicked: {join_err}"))
            }
            Err(_elapsed) => {
                // Настоящий таймаут: рвём TCP, чтобы заблокированный read_until
                // немедленно вернулся и поток вышел из spawn_blocking. Клон сокета
                // (cancel_socket) здесь же и уходит в drop — он разделял fd с
                // сессией, shutdown уже закрыл соединение. Сессия остаётся None:
                // late-воркер её НЕ reinstates (join больше не await'им).
                worker.abort(); // Also cancel a job that has not started yet.
                Err(anyhow::anyhow!(
                    "Full scan timed out after {}s (connection reset)",
                    budget.as_secs()
                ))
            }
        }
    }

    /// Fetch messages in one mailbox: either the most recent `limit`
    /// (first sync, no cursor) or everything with UID > `last_uid`
    /// (incremental poll). Returns the messages and the new high-water mark
    /// (max UID actually seen in this folder).
    fn fetch_folder_from(
        &mut self,
        folder: &str,
        last_uid: Option<u32>,
        limit: usize,
    ) -> Result<(Vec<EmailMessage>, u32)> {
        let session = self
            .imap_session
            .as_mut()
            .context("Not connected to IMAP server")?;

        // Нет такой папки → пустой результат и max_uid = 0. Ноль важен: пустой
        // результат НЕ продвигает курсор (см. collect() в fetch_newer), поэтому
        // пропущенный ящик не «отравляет» курсор и не заставляет клиент
        // переподключаться. Реальные ошибки сети идут в Err как раньше.
        if let Err(e) = session.select(folder) {
            let err = anyhow::anyhow!("select {folder} failed: {e}");
            if Self::is_missing_folder_error(&err) {
                eprintln!("[email] folder {folder} missing on server — skipped");
                return Ok((Vec::new(), 0));
            }
            return Err(err);
        }

        let uid_list = match last_uid {
            None => session.uid_search("ALL")?,
            // Диапазон X:* на Gmail НЕНАДЁЖЕН: при скоплении нескольких
            // писем после курсора (17 писем за день офлайна) он возвращал
            // ТОЛЬКО максимальный uid — середина диапазона (все письма
            // между курсором и max) терялась навсегда, чат пустел
            // (кейс 13.09: группа «Четыре», uid 1551-1567, получен один).
            // Надёжный путь: полный список ALL + клиентский фильтр
            // uid > last. Папка уже выбрана, ALL — один RTT, объём
            // копеечный (uid-числа). Self-валиддность проверок ниже
            // (UIDVALIDITY reset, max == last) сохраняется.
            Some(_last) => session.uid_search("ALL")?,
        };
        let raw_uids: Vec<u32> = uid_list.iter().copied().collect();
        let raw_max = raw_uids.iter().copied().max().unwrap_or(0);
        // САМОВОССТАНОВЛЕНИЕ: Gmail периодически ПЕРЕСОЗДАЁТ папку
        // Спама (автоочистка) — UIDVALIDITY меняется, UID'ы начинаются с 1.
        // Старый курсор (например 2963) оказывается ВПЕРЕДИ реального max
        // (например 69), и клиентский фильтр uid > last_uid навсегда
        // отбрасывает всё — инкрементальный фетч слепнет (входящие звонки в
        // Спаме не видны). Признак сброса: search вернул непустой список,
        // но его max ≤ курсора. Если max == курсор — это обычный «нет новых»
        // (quirk Gmail: X:* на пустом диапазоне возвращает max) — тихо.
        // Если max < курсор — пересканируем папку целиком и пере-семеним.
        if let Some(last) = last_uid {
            if !raw_uids.is_empty() && raw_max < last {
                eprintln!(
                    "[email] folder {folder}: cursor {last} AHEAD of mailbox max {raw_max} \
                     (UIDVALIDITY reset) — full re-scan, re-seeding cursor"
                );
                return self.fetch_folder_from(folder, None, limit);
            }
        }
        let mut uids: Vec<u32> = raw_uids
            .into_iter()
            .filter(|u| match last_uid {
                None => true,
                Some(last) => *u > last,
            })
            .collect();
        let max_uid = uids.iter().copied().max().unwrap_or(0);
        uids.sort_by(|a, b| b.cmp(a));
        if last_uid.is_none() {
            uids.truncate(limit);
        }

        let mut messages = Vec::new();
        if !uids.is_empty() {
            let uid_set = uids
                .iter()
                .map(|u| u.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let data = session
                .uid_fetch(&uid_set, "(UID FLAGS RFC822.HEADER RFC822.SIZE)")
                .with_context(|| format!("UID FETCH failed in folder {folder}"))?;
            for fetch in data.iter() {
                let uid = fetch.uid.unwrap_or_default().to_string();
                let flags = fetch.flags();
                let is_read = flags.iter().any(|f| matches!(f, imap::types::Flag::Seen));
                if let Some(header) = fetch.header() {
                    let header_str = String::from_utf8_lossy(header);
                    messages.push(EmailMessage {
                        id: uid,
                        from: mail_headers::value(&header_str, "From:")
                            .unwrap_or_else(|| "Unknown".to_string()),
                        to: mail_headers::value(&header_str, "To:")
                            .unwrap_or_else(|| "Unknown".to_string()),
                        subject: mail_headers::value(&header_str, "Subject:")
                            .unwrap_or_else(|| "(no subject)".to_string()),
                        date: mail_headers::value(&header_str, "Date:")
                            .unwrap_or_else(|| "Unknown".to_string()),
                        is_read,
                        folder: folder.to_string(),
                        message_id: mail_headers::value(&header_str, "Message-ID:")
                            .unwrap_or_default(),
                        size: fetch.size.unwrap_or(0),
                    });
                }
            }
        }

        messages.sort_by(|a, b| b.id.cmp(&a.id));
        Ok((messages, max_uid))
    }

    /// Incremental fetch: only messages NEWER than the per-folder UID cursors,
    /// then advance the cursors. First sync (empty cursors) does a full scan
    /// of the recent folders (like fetch_messages) and seeds the cursors.
    /// Polling the mailbox every 30s with a full re-scan was both wasteful and
    /// a Gmail-throttling trigger; with cursors a quiet inbox costs one UID
    /// SEARCH per folder instead of re-fetching the last 50-100 envelopes.
    /// Returns (new_messages, updated_cursors).
    pub async fn fetch_newer(
        &mut self,
        cursors: &HashMap<String, u32>,
    ) -> Result<(Vec<EmailMessage>, HashMap<String, u32>)> {
        let folders = self.find_special_folders();
        eprintln!(
            "[email] fetch_newer: junk={:?} all={:?} cursors_junk={:?}",
            folders.junk,
            folders.all,
            cursors.get("JUNK")
        );
        let mut new_cursors = cursors.clone();
        // Дедуп по Message-ID внутри одного батча: одно письмо может лежать
        // в двух папках (провайдер положил в INBOX, потом перенёс в Спам).
        // Ключ дедупа — message_id + папка: копия из ДРУГОЙ папки не
        // глотается, а отдаётся фронту — там она «оживит» запись, чей
        // старый (INBOX, uid) стал мёртвым после переноса письма.
        let mut seen: HashSet<String> = HashSet::new();
        let mut messages: Vec<EmailMessage> = Vec::new();

        let mut collect = |_folder: &str, fallback: &str, msgs: Vec<EmailMessage>, max_uid: u32| {
            // Пустой результат НЕ продвигает курсор: uid_search мог вернуть
            // пусто из-за троттлинга/рассинхрона сессии, и запись 0
            // «отравляла» папку — инкремент от 0 при следующих поллингах
            // тоже возвращал пусто (Zoho), чаты пустели навсегда.
            // Курсор движется только при реально полученных письмах.
            if max_uid > 0 {
                new_cursors.insert(fallback.to_string(), max_uid);
            }
            if max_uid == 0 {
                return; // empty folder — nothing new
            }
            for m in msgs {
                // Ключ дедупа = message_id + папка (folder — String
                // с serde-default «INBOX», пустым не бывает).
                let dedup_key = format!("{}|{}", m.message_id, m.folder);
                if !m.message_id.is_empty() && !seen.insert(dedup_key) {
                    continue;
                }
                messages.push(m);
            }
        };

        // INBOX — всегда (основной источник входящих).
        match self.fetch_folder_from("INBOX", cursors.get("INBOX").copied(), 100) {
            Ok((msgs, max)) => collect("INBOX", "INBOX", msgs, max),
            Err(e) => eprintln!("[email] INBOX incremental fetch failed: {e}"),
        }

        // Спам — всегда: Gmail кладёт шифрописьма в Junk.
        // Важно: имя папки Спама в IMAP (modified UTF-7) МЕНЯЕТСЯ между
        // сессиями (Gmail encoding variance). Ключ курсора для Junk — всегда
        // "JUNK" (не имя папки), чтобы курсор переживал перезапуск.
        if let Some(junk) = &folders.junk {
            match self.fetch_folder_from(junk, cursors.get("JUNK").copied(), 50) {
                Ok((msgs, max)) => collect(junk, "JUNK", msgs, max),
                Err(e) => eprintln!("[email] Junk folder {junk} incremental fetch failed: {e}"),
            }
        }

        // «Письма себе» (mail.ru: INBOX/ToMyself) — эскроу-письмо Key Recovery
        // автосортировкой провайдера уезжает туда, минуя INBOX. Курсор "SELF".
        if let Some(selfl) = &folders.self_letters {
            match self.fetch_folder_from(selfl, cursors.get("SELF").copied(), 50) {
                Ok((msgs, max)) => collect(selfl, "SELF", msgs, max),
                Err(e) => eprintln!("[email] self-letters {selfl} incremental fetch failed: {e}"),
            }
        }

        // Вернуть сессию в INBOX — последующие вызовы ожидают её выбранной.
        let _ = self.imap_session.as_mut().map(|s| s.select("INBOX"));
        Ok((messages, new_cursors))
    }

    /// Fetch the body of a single message by UID, decoding quoted-printable so
    /// the Vault encrypted base64 block survives provider line wrapping.
    /// `folder` must match the mailbox the message lives in (UIDs are
    /// per-folder); defaults to INBOX.
    ///
    /// Returns Err (not Ok("")) when the body comes back empty: a desynced IMAP
    /// session can answer a UID FETCH with no literal, and the caller (lib.rs)
    /// treats Err as "reconnect + retry". Returning Ok("") used to poison the
    /// frontend body-cache permanently — invites/attachments/voice notes then
    /// rendered blank forever.
    pub async fn fetch_message_body(&mut self, uid: &str, folder: &str) -> Result<String> {
        // Виртуальное письмо релея / не-IMAP адрес: тела на сервере нет,
        // тело уже в кэше фронта. Пустой ответ БЕЗ ошибки — сессию не трогаем
        // (см. VIRTUAL_FOLDER и is_imap_uid).
        if relay::is_virtual_folder(folder) {
            eprintln!("[email] body fetch: virtual folder {folder} — skipped");
            return Ok(String::new());
        }
        if !relay::is_imap_uid(uid) {
            eprintln!("[email] body fetch: uid {uid:?} is not an IMAP uid — skipped");
            return Ok(String::new());
        }
        let session = self
            .imap_session
            .as_mut()
            .context("Not connected to IMAP server")?;

        // Всегда select (включая INBOX) — на новом соединении папка не выбрана.
        // ошибка select БОЛЬШЕ не игнорируется. Пример: select
        // Спама упал → uid_fetch по совпавшему ЧИСЛУ uid вытянул тело ЧУЖОГО
        // письма из INBOX (100КБ рассылка) → base64 невалиден → «decrypt
        // failed» навсегда (звонок при смахнутом приложении не показывался).
        // Также проверяем UIDVALIDITY? Достаточно Err: невозможно определить
        // папку — честный Err (caller делает retry).
        let sel = match session.select(folder) {
            Ok(sel) => sel,
            Err(e) => {
                let err = anyhow::anyhow!("select {folder} failed: {e}");
                // Отсутствующая папка — не сетевой сбой и не рассинхрон:
                // reconnect+retry её не создаст, вызывающий в lib.rs будет
                // повторять попытки и в итоге уйдёт в backoff на 60с
                // (шторм реконнектов, телефон X50, 04.10.2026). Возвращаем
                // пустое тело БЕЗ Err — цикл пропустит эту папку и пойдёт
                // дальше. Отличие от «теряем письмо»: здесь письма в папке
                // физически нет, пустой кэш тела корректен.
                if Self::is_missing_folder_error(&err) {
                    eprintln!("[email] body fetch: folder {folder} missing — skipped");
                    let _ = session.select("INBOX");
                    return Ok(String::new());
                }
                return Err(err);
            }
        };
        // Папки берутся из настроек и могут отсутствовать на сервере (удалены,
        // не созданы провайдером). Это НЕ рассинхрон сессии: переподключение
        // не поможет — папки всё так же нет. Пустое тело из-за РЕАЛЬНОГО
        // рассинхрона по-прежнему даёт Err (проверка body.is_empty() ниже),
        // чтобы вызывающий всё-таки сделал reconnect и повторил.
        if sel.exists == 0 {
            anyhow::bail!("select {folder}: mailbox empty (select failed silently?)");
        }

        let mut body = String::new();
        let fetch_res = session.uid_fetch(uid, "(RFC822.TEXT)");
        if let Ok(data) = fetch_res {
            for fetch in data.iter() {
                if let Some(text) = fetch.text() {
                    body = mail_codec::quoted_printable(&String::from_utf8_lossy(text));
                    break;
                }
            }
        }

        // Пустое тело ОДНОГО uid — то же различие, что и в fetch_bodies: письмо
        // ушло из папки (курсор мёртв, сессия жива — отдаём пусто без ошибки)
        // или FETCH молчит при живом письме (рассинхрон — Err на reconnect).
        // Проверка — до возврата в INBOX, пока выбрана нужная папка.
        //
        // Тот же контракт, что и в батче (см. absent_bodies): Ok("") = «этого
        // тела не будет никогда», Err = «повтори после reconnect». Фронт по
        // Ok("") кэширует негатив и перестаёт переспрашивать письмо каждый тик.
        let mut desync = false;
        if body.is_empty() {
            let probe = [uid.to_string()];
            match Self::uids_absent(session, &probe) {
                Ok(absent) if absent.is_empty() => desync = true,
                Ok(_) => {
                    eprintln!("[email] body fetch: uid {uid} in {folder} отсутствует на сервере — не рассинхрон");
                }
                Err(e) => return Err(e),
            }
        }

        // Вернуть сессию в INBOX.
        if folder != "INBOX" {
            let _ = session.select("INBOX");
        }

        if desync {
            anyhow::bail!("Empty body for uid {uid} in {folder} (session desync?)");
        }
        Ok(body)
    }

    /// Скопировать письмо из его папки (Спам/«Письма себе»/др.) во INBOX.
    /// Безопасный COPY: оригинал НЕ удаляется (нет риска потерять письмо при
    /// сбое). Эскроу-письмо восстановления должно лежать в папке, которую
    /// провайдер не чистит, — иначе через ~30 дней восстановление станет
    /// невозможным.
    pub async fn copy_to_inbox(&mut self, folder: &str, uid: &str) -> Result<(), String> {
        let session = self
            .imap_session
            .as_mut()
            .ok_or_else(|| "Not connected to IMAP server".to_string())?;
        session
            .select(folder)
            .map_err(|e| format!("select {folder} failed: {e}"))?;
        let _ = session.uid_copy(uid, "INBOX");
        let _ = session.select("INBOX");
        Ok(())
    }

    /// Те из uid, которых в ВЫБРАННОЙ папке НЕТ. `UID SEARCH UID <set>` отвечает
    /// номерами найденных писем: ушедшие письма (перенесены, удалены, утонули в
    /// спам-очистке) дают пустой ответ — и это НЕ рассинхрон сессии. Не отвеченный
    /// uid — письмо ушло, его тело не появится никогда (см. `absent_bodies`).
    ///
    /// Без этого различия мёртвый курсор гонял почтовый цикл по кругу: пустой
    /// FETCH считался поломкой соединения, вызывающий делал reconnect и повторял
    /// ТОТ ЖЕ батч. Замер на стенде 22.10 (папка Gmail с пятью исчезнувшими
    /// письмами): 32 переподключения в минуту, живых писем не дождаться.
    fn uids_absent(
        session: &mut Session<TlsStream<TcpStream>>,
        uids: &[String],
    ) -> Result<Vec<String>> {
        let found = session
            .uid_search(&format!("UID {}", uids.join(",")))
            .context("uid_search existence check failed")?;
        Ok(uids
            .iter()
            .filter(|u| {
                let Ok(n) = u.trim().parse::<u32>() else {
                    return true;
                };
                !found.contains(&n)
            })
            .cloned()
            .collect())
    }

    /// Fetch bodies of many messages from one mailbox in a batch: select the
    /// folder once, then UID FETCH each id. The UI previously fetched bodies
    /// one-by-one (each call re-selecting the folder) — dozens of round-trips
    /// made the chat look empty for a minute.
    pub async fn fetch_bodies(
        &mut self,
        uids: &[String],
        folder: &str,
    ) -> Result<Vec<(String, String)>> {
        // Одна виртуальная папка релея или батч из одних безадресных uid —
        // на IMAP-сервере такого нет. Пустой результат БЕЗ ошибки: иначе
        // lib.rs считал это рассинхроном и рвал живую IMAP-сессию
        // (см. VIRTUAL_FOLDER/is_imap_uid). Но пустой результат обязан быть
        // ОТЛИЧЕН от «не знаю» — иначе фронт повторяет запрос каждый тик
        // (см. absent_bodies). Поэтому: каждый запрошенный uid возвращается
        // записью с пустым телом = «тела не будет никогда».
        if relay::is_virtual_folder(folder) {
            eprintln!("[fetch_bodies] folder={folder} virtual — skipped");
            return Ok(body_absence::absent_bodies(uids));
        }
        let real_uids: Vec<String> = uids
            .iter()
            .filter(|u| relay::is_imap_uid(u))
            .cloned()
            .collect();
        let pseudo_uids: Vec<String> = uids
            .iter()
            .filter(|u| !relay::is_imap_uid(u))
            .cloned()
            .collect();
        if real_uids.is_empty() {
            eprintln!(
                "[fetch_bodies] folder={folder} requested={} but no real IMAP uids — skipped",
                uids.len()
            );
            return Ok(body_absence::absent_bodies(uids));
        }
        let uids = real_uids.as_slice();
        let session = self
            .imap_session
            .as_mut()
            .context("Not connected to IMAP server")?;

        // ВСЕГДА select(folder), включая INBOX: на новом соединении (теперь
        // каждый fetch_bodies — отдельный клиент) папка не выбрана, uid_fetch
        // без select возвращает пусто.
        //
        // Отсутствующая папка — не рассинхрон: без проверки ошибки select все
        // uid_fetch ниже вернули бы пусто, сработал bail «Empty body for ALL N
        // uids», и вызывающий в lib.rs пошёл переподключаться по кругу
        // (шторм реконнектов, телефон X50, 04.10.2026). Отдаём пустой батч
        // без Err — цикл пропустит папку. Реальная ошибка сети — в Err.
        //
        // Пометка «никогда» здесь корректна в границах СЕССИИ: имена папок
        // приходят из настроек и переоткрываются на каждом подключении, поэтому
        // ключ `folder:uid` на новом соединении другой и негатив не переиспользуется
        // (Gmail меняет modified UTF-7 имя спама между сессиями — письмо всё
        // равно было недостижимо, раз папка не SELECTится).
        if let Err(e) = session.select(folder) {
            let err = anyhow::anyhow!("select {folder} failed: {e}");
            if Self::is_missing_folder_error(&err) {
                eprintln!("[fetch_bodies] folder={folder} missing on server — skipped");
                let mut all = body_absence::absent_bodies(uids);
                all.extend(body_absence::absent_bodies(&pseudo_uids));
                return Ok(all);
            }
            return Err(err);
        }

        let mut out = Vec::with_capacity(uids.len());
        let mut empty_uids: Vec<String> = Vec::new();
        for uid in uids {
            let mut body = String::new();
            if let Ok(data) = session.uid_fetch(uid, "(RFC822.TEXT)") {
                for fetch in data.iter() {
                    if let Some(text) = fetch.text() {
                        body = mail_codec::quoted_printable(&String::from_utf8_lossy(text));
                        break;
                    }
                }
            }
            // Пустое тело одного uid НЕ должно обрывать весь батч: провайдер
            // переносит письмо INBOX→Спам после индексации, и uid в старой
            // папке остаётся мёртвым навсегда. Раньше первый такой uid
            // ронял весь запрос (break + bail!) — и тела всех остальных
            // писем папки не загружались до полного рескана. Мёртвые uid
            // пропускаем и собираем отдельно; живые тела отдаём.
            if body.is_empty() {
                empty_uids.push(uid.clone());
                continue;
            }
            out.push((uid.clone(), body));
        }
        eprintln!(
            "[fetch_bodies] folder={folder} requested={} returned={} empty_uids={:?}",
            uids.len(),
            out.len(),
            empty_uids
        );

        // «Все тела пустые» — это два разных мира, и путать их нельзя:
        //   · письма УШЛИ из папки (перенос, очистка, спам-очистка) — курсор
        //     мёртв, сессия жива. Ошибки нет: иначе вызывающий переподключается
        //     и вечно повторяет тот же батч (шторм реконнектов).
        //   · сессия правда рассинхронизирована — письмо в папке есть, но FETCH
        //     молчит. Тогда Err, чтобы lib.rs сделал reconnect и повторил.
        // Различает серверный вопрос UID SEARCH, пока папка ещё выбрана.
        // Мёртвые uid при этом помечаем окончательными — по этой пометке фронт
        // перестаёт перепрашивать их на каждом поллинге (absent_bodies).
        let (dead, desync) = if empty_uids.is_empty() {
            (Vec::new(), false)
        } else {
            match Self::uids_absent(session, &empty_uids) {
                Ok(absent) => {
                    if !absent.is_empty() {
                        eprintln!(
                            "[fetch_bodies] folder={folder}: {n} uid отсутствуют на сервере — мёртвый курсор, не рассинхрон",
                            n = absent.len()
                        );
                    }
                    body_absence::classify_empty_batch(out.len(), &empty_uids, &absent)
                }
                Err(e) => return Err(e),
            }
        };

        if folder != "INBOX" {
            let _ = session.select("INBOX");
        }

        if desync {
            anyhow::bail!(
                "Empty body for ALL {n} uids in {folder} (session desync?)",
                n = empty_uids.len()
            );
        }
        out.extend(body_absence::absent_bodies(&dead));
        out.extend(body_absence::absent_bodies(&pseudo_uids));
        Ok(out)
    }

    pub async fn send_email(&mut self, to: &str, subject: &str, body: &str) -> Result<()> {
        self.send_email_with_id(to, subject, body, None).await
    }

    /// Отправка с явным Message-ID (download-on-demand): мета-сообщение
    /// ссылается на data-письмо по Message-ID, поэтому тот должен быть
    /// известен ДО отправки. Нейтральный вид (<vault-...@dom>) не выдаёт
    /// больше информации, чем UUID, генерируемый провайдером.
    pub async fn send_email_with_id(
        &mut self,
        to: &str,
        subject: &str,
        body: &str,
        message_id: Option<&str>,
    ) -> Result<()> {
        let from_mailbox: Mailbox = self.config.email.parse().context("Invalid sender email")?;
        let to_mailbox: Mailbox = to.parse().context("Invalid recipient email")?;

        let mut builder = Message::builder()
            .from(from_mailbox)
            .to(to_mailbox)
            .subject(subject)
            .header(ContentType::TEXT_PLAIN);
        if let Some(mid) = message_id {
            builder = builder.message_id(Some(mid.to_string()));
        }
        let email = builder
            .body(mail_codec::fold_lines(body))
            .context("Failed to build email")?;

        let creds = Credentials::new(self.config.email.clone(), self.config.password.clone());

        // Яндекс SMTP — порт 465 (SMTPS: TLS сразу, без STARTTLS). Для порта
        // 465 нужен relay (TLS), для 587 — starttls_relay.
        // всегда делал starttls_relay даже на 465 — Яндекс ждал TLS-рукопожатие,
        // а клиент начинал с STARTTLS-команды → соединение рвалось, «Failed to
        // send email».
        let transport_builder = if self.config.smtp_port == 465 {
            AsyncSmtpTransport::<Tokio1Executor>::relay(&self.config.smtp_server)?
                .port(self.config.smtp_port)
        } else {
            AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&self.config.smtp_server)?
                .port(self.config.smtp_port)
        };
        let transport = transport_builder
            .credentials(creds)
            // 10с вместо 30с: при зависании SMTP сигнал звонка
            // (call_accept/answer) ждал 30с до ретрая — собеседник висел
            // в «Соединение…». 10с достаточно для штатной отправки.
            .timeout(Some(std::time::Duration::from_secs(10)))
            .build();

        transport
            .send(email)
            .await
            .context("Failed to send email")?;
        Ok(())
    }

    pub fn disconnect(&mut self) {
        if let Some(mut session) = self.imap_session.take() {
            let _ = session.logout();
        }
        self.imap_socket = None;
        self.selected_folder = None;
        self.fail_streak = 0;
        self.connect_retry_after = None;
    }

    // ── IMAP IDLE (Фаза 1.5 звонков) ────────────────────────────────────────
    // Серверный push вместо поллинга: IDLE блокируется, пока в выбранной
    // папке не появится письмо (или не истечёт таймаут). Сигналы call_*
    // доходят за ~1с вместо 3с ускоренного поллинга.
    //
    // ВАЖНО: вызывать только на ОТДЕЛЬНОМ EmailClient (слот 2 в lib.rs) —
    // IDLE держит сессию занятой, и пока идёт ожидание, команды поверх неё
    // невозможны. Основной клиент (поллинг/UI) не должен об этом знать.
    pub async fn idle_wait(&mut self, folder: &str, timeout: Duration) -> Result<IdleOutcome> {
        match self.idle_wait_once(folder, timeout).await {
            Ok(outcome) => {
                self.note_success();
                Ok(outcome)
            }
            Err(first_err) => {
                // Отсутствие папки — НЕ сетевая неудача: не растим streak и не
                // переподключаемся (лестница backoff остаётся для настоящих
                // обрывов). Цикл просто пропустит эту папку.
                if Self::is_missing_folder_error(&first_err) {
                    log::info!(
                        "imap: idle_wait skip — folder missing on server \
                         (no streak, no reconnect): {first_err}"
                    );
                    return Ok(IdleOutcome::TimedOut);
                }
                // Сервер оборвал IDLE-соединение (провайдер рвёт idle-сессии,
                // сетевой сбой) — переподключаемся и пробуем ещё раз.
                //
                // BACKOFF: раньше каждый вызов idle_wait при ошибке дёргал
                // reconnect_imap() без всякой паузы. В сочетании с двумя
                // параллельными IDLE-циклами на один аккаунт это давало
                // серию reconnect'ов раз в 1–2 секунды («imap: connected»
                // десятками строк в logcat). Теперь перед переподключением
                // выдерживается ступень лестницы 2с→5с→15с→30с→60с, а сам
                // reconnect_imap_rate_limited откладывает попытку, если
                // пауза ещё не истекла. Успех сбрасывает лестницу.
                let delay = self.note_failure();
                log::warn!(
                    "imap: idle_wait failed (streak={}, reconnect in {}s): {first_err}",
                    self.fail_streak,
                    delay.as_secs()
                );
                // max_wait = полный IDLE-таймаут: паузу ждать есть где, и она
                // не приведёт к выходу по таймауту вызывающего. При превышении
                // reconnect_imap_rate_limited сбросит битую сессию и вернёт
                // управление — восстановление доделает следующий тик.
                self.reconnect_imap_rate_limited(timeout).await?;
                match self.idle_wait_once(folder, timeout).await {
                    Ok(outcome) => {
                        self.note_success();
                        Ok(outcome)
                    }
                    Err(e) => Err(anyhow::anyhow!(
                        "IDLE retry failed after reconnect: {e} (original: {first_err})"
                    )),
                }
            }
        }
    }

    /// Переподключение с учётом лестницы backoff: если пауза после
    /// предыдущей неудачи ещё не истекла — ждём её остаток и только затем
    /// идём к провайдеру. Это ограничивает частоту реконнектов при серии
    /// сбоев (и не даёт «штормить» IMAP-сервер).
    ///
    /// Публичный метод: тем же ограниченным реконнектом пользуется быстрый
    /// путь звонков (email_fetch_incremental_fast), который дёргается из JS
    /// по таймеру — без лестницы серия сбоев давала бы новое TCP+TLS каждый
    /// тик (7с).
    pub async fn reconnect_imap_rate_limited(&mut self, max_wait: Duration) -> Result<()> {
        // СЕССИЮ ВЫБРАСЫВАЕМ ДО паузы, а не после неё.
        //
        // Это и есть фикс livelock'а, наблюдённого на телефоне 04.10
        // (0.1.209): «imap: connected» = 0 при streak=335 и
        // «backoff wait 59s before reconnect #4» каждые 15с. Прежний код
        // спал остаток паузы ВНУТРИ этой функции, а все вызывающие в lib.rs
        // оборачивали её в t_timeout(15s/20s). Пауза 60с туда физически не
        // помещалась → t_timeout срывал функцию ДО reconnect_imap(), битая
        // сессия оставалась в self.imap_session (is_some() == true), поэтому
        // даже ensure_connected() её не трогал. Следующий тик повторял то
        // же самое — восстановление становилось невозможным навсегда, и
        // клиент пил CPU каждые 15с вместо построения соединения.
        //
        // Теперь: битая сессия сбрасывается немедленно, поэтому любой
        // последующий путь (ensure_connected / fetch_*) увидит «нет сессии»
        // и построит соединение сам, когда пауза истечёт. Состояние после
        // обрыва таймаута — всегда восстановимое.
        if let Some(mut session) = self.imap_session.take() {
            let _ = session.logout();
        }
        self.imap_socket = None;
        if let Some(t) = self.connect_retry_after {
            let now = Instant::now();
            if now < t {
                let wait = t - now;
                // Пауза не помещается в бюджет вызывающего — НЕ спим здесь,
                // а отдаём управление: сессия уже сброшена, reconnect доделает
                // ближайший тик. Иначе снова выйдем по таймауту.
                if wait > max_wait {
                    log::info!(
                        "imap: reconnect deferred, backoff {}s left > caller budget {}s (session dropped, retry later)",
                        wait.as_secs(),
                        max_wait.as_secs()
                    );
                    return Err(anyhow::anyhow!(
                        "IMAP reconnect deferred: backoff {}s exceeds caller budget {}s",
                        wait.as_secs(),
                        max_wait.as_secs()
                    ));
                }
                log::info!(
                    "imap: backoff wait {}s before reconnect #{}",
                    wait.as_secs(),
                    self.reconnects + 1
                );
                tokio::time::sleep(wait).await;
            }
        }
        self.reconnect_imap().await
    }

    async fn idle_wait_once(&mut self, folder: &str, timeout: Duration) -> Result<IdleOutcome> {
        if self.imap_session.is_none() {
            self.connect_imap().await?;
            self.selected_folder = None;
        }
        let session = self
            .imap_session
            .as_mut()
            .context("Not connected to IMAP server")?;
        // SELECT делаем только при смене папки — это один round-trip.
        if self.selected_folder.as_deref() != Some(folder) {
            if let Err(e) = session.select(folder) {
                let err = anyhow::anyhow!("select {folder} failed: {e}");
                // Нет такой папки — это НЕ обрыв сети. Сессия жива, просто
                // ящик удалён/не создан. Возвращаем «таймаут без новых писем»:
                // IDLE-цикл просто пропустит эту папку, БЕЗ note_failure() и
                // БЕЗ переподключения. Иначе клиент на каждый несуществующий
                // ящик растил streak и уходил в backoff на 60с (X50, 0.1.211).
                if Self::is_missing_folder_error(&err) {
                    log::info!(
                        "imap: idle skip folder {folder} — no such folder on server \
                         (not a network failure, keeping session)"
                    );
                    return Ok(IdleOutcome::TimedOut);
                }
                return Err(err);
            }
            self.selected_folder = Some(folder.to_string());
        }
        let handle = session
            .idle()
            .map_err(|e| anyhow::anyhow!("IDLE command failed: {e}"))?;
        match handle
            .wait_with_timeout(timeout)
            .map_err(|e| anyhow::anyhow!("IDLE wait failed: {e}"))?
        {
            imap::extensions::idle::WaitOutcome::MailboxChanged => Ok(IdleOutcome::Changed),
            imap::extensions::idle::WaitOutcome::TimedOut => Ok(IdleOutcome::TimedOut),
        }
    }
}

// Dropping a JoinHandle alone does not stop a running spawn_blocking task.
// This guard shuts down the socket on deadline AND future cancellation.
struct ImapScanCancellation(Option<TcpStream>);

impl Drop for ImapScanCancellation {
    fn drop(&mut self) {
        if let Some(socket) = self.0.take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}
/// Тип папки по результату классификации одной LIST-записи.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FolderKind {
    Junk,
    SelfLetters,
    Other,
}

/// Строгая классификация LIST-имён: `LIST` обязателен и его ошибки НЕ глотаются.
/// Возвращает (junk, self_letters). Отличается от `find_special_folders` только
/// обработкой ошибок: find_special_folders при любой ошибке LIST возвращает
/// `None` (для обратной совместимости инкрементального пути), а здесь ошибка LIST
/// пробрасывается — полный скан не должен выдавать ложное «нет писем» при сбое.
fn list_special_folders_strict(
    session: &mut Session<TlsStream<TcpStream>>,
) -> Result<(Option<String>, Option<String>)> {
    let names = session
        .list(None, Some("*"))
        .map_err(|e| anyhow::anyhow!("LIST failed: {e}"))?;

    // Тот же классификатор, что у `find_special_folders` и у CLI:
    // `vault_client::vault::mailbox_names` (мутации `rust-mailbox-names`).
    let mut found = mailbox_names::MailboxMap::default();
    for name in names.iter() {
        if name.name().is_empty() {
            continue;
        }
        found.absorb(&custom_attrs(name.attributes()), name.name());
    }

    Ok((found.junk, found.self_letters))
}

/// Тело полного скана над &mut-сессией. Вынесено из `full_scan_on_session`,
/// чтобы тот гарантированно вернул сессию наружу (по значению) при любом исходе.
///
/// Полностью повторяет прежний `fetch_messages`: LIST → INBOX(250) → Junk(150) →
/// Self(100) → SELECT INBOX, dedup по непустому Message-ID без изменений,
/// лимиты/набор папок прежние (Sent/All НЕ читаются). Отличия от старого
/// поведения — только в обработке ошибок (см. тело): LIST и настоящий
/// I/O/timeout/parse в Junk/Self больше не прглатываются молча.
fn full_scan_body(session: &mut Session<TlsStream<TcpStream>>) -> Result<Vec<EmailMessage>> {
    // LIST — строго: сбой/таймаут на LIST пробрасываем, не делаем вид что папок нет.
    let (junk, self_letters) = list_special_folders_strict(session)?;

    // INBOX — строго: без писем в INBOX по сети/timeout это ошибка, не пустой Ok.
    let mut messages = scan_folder(session, "INBOX", 250)?;
    let mut seen: HashSet<String> = messages
        .iter()
        .filter(|m| !m.message_id.is_empty())
        .map(|m| m.message_id.clone())
        .collect();

    // Junk: необязательная папка может отсутствовать (пропускаем как раньше), но
    // настоящая ошибка I/O/timeout/parse пробрасывается — не green-partial-empty.
    if let Some(junk) = &junk {
        match scan_folder(session, junk, 150) {
            Ok(junk_msgs) => {
                for m in junk_msgs {
                    if !m.message_id.is_empty() && !seen.insert(m.message_id.clone()) {
                        continue;
                    }
                    messages.push(m);
                }
            }
            Err(e) if EmailClient::is_missing_folder_error(&e) => {
                log::info!("[email] full scan: junk folder {junk} missing, skipped: {e}");
            }
            Err(e) => return Err(e),
        }
    }

    // «Письма себе» — та же логика: отсутствие — пропуск, реальный сбой — ошибка.
    if let Some(selfl) = &self_letters {
        match scan_folder(session, selfl, 100) {
            Ok(self_msgs) => {
                for m in self_msgs {
                    if !m.message_id.is_empty() && !seen.insert(m.message_id.clone()) {
                        continue;
                    }
                    messages.push(m);
                }
            }
            Err(e) if EmailClient::is_missing_folder_error(&e) => {
                log::info!("[email] full scan: self-letters folder {selfl} missing, skipped: {e}");
            }
            Err(e) => return Err(e),
        }
    }

    // Вернуть сессию в INBOX — последующие вызовы ожидают её выбранной. Старый
    // код игнорировал результат этого select; на успехе всего скана делаем строго:
    // не смогли вернуть INBOX — скан неполноценен (дедлайн покрывает и этот шаг).
    session
        .select("INBOX")
        .map_err(|e| anyhow::anyhow!("final SELECT INBOX failed: {e}"))?;

    Ok(messages)
}

/// Полный скан на ЗАХВАЧЕННОЙ (owned) сессии. Выполняется в blocking-потоке
/// `fetch_messages_with_timeout`. Возвращает `(session, Result)`: сессия — ВСЕГДА,
/// чтобы вызывающий решил судьбу слота (восстановить на успех / выбросить на
/// провал/таймаут), а не оставить мусор в потоке.
fn full_scan_on_session(
    mut session: Session<TlsStream<TcpStream>>,
) -> (Session<TlsStream<TcpStream>>, Result<Vec<EmailMessage>>) {
    let result = full_scan_body(&mut session);
    (session, result)
}

/// Скан одной папки: SELECT → UID SEARCH ALL → UID FETCH (самые свежие `limit`).
/// Эквивалент прежнего `fetch_folder`, но работает над &mut-сессией (без доступа
/// к `self`), чтобы вызываться из blocking-потока. Парсинг писем и порядок
/// сортировки — без изменений (id DESC), поля EmailMessage совпадают с прежними.
fn scan_folder(
    session: &mut Session<TlsStream<TcpStream>>,
    folder: &str,
    limit: usize,
) -> Result<Vec<EmailMessage>> {
    // Папки из настроек — динамические. Отсутствие папки НЕ выглядит как сетевой
    // сбой: пустой результат, вызывающий цикл пропускает её. Реальные ошибки — Err.
    if let Err(e) = session.select(folder) {
        let err = anyhow::anyhow!("select {folder} failed: {e}");
        if EmailClient::is_missing_folder_error(&err) {
            eprintln!("[email] full scan: folder {folder} missing on server — skipped");
            return Ok(Vec::new());
        }
        return Err(err);
    }

    let message_ids = session
        .uid_search("ALL")
        .with_context(|| format!("uid_search in {folder} failed"))?;
    let mut messages = Vec::new();

    let mut uids: Vec<u32> = message_ids.iter().copied().collect();
    uids.sort_by(|a, b| b.cmp(a));
    uids.truncate(limit);

    // Один round-trip вместо поштучных uid_fetch. Ошибка батч-фетча
    // пробрасывается наверх (НЕ молчаливый пустой — иначе приложение молча
    // видело бы пустой ящик при реальном сбое).
    if !uids.is_empty() {
        let uid_set = uids
            .iter()
            .map(|u| u.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let data = session
            .uid_fetch(&uid_set, "(UID FLAGS RFC822.HEADER RFC822.SIZE)")
            .with_context(|| format!("UID FETCH failed in folder {folder}"))?;
        for fetch in data.iter() {
            let uid = fetch.uid.unwrap_or_default().to_string();
            let flags = fetch.flags();
            let is_read = flags.iter().any(|f| matches!(f, imap::types::Flag::Seen));

            if let Some(header) = fetch.header() {
                let header_str = String::from_utf8_lossy(header);
                let from = mail_headers::value(&header_str, "From:")
                    .unwrap_or_else(|| "Unknown".to_string());
                let to = mail_headers::value(&header_str, "To:")
                    .unwrap_or_else(|| "Unknown".to_string());
                let subject = mail_headers::value(&header_str, "Subject:")
                    .unwrap_or_else(|| "(no subject)".to_string());
                let date = mail_headers::value(&header_str, "Date:")
                    .unwrap_or_else(|| "Unknown".to_string());
                let message_id =
                    mail_headers::value(&header_str, "Message-ID:").unwrap_or_default();

                messages.push(EmailMessage {
                    id: uid,
                    from,
                    to,
                    subject,
                    date,
                    is_read,
                    folder: folder.to_string(),
                    message_id,
                    size: fetch.size.unwrap_or(0),
                });
            }
        }
    }

    messages.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(messages)
}

#[cfg(test)]
#[path = "email/full_scan_tests.rs"]
mod full_scan_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// Регресс на livelock №2 (живой тест, телефон X50, 04.10.2026, 0.1.210):
    /// серия неудач не должна БЕСКОНЕЧНО отодвигать дедлайн следующего CONNECT.
    /// Прежний код писал `now + delay` на каждой неудаче, поэтому при
    /// фаст-пути (тик каждые ~3мс) пауза не истекала НИКОГДА: 32 «reconnect
    /// deferred» за 40с при streak=492 и нул успешных подключений.
    #[test]
    fn connect_deadline_is_not_extended_by_failure_series() {
        let t0 = Instant::now();
        // Первая неудача серии: пауза назначается по лестнице (streak=1 → 2с).
        let (mut deadline, remaining) = next_connect_deadline(1, None, t0);
        assert_eq!(remaining, Duration::from_secs(2));
        let first_deadline = deadline.expect("дедлайн назначен");

        // 500 неудач подряд, каждая через 3мс (тик фаст-пути). Дедлайн обязан
        // остаться ТОТ ЖЕ — иначе пауза не истекает никогда.
        for i in 2..=500u32 {
            let now = t0 + Duration::from_millis(3 * (i - 1) as u64);
            let (new_deadline, _) = next_connect_deadline(i, deadline, now);
            assert_eq!(
                new_deadline, deadline,
                "неудача #{i} передвинула дедлайн: {new_deadline:?} != {deadline:?}"
            );
            deadline = new_deadline;
        }
        assert_eq!(deadline, Some(first_deadline));

        // Спустя 2с пауза ИСТЕКАЕТ: следующая неудача назначает новую паузу.
        let after = first_deadline + Duration::from_millis(1);
        let (d2, r2) = next_connect_deadline(500, deadline, after);
        assert_eq!(r2, Duration::from_secs(60), "после истечения — плато 60с");
        assert!(d2 > deadline, "истёкшая пауза должна назначать новую");
    }

    /// Без предыдущей серии лестница идёт 2с → 5с → 15с → 30с → 60с (плато).
    /// Каждая ступень «начинается» после полного истечения предыдущей.
    #[test]
    fn backoff_ladder_then_plateau() {
        let t0 = Instant::now();
        let mut deadline: Option<Instant> = None;
        let mut offset = Duration::ZERO;
        for (streak, want) in [
            (1u32, 2u64),
            (2, 5),
            (3, 15),
            (4, 30),
            (5, 60),
            (6, 60),
            (99, 60),
        ] {
            let now = t0 + offset;
            let (d, r) = next_connect_deadline(streak, deadline, now);
            assert_eq!(r, Duration::from_secs(want), "ступень streak={streak}");
            deadline = d;
            offset = d.expect("дедлайн") - t0;
        }
    }

    /// note_success() обязан полностью сбрасывать лестницу backoff:
    /// после успеха deadline = None → паузы нет, и ensure_connected()
    /// сразу идёт к провайдеру (лестница начинается заново с 2с).
    #[test]
    fn note_success_resets_backoff() {
        let t0 = Instant::now();
        // Глубокая серия неудач назначает плато 60с.
        let (deadline, r) = next_connect_deadline(7, None, t0);
        assert_eq!(r, Duration::from_secs(60));
        assert!(deadline.is_some());

        // note_success() → connect_retry_after = None.
        let after_success: Option<Instant> = None;
        let (_, r2) = next_connect_deadline(1, after_success, t0);
        assert_eq!(r2, Duration::from_secs(2), "после успеха лестница с 2с");
    }

    /// Активная пауза обязана отдавать НАСТОЯЩИЙ остаток, а не полную ступень и
    /// не ноль.
    ///
    /// Зачем отдельная проба: тест выше сверяет только МОМЕНТ дедлайна и
    /// выбрасывает второе значение (`let (new_deadline, _) = …`), поэтому три
    /// мутации, портящие именно остаток, проходили зелёными. В том числе
    /// обратная разность `now - t`: на этой платформе она не паникует, а даёт
    /// `0ns`, то есть молча превращает «осталось 5с» в «пауза уже кончилась».
    /// Подбираем числа так, чтобы остаток не совпадал ни со ступенью серии (60с),
    /// ни с первой ступенью (2с) — тогда любая подмена видна по значению.
    #[test]
    fn connect_deadline_active_pause_reports_the_remaining_time() {
        let t0 = Instant::now();
        // Глубокая серия: пауза 60с, назначена первой неудачей этой серии.
        let (deadline, rung) = next_connect_deadline(7, None, t0);
        assert_eq!(rung, Duration::from_secs(60));
        let deadline = deadline.expect("пауза назначена");

        // Спустя 55с из 60с остаётся ровно 5с.
        let now = t0 + Duration::from_secs(55);
        let (d, remaining) = next_connect_deadline(7, Some(deadline), now);
        assert_eq!(d, Some(deadline), "момент паузы не двигается");
        assert_eq!(
            remaining,
            Duration::from_secs(5),
            "отдаётся остаток активной паузы, а не ступень лестницы"
        );
    }

    /// Граница «пауза истекла» — это `now == deadline`, а не «строго после».
    /// Расходятся `> now` и `>= now` ТОЛЬКО на равенстве, поэтому проба стоит на
    /// равенстве: зазор в миллисекунду это утверждение не меряет.
    #[test]
    fn connect_deadline_expired_on_the_boundary_starts_the_next_rung() {
        let t0 = Instant::now();
        let (deadline, _) = next_connect_deadline(1, None, t0);
        let deadline = deadline.expect("первая пауза — 2с");

        // now совпадает с дедлайном: пауза больше не активна → streak=2 даёт
        // ступень 5с, отсчитываемую от границы.
        let (d, remaining) = next_connect_deadline(2, Some(deadline), deadline);
        assert_eq!(
            remaining,
            Duration::from_secs(5),
            "на границе ступень считается заново, а не отдаётся нулевой остаток"
        );
        assert_eq!(d, Some(deadline + Duration::from_secs(5)));
    }

    /// Проводка внутри `EmailClient`: какие аргументы мост передаёт в чистую
    /// функцию. Чистые пробы выше это не видят — там `now` и `deadline` приходят
    /// параметром, а здесь их берёт из состояния (`self.fail_streak`,
    /// `self.connect_retry_after`) и их же мутант может подменить.
    ///
    /// Дедлайн серии подставлен НАМЕРЕННО далеко (60 с), а ступень следующей
    /// неудачи (streak 2→3) — 15 с: тогда «остаток активной паузы» и «ступень
    /// лестницы» различаются на 45 секунд, и проба не зависит от того, как долго
    /// машина делала паузу между двумя обращениями к часам (допуск — секунды, а
    /// не наносекунды). Числа выбраны так, чтобы ступень после инкремента streak
    /// НЕ совпадала с остатком: при глубокой серии (streak 6→7) обе величины
    /// равны 60 с и подмена стала бы невидимой.
    #[test]
    fn connect_deadline_note_failure_returns_remaining_of_active_pause() {
        let mut client = EmailClient::new(EmailConfig::default());
        let r1 = client.note_failure();
        assert_eq!(r1, Duration::from_secs(2), "первая неудача серии — 2с");

        // Активная пауза: осталось ~60с, ступень streak=3 — 15с.
        let seeded = Instant::now() + Duration::from_secs(60);
        client.connect_retry_after = Some(seeded);
        client.fail_streak = 2;
        let r2 = client.note_failure();
        assert_eq!(
            client.connect_retry_after,
            Some(seeded),
            "неудача внутри активной паузы не передвигает дедлайн (livelock X50)"
        );
        assert!(
            r2 > Duration::from_secs(45) && r2 <= Duration::from_secs(60),
            "отдаётся остаток активной паузы (~60с), а не ступень streak=3 (15с): r2={r2:?}"
        );
    }

    /// Разделение «нет такой папки» и сетевого сбоя (живой тест, телефон X50,
    /// 04.10.2026, 0.1.211): 59 «reconnect deferred» при streak≈60 и 8
    /// реальных переподключений — клиент растил streak на ответ сервера об
    /// отсутствующем ящике. Отсутствие папки обязано распознаваться и НЕ
    /// обрабатываться как сетевая неудача.
    ///
    /// Формулировки «папки нет» от разных провайдеров. Каждая обязана
    /// распознаваться: нераспознанная = сетевой сбой = backoff = почта встала
    /// целиком (см. комментарий у is_missing_folder_error).
    #[test]
    fn is_missing_folder_error_knows_all_provider_wordings() {
        let cases = [
            // Gmail (классическая форма).
            "select RELAY failed: No Response: [CLIENTBUG] SELECT No such folder",
            // Gmail (актуальная форма в скобках).
            "select RELAY failed: No Response: [NONEXISTENT] Unknown Mailbox: RELAY",
            // Zoho — найдено на живом стенде 22.10.2026.
            "select RELAY failed: No Response: [NONEXISTENT] Unknown Mailbox: RELAY (now in authenticated state) (Failure)",
            // Yandex/прочие.
            "select RELAY failed: No such mailbox",
            // Ещё одна встречающаяся форма.
            "Mailbox doesn't exist: RELAY",
        ];
        for c in cases {
            let e = anyhow::anyhow!("{c}");
            assert!(
                EmailClient::is_missing_folder_error(&e),
                "не распознана формулировка об отсутствующей папке: {c}"
            );
        }
    }

    /// Обратная сторона: настоящий сетевой сбой НЕ должен считаться
    /// «нет папки» — иначе почтовый цикл будет молча пропускать реальные
    /// ошибки и не переподключаться.
    #[test]
    fn is_missing_folder_error_does_not_swallow_real_failures() {
        for c in [
            "Not connected to IMAP server",
            "connection reset by peer",
            "authentication failed",
            "SELECT command failed: mailbox busy",
        ] {
            let e = anyhow::anyhow!("{c}");
            assert!(
                !EmailClient::is_missing_folder_error(&e),
                "сетевой сбой ошибочно принят за отсутствие папки: {c}"
            );
        }
    }

    #[test]
    fn is_missing_folder_error_true_for_missing_folder() {
        // Точная строка из лога провайдера (папка из настроек, имя динамическое).
        let missing =
            anyhow::anyhow!("select RELAY failed: No Response: [CLIENTBUG] SELECT No such folder");
        assert!(
            EmailClient::is_missing_folder_error(&missing),
            "«No such folder» обязан распознаваться как отсутствие папки"
        );

        // Сетевой сбой — обычный Err, лестница backoff обязана применяться.
        let network = anyhow::anyhow!("select &BCEEPwQwBDw- failed: unexpected EOF");
        assert!(
            !EmailClient::is_missing_folder_error(&network),
            "unexpected EOF — сетевой сбой, не отсутствие папки"
        );
    }
}

#[cfg(test)]
mod host_tests {
    use super::*;

    #[test]
    fn normalize_host_strips_scheme_path_and_port() {
        assert_eq!(normalize_host("https://mail.example.com/"), "mail.example.com");
        assert_eq!(normalize_host("  IMAP.Example.COM:993 "), "imap.example.com");
        assert_eq!(normalize_host("https://imap.example.com:993/dav?x=1"), "imap.example.com");
        assert_eq!(normalize_host("imap.example.com."), "imap.example.com");
    }

    #[test]
    fn normalize_host_rejects_bad_hosts_in_config() {
        let mut cfg = EmailConfig::default();
        cfg.imap_server = "https://mail.example.com/".into();
        cfg.smtp_server = "smtp.example.com".into();
        let ok = cfg.clone().normalized().unwrap();
        assert_eq!(ok.imap_server, "mail.example.com");

        cfg.imap_server = "не хост".into();
        let err = cfg.normalized().unwrap_err().to_string();
        assert!(err.contains("IMAP server"), "err: {err}");
    }

    #[test]
    fn normalize_host_validity_requires_bare_host() {
        assert!(host_is_valid("imap.example.com"));
        assert!(!host_is_valid(""));
        assert!(!host_is_valid("imap example.com"));
        assert!(!host_is_valid("imap.example.com/path"));
        assert!(!host_is_valid("user@imap.example.com"));
        assert!(!host_is_valid("imap.example.com:993"));
    }
}
