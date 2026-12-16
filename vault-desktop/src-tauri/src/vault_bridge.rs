//! M1.9: Bridge between Desktop Tauri cmds and vault-client reusable core.
//!
//! Exposes tauri::commands for the JS frontend (features/incoming.js parity):
//! - vault_classify_incoming: classify a decrypted plaintext envelope
//! - vault_store_incoming_message: persist a classified Message in MessageStore
//! - vault_download_attachment: decrypt an EncryptedEnvelope → native file
//! - vault_save_file: save already-decrypted base64 data → native file
//!
//! State (MessageStore) инициализируется лениво и хранится в
//! Tauri State[VaultBridgeState].

use serde::Deserialize;
use std::path::PathBuf;
use vault_client::vault::ClassifyResult;
use vault_client::vault::MessageStore;
// ClassifyKind нужен только тестам (test_classify_kind_display) — в прод-сборке не используется.
#[cfg(test)]
use vault_client::vault::ClassifyKind;

/// Bridge state — singleton via Tauri State.
#[derive(Default)]
pub struct VaultBridgeState {
    messages: std::sync::Mutex<MessageStore>,
}

impl VaultBridgeState {
    pub fn new() -> Self {
        Self {
            messages: std::sync::Mutex::new(MessageStore::new().unwrap_or_default()),
        }
    }

    pub fn messages(&self) -> std::sync::MutexGuard<'_, MessageStore> {
        self.messages.lock().unwrap()
    }
}

/// Input for `vault_classify_incoming`.
#[derive(Debug, Deserialize)]
pub struct ClassifyInput {
    /// Sender email (canonicalized).
    pub from: String,
    /// Decrypted plaintext JSON.
    pub decrypted: String,
    /// Сырой заголовок `Date` письма (RFC 2822) или ISO relay-копии.
    /// Старые вызовы без поля не ломаются: `default` = пусто = «не свежее».
    #[serde(default)]
    pub date: String,
}

/// Convert ClassifyResult to JSON-safe Value.
fn classify_result_to_json(r: &ClassifyResult, fresh: bool) -> serde_json::Value {
    serde_json::json!({
        "kind": r.kind.to_string(),
        "msg_type": r.msg_type.as_ref().and_then(|mt| serde_json::to_value(mt).ok()),
        "env_id": r.env_id,
        "chat_key": r.chat_key,
        "title": r.title,
        // Свежесть для уведомления решает ядро (`timings::poll_fresh_at`),
        // а не фронт: политика «неизвестный Date не будит» — протокольная.
        "fresh": fresh,
    })
}

/// Классификация + свежесть как единый ответ роутеру.
///
/// `now_ms` — параметр, а не обращение к часам: тесты фиксируют время, и
/// мутация порога ловится, а не списывается на «повезло с часами».
fn classify_json(input: &ClassifyInput, now_ms: i64) -> Option<serde_json::Value> {
    let r = vault_client::vault::classify(&input.decrypted, &input.from)?;
    let fresh = vault_client::vault::timings::poll_fresh_at(&input.date, now_ms);
    Some(classify_result_to_json(&r, fresh))
}

/// Classify an incoming decrypted plaintext via core.
/// Returns JSON {kind, msg_type, env_id, chat_key, title, fresh} or null.
///
/// Классификатор чистый: ему нужны только байты письма, состояние — нет.
/// Раньше здесь создавался `MessageStore::new()`, который на КАЖДОЕ входящее
/// письмо читал `~/.vault/messages.json` с диска. Пока команда была мёртвой,
/// это было незаметно; с W1 она на горячем пути поллинга, поэтому вызов идёт
/// напрямую в `vault::classify`.
#[tauri::command]
pub async fn vault_classify_incoming(
    input: ClassifyInput,
) -> Result<Option<serde_json::Value>, String> {
    Ok(classify_json(
        &input,
        vault_client::vault::timings::now_ms(),
    ))
}

/// Снимок окон фоновой доставки — данные для фронта (ADR-005 §W4).
///
/// Мост не решает и не дублирует числа: всё приходит из
/// `vault_client::vault::timings::snapshot`. Нужен, чтобы окно свежести в
/// `features/incoming.js` перестало быть литералом, а UI мог показать
/// настоящий порог вместо копии.
#[tauri::command]
pub fn vault_timings_snapshot() -> vault_client::vault::timings::TimingsSnapshot {
    vault_client::vault::timings::snapshot()
}

/// Вердикт по отказу входа — из ядра, а не из `msg.includes(...)` во фронте.
///
/// ЗАЧЕМ. `src/api.js` сам решал по тексту ответа, что «пароль отвергнут», и
/// в этой ветке стирал сохранённые креды. Двусмысленный ответ Яндекса
/// («invalid credentials or IMAP is disabled») попадал в ту же ветку, и одна
/// неудачная минута на живом X50 стоила недель восстановления входа (27.10).
/// Теперь классификация в `vault::login_failure` (меряется мутациями
/// `rust-login-failure`), а фронт по этому вердикту креды НЕ трогает.
///
/// Возвращает стабильный код (`auth`/`disabled`/`throttled`/`network`/
/// `unknown`) — ключ для локали и для `api.lastRestoreError`.
#[tauri::command]
pub fn vault_classify_login_failure(message: String) -> String {
    vault_client::vault::login_failure::classify(&message)
        .code()
        .to_string()
}

/// ADR-005 R1 / W4: правило времени жизни сообщения — в Rust.
/// JS не считает «когда истечёт» сам: он получает готовые значения отсюда.
///
/// Правило состояния звонка — в ядре (ADR-005 R1 / W4).
///
/// JS не решает, «занято ли», «вытеснять ли» и «какой сигнал уходит при
/// отбое»: это протокол, и по нему фронт с ядром обязаны считать одинаково.
/// Здесь только транспорт: строка → enum → правило → строка.
///
/// Неизвестное состояние/событие трактуем как «состояние не меняется»:
/// решение не принято — значит, перехода нет.
#[tauri::command]
pub fn vault_call_next_state(current: String, event: String) -> String {
    use vault_client::vault::call_state::{next_state, CallEvent, CallState};
    let st = match CallState::from_str(&current) {
        Some(s) => s,
        None => return current,
    };
    // Имя события разбирает ядро (`CallEvent::from_name`): таблица имён —
    // протокол, и вторая её копия была бы второй версией того же контракта.
    let ev = match CallEvent::from_name(&event) {
        Some(ev) => ev,
        None => return current,
    };
    match next_state(st, ev) {
        Some(next) => next.as_str().to_string(),
        None => current,
    }
}

/// Собрать конверт сигнала звонка — обратная сторона `call_parse_signal`.
///
/// ФОРМАТ — В ЯДРЕ: `vault::call::build_call_signal` решает маркер `vault:1`,
/// имена и порядок ключей и «отсутствующее поле не пишется». Мост только
/// передаёт поля. Пока сборка жила в JS, формат существовал в двух копиях, и
/// они разошлись ровно на `tok` (relay-адрес отправителя терялся у собеседника).
///
/// `Option<String>`: отсутствующее поле приходит из JS как `null` (None).
#[tauri::command]
pub fn call_build_signal(
    id: String,
    call_type: String,
    call_id: String,
    ts: i64,
    sdp: Option<String>,
    role: Option<String>,
    kemct: Option<String>,
    sender_ek: Option<String>,
    tok: Option<String>,
) -> String {
    vault_client::vault::build_call_signal(&vault_client::vault::CallSignal {
        id,
        call_type,
        call_id,
        ts,
        sdp,
        role,
        kemct,
        sender_ek,
        tok,
    })
}

/// Разобрать data-письмо (download-on-demand) — ADR-005 R1 / W4.
///
/// ФОРМАТ — В ЯДРЕ: «что считается data-письмом» (`vault_dod_data` строго 1 и
/// непустое тело) решает Rust. JS получает `ref` и `data`.
#[tauri::command]
pub fn vault_parse_dod_data(plain: String) -> Option<vault_client::vault::signals::DodData> {
    vault_client::vault::signals::parse_dod_data(&plain)
}

/// Разобрать канальный конверт — ADR-005 R1 / W4.
///
/// ФОРМАТ — В ЯДРЕ: `channel === 1` и набор полей (meta/post/hello). JS
/// получает разобранные поля и применяет последствия (обновить аватар,
/// показать пост, запомнить подписчика).
#[tauri::command]
pub fn vault_parse_channel_envelope(
    plain: String,
) -> Option<vault_client::vault::channels::ChannelEnvelope> {
    vault_client::vault::channels::parse_channel_envelope(&plain)
}

/// Идентификатор сообщения из конверта — ADR-005 R1 / W4.
///
/// Правило «как вытащить id» — в ядре (envelope::id_of): значение поля `id`
/// возвращается как есть (нулевой id валиден), отсутствие поля или null —
/// пустая строка.
#[tauri::command]
pub fn vault_envelope_id(text: String) -> Option<serde_json::Value> {
    vault_client::vault::envelope::id_of(&text)
}

/// Разобрать сервисный сигнал (реакция/правка/квитанция/голос/presence/мета) —
/// ADR-005 R1 / W4.
///
/// РОУТЕР В ЯДРЕ: «что это за письмо — сообщение или служебный сигнал» решает
/// Rust (vault::signals::parse_signal). Раньше JS разбирал это сам, одинаково
/// в личных чатах и группах, и местами РАЗНЫМИ правилами (квитанцию о
/// доставке личные чаты скрывали, а групповые показывали как обычный текст).
#[tauri::command]
pub fn vault_parse_signal(plain: String) -> Option<vault_client::vault::signals::SignalEnvelope> {
    vault_client::vault::signals::parse_signal(&plain)
}

/// Собрать data-письмо (download-on-demand) — ADR-005 R1 / W4.
#[tauri::command]
pub fn vault_build_dod_data(reference: String, data: String) -> String {
    vault_client::vault::signals::build_dod_data(&reference, &data)
}

/// Сырой объект конверта (как JSON-объект, без разбора полей) — ADR-005 R1 / W4.
///
/// Релей-дубль отправки требует ОБЪЕКТ конверта (а не строку). Раньше JS
/// разбирал его сам (`JSON.parse(envelope)`) — это был разбор протокола в
/// фронте. Теперь разбор — в ядре; правила полей конверта при этом не
/// меняются: возвращается ровно тот объект, что внутри конверта.
#[tauri::command]
pub fn vault_envelope_object(text: String) -> Option<serde_json::Value> {
    vault_client::vault::envelope::raw_object(&text)
}

/// Разобрать wire-конверт сообщения (ADR-005 R1 / W4).
///
/// ПРАВИЛА РАЗБОРА — В ЯДРЕ: какие поля берутся, что считается «не наш
/// конвертом» (нет метки `vault: 1` или `text` не строка) и как устроен
/// подконверт голосования. JS получает готовые поля.
///
/// `None` — письмо не наш конверт (legacy-текст, чужой JSON, битый JSON).
#[tauri::command]
pub fn vault_parse_envelope(plain: String) -> Option<serde_json::Value> {
    use vault_client::vault::envelope::parse;
    parse(&plain).map(|fields| serde_json::to_value(fields).unwrap_or(serde_json::Value::Null))
}

/// Собрать wire-конверт сообщения (ADR-005 R1 / W4).
///
/// ФОРМАТ КОНВЕРТА — В ЯДРЕ: какие поля входят и при каких условиях.
/// JS приносит данные (id, текст, имя, аватары, ключи, ttl, ts) и получает
/// готовую строку. Пока сборка жила в App.vue, а разбор — в Rust
/// (incoming::classify), формат был описан в двух местах.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn vault_build_envelope(
    id: String,
    text: String,
    name: String,
    avatar: String,
    gavatar: Option<String>,
    key: String,
    pq_ek: Option<String>,
    tok: Option<String>,
    msg_type: Option<String>,
    ttl_secs: i64,
    ts_ms: i64,
) -> String {
    use vault_client::vault::envelope::{build, EnvelopeInput};
    build(&EnvelopeInput {
        id,
        text,
        name,
        avatar,
        gavatar,
        key,
        pq_ek,
        tok,
        msg_type,
        ttl_secs,
        ts_ms,
    })
}

/// Таблица ответов «можно ли» для всех состояний звонка — ADR-005 R1 / W4.
///
/// Одним вызовом: часть решений о состоянии читается в СИНХРОННЫХ местах
/// (шаблон компонента, fire-and-forget `hangup`, где await внутри сдвинул бы
/// сброс состояния на микротаск). Ответ зависит только от состояния, поэтому
/// JS кэширует таблицу и читает из неё — а решает по-прежнему ядро.
#[tauri::command]
pub fn vault_call_can_table() -> serde_json::Value {
    use vault_client::vault::call_state::can_table;
    serde_json::to_value(can_table()).unwrap_or(serde_json::Value::Null)
}

/// Полный словарь проводных имён протокола звонка (события и вопросы) — W4.
///
/// Зачем одним вызовом: JS-гейт `scripts/call-wire-names-gate.mjs` сверяет
/// литералы в фичах с этим словарём. Ядро печатает имена, JS только читает,
/// поэтому переименование на одной стороне не даёт «понятное JS слово,
/// которое ядро молча не заметило».
#[tauri::command]
pub fn vault_call_wire_names() -> vault_client::vault::call_state::CallWireNames {
    vault_client::vault::call_state::wire_names()
}

#[tauri::command]
pub fn vault_call_can(current: String, question: String) -> bool {
    use vault_client::vault::call_state::{can, CallQuestion, CallState};
    let st = match CallState::from_str(&current) {
        Some(s) => s,
        None => return false,
    };
    // Имя вопроса разбирает ядро: оно же их и печатает в `can_table`, поэтому
    // round-trip «напечатал ↔ прочитал» держится тестом `question_names_roundtrip`.
    let q = match CallQuestion::from_name(&question) {
        Some(q) => q,
        None => return false,
    };
    can(st, q)
}

/// Применим ли переход в текущем состоянии (решение — тоже в Rust).
#[tauri::command]
pub fn vault_call_can_apply(current: String, event: String) -> bool {
    use vault_client::vault::call_state::{can_apply, CallEvent, CallState};
    let st = match CallState::from_str(&current) {
        Some(s) => s,
        None => return false,
    };
    let ev = match CallEvent::from_name(&event) {
        Some(ev) => ev,
        None => return false,
    };
    can_apply(st, ev)
}

/// Что делать с пришедшим `call_request`: принять / проигнорировать / отказать
/// (занято) / вытеснить текущий звонок.
#[tauri::command]
pub fn vault_call_incoming_action(current: String, same_call: bool, has_current: bool) -> String {
    use vault_client::vault::call_state::{incoming_request_action, CallState};
    let st = match CallState::from_str(&current) {
        Some(s) => s,
        None => return "ignore".to_string(),
    };
    incoming_request_action(st, same_call, has_current)
        .as_str()
        .to_string()
}

/// Тип терминального сигнала при отбое: `call_end` (разговор был) или
/// `call_cancel` (звонок не состоялся).
#[tauri::command]
pub fn vault_call_hangup_signal_kind(state: String) -> String {
    use vault_client::vault::call_state::{hangup_signal_kind, CallState};
    let st = match CallState::from_str(&state) {
        Some(s) => s,
        None => return "call_cancel".to_string(),
    };
    hangup_signal_kind(st).to_string()
}

/// Можно ли начать исходящий звонок из этого состояния.
#[tauri::command]
pub fn vault_call_can_start(state: String) -> bool {
    use vault_client::vault::call_state::{can_start_outgoing, CallState};
    match CallState::from_str(&state) {
        Some(s) => can_start_outgoing(s),
        None => false,
    }
}

/// Игнорировать ли «поздний» таймаут гудка (звонок уже идёт).
#[tauri::command]
pub fn vault_call_ignore_stale_ring_timeout(state: String) -> bool {
    use vault_client::vault::call_state::{ignore_stale_ring_timeout, CallState};
    match CallState::from_str(&state) {
        Some(s) => ignore_stale_ring_timeout(s),
        None => false,
    }
}

/// Момент истечения: `base_ms + ttl_secs*1000` (0 — не исчезает).
#[tauri::command]
pub fn vault_ephemeral_expire_at(base_ms: i64, ttl_secs: i64) -> i64 {
    vault_client::vault::ephemeral::expire_at(base_ms, ttl_secs)
}

/// Истекло ли сообщение к моменту `now_ms` (`expires_at == 0` — никогда).
#[tauri::command]
pub fn vault_ephemeral_is_expired(expires_at: i64, now_ms: i64) -> bool {
    vault_client::vault::ephemeral::is_expired(expires_at, now_ms)
}

/// Сколько миллисекунд осталось до истечения (0 — истекло или не истекает).
#[tauri::command]
pub fn vault_ephemeral_remaining_ms(expires_at: i64, now_ms: i64) -> i64 {
    vault_client::vault::ephemeral::remaining_ms(expires_at, now_ms)
}

/// Store an incoming message (after classify confirmed kind=Message).
///
/// JS передаёт `from`, `envId`, `plain` (decrypted payload JSON) + `chatKey`.
/// Rust парсит payload и создаёт VaultMessage via store logic. Это parity
/// с CLI `messages.rs:store_incoming`.
#[tauri::command]
pub async fn vault_store_incoming_message(
    state: tauri::State<'_, VaultBridgeState>,
    from: String,
    chat_key: Option<String>,
    env_id: Option<String>,
    plain: String,
) -> Result<bool, String> {
    // Разбор payload — формат протокола, поэтому в ядре (`messages`).
    let vm = vault_client::vault::messages::message_from_payload(
        &from,
        &std::env::var("VAULT_EMAIL").unwrap_or_default(),
        env_id.as_deref(),
        &plain,
    )?;
    let mut store = state.messages();
    let from = vm.from.clone();
    let stored = store.store_incoming(&from, chat_key.as_deref(), vm);
    if stored {
        if let Err(e) = store.save() {
            log::warn!("[vault_bridge] MessageStore save failed: {}", e);
        }
    }
    Ok(stored)
}

// ── Attachment download (shared vault-core unpacking path) ──────────────

/// Download (decrypt) an `EncryptedEnvelope` and write the original file to
/// the user's downloads directory.
///
/// Uses `vault_client::vault::download_file` so that the CLI and Desktop share
/// the **same** unpacking logic (envelope parse + XChaCha20-Poly1305 decrypt).
///
/// JS passes the full ASCII-armored envelope text.  Returns the absolute path
/// to the saved file, or an `Err` string on failure.
#[tauri::command]
pub async fn vault_download_attachment(
    envelope_text: String,
    #[allow(unused_variables)] output_dir: Option<PathBuf>,
    output_name: Option<String>,
) -> Result<String, String> {
    let dir: PathBuf = match &output_dir {
        Some(d) => d.clone(),
        None => dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir),
    };
    let path =
        vault_client::vault::download_file(&envelope_text, Some(&dir), output_name.as_deref())
            .map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

/// Имя файла без путей и управляющих символов.
///
/// Имя вложения приходит из расшифрованного конверта, то есть от отправителя —
/// это НЕ доверенный ввод. `../` в имени увёл бы запись за пределы каталога
/// загрузок (`dir.join(filename)`), поэтому имя чистим до обоих путей
/// сохранения (desktop и Android). Функция чистая и тестируется на хосте.
pub fn sanitize_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base.chars().filter(|c| !c.is_control()).collect();
    // `.` и `..` — не имена файлов; ведущие точки убираем, чтобы не создавать
    // скрытые файлы и не ломать MediaStore.
    let trimmed = cleaned.trim().trim_start_matches('.').trim();
    if trimmed.is_empty() {
        "file".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Decode base64 and write it to `dir/filename`, creating `dir` if needed.
///
/// Pure filesystem helper (no HOME/download-dir lookup) so the real code path
/// is unit-testable with an explicit temp dir. Имя файла санитизируется
/// (`sanitize_filename`): источник имени — отправитель вложения.
pub fn save_base64_file(
    base64_data: &str,
    filename: &str,
    dir: &std::path::Path,
) -> Result<PathBuf, String> {
    use base64::Engine as _;
    let binary = base64::engine::general_purpose::STANDARD
        .decode(base64_data)
        .map_err(|e| format!("base64 decode error: {}", e))?;

    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join(sanitize_filename(filename));
    std::fs::write(&path, &binary).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Save already-decrypted base64 file data to the downloads directory.
///
/// Used by the Desktop "Download" button on attachment cards and the
/// full-size image viewer.  Falls back to the browser `<a download>`
/// mechanism if the Tauri command fails.
///
/// Android: `dirs` здесь непригоден (см. `android_save`): `download_dir()`
/// = None, `home_dir()` = приватный каталог приложения, куда пользователь не
/// попадёт. Файл кладём в общие Downloads через MediaStore; если MediaStore
/// недоступен (API < 29) — откатываемся на прежний `dirs`-путь.
#[tauri::command]
pub async fn vault_save_file(
    base64_data: String,
    filename: String,
    mime_type: String,
) -> Result<String, String> {
    #[cfg(target_os = "android")]
    {
        let result = crate::android_save::save_base64_to_public_downloads(
            &base64_data,
            &filename,
            &mime_type,
        );
        match result {
            Ok(path) => return Ok(path),
            Err(e) => {
                eprintln!("[vault_save_file] MediaStore недоступен, откат на dirs: {e}");
            }
        }
    }
    let dir = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir);
    let path = save_base64_file(&base64_data, &filename, &dir)?;
    let _ = mime_type; // reserved for future MIME-aware handling
    Ok(path.to_string_lossy().to_string())
}

// ─────────────────────────────────────────────────────────────────────────────
// M3.2: мини-приложения в переписке. Правила — в ядре (vault_client::vault::miniapp),
// здесь только мост: JS не должен сам решать, валиден ли пакет и чья ревизия новее.
// ─────────────────────────────────────────────────────────────────────────────

/// Собирает текст конверта `miniapp` из метаданных (проверяет ядро).
/// Возвращает текст либо причину отказа — её показываем пользователю как есть.
#[tauri::command]
pub fn vault_miniapp_build_meta(meta_json: String) -> Result<String, String> {
    let meta: vault_client::vault::miniapp::MiniAppMeta = serde_json::from_str(&meta_json)
        .map_err(|e| format!("метаданные не разбираются: {e}"))?;
    vault_client::vault::miniapp::build_meta(&meta)
}

/// Разбирает текст конверта `miniapp`, возвращая объект метаданных.
#[tauri::command]
pub fn vault_miniapp_parse_meta(text: String) -> Result<serde_json::Value, String> {
    let meta = vault_client::vault::miniapp::parse_meta(&text)?;
    serde_json::to_value(meta).map_err(|e| e.to_string())
}

/// Отпечаток архива (SHA-256, hex) — для сверки пакета при получении.
#[tauri::command]
pub fn vault_miniapp_sha256(bytes: Vec<u8>) -> String {
    vault_client::vault::miniapp::sha256_hex(&bytes)
}

/// Собирает текст конверта `miniapp_update` (состояние апплета).
#[tauri::command]
pub fn vault_miniapp_build_state(
    applet_id: String,
    rev: u64,
    state: serde_json::Value,
) -> Result<String, String> {
    vault_client::vault::miniapp::build_state(&vault_client::vault::miniapp::MiniAppState {
        applet_id,
        rev,
        state,
    })
}

/// Разбирает состояние апплета из текста конверта.
#[tauri::command]
pub fn vault_miniapp_parse_state(text: String) -> Result<serde_json::Value, String> {
    let st = vault_client::vault::miniapp::parse_state(&text)?;
    serde_json::to_value(st).map_err(|e| e.to_string())
}

/// Собирает тело конверта `miniapp` (метаданные + архив либо DoD-ссылка).
#[tauri::command]
pub fn vault_miniapp_build_package(
    meta_json: String,
    name: String,
    mime: String,
    data_b64: Option<String>,
    dod: Option<String>,
) -> Result<String, String> {
    let meta: vault_client::vault::miniapp::MiniAppMeta = serde_json::from_str(&meta_json)
        .map_err(|e| format!("метаданные не разбираются: {e}"))?;
    vault_client::vault::miniapp::build_package(
        &meta,
        &name,
        &mime,
        data_b64.as_deref(),
        dod.as_deref(),
    )
}

/// Собирает ПОДПИСАННЫЙ пакет: подпись ставится ключом этого устройства.
///
/// Приватный ключ остаётся в `~/.vault/keys/applet_signing.json`; наружу уходят
/// только открытый ключ и подпись, и они проверяются ядром при сборке.
#[tauri::command]
pub fn vault_miniapp_build_package_signed(
    meta_json: String,
    name: String,
    mime: String,
    data_b64: Option<String>,
) -> Result<String, String> {
    let meta: vault_client::vault::miniapp::MiniAppMeta = serde_json::from_str(&meta_json)
        .map_err(|e| format!("метаданные не разбираются: {e}"))?;
    let (pub_hex, sig) = crate::applet_signing::sign_package(&meta.id, &meta.version, &meta.sha256)
        .map_err(|e| format!("не подписать пакет: {e}"))?;
    vault_client::vault::miniapp::build_package_signed(
        &meta,
        &name,
        &mime,
        data_b64.as_deref(),
        None,
        Some((&pub_hex, &sig)),
    )
}

/// Список доверенных авторов апплетов.
#[tauri::command]
pub fn applets_trust_list() -> Result<serde_json::Value, String> {
    let items = crate::applet_trust::list().map_err(|e| e.to_string())?;
    serde_json::to_value(items).map_err(|e| e.to_string())
}

/// Поставить доверие автору по открытому ключу подписи (только по действию человека).
#[tauri::command]
pub fn applets_trust_add(
    key_hex: String,
    label: String,
    role: Option<String>,
) -> Result<serde_json::Value, String> {
    let now = chrono::Utc::now().timestamp_millis();
    let role = role.unwrap_or_else(|| crate::applet_trust::ROLE_AUTHOR.to_string());
    let entry = crate::applet_trust::add(&key_hex, &label, &role, now).map_err(|e| e.to_string())?;
    serde_json::to_value(entry).map_err(|e| e.to_string())
}

/// Снять доверие (по умолчанию — авторское). Возвращает true, если запись была.
#[tauri::command]
pub fn applets_trust_forget(key_hex: String, role: Option<String>) -> Result<bool, String> {
    let role = role.unwrap_or_else(|| crate::applet_trust::ROLE_AUTHOR.to_string());
    crate::applet_trust::remove(&key_hex, &role).map_err(|e| e.to_string())
}

/// Разбирает и проверяет каталог апплетов.
///
/// Каталог принимается только с валидной подписью; доверие — только ключам
/// издателей каталога (роль `catalog`), отдельно от доверия авторам пакетов.
#[tauri::command]
pub fn vault_applet_catalog_parse(
    app: tauri::AppHandle,
    text: String,
) -> Result<serde_json::Value, String> {
    use vault_client::vault::applet_catalog::{parse_catalog, CatalogTrust};
    // Доверие = вшитые якоря (минус отозванные) + добавленные человеком.
    // Вшитый якорь нужен обычному пользователю: он не должен настраивать ключи,
    // чтобы поставить мини-приложение из официального каталога.
    let trusted = crate::applet_trust::all_catalog_keys();
    let (mut catalog, trust) = parse_catalog(&text, &trusted)?;
    // Имя в списке — на языке интерфейса. Подпись проверена ВЫШЕ и покрывает
    // канонический JSON записей; подстановка перевода идёт после проверки и
    // ничего не подписывает.
    let locale = crate::applets_host::current_ui_locale(&app);
    for e in &mut catalog.entries {
        if let Some(localized) = e.names.get(&locale).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            e.name = localized.to_string();
        }
    }
    let trust_str = match trust {
        CatalogTrust::Trusted => "trusted",
        CatalogTrust::UnknownPublisher => "unknown_publisher",
    };
    Ok(serde_json::json!({
        "entries": catalog.entries,
        "publisher": catalog.pub_key,
        "publisher_fingerprint": vault_client::vault::miniapp::key_fingerprint(&catalog.pub_key),
        "trust": trust_str,
        "updated_ms": catalog.updated_ms,
    }))
}

/// Разбор подписанного каталога ботов (ADR-012).
///
/// Доверие — те же якоря, что у каталога апплетов: человек не должен
/// настраивать ключи, чтобы увидеть официальный каталог. Подпись проверяется
/// ДО отдачи в UI: битый или чужой каталог не показывается вовсе.
///
/// Порядок записей — правило ядра `sorted_for_display`: поднятые (`featured`)
/// выше, остальные по названию на языке интерфейса. Подпись от этого не
/// зависит: подписывается канонический порядок по `id`.
#[tauri::command]
pub fn vault_bot_catalog_parse(
    app: tauri::AppHandle,
    text: String,
) -> Result<serde_json::Value, String> {
    use vault_client::vault::bot_catalog::{parse_catalog, sorted_for_display, BotCatalogTrust};
    let trusted = crate::applet_trust::all_catalog_keys();
    let (catalog, trust) = parse_catalog(&text, &trusted)?;
    let locale = crate::applets_host::current_ui_locale(&app);
    let ordered = sorted_for_display(&catalog.entries, &locale);
    let entries: Vec<serde_json::Value> = ordered
        .iter()
        .map(|e| {
            serde_json::json!({
                "id": e.id,
                "address": e.address,
                "key": e.key,
                "name": e.name_for(&locale),
                "description": e.description_for(&locale),
                "docs": e.docs,
                "api": e.api,
                // ADR-012: платное размещение. UI обязан показать плашку, иначе
                // это скрытая реклама.
                "featured": e.featured,
                "promoted": e.featured.is_some(),
            })
        })
        .collect();
    let trust_str = match trust {
        BotCatalogTrust::Trusted => "trusted",
        BotCatalogTrust::UnknownPublisher => "unknown_publisher",
    };
    Ok(serde_json::json!({
        "entries": entries,
        "publisher": catalog.pub_key,
        "publisher_fingerprint": vault_client::vault::miniapp::key_fingerprint(&catalog.pub_key),
        "trust": trust_str,
        "updated_ms": catalog.updated_ms,
        "lang": locale,
    }))
}

/// Ключи издателей каталога, которым доверяет человек.
#[tauri::command]
pub fn applets_catalog_keys() -> serde_json::Value {
    serde_json::json!({
        "keys": crate::applet_trust::catalog_keys(),
        "known_authors": crate::applet_trust::known_keys(),
    })
}

/// Отпечаток ключа подписи этого устройства (hex, только открытый ключ).
#[tauri::command]
pub fn applets_signing_fingerprint() -> Result<String, String> {
    let pub_hex = crate::applet_signing::public_hex().map_err(|e| e.to_string())?;
    Ok(vault_client::vault::miniapp::key_fingerprint(&pub_hex))
}

/// Доверие к полученному пакету: self | known | unknown | unsigned.
///
/// Решение принимает ядро; UI только показывает его человеку. Незнакомый ключ —
/// это не «плохо» и не «хорошо», это «автор не проверен», и так и показываем.
#[tauri::command]
pub fn vault_miniapp_trust(
    payload_json: String,
    known_keys: Vec<String>,
) -> Result<serde_json::Value, String> {
    use vault_client::vault::miniapp::AppletTrust;
    let payload: vault_client::vault::miniapp::PackagePayload = serde_json::from_str(&payload_json)
        .map_err(|e| format!("пакет не разбирается: {e}"))?;
    // Известные ключи — из хранилища доверия, а не «пусто по умолчанию»:
    // иначе кнопка «доверять автору» ни на что не влияла бы.
    let mut known = known_keys;
    for k in crate::applet_trust::known_keys() {
        if !known.iter().any(|x| x.eq_ignore_ascii_case(&k)) {
            known.push(k);
        }
    }
    let local = crate::applet_signing::public_hex().ok();
    let trust = match vault_client::vault::miniapp::classify_trust(&payload, local.as_deref(), &known) {
        AppletTrust::SelfSigned => "self",
        AppletTrust::SignedKnown => "known",
        AppletTrust::SignedUnknown => "unknown",
        AppletTrust::Unsigned => "unsigned",
    };
    // Отпечаток считает ядро — короткая форма того же ключа, что в подписи.
    let fingerprint = payload
        .pub_key
        .as_deref()
        .map(vault_client::vault::miniapp::key_fingerprint)
        .unwrap_or_default();
    Ok(serde_json::json!({ "trust": trust, "fingerprint": fingerprint }))
}

/// Разбирает тело конверта `miniapp`, проверяя размер и отпечаток.
#[tauri::command]
pub fn vault_miniapp_parse_package(text: String) -> Result<serde_json::Value, String> {
    let pkg = vault_client::vault::miniapp::parse_package(&text)?;
    serde_json::to_value(pkg).map_err(|e| e.to_string())
}

/// Собирает wire-конверт состояния апплета (`type: miniapp_update`).
///
/// Формат конверта — правило ядра (ADR-005 R1), поэтому JS не собирает его сам:
/// иначе порядок полей и набор ключей разъедутся между путями отправки.
#[tauri::command]
pub fn vault_miniapp_build_state_envelope(
    id: String,
    text: String,
    name: String,
    key: String,
    ts_ms: i64,
) -> String {
    use vault_client::vault::envelope::{build, EnvelopeInput};
    build(&EnvelopeInput {
        id,
        text,
        name,
        avatar: String::new(),
        gavatar: None,
        key,
        pq_ek: None,
        tok: None,
        msg_type: Some(vault_client::vault::miniapp::MINIAPP_UPDATE_TYPE.to_string()),
        ttl_secs: 0,
        ts_ms,
    })
}

/// Применять ли пришедшее состояние: только если его ревизия новее.
#[tauri::command]
pub fn vault_miniapp_should_apply(current_rev: Option<u64>, incoming_rev: u64) -> bool {
    vault_client::vault::miniapp::should_apply_state(current_rev, incoming_rev)
}

/// B2: сообщение бота с кнопками — построение и разбор (правила в ядре).
///
/// UI не собирает протокол руками: текст конверта формирует ядро, там же
/// проверяются лимиты (12 кнопок, подпись 40, данные 64 байта, текст 4096).
#[tauri::command]
pub fn vault_bot_ui_parse(text: String) -> Result<serde_json::Value, String> {
    let ui = vault_client::vault::bot_ui::parse_ui(&text)?;
    serde_json::to_value(ui).map_err(|e| format!("bot.invalid_ui|serialize: {e}"))
}

/// Текст конверта `bot_callback` для нажатой кнопки.
#[tauri::command]
pub fn vault_bot_callback_build(
    id: String,
    data: String,
    msg_id: String,
) -> Result<String, String> {
    let cb = vault_client::vault::bot_ui::BotCallback { id, data, msg_id };
    vault_client::vault::bot_ui::validate_callback(&cb)?;
    serde_json::to_string(&cb).map_err(|e| format!("bot.invalid_ui|serialize: {e}"))
}

/// B3: разобрать список команд бота и вернуть подсказки на нужном языке,
/// отфильтрованные по набранному префиксу. Фильтрация — здесь, а не в JS:
/// иначе UI и ядро разойдутся в том, что считать совпадением.
#[tauri::command]
pub fn vault_bot_commands_hints(
    text: String,
    lang: String,
    prefix: String,
) -> Result<Vec<serde_json::Value>, String> {
    let list = vault_client::vault::bot_commands::parse_commands(&text)?;
    let hints = vault_client::vault::bot_commands::hints_for(&list, &lang)
        .into_iter()
        .filter(|(cmd, _)| vault_client::vault::bot_commands::matches_prefix(cmd, &prefix))
        .map(|(cmd, desc)| serde_json::json!({ "cmd": cmd, "desc": desc }))
        .collect();
    Ok(hints)
}

/// Тип конверта относится к ботам (кнопки или нажатие).
#[tauri::command]
pub fn vault_bot_is_message(msg_type: String) -> bool {
    vault_client::vault::bot_ui::is_bot_message(&msg_type)
}

/// Тип конверта относится к апплетам (пакет или состояние).
#[tauri::command]
pub fn vault_miniapp_is_message(msg_type: String) -> bool {
    vault_client::vault::miniapp::is_applet_message(&msg_type)
}

/// Допустимо ли обновление: тот же апплет и не даунгрейд.
#[tauri::command]
pub fn vault_miniapp_is_acceptable_update(
    installed_id: String,
    installed_version: String,
    meta_json: String,
) -> Result<bool, String> {
    let meta: vault_client::vault::miniapp::MiniAppMeta = serde_json::from_str(&meta_json)
        .map_err(|e| format!("метаданные не разбираются: {e}"))?;
    Ok(vault_client::vault::miniapp::is_acceptable_update(
        &installed_id,
        &installed_version,
        &meta,
    ))
}


/// Офлайн-перевод: определить язык текста (ru/en/zh/other) в ядре.
#[tauri::command]
pub fn vault_translate_detect(text: String) -> &'static str {
    use vault_client::vault::translate::{detect, Lang};
    match detect(&text) {
        Lang::Ru => "ru",
        Lang::En => "en",
        Lang::Zh => "zh",
        Lang::Other => "other",
    }
}

/// Офлайн-перевод по локальному глоссарию: `glossary_json` — массив
/// `[{ "from": "...", "to": "..." }]`; неизвестные фразы остаются как есть.
#[tauri::command]
pub fn vault_translate_text(text: String, glossary_json: String) -> Result<String, String> {
    let items: Vec<serde_json::Value> =
        serde_json::from_str(&glossary_json).map_err(|e| format!("translate.glossary_parse|{e}"))?;
    let mut g = vault_client::vault::translate::Glossary::new();
    for it in items {
        if let (Some(f), Some(t)) = (
            it.get("from").and_then(|v| v.as_str()),
            it.get("to").and_then(|v| v.as_str()),
        ) {
            g.add(f, t);
        }
    }
    Ok(g.translate(&text))
}

/// Локальный глоссарий перевода: прочитать `~/.vault/translate_glossary.json`
/// (массив `[{from,to}]`) или вернуть `[]`, если файла нет. Битый файл — ошибка,
/// а не тихая пустота. Текст никуда не уходит — файл читается на устройстве.
#[tauri::command]
pub fn vault_translate_glossary_load() -> Result<String, String> {
    // HOME (на mobile выставляется в setup до вызова команд), как у key_store.
    let home = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .ok_or_else(|| "translate.home|HOME не определён".to_string())?;
    let path = home.join(".vault").join("translate_glossary.json");
    if !path.exists() {
        return Ok("[]".to_string());
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("translate.glossary_read|{e}"))?;
    let items: Vec<serde_json::Value> =
        serde_json::from_str(&raw).map_err(|e| format!("translate.glossary_parse|{e}"))?;
    if items
        .iter()
        .any(|it| it.get("from").and_then(|v| v.as_str()).is_none()
            || it.get("to").and_then(|v| v.as_str()).is_none())
    {
        return Err("translate.glossary_pair|каждая пара должна иметь from и to".to_string());
    }
    serde_json::to_string(&items).map_err(|e| format!("translate.glossary_serialize|{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_classify_kind_display() {
        assert_eq!(ClassifyKind::Message.to_string(), "message");
        assert_eq!(ClassifyKind::Presence.to_string(), "presence");
        assert_eq!(ClassifyKind::Profile.to_string(), "profile");
        assert_eq!(ClassifyKind::Call.to_string(), "call");
        assert_eq!(ClassifyKind::Unknown.to_string(), "unknown");
    }

    #[test]
    fn test_classify_result_to_json() {
        let r = ClassifyResult {
            kind: ClassifyKind::Message,
            msg_type: None,
            env_id: Some("m1".to_string()),
            chat_key: Some("alice@x".to_string()),
            title: Some("Alice".to_string()),
        };
        let v = classify_result_to_json(&r, true);
        assert_eq!(v["kind"], "message");
        assert_eq!(v["env_id"], "m1");
        assert_eq!(v["chat_key"], "alice@x");
        assert_eq!(v["fresh"], true);
    }

    /// Свежесть — это ответ ядра в том же вызове, что и тип письма.
    /// Фиксированное `now` (1700000000 = Tue, 14 Nov 2023 22:13:20 UTC):
    /// тест не зависит от часов машины.
    #[test]
    fn test_classify_json_carries_core_freshness() {
        const NOW: i64 = 1_700_000_000_000;
        let input = |date: &str| ClassifyInput {
            from: "peer@x".to_string(),
            decrypted: r#"{"vault":1,"text":"hi"}"#.to_string(),
            date: date.to_string(),
        };
        // email-копия (RFC 2822) и relay-копия (ISO) одного момента.
        assert_eq!(
            classify_json(&input("Tue, 14 Nov 2023 22:13:20 +0000"), NOW).unwrap()["fresh"],
            true
        );
        assert_eq!(
            classify_json(&input("2023-11-14T22:13:20.000Z"), NOW).unwrap()["fresh"],
            true
        );
        // 901 секунда — за окном 15 минут.
        assert_eq!(
            classify_json(&input("Tue, 14 Nov 2023 21:58:19 +0000"), NOW).unwrap()["fresh"],
            false
        );
        // Политика опроса: неизвестный Date не будит.
        assert_eq!(
            classify_json(&input("garbage"), NOW).unwrap()["fresh"],
            false
        );
        assert_eq!(classify_json(&input(""), NOW).unwrap()["fresh"], false);
        // Не наше письмо — по-прежнему null, свежесть не выдумывается.
        let not_ours = ClassifyInput {
            decrypted: "plain text".to_string(),
            ..input("")
        };
        assert!(classify_json(&not_ours, NOW).is_none());
    }

    /// Имена полей снапшота — контракт с JS: переименование превратило бы
    /// окно во фронте в `undefined` (и свежесть — в NaN-сравнение).
    #[test]
    fn test_timings_snapshot_contract() {
        let v = serde_json::to_value(vault_timings_snapshot()).unwrap();
        assert_eq!(v["freshSecs"], 15 * 60);
        assert_eq!(v["callStaleMs"], 10 * 60 * 1000);
        assert_eq!(v["ringTimeoutMs"], 45 * 1000);
        assert_eq!(v["callTombstoneMs"], 10 * 60 * 1000);
        assert_eq!(v["seenCap"], 200);
    }

    /// Новый мост пуст. Раньше проба была «не паникует»: она проходила и когда
    /// состояние по умолчанию содержит мусор, и когда `messages()` возвращает
    /// чужой замок.
    #[test]
    fn test_vault_bridge_state_new() {
        let state = VaultBridgeState::new();
        assert!(
            state.messages().messages_for("alice@x", None).is_empty(),
            "в новом мосте нет сообщений ни в одном чате"
        );
        assert!(state.messages().find("alice@x", None, "m1").is_none());
    }

    #[test]
    fn test_store_incoming_persists() {
        let tmp = std::env::temp_dir().join("m19_test_store_incoming.json");
        let _ = std::fs::remove_file(&tmp);
        let mut store = vault_client::vault::MessageStore::with_path(tmp.clone()).unwrap();
        let vm = vault_client::vault::VaultMessage {
            id: "m1".to_string(),
            from: "alice@x".to_string(),
            to: "me@x".to_string(),
            ts: 1700000000,
            text: "hello".to_string(),
            name: "Alice".to_string(),
            avatar: "".to_string(),
            reactions: vec![],
            edited: false,
            replies: vec![],
            in_reply_to: None,
            ttl: Some(0),
        };
        let from = vm.from.clone();
        assert!(store.store_incoming(&from, None, vm));
        assert!(store.save().is_ok());
        // persisted → reload
        let loaded = vault_client::vault::MessageStore::with_path(tmp).unwrap();
        assert_eq!(loaded.messages_for("alice@x", None).len(), 1);
        let _ = std::fs::remove_file(std::env::temp_dir().join("m19_test_store_incoming.json"));
    }

    #[test]
    fn test_download_attachment_roundtrip() {
        use vault_client::crypto::Encryptor;
        let enc = Encryptor::new();
        let temp = std::env::temp_dir().join("vault_bridge_dl_test");
        std::fs::create_dir_all(&temp).unwrap();
        let src = temp.join("test.txt");
        std::fs::write(&src, b"bridge test data").unwrap();
        let envelope = enc.encrypt_file(&src).unwrap();
        let _ = std::fs::remove_file(&src);

        let result = vault_client::vault::download_file(&envelope, Some(&temp), None);
        assert!(result.is_ok());
        let recovered = std::fs::read(result.unwrap()).unwrap();
        assert_eq!(recovered, b"bridge test data");
        let _ = std::fs::remove_dir_all(&temp);
    }

    #[test]
    fn test_save_file_roundtrip() {
        use base64::Engine as _;
        // Явный temp-dir: тест не зависит от $HOME/dirs::download_dir() и не
        // гоняется с env-тестами, которые временно подменяют HOME.
        let dir = std::env::temp_dir().join(format!("vault_bridge_save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let original = b"save file test";
        let b64 = base64::engine::general_purpose::STANDARD.encode(original);

        // Реальный путь сохранения (тот же код, что зовёт Tauri-команда).
        let path = save_base64_file(&b64, "vault_test_save_file.bin", &dir).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);

        // Кривой base64 → Err, а не panic.
        assert!(save_base64_file("!!!not-base64!!!", "x.bin", &dir).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    // Имя вложения приходит из расшифрованного конверта (недоверенный ввод).
    // До 19.10.2026 `save_base64_file` делал `dir.join(filename)` как есть —
    // `../../` в имени писал файл за пределами каталога загрузок.
    #[test]
    fn test_sanitize_filename_strips_paths_and_traversal() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename("/sdcard/Download/a.png"), "a.png");
        assert_eq!(sanitize_filename("C:\\Users\\x\\b.txt"), "b.txt");
        assert_eq!(sanitize_filename(".."), "file");
        assert_eq!(sanitize_filename("."), "file");
        assert_eq!(sanitize_filename("   "), "file");
        assert_eq!(sanitize_filename(".hidden"), "hidden");
        assert_eq!(sanitize_filename("dod\ntest.png"), "dodtest.png");
        assert_eq!(sanitize_filename("человек.png"), "человек.png");
        assert_eq!(sanitize_filename("dodtest.png"), "dodtest.png");
    }

    #[test]
    fn test_save_file_does_not_escape_target_dir() {
        use base64::Engine as _;
        let dir =
            std::env::temp_dir().join(format!("vault_bridge_traversal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let b64 = base64::engine::general_purpose::STANDARD.encode(b"x");

        let path = save_base64_file(&b64, "../../escaped.bin", &dir).unwrap();
        assert_eq!(path, dir.join("escaped.bin"));
        assert!(!dir.parent().unwrap().join("escaped.bin").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Мост только передаёт поля: перепутанное имя аргумента (role ↔ kemct,
    /// sender_ek ↔ tok) не поймает ни одна сторона по отдельности — ядро
    /// соберёт валидный конверт, а собеседник не соберёт media_key.
    #[test]
    fn call_build_signal_maps_every_field() {
        let json = call_build_signal(
            "i1".to_string(),
            "call_request".to_string(),
            "c1".to_string(),
            7,
            Some("S".to_string()),
            Some("caller".to_string()),
            Some("K".to_string()),
            Some("E".to_string()),
            Some("T".to_string()),
        );
        let sig = vault_client::vault::parse_call_signal(&json).expect("конверт разбирается");
        assert_eq!(sig.id, "i1");
        assert_eq!(sig.call_type, "call_request");
        assert_eq!(sig.call_id, "c1");
        assert_eq!(sig.ts, 7);
        assert_eq!(sig.sdp.as_deref(), Some("S"));
        assert_eq!(sig.role.as_deref(), Some("caller"));
        assert_eq!(sig.kemct.as_deref(), Some("K"));
        assert_eq!(sig.sender_ek.as_deref(), Some("E"));
        assert_eq!(sig.tok.as_deref(), Some("T"));
    }

    /// Отсутствующие поля — None, а не пустые строки: получатель отличает
    /// «поля нет» от «поле есть и пустое» (то же правило у конверта сообщения).
    #[test]
    fn call_build_signal_keeps_absent_fields_absent() {
        let json = call_build_signal(
            "i2".to_string(),
            "call_end".to_string(),
            "c2".to_string(),
            1,
            None,
            None,
            None,
            None,
            None,
        );
        for field in ["sdp", "role", "kemct", "sender_ek", "tok"] {
            assert!(!json.contains(&format!("\"{field}\"")), "{field} не должен уехать: {json}");
        }
    }
}
