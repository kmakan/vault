// Android library entry point — re-exports main.rs for Tauri cdylib

/// Thread-safe set_env: setenv(3) на Android/Linux не является thread-safe.
/// Если другие потоки одновременно вызывают getenv, это даёт
/// `pthread_mutex_lock called on a destroyed mutex` (FORTIFY).
/// Блокируем все вызовы set_var через Mutex.
static ENV_MUTEX: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn set_env_safe(key: &str, value: impl AsRef<std::ffi::OsStr>) {
    let _guard = ENV_MUTEX.lock().unwrap();
    std::env::set_var(key, value);
}

/// Снимает тестовый редирект под тем же замком, что и запись переменной.
///
/// Нужен, чтобы тесты не вызывали `std::env::remove_var` напрямую: прямой вызов
/// обходит `ENV_MUTEX` и гейт изоляции справедливо считает это общей записью env.
pub fn clear_env_safe(key: &str) {
    let _guard = ENV_MUTEX.lock().unwrap();
    std::env::remove_var(key);
}

/// ЕДИНЫЙ замок для тестов, которые редиректят переменные окружения
/// (`VAULT_TEST_DB_FILE`, `VAULT_TEST_KEYS_DIR`, `VAULT_GROUPS_FILE`, …).
///
/// ЗАЧЕМ ОН ОБЩИЙ, а не по модулю. Cargo гоняет тесты параллельными потоками в
/// ОДНОМ процессе, а env — процесс-глобальный. По модульному `static TMP_LOCK`
/// сериализует тесты только внутри своего модуля: поток из `key_store` снимал
/// `VAULT_TEST_KEYS_DIR` ровно в тот момент, когда тест `duress` держал
/// редирект, — и тест дописывался в ЖИВУЮ базу/каталог ключей разработчика
/// (найено 25.10, пункт 11 очереди `t_61bd5090`). Следствие хуже флейка:
/// зелёный тест проверял не то, что заявляет, а мутационный гейт ловил ложных
/// выживших. Живучесть правила меряет `npm run gate:test-isolation`.
#[cfg(test)]
pub(crate) static ENV_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Взять [`ENV_TEST_LOCK`]. Отравленный замок не читаем: данные — `()`, а
/// паника внутри чужого теста не должна превращаться в каскад отказов.
#[cfg(test)]
pub(crate) fn env_test_guard() -> std::sync::MutexGuard<'static, ()> {
    ENV_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

mod applet_signing;
mod applet_trust;
mod applets;
mod applets_host;
mod applet_server;
mod applet_grants;
mod applet_receipts_store;
mod audio;
mod channel_signing;
mod channels;
mod credential_store;
mod crypto;
pub use vault_core::crypto_pq;
mod duress;
mod email;
mod file_lock;
mod groups;
/// M2.2: Presence ledger core + bridge.
mod presence;
// Legacy-модуль (первые итерации): не вызывается из lib.rs, оставлен как
// API-запас.
mod backup_import;
mod key_escrow;
#[cfg(test)]
mod key_escrow_smoke;
#[cfg(test)]
mod body_decode_smoke;
mod key_store;
/// Открытие входящего письма одной книгой ключей (контакты + peer_keys).
/// Решение «каким ключом» — в ядре, здесь чтение двух мест записи и PQ/legacy.
mod letter_keys;
mod media;
// Справочник «адрес контакта → ключ». Потребитель (`service_monitor`) компилируется
// только под Android, на хосте модуль нужен ради тестов самого обхода.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod peer_index;
// Связывание Sfera (ADR-009): QR с bundle, подписанным ключом аккаунта.
mod sfera_link;
mod storage;
// Видеозвонки (M3, шаг 2/3): захват камеры + запись кадров в VP8-трек звонка.
mod video;
#[cfg(not(target_os = "android"))]
mod vp8_decoder;
// VP8-энкодер десктопа (libvpx через C-шим): WebKitGTK не отдаёт кадры
// камеры в JS, поэтому кодирование кадра звонка живёт в Rust (ADR-005).
#[cfg(target_os = "linux")]
mod vp8_encoder;
// Headless IMAP-монитор для FGS-процесса: уведомления при убитом
// activity (свайп из recents). Android-only: JNI-входы из VaultForegroundService.
#[cfg(target_os = "android")]
mod service_monitor;
// Его состояние (pending-очередь, seen-дедуп, машина состояний звонка,
// классификация письма) — БЕЗ cfg: то же самое, но проверяемое с хоста.
// Под cfg(android) модуль не компилируется на хосте, и `rust-mutation-gate`
// его не видит — 1509 строк поведения без единой проверки (очередь моста #13).
mod monitor_state;

// Таймауты/пороги монитора и сравнение версий — в ядре (`vault-client`:
// `vault::timings`, `vault::semver`), потому что мост не покрывается
// `rust-mutation-gate`, а CLI-слушатель эти же окна должен видеть общими.

/// M2.3-b: push-режим — сервис остаётся жить в режиме ntfy-подписки
/// (без IMAP/wakeLock). topic = hex-hash read-токена (вычисляет JS),
/// ntfy_base = https://ntfy.vault-msg.ru (или свой).
#[tauri::command]
fn push_set(enabled: bool, topic: String, ntfy_base: String) -> Result<bool, String> {
    #[cfg(target_os = "android")]
    {
        use jni::objects::JValue;
        let ctx = ndk_context::android_context();
        let vm =
            unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("vm: {e}"))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|e| format!("attach: {e}"))?;
        let activity = unsafe { jni::objects::JObject::from_raw(ctx.context().cast()) };
        let cls = crate::audio::audio_android::find_app_class(
            &mut env,
            &activity,
            "com.vault.vault.VaultForegroundService",
        )
        .map_err(|e| format!("find class: {e}"))?;
        let call = if enabled {
            let jtopic = env.new_string(&topic).map_err(|e| e.to_string())?;
            let jbase = env.new_string(&ntfy_base).map_err(|e| e.to_string())?;
            env.call_static_method(
                &cls,
                "pushModeStart",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)V",
                &[(&activity).into(), (&jtopic).into(), (&jbase).into()],
            )
        } else {
            env.call_static_method(
                &cls,
                "pushModeStop",
                "(Landroid/content/Context;)V",
                &[(&activity).into()],
            )
        };
        if let Err(err) = call {
            let _ = env.exception_clear();
            return Err(format!("push_set: {err}"));
        }
        Ok(true)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (enabled, topic, ntfy_base);
        Ok(true)
    }
}

/// M2.3: экономный режим — форс-стоп/запуск foreground-сервиса.
/// eco=true: сервис остановлен пользователем (без AlarmManager-воскрешения),
/// wakeLock/wifiLock сняты, иконка из шапки исчезает. eco=false: сервис поднят.
#[tauri::command]
fn eco_set(enabled: bool) -> Result<bool, String> {
    #[cfg(target_os = "android")]
    {
        let ctx = ndk_context::android_context();
        let vm =
            unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("vm: {e}"))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|e| format!("attach: {e}"))?;
        let activity = unsafe { jni::objects::JObject::from_raw(ctx.context().cast()) };
        let cls = crate::audio::audio_android::find_app_class(
            &mut env,
            &activity,
            "com.vault.vault.VaultForegroundService",
        )
        .map_err(|e| format!("find class: {e}"))?;
        let method = if enabled { "ecoStop" } else { "ecoStart" };
        let call = env.call_static_method(
            &cls,
            method,
            "(Landroid/content/Context;)V",
            &[(&activity).into()],
        );
        if let Err(err) = call {
            let _ = env.exception_clear();
            return Err(format!("{method}: {err}"));
        }
        Ok(true)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = enabled;
        Ok(true) // desktop: фоновой службы нет
    }
}

/// Общий вход инициализации ndk-context: MainActivity
/// (audio_android) и headless-монитор FGS (service_monitor) делят один
/// флаг — двойная инициализация паниковала бы (panic=abort).
#[cfg(target_os = "android")]
pub(crate) fn service_monitor_ensure_ctx(env: &mut jni::JNIEnv, context: &jni::objects::JObject) {
    service_monitor::ensure_ndk_context(env, context);
}

/// M1.9: Bridge — vault-client reusable core (MessageStore, attachments, classify).
mod vault_bridge;

/// Android: сохранение вложений в ПУБЛИЧНЫЕ Downloads (MediaStore) вместо
/// приватного каталога приложения, куда `dirs` уводит на мобильной платформе
/// (живая приёмка 19.10.2026, t_e66389bd).
#[cfg(target_os = "android")]
mod android_save;

pub mod voicenote;

use credential_store::StoredCredentials;
use storage::sqlite::Storage;

use crypto::{CryptoState, KeyPair};
use email::{EmailClient, EmailConfig, EmailMessage, IdleOutcome};
use key_store::{KeyStoreMetadata, StoredKeyPair, StoredPeerKey};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{Manager, State};
use tokio::sync::Mutex;
use tokio::time::{timeout as t_timeout, Duration};

static CLOSE_TO_TRAY: AtomicBool = AtomicBool::new(false);

#[tauri::command]
fn generate_keypair() -> KeyPair {
    crypto::generate_keypair_cmd()
}

#[tauri::command]
fn encrypt_message(
    plaintext: String,
    private_key: String,
    peer_public_key: Option<String>,
) -> Result<String, String> {
    crypto::encrypt_cmd(&plaintext, &private_key, peer_public_key.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn decrypt_message(
    ciphertext: String,
    private_key: String,
    peer_public_key: Option<String>,
) -> Result<String, String> {
    crypto::decrypt_cmd(&ciphertext, &private_key, peer_public_key.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn encrypt_vault_message(
    plaintext: String,
    private_key: String,
    peer_public_key: Option<String>,
    my_pq_seed: Option<String>,
    peer_pq_ek: Option<String>,
) -> Result<String, String> {
    // PQ: если у контакта есть ML-KEM-ключ — гибридный конверт.
    // Фронт получает (wire, {pq, kemct}) и кладёт метаданные в JSON-конверт.
    // Нет PQ-ключа — legacy X25519 (старые контакты/клиенты).
    match (peer_public_key.as_deref(), peer_pq_ek.as_deref()) {
        (Some(peer), Some(ek)) => {
            let (wire, hdr) = crypto_pq::hybrid_encrypt_vault(
                &plaintext,
                &private_key,
                peer,
                my_pq_seed.as_deref(),
                ek,
            )
            .map_err(|e| e.to_string())?;
            // Складываем pq/kemct в wire как разделитель:
            // "PQ1:<kemct_b64>|:<wire_b64>" — расшифровщик понимает оба формата.
            let kemct = hdr.kemct.unwrap_or_default();
            let pq = hdr.pq.unwrap_or_default();
            Ok(format!("PQ1:{kemct}|{pq}|{wire}"))
        }
        _ => crypto::encrypt_vault_cmd(&plaintext, &private_key, peer_public_key.as_deref())
            .map_err(|e| e.to_string()),
    }
}

/// Открыть письмо для старого адаптера (`CryptoClient.decryptVault`).
///
/// Сигнатура сохранена: этим путём ходят все экраны, которые ещё берут ключ
/// одной строкой `peerKeys[From]` (квитанции, вложения, история). Подсказка
/// пробуется первой, но если она устарела — добираем книгой ключей: иначе
/// письмо от человека со вторым ящиком пропадало бы в этих местах молча.
/// `book_fallback=false` оставлен для ручного расшифровщика (CipherTool):
/// там человек выбрал контакт осознанно, и подмена ключа вводила бы в
/// заблуждение.
#[tauri::command]
fn decrypt_vault_message(
    ciphertext: String,
    private_key: String,
    peer_public_key: Option<String>,
    my_pq_seed: Option<String>,
    sender_pq_ek: Option<String>,
    book_fallback: Option<bool>,
) -> Result<String, String> {
    let hint = peer_public_key.as_deref().filter(|k| !k.trim().is_empty());
    // Письмо СЕБЕ (peer=None) шифруется своим ключом: это не книга контактов,
    // и путь должен остаться ровно прежним, иначе сломается эхо-профиль.
    let Some(hint) = hint else {
        if ciphertext.trim_start().starts_with("PQ1:") {
            return Err("PQ message but no sender key".to_string());
        }
        return crypto::decrypt_vault_cmd(&ciphertext, &private_key, None)
            .map_err(|e| e.to_string());
    };
    let book = if book_fallback.unwrap_or(true) {
        letter_keys::load_book()
    } else {
        Vec::new()
    };
    letter_keys::open_letter(
        &book,
        "",
        &ciphertext,
        &private_key,
        my_pq_seed.as_deref(),
        Some(letter_keys::KeyHint {
            public_key: hint,
            pq_ek: sender_pq_ek.as_deref(),
        }),
    )
    .map(|opened| opened.plain)
    .map_err(|e| e.to_string())
}

/// Открыть письмо и сказать, ЧЕМ оно открылось.
///
/// Этим путём идёт разбор входящих: адрес победившего ключа нужен, чтобы
/// (а) отличить обычное письмо от письма со второго ящика, (б) записать
/// ключ за новым адресом и (в) объяснить отказ в логе, а не молчанием.
#[tauri::command]
fn decrypt_vault_letter(
    ciphertext: String,
    private_key: String,
    my_pq_seed: Option<String>,
    sender: String,
    hint_public_key: Option<String>,
    hint_pq_ek: Option<String>,
) -> Result<letter_keys::OpenedLetter, String> {
    let book = letter_keys::load_book();
    let hint = hint_public_key
        .as_deref()
        .filter(|k| !k.trim().is_empty())
        .map(|k| letter_keys::KeyHint {
            public_key: k,
            pq_ek: hint_pq_ek.as_deref(),
        });
    letter_keys::open_letter(
        &book,
        &sender,
        &ciphertext,
        &private_key,
        my_pq_seed.as_deref(),
        hint,
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_app_icon(app: tauri::AppHandle, icon_id: String) -> Result<(), String> {
    let png: &[u8] = match icon_id.as_str() {
        "door" => include_bytes!("../icons/vault_icon_vault-door.png"),
        "envelope" => include_bytes!("../icons/vault_icon_vault-envelope.png"),
        "keyhole" => include_bytes!("../icons/vault_icon_vault-keyhole.png"),
        "letter" => include_bytes!("../icons/vault_icon_vault-letter.png"),
        "shield" => include_bytes!("../icons/vault_icon_vault-shield.png"),
        _ => return Err("unknown icon".to_string()),
    };

    let image = tauri::image::Image::from_bytes(png).map_err(|e| e.to_string())?;
    #[cfg(desktop)]
    if let Some(win) = app.get_webview_window("main") {
        win.set_icon(image).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn get_fingerprint(public_key: String) -> Result<String, String> {
    crypto::fingerprint_cmd(&public_key).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_my_keypair(
    public_key: String,
    private_key: String,
    pq_public_key: Option<String>,
    pq_private_key: Option<String>,
) -> Result<(), String> {
    // PQ-мерж: при отсутствии новых PQ-полей сохраняем старые
    // экспорт/импорт и старый фронт (без PQ) не должны стирать PQ-пару.
    let (pq_public_key, pq_private_key) = match (pq_public_key, pq_private_key) {
        (Some(p), Some(s)) => (Some(p), Some(s)),
        _ => match key_store::load_keypair() {
            Ok(Some(old)) => (old.pq_public_key, old.pq_private_key),
            _ => (None, None),
        },
    };
    let keypair = StoredKeyPair {
        public_key,
        private_key,
        created_at: chrono::Utc::now().to_rfc3339(),
        pq_public_key,
        pq_private_key,
    };
    key_store::save_keypair(&keypair).map_err(|e| e.to_string())
}

#[tauri::command]
fn load_my_keypair() -> Result<Option<StoredKeyPair>, String> {
    key_store::load_keypair().map_err(|e| e.to_string())
}

#[tauri::command]
fn save_peer_key(
    email: String,
    public_key: String,
    label: Option<String>,
    pq_public_key: Option<String>,
    own_email: Option<String>,
) -> Result<(), String> {
    // GATE от не-адресов (fp:<fingerprint> и прочее) и SELF/OWN-ADDRESS GUARD
    // — в key_store::add_peer_key: единая точка записи всех путей + тест.
    let key = StoredPeerKey {
        email,
        public_key,
        label,
        added_at: chrono::Utc::now().to_rfc3339(),
        pq_public_key,
    };
    key_store::add_peer_key_as(key, own_email).map_err(|e| e.to_string())
}

#[tauri::command]
fn load_peer_keys() -> Result<Vec<StoredPeerKey>, String> {
    key_store::load_peer_keys().map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_peer_key(email: String) -> Result<bool, String> {
    key_store::remove_peer_key(&email).map_err(|e| e.to_string())
}

#[tauri::command]
fn export_keys() -> Result<String, String> {
    key_store::export_keys().map_err(|e| e.to_string())
}

#[tauri::command]
fn import_keys(json_data: String) -> Result<KeyStoreMetadata, String> {
    key_store::import_keys(&json_data).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_key_store_metadata() -> Result<Option<KeyStoreMetadata>, String> {
    key_store::get_store_metadata().map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_all_keys() -> Result<(), String> {
    key_store::delete_all_keys().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_close_to_tray(enabled: bool) {
    CLOSE_TO_TRAY.store(enabled, Ordering::Relaxed);
}

// --- Заголовок окна (декорации) ---
//
// Пользователь решает сам: на тайловом Hyprland заголовок мешает, в KDE/GNOME
// без него окно не свернуть мышью. Значение хранится в kv приложения, а
// умолчание зависит от среды: на Hyprland заголовок скрыт, иначе показан.

/// Показать или скрыть заголовок окна (системные кнопки).
///
/// `set_decorations` есть только на desktop: на Android окно одно и системных
/// заголовков нет, поэтому там команда — no-op, а не ошибка. Без разделения
/// по платформе Android-сборка падает с E0599 (метод не существует).
#[tauri::command]
fn set_window_decorations(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    #[cfg(desktop)]
    {
        if let Some(win) = app.get_webview_window("main") {
            win.set_decorations(enabled).map_err(|e| e.to_string())?;
        }
    }
    #[cfg(mobile)]
    {
        let _ = (app, enabled);
    }
    Ok(())
}

/// Умолчание для текущей среды: на Hyprland — скрыт, иначе — показан.
#[tauri::command]
fn window_decorations_default() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none()
}

// --- Saved mailbox credentials (encrypted on device, auto-login on start) ---

#[tauri::command]
fn save_credentials(
    email: String,
    password: String,
    imap_server: String,
    imap_port: u16,
    smtp_server: String,
    smtp_port: u16,
) -> Result<(), String> {
    let creds = StoredCredentials {
        email,
        password,
        imap_server,
        imap_port,
        smtp_server,
        smtp_port,
        saved_at: chrono::Utc::now().to_rfc3339(),
    };
    credential_store::save_credentials(&creds).map_err(|e| e.to_string())
}

#[tauri::command]
fn load_credentials() -> Result<Option<StoredCredentials>, String> {
    credential_store::load_credentials().map_err(|e| e.to_string())
}

#[tauri::command]
fn delete_credentials() -> Result<bool, String> {
    credential_store::delete_credentials().map_err(|e| e.to_string())
}

#[tauri::command]
fn get_close_to_tray() -> bool {
    CLOSE_TO_TRAY.load(Ordering::Relaxed)
}

#[tauri::command]
fn encrypt_symmetric(plaintext: String, key: String) -> Result<String, String> {
    crypto::encrypt_symmetric_cmd(&plaintext, &key).map_err(|e| e.to_string())
}

#[tauri::command]
fn decrypt_symmetric(ciphertext: String, key: String) -> Result<String, String> {
    crypto::decrypt_symmetric_cmd(&ciphertext, &key).map_err(|e| e.to_string())
}

/// Holds the live IMAP/SMTP session between Tauri command calls.
/// Слот 0 — IMAP-клиент (поллинг/фетчи); слот 1 — конфиг для SMTP-отправки.
/// SMTP отдельно от IMAP-lock: при зависшей IMAP-сессии (сломанный сокет,
/// каждая операция упирается в 30с таймаут) отправка НЕ должна ждать lock
/// и падать «Timed out waiting for email client lock».
/// Слот 2 — IMAP IDLE-клиент (Фаза 1.5 звонков): отдельная сессия, чтобы
/// IDLE (блокирующее ожидание) не держал lock основной сессии поллинга/UI.
/// Владелец IDLE — Rust-монитор (email_start_idle_monitor, слот 1). Слот 2
/// держит клиента команды email_idle_wait — это РЕЗЕРВ на стороне JS: цикл
/// api.idleWait включается только если email_idle_start упал, поэтому одновременно
/// слот 1 и слот 2 не работают (иначе на один аккаунт висело бы два IDLE).
/// Слот 3 — «быстрый» клиент звонков (email_fetch_incremental_fast):
/// раньше он СОЗДАВАЛСЯ и логинился заново на каждом страховочном тике
/// (раз в 7с) — это был второй источник постоянных переподключений.
/// Теперь сессия переиспользуется между тиками и пересоздаётся только
/// при реальном обрыве.
pub struct EmailState(
    pub Mutex<Option<EmailClient>>,
    pub Mutex<Option<EmailConfig>>,
    pub Mutex<Option<EmailClient>>,
    pub Mutex<Option<EmailClient>>,
);

/// Результат инкрементального фетча: новые письма + обновлённые курсоры.
#[derive(Serialize)]
pub struct IncrementalFetchResult {
    pub messages: Vec<EmailMessage>,
    pub cursors: HashMap<String, u32>,
}

impl Default for EmailState {
    fn default() -> Self {
        Self(
            Mutex::new(None),
            Mutex::new(None),
            Mutex::new(None),
            Mutex::new(None),
        )
    }
}

/// Фоновый IMAP IDLE-монитор: цикл «IDLE → fetch → emit»
/// живёт в Rust-таске и НЕ зависит от JS-таймеров — при заморозке/торможении
/// WebView доставка писем и сигналов звонков не деградирует до 30с-поллинга.
/// Каждое событие: fetch_newer (INBOX+JUNK+All, свои курсоры) → emit
/// «mail-changed» {messages, cursors}; фронт обрабатывает их тем же путём,
#[derive(Default)]
pub struct IdleMonitor {
    stop: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
}

#[allow(dead_code)]
fn idle_stop_flag(state: &tauri::State<'_, IdleMonitor>) {
    state.stop.store(true, Ordering::SeqCst);
}

#[tauri::command]
async fn email_idle_start(
    app: tauri::AppHandle,
    email_state: State<'_, EmailState>,
    monitor: State<'_, IdleMonitor>,
    cursors: HashMap<String, u32>,
) -> Result<(), String> {
    use tauri::Emitter;
    let cfg = email_state
        .1
        .lock()
        .await
        .clone()
        .ok_or_else(|| "Not connected to email server".to_string())?;
    // Идемпотентно: повторный старт (смена почты, ребилд сессии) не плодит
    // второй цикл — старый останавливаем и запускаем новый со свежим конфигом.
    monitor.stop.store(true, Ordering::SeqCst);
    // ждём, пока старый таск завершится (макс. ~8с: idle tick 7с)
    for _ in 0..40 {
        if !monitor.running.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    monitor.stop.store(false, Ordering::SeqCst);
    monitor.running.store(true, Ordering::SeqCst);
    let stop = monitor.stop.clone();
    let running = monitor.running.clone();
    tauri::async_runtime::spawn(async move {
        let mut client = EmailClient::new(cfg);
        // Стартовые курсоры приходят от фронта (cursorsCache) — иначе
        // пустой HashMap заставил бы fetch_newer тянуть последние ~100
        // писем INBOX при каждом старте монитора.
        let mut cursors: HashMap<String, u32> = cursors;
        loop {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            // Подключение — ТОЛЬКО если сессии нет (ensure_connected), плюс
            // backoff после серии неудач. Раньше здесь стоял безусловный
            // connect_imap(): каждая итерация цикла (раз в 7с) создавала
            // НОВОЕ TCP+TLS+login-соединение и печатала «imap: connected» —
            // то есть постоянный шторм подключений в logcat при полностью
            // рабочем ящике. Теперь соединение живёт, пока живо.
            if let Err(e) = client.ensure_connected().await {
                // Пауза уже выдержана внутри ensure_connected (лестница
                // 2с→5с→15с→30с→60с). Ждём кусок её, чтобы stop был быстрым.
                let wait = client.backoff_delay().min(Duration::from_secs(2));
                eprintln!("[idle-monitor] connect backoff {}s: {e}", wait.as_secs());
                for _ in 0..((wait.as_millis() as u64) / 100).max(1) {
                    if stop.load(Ordering::SeqCst) {
                        running.store(false, Ordering::SeqCst);
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                continue;
            }
            // IDLE-тик 7с: серверный push приходит за ~1с, а сам тик служит
            // страховкой для JUNK (Gmail кладёт call_* в спам, IDLE-INBOX его
            let changed = match client.idle_wait("INBOX", Duration::from_secs(7)).await {
                Ok(o) => o == IdleOutcome::Changed,
                Err(e) => {
                    // idle_wait уже выдержал backoff и переподключился внутри.
                    // Даём паузу перед следующим витком, чтобы при устойчивом
                    // сбое не крутить цикл вхолостую.
                    let wait = client.backoff_delay().min(Duration::from_secs(5));
                    eprintln!("[idle-monitor] idle failed: {e}");
                    for _ in 0..((wait.as_millis() as u64) / 100).max(1) {
                        if stop.load(Ordering::SeqCst) {
                            running.store(false, Ordering::SeqCst);
                            return;
                        }
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    continue;
                }
            };
            if stop.load(Ordering::SeqCst) {
                break;
            }
            match client.fetch_newer(&cursors).await {
                Ok((msgs, new_cursors)) => {
                    cursors = new_cursors;
                    if !msgs.is_empty() || changed {
                        let payload = serde_json::json!({
                            "messages": msgs,
                            "cursors": cursors,
                        });
                        if let Err(e) = app.emit("mail-changed", payload) {
                            eprintln!("[idle-monitor] emit failed: {e}");
                        }
                    }
                }
                Err(e) => {
                    eprintln!("[idle-monitor] fetch_newer failed: {e}");
                    // Сессия могла рассинхрониться — на следующем витке
                    // переподключимся (connect_imap выше).
                    let _ = client.disconnect();
                }
            }
        }
        let _ = client.disconnect();
        running.store(false, Ordering::SeqCst);
    });
    Ok(())
}

#[tauri::command]
async fn email_idle_stop(monitor: State<'_, IdleMonitor>) -> Result<(), String> {
    monitor.stop.store(true, Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
async fn email_connect(config: EmailConfig, state: State<'_, EmailState>) -> Result<bool, String> {
    // Хост — только имя хоста: схема/путь/порт из вставленного URL срезаются
    // до подключения (пользователь вставляет `https://mail.example.com/`).
    let config = config.normalized().map_err(|e| e.to_string())?;
    // Disconnect any previous session before opening a new one.
    let mut guard = state.0.lock().await;
    if let Some(mut client) = guard.take() {
        client.disconnect();
    }

    let mut client = EmailClient::new(config.clone());
    client
        .connect_imap()
        .await
        .map_err(|e| format!("Failed to connect: {e}"))?;

    *guard = Some(client);
    drop(guard);
    *state.1.lock().await = Some(config);
    // Смена аккаунта/конфига обесценивает и фоновые сессии (слоты 2 и 3):
    // они держат клиента со СТАРЫМ конфигом. Иначе «быстрый» клиент
    // звонков продолжил бы ходить в прежний ящик (или падал на каждом тике).
    if let Some(mut c) = state.2.lock().await.take() {
        c.disconnect();
    }
    if let Some(mut c) = state.3.lock().await.take() {
        c.disconnect();
    }
    Ok(true)
}

#[tauri::command]
async fn email_fetch_messages(state: State<'_, EmailState>) -> Result<Vec<EmailMessage>, String> {
    email_fetch_messages_inner(&state).await
}

async fn email_fetch_messages_inner(state: &EmailState) -> Result<Vec<EmailMessage>, String> {
    // Занят — это НЕ «нет писем». Прежде при try_lock-неудаче возвращалось
    // Ok(пусто), и recovery ложно считал, что эскроу-писем нет. Теперь честная
    // ошибка: UI перепробует, а не уйдёт в ложный зелёный «пустой ящик».
    let Ok(mut guard) = state.0.try_lock() else {
        return Err("Email client busy; retry full scan".to_string());
    };
    let client = guard
        .as_mut()
        .ok_or_else(|| "Not connected to email server".to_string())?;
    // Дедлайн полного скана — 30с, единственный. fetch_messages_with_timeout
    // РЕАЛЬНО прерывает блокирующий I/O (shutdown сокета), поэтому по истечении
    // нет смысла в автоматическом ретрае ещё на 75с: таймаут = нездоровая
    // сессия/сервер, следующий deliberate attempt сам переподключится через
    // ensure_connected после backoff.
    match client.fetch_messages().await {
        Ok(v) => {
            client.note_success();
            Ok(v)
        }
        Err(e) => {
            // Реальная ошибка (сеть/parse/таймаут внутри fetch): засчитываем в
            // лестницу backoff и возвращаем сразу. Сессия уже сброшена на Err
            // (fetch_messages_with_timeout), слот переиспользуем — следующий
            // вызов ensure_connected переподключится после паузы. НЕ делаем
            // немедленный 75с-ретрай-шторм.
            let delay = client.note_failure();
            log::warn!(
                "imap: fetch failed (streak={}, next connect in {}s): {e}",
                client.fail_streak(),
                delay.as_secs()
            );
            Err(e.to_string())
        }
    }
}

/// Инкрементальный фетч: только письма новее per-folder UID-курсоров.
/// Возвращает новые письма + обновлённые курсоры; первый запуск (пустые
/// курсоры) — полный скан последних писем + инициализация курсоров.
#[tauri::command]
async fn email_fetch_incremental(
    state: State<'_, EmailState>,
    cursors: HashMap<String, u32>,
) -> Result<IncrementalFetchResult, String> {
    // Поллинг НЕ ждёт lock: если клиент занят UI-операцией (fetch_bodies при
    // открытии чата), тик молча пропускается — фоновый поллинг не должен
    // из-за «Timed out waiting for email client lock»).
    let Ok(mut guard) = state.0.try_lock() else {
        eprintln!("[email] incremental SKIPPED: client lock busy");
        return Ok(IncrementalFetchResult {
            messages: vec![],
            cursors,
        });
    };
    // Весь поллинг ≤ 35с: если IMAP-сессия деградировала (троттлинг Gmail,
    // сеть), fetch_newer/reconnect не должны держать клиент и lock вечно.
    let result = t_timeout(Duration::from_secs(35), async {
        let client = guard
            .as_mut()
            .ok_or_else(|| "Not connected to email server".to_string())?;
        let to_result = |r: anyhow::Result<(Vec<EmailMessage>, HashMap<String, u32>)>| {
            r.map(|(messages, cursors)| IncrementalFetchResult { messages, cursors })
                .map_err(|e| e.to_string())
        };
        match to_result(client.fetch_newer(&cursors).await) {
            Ok(v) => Ok(v),
            Err(first_err) => {
                // Тот же backoff, что в быстром пути: иначе поллинг каждые
                // несколько секунд поднимал новый TCP+TLS без паузы — вклад в
                // шторм реконнектов.
                let delay = client.note_failure();
                log::warn!(
                    "imap: incremental fetch failed (streak={}, reconnect in {}s): {first_err}",
                    client.fail_streak(),
                    delay.as_secs()
                );
                t_timeout(
                    Duration::from_secs(20),
                    client.reconnect_imap_rate_limited(Duration::from_secs(5)),
                )
                .await
                .map_err(|_| format!("Reconnect timed out (original: {first_err})"))?
                .map_err(|e| format!("Reconnect failed: {e} (original: {first_err})"))?;
                let retry = to_result(client.fetch_newer(&cursors).await);
                if retry.is_ok() {
                    client.note_success();
                }
                retry
            }
        }
    })
    .await
    .map_err(|_| "Incremental fetch timed out".to_string())?;
    drop(guard);
    result
}

#[tauri::command]
async fn email_fetch_incremental_fast(
    state: State<'_, EmailState>,
    cursors: HashMap<String, u32>,
) -> Result<IncrementalFetchResult, String> {
    // email_fetch_bodies), НЕ конкурирует за основной lock (state.0), который
    // может быть занят зависшими операциями (троттлинг Gmail) — при этом
    // входящий call_request не виден часами.
    let cfg = t_timeout(Duration::from_secs(10), state.1.lock())
        .await
        .map_err(|_| "Timed out waiting for config lock".to_string())?
        .clone()
        .ok_or_else(|| "Not connected to email server".to_string())?;
    // Постоянная сессия в слоте 3: раньше здесь каждый страховочный тик
    // (раз в 7с) создавал НОВЫЙ EmailClient и делал полный TCP+TLS+login —
    // вторая (после IDLE-монитора) причина постоянных «imap: connected».
    // Теперь клиент живёт между тиками; при обрыве — reconnect_imap()
    // с тем же backoff-лестницей.
    let mut guard = t_timeout(Duration::from_secs(10), state.3.lock())
        .await
        .map_err(|_| "Timed out waiting for fast client lock".to_string())?;
    if guard.is_none() {
        *guard = Some(EmailClient::new(cfg.clone()));
    }
    let client = guard.as_mut().expect("just set");
    // ensure_connected: сессия переиспользуется между тиками, а новый
    // TCP+TLS поднимается только при реальном обрыве (+ backoff-лестница при
    // серии неудач). Прежде здесь стоял безусловный connect_imap() — каждое
    // срабатывание страховочного таймера (раз в 7с) открывало новое соединение
    // с ящиком, даже когда старое было живо.
    if let Err(e) = t_timeout(Duration::from_secs(20), client.ensure_connected()).await {
        return Err(format!("Failed to connect for fast fetch: {e}"));
    }
    let to_result = |r: anyhow::Result<(Vec<EmailMessage>, HashMap<String, u32>)>| {
        r.map(|(messages, cursors)| IncrementalFetchResult { messages, cursors })
            .map_err(|e| e.to_string())
    };
    let first = t_timeout(Duration::from_secs(30), client.fetch_newer(&cursors)).await;
    match first {
        Ok(Ok(v)) => {
            client.note_success();
            to_result(Ok(v)).map_err(|e| e)
        }
        Ok(Err(first_err)) => {
            // Сессия рассыпалась — засчитываем неудачу в лестнице и делаем
            // ОДИН ограниченный реконнект с повтором. note_failure() ставит
            // connect_retry_after, reconnect_imap_rate_limited() выжидает
            // остаток паузы (2с→5с→15с→30с→60с): серия сбоев больше не даёт
            // новый TCP+TLS на каждом тике таймера. Без этого быстрый путь
            // был второй половиной шторма подключений.
            let delay = client.note_failure();
            log::warn!(
                "imap: fast fetch failed (streak={}, reconnect in {}s): {first_err}",
                client.fail_streak(),
                delay.as_secs()
            );
            t_timeout(
                Duration::from_secs(20),
                client.reconnect_imap_rate_limited(Duration::from_secs(5)),
            )
            .await
            .map_err(|_| format!("Fast reconnect timed out (original: {first_err})"))?
            .map_err(|e| format!("Fast reconnect failed: {e} (original: {first_err})"))?;
            match t_timeout(Duration::from_secs(30), client.fetch_newer(&cursors)).await {
                Ok(Ok(v)) => {
                    client.note_success();
                    to_result(Ok(v)).map_err(|e| e)
                }
                Ok(Err(e)) => Err(format!(
                    "Fast fetch retry failed: {e} (original: {first_err})"
                )),
                Err(_) => Err("Fast incremental fetch timed out (retry)".to_string()),
            }
        }
        Err(_) => Err("Fast incremental fetch timed out".to_string()),
    }
}

#[tauri::command]
async fn email_fetch_body(
    uid: String,
    folder: Option<String>,
    state: State<'_, EmailState>,
) -> Result<String, String> {
    let folder = folder.unwrap_or_else(|| "INBOX".to_string());
    // Поштучный фетч (инвайты/аватары) НЕ должен держать lock вечно:
    // таймаут на lock и на саму операцию — иначе при медленном сокете
    // N писем × 30с блокируют UI-фетчи тел.
    let mut guard = t_timeout(Duration::from_secs(30), state.0.lock())
        .await
        .map_err(|_| "Timed out waiting for email client lock".to_string())?;
    let client = guard
        .as_mut()
        .ok_or_else(|| "Not connected to email server".to_string())?;
    match t_timeout(
        Duration::from_secs(25),
        client.fetch_message_body(&uid, &folder),
    )
    .await
    {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(first_err)) => {
            // Поштучный фетч тоже идёт по лестнице backoff: иначе N писем
            // подряд давали N реконнектов без паузы.
            let delay = client.note_failure();
            log::warn!(
                "imap: fetch body failed (streak={}, reconnect in {}s): {first_err}",
                client.fail_streak(),
                delay.as_secs()
            );
            t_timeout(
                Duration::from_secs(15),
                client.reconnect_imap_rate_limited(Duration::from_secs(3)),
            )
            .await
            .map_err(|_| format!("Reconnect timed out (original: {first_err})"))?
            .map_err(|e| format!("Reconnect failed: {e} (original: {first_err})"))?;
            let retry = t_timeout(
                Duration::from_secs(25),
                client.fetch_message_body(&uid, &folder),
            )
            .await
            .map_err(|_| "Timed out fetching body (retry)".to_string())?;
            if retry.is_ok() {
                client.note_success();
            }
            retry.map_err(|e| e.to_string())
        }
        Err(_) => Err("Timed out fetching message body".to_string()),
    }
}

#[tauri::command]
async fn email_fetch_bodies(
    uids: Vec<String>,
    folder: Option<String>,
    state: State<'_, EmailState>,
) -> Result<Vec<(String, String)>, String> {
    let folder = folder.unwrap_or_else(|| "INBOX".to_string());
    // Батчевый фетч тел идёт через ОБЩИЙ клиент из слота 0, а не через
    // новый EmailClient + connect_imap() на каждый вызов: тот вариант
    // поднимал новый TCP+TLS на каждый батч и плодил IMAP-шторм
    // (connect → обрыв ~30с → reconnect → connect …), плюс не делил
    // лестницу backoff (note_failure/fail_streak), поэтому её streak
    // всегда оставался 0 и паузы между реконнектами не было.
    //
    // Батч бывает долгим (до 60с), поэтому блокировать слот 0 нельзя:
    // try_lock + «Busy, retry later» вместо ожидания. Пока слот занят
    // поллингом/UI-операцией, UI покажет ошибку и повторит.
    let Ok(mut guard) = state.0.try_lock() else {
        return Err("Busy, retry later".to_string());
    };
    let client = guard
        .as_mut()
        .ok_or_else(|| "Not connected to email server".to_string())?;
    match t_timeout(Duration::from_secs(60), client.fetch_bodies(&uids, &folder)).await {
        Ok(Ok(v)) => {
            client.note_success();
            Ok(v)
        }
        Ok(Err(first_err)) => {
            // Рассинхрон сессии (fetch_bodies возвращает Err, когда ВСЕ тела
            // пустые) на общем долгоживущем соединении — лечим реконнектом
            // по лестнице backoff, как это делают fetch_messages/fetch_body.
            let delay = client.note_failure();
            log::warn!(
                "imap: fetch_bodies failed (streak={}, reconnect in {}s): {first_err}",
                client.fail_streak(),
                delay.as_secs()
            );
            t_timeout(
                Duration::from_secs(15),
                client.reconnect_imap_rate_limited(Duration::from_secs(3)),
            )
            .await
            .map_err(|_| format!("Reconnect timed out (original: {first_err})"))?
            .map_err(|e| format!("Reconnect failed: {e} (original: {first_err})"))?;
            let retry = t_timeout(Duration::from_secs(60), client.fetch_bodies(&uids, &folder))
                .await
                .map_err(|_| "Timed out fetching message bodies (retry)".to_string())?;
            if retry.is_ok() {
                client.note_success();
            }
            retry.map_err(|e| e.to_string())
        }
        Err(_) => Err("Timed out fetching message bodies".to_string()),
    }
}

/// Скопировать эскроу-письмо из спама/ToMyself во INBOX.
/// Вызывается из locateEscrow при нахождении письма не в INBOX.
#[tauri::command]
async fn email_copy_to_inbox(
    uid: String,
    folder: String,
    state: State<'_, EmailState>,
) -> Result<(), String> {
    // COPY тоже идёт через общий клиент из слота 0: новый EmailClient +
    // connect_imap() на каждый вызов (как было) давал ещё один TCP+TLS
    // в и без того штормящий IMAP-пул. Операция быстрая, но слот 0 всё
    // равно не блокируем — try_lock, при конкуренции «Busy, retry later».
    let Ok(mut guard) = state.0.try_lock() else {
        return Err("Busy, retry later".to_string());
    };
    let client = guard
        .as_mut()
        .ok_or_else(|| "Not connected to email server".to_string())?;
    t_timeout(Duration::from_secs(30), client.copy_to_inbox(&folder, &uid))
        .await
        .map_err(|_| "Timed out copying to inbox".to_string())
        .and_then(|r| r.map_err(|e| e.to_string()))
}

#[tauri::command]
async fn email_send(
    to: String,
    subject: String,
    body: String,
    state: State<'_, EmailState>,
) -> Result<bool, String> {
    // SMTP НЕ ждёт IMAP-lock: берём config из отдельного слота и отправляем
    // своим транспортом. Иначе при зависшей IMAP-сессии (сломанный сокет —
    // каждая операция упирается в 30с таймаут) отправка ждала бы lock и
    // падала «Timed out waiting for email client lock».
    // EmailClient здесь — ТОЛЬКО контейнер EmailConfig для lettre-транспорта:
    // send_email() не обращается к imap_session и не открывает IMAP-соединение
    // (новый EmailClient просто создаётся с imap_session: None). Поэтому на
    // IMAP-шторм это не влияет — SMTP-соединение своё, короткоживущее.
    let cfg = t_timeout(Duration::from_secs(10), state.1.lock())
        .await
        .map_err(|_| "Timed out waiting for config lock".to_string())?
        .clone()
        .ok_or_else(|| "Not connected to email server".to_string())?;
    let mut client = EmailClient::new(cfg);
    // SMTP: lettre-транспорт с 30с таймаутом на операцию. ВАЖНО
    // отправку успешной, ретрай не запускался, сигнал звонка терялся навсегда
    // Теперь возвращаем реальный статус: Err → JS-ретрай sendCallEnvelope ×3.
    match t_timeout(
        Duration::from_secs(45),
        client.send_email(&to, &subject, &body),
    )
    .await
    {
        Ok(Ok(())) => Ok(true),
        Ok(Err(e)) => {
            eprintln!("[email] send error: {e}");
            Err(format!("SMTP send failed: {e}"))
        }
        Err(_) => {
            eprintln!("[email] send timed out (45s)");
            Err("SMTP send timed out".to_string())
        }
    }
}

/// Отправка data-письма download-on-demand с заданным Message-ID.
/// Тело — большой зашифрованный конверт (десятки МБ base64), поэтому таймаут
/// больше, чем у обычных писем (120с против 45с).
#[tauri::command]
async fn email_send_dod(
    to: String,
    subject: String,
    body: String,
    message_id: String,
    state: State<'_, EmailState>,
) -> Result<bool, String> {
    // Как и в email_send: EmailClient — только контейнер EmailConfig для
    // lettre (SMTP через send_email_with_id). imap_session не используется,
    // IMAP-соединение не открывается → на IMAP-шторм не влияет.
    let cfg = t_timeout(Duration::from_secs(10), state.1.lock())
        .await
        .map_err(|_| "Timed out waiting for config lock".to_string())?
        .clone()
        .ok_or_else(|| "Not connected to email server".to_string())?;
    let mut client = EmailClient::new(cfg);
    let mid = if message_id.trim().is_empty() {
        None
    } else {
        Some(message_id.as_str())
    };
    match t_timeout(
        Duration::from_secs(120),
        client.send_email_with_id(&to, &subject, &body, mid),
    )
    .await
    {
        Ok(Ok(())) => Ok(true),
        Ok(Err(e)) => {
            eprintln!("[email] dod send error: {e}");
            Err(format!("SMTP send failed: {e}"))
        }
        Err(_) => {
            eprintln!("[email] dod send timed out (120s)");
            Err("SMTP send timed out".to_string())
        }
    }
}

#[tauri::command]
async fn email_disconnect(
    state: State<'_, EmailState>,
    monitor: State<'_, IdleMonitor>,
) -> Result<(), String> {
    // Фоновый монитор гасим первым — иначе он переподключится сразу после disconnect.
    monitor.stop.store(true, Ordering::SeqCst);
    let mut guard = state.0.lock().await;
    if let Some(mut client) = guard.take() {
        client.disconnect();
    }
    // IDLE-клиент тоже закрываем — отдельная сессия (слот 2).
    let mut idle = state.2.lock().await;
    if let Some(mut client) = idle.take() {
        client.disconnect();
    }
    // И «быстрый» клиент звонков (слот 3) — постоянная сессия между тиками.
    let mut fast = state.3.lock().await;
    if let Some(mut client) = fast.take() {
        client.disconnect();
    }
    *state.1.lock().await = None;
    Ok(())
}

/// Результат IMAP IDLE (Фаза 1.5 звонков): появилось ли новое письмо.
#[derive(Serialize)]
struct IdleResult {
    changed: bool,
}

/// РЕЗЕРВНЫЙ IMAP IDLE (владелец IDLE — монитор email_start_idle_monitor).
/// Блокируется до появления нового письма в `folder` или истечения
/// `timeout_ms`; сигнализация звонков call_* доходит за ~1с вместо 3с
/// ускоренного поллинга. Своя сессия (слот 2 EmailState) — основная
/// (поллинг/UI) не блокируется.
///
/// Вызывается из JS ТОЛЬКО когда монитор не поднялся (см. features/relay.js
/// idleLoop): держать второй IDLE параллельно монитору нельзя — это ровно тот
/// двойной IDLE, из-за которого штормили подключения.
#[tauri::command]
async fn email_idle_wait(
    state: State<'_, EmailState>,
    folder: Option<String>,
    timeout_ms: Option<u64>,
) -> Result<IdleResult, String> {
    let folder = folder.unwrap_or_else(|| "INBOX".to_string());
    let timeout_ms = timeout_ms.unwrap_or(20_000).clamp(1000, 120_000);
    // Конфиг из слота 1 (как email_fetch_bodies) — IDLE-клиент создаётся
    // лениво при первом вызове и живёт до email_disconnect.
    let cfg = state
        .1
        .lock()
        .await
        .clone()
        .ok_or_else(|| "Not connected to email server".to_string())?;
    let mut guard = state.2.lock().await;
    if guard.is_none() {
        *guard = Some(EmailClient::new(cfg));
    }
    let client = guard.as_mut().expect("just set");
    // IDLE — синхронная IMAP-операция (как uid_fetch в imap 2.4.1);
    // ограничивается самим wait_with_timeout, t_timeout её не прервёт.
    client
        .idle_wait(&folder, Duration::from_millis(timeout_ms))
        .await
        .map(|o| IdleResult {
            changed: o == IdleOutcome::Changed,
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn groups_load() -> Result<Vec<groups::Group>, String> {
    groups::load_groups()
        .map(|g| g.into_values().collect())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn groups_create(name: String, creator: String) -> Result<groups::Group, String> {
    groups::create_group(&name, &creator).map_err(|e| e.to_string())
}

#[tauri::command]
fn groups_add_member(group_id: String, email: String) -> Result<groups::Group, String> {
    groups::add_member(&group_id, &email).map_err(|e| e.to_string())?;
    groups::load_groups()
        .map(|g| {
            g.get(&group_id)
                .cloned()
                .ok_or_else(|| "Group not found".to_string())
        })
        .map_err(|e| e.to_string())?
}

/// M2.1: Generate an invite token for group sync (ADR-001).
#[tauri::command]
fn groups_invite(group_id: String, invitee_email: String) -> Result<groups::InviteToken, String> {
    groups::group_invite(&group_id, &invitee_email).map_err(|e| e.to_string())
}

/// M2.1: Accept an invite token — registers invitee as member (idempotent),
/// returns the resolved group_id so JS can fetch the encrypted key share
/// via import_group.
#[tauri::command]
fn groups_accept_invite(token: String, invitee_email: String) -> Result<String, String> {
    groups::accept_invite(&token, &invitee_email).map_err(|e| e.to_string())
}

/// M2.2: Ingest a presence heartbeat (ledger persist).
#[tauri::command]
fn presence_ingest(email: String, ts: i64, source: String) -> Result<(), String> {
    presence::ingest_heartbeat(&email, ts, &source).map_err(|e| e.to_string())
}

/// M2.2: Query last-seen timestamp for a peer.
#[tauri::command]
fn presence_last_seen(email: String) -> Result<Option<i64>, String> {
    presence::last_seen(&email).map_err(|e| e.to_string())
}

/// M2.3: Parse a decrypted call-signal envelope (parity JS parseCallSignal).
#[tauri::command]
fn call_parse_signal(decrypted: String) -> Result<Option<vault_client::vault::CallSignal>, String> {
    Ok(vault_client::vault::parse_call_signal(&decrypted))
}

/// Смена адреса участника группы (смена почты, тот же fingerprint).
/// Фронт проверяет, что old/new привязаны к одному ключу (peer_keys).
#[tauri::command]
fn groups_rename_member(
    group_id: String,
    old_email: String,
    new_email: String,
) -> Result<groups::Group, String> {
    groups::rename_member(&group_id, &old_email, &new_email).map_err(|e| e.to_string())?;
    groups::load_groups()
        .map(|g| {
            g.get(&group_id)
                .cloned()
                .ok_or_else(|| "Group not found".to_string())
        })
        .map_err(|e| e.to_string())?
}

/// Membership по fingerprint: ленивая починка отпечатков участников группы по
/// `peer_keys`. Заменяет прежний `groups_save_member_fingerprints`, которому
/// фронт передавал публичные ключи и который писал их в поле отпечатка —
/// оттуда в живом `groups.json` две формы одного поля. Теперь ключ читает
/// мост, а форму отпечатка решает ядро, поэтому фронт не знает ни того, ни
/// другого.
#[tauri::command]
fn groups_backfill_member_fingerprints(group_id: String) -> Result<groups::Group, String> {
    groups::backfill_member_fingerprints(&group_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Group not found".to_string())
}

/// «Мои группы»: фильтр по fingerprint (первичный) + адресам (текущий и алиасы).
///
/// Идентичность = отпечаток публичного ключа: он не меняется при смене почты.
/// Адрес — legacy-fallback. Именно поэтому после смены email группы, контакты
/// и каналы продолжают работать: участник опознаётся по отпечатку, а не по
/// адресу. Логика и тесты — в groups::filter_own_groups.
#[tauri::command]
fn groups_load_own(
    email: String,
    fingerprint: String,
    aliases: Vec<String>,
) -> Result<Vec<groups::Group>, String> {
    let all = groups::load_groups()
        .map(|g| g.into_values().collect::<Vec<_>>())
        .map_err(|e| e.to_string())?;
    let mut mine = groups::filter_own_groups(&all, &email, &fingerprint, &aliases);
    // Порядок групп обязан быть детерминированным: groups.json лежит в
    // HashMap, а итерация по HashMap в Rust рандомизирована на каждый процесс
    // (SipHash со случайным seed). Без сортировки список в UI прыгал между
    // перезапусками/перечитываниями — «список групп меняется сам».
    // Само решение (created_at по убыванию, тай-брейкер id) — в ядре
    // (`group_rules::group_order`), здесь только обход.
    mine.sort_by(|a, b| {
        vault_client::vault::group_rules::group_order(&a.created_at, &a.id, &b.created_at, &b.id)
    });
    Ok(mine)
}

/// Кого из участников групп добавить в список контактов. Одна команда на
/// всю добивку вместо вопроса «это я?» на каждого участника: решение
/// («свой», «уже известный адрес», «та же идентичность под другим адресом»)
/// принимает ядро (`vault::identity` + `groups::contacts_to_pad`), фронт
/// складывает возвращённые адреса в строки списка.
///
/// Алиасы своих аккаунтов лежат в peer_keys наравне с чужими ключами, поэтому
/// наш публичный ключ берётся из keypair хранилища, а отпечаток — вычисленный
/// по нему (значение фронта может быть пустым на первом запуске).
#[tauri::command]
fn groups_contacts_to_pad(
    email: String,
    fingerprint: String,
    aliases: Vec<String>,
    members: Vec<(String, String)>,
    contacts: Vec<(String, String)>,
) -> Result<Vec<String>, String> {
    let own_public_key = key_store::load_keypair()
        .map_err(|e| e.to_string())?
        .map(|kp| kp.public_key)
        .unwrap_or_default();
    let fp = match crypto::fingerprint_cmd(&own_public_key) {
        Ok(computed) => computed,
        Err(_) => fingerprint,
    };
    Ok(groups::contacts_to_pad(
        &members,
        &contacts,
        &email,
        &aliases,
        &fp,
        &own_public_key,
    ))
}

/// Отфильтровать список контактов, убрав «себя»: свой адрес (email ∪
/// алиасы, нормальная форма) и записи с нашим публичным ключом. Контакты —
/// общий peer-store на машину, прежний фильтр фронта сравнивал строки
/// регистрозависимо и без ключа, из-за чего собственный аккаунт стоял в
/// списке контактом. Пара (email, public_key) — форма, решение — в ядре.
#[tauri::command]
fn contacts_drop_own(
    email: String,
    fingerprint: String,
    aliases: Vec<String>,
    contacts: Vec<(String, String)>,
) -> Result<Vec<(String, String)>, String> {
    let own_public_key = key_store::load_keypair()
        .map_err(|e| e.to_string())?
        .map(|kp| kp.public_key)
        .unwrap_or_default();
    Ok(groups::contacts_drop_own(
        &contacts,
        &email,
        &aliases,
        &fingerprint,
        &own_public_key,
    ))
}

/// Формы адреса, под которыми может лежать ключ собеседника после смены
/// почты: сам адрес, конец цепочки `email-aliases` и адреса, которые резолвятся
/// В этот. Правило цепочки (и защита от цикла A→B→A) — в ядре
/// (`vault_core::identity::address_variants`); здесь только словарь из kv
/// аккаунта и его разбор.
///
/// ЗАЧЕМ. Гейт «есть ли ключ пира» спрашивал ключ по ГОЛОЙ строке адреса, не
/// зная словаря: после ренейма тап по известному адресу открывал попап
/// «Добавить контакт» вместо чата (живые данные телефона, 24.10).
#[tauri::command]
fn identity_address_variants(account: String, address: String) -> Result<Vec<String>, String> {
    let db = open_db()?;
    let aliases = alias_dictionary(&db, &account)?;
    Ok(vault_core::identity::address_variants(&aliases, &address))
}

/// Строки словаря смены почты, уже разрешённые ядром в свежий адрес:
/// `(строка, которой адрес был, → адрес, которым он стал)`. Фронт держит ответ
/// как кэш и резолвит строку из письма одним поиском, а не обходом цепочки
/// в JS (вторая копия обхода расходилась с ядром молча).
#[tauri::command]
fn identity_alias_resolutions(account: String) -> Result<Vec<(String, String)>, String> {
    let db = open_db()?;
    let aliases = alias_dictionary(&db, &account)?;
    Ok(vault_core::identity::alias_resolutions(&aliases))
}

/// Запомнить смену почты собеседника в словаре `email-aliases` аккаунта.
///
/// Правило записи (замена старой пары и анти-цикл `A→B→A`) — в ядре
/// (`alias_pairs_after_remember`): цепочка `{A:B, B:A}` зацикливала резолв,
/// и победитель зависел от порядка перечитывания писем. Ошибку чтения не
/// подменяем пустым словарём: иначе один сбой чтения затёр бы все прежние
/// смены единственной новой парой.
#[tauri::command]
fn identity_alias_remember(
    account: String,
    old_email: String,
    new_email: String,
) -> Result<Vec<(String, String)>, String> {
    let db = open_db()?;
    let aliases = alias_dictionary(&db, &account)?;
    let next = vault_core::identity::alias_pairs_after_remember(&aliases, &old_email, &new_email);
    write_alias_dictionary(&db, &account, &next)?;
    Ok(vault_core::identity::alias_resolutions(&next))
}

/// «Это письмо от нас?» — один предикат для всех handshake-путей фронта
/// (sweep старых писем, попап инвайта, авто-принятие accept). Отправитель
/// приводится к свежему адресу и сравнивается с нашим нормальной формой;
/// четыре прежние копии сравнивали строки ПОСЛЕ резолва регистрозависимо,
/// поэтому своё письмо с адресом в другом регистре возвращало наш ключ в
/// контакты. Ошибку чтения словаря отдаём ошибкой, а не `false`: фронт
/// откатывается к прежнему сравнению, а не считает своё письмо чужим молча.
#[tauri::command]
fn identity_is_own_address(
    account: String,
    own_email: String,
    address: String,
) -> Result<bool, String> {
    let db = open_db()?;
    let aliases = alias_dictionary(&db, &account)?;
    Ok(vault_core::identity::is_own_address(
        &aliases,
        &own_email,
        &address,
    ))
}

/// Словарь `email-aliases` (kv, JSON-объект `{старый: новый}`) в пары ядра.
/// Неразобранное значение — пустой словарь: фронт тогда резолвит по голому
/// адресу, как до переноса правила в Rust.
fn alias_pairs(raw: Option<String>) -> Vec<(String, String)> {
    let Some(s) = raw else { return Vec::new() };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&s) else {
        return Vec::new();
    };
    match value.as_object() {
        Some(map) => map
            .iter()
            .map(|(from, to)| (from.clone(), to.as_str().unwrap_or_default().to_string()))
            .collect(),
        None => Vec::new(),
    }
}

/// Чтение словаря аккаунта — единственная строка kv, из которой живут все
/// четыре команды (`address_variants`, `alias_resolutions`, `alias_remember`,
/// `is_own_address`).
/// Ошибку чтения отдаём ошибкой, а не пустым словарём (тот же контракт, что у
/// `settings_flag`): соврать «алиасов нет» хуже, чем вернуть ошибку.
fn alias_dictionary(db: &Storage, account: &str) -> Result<Vec<(String, String)>, String> {
    let raw = db
        .kv_get(account, "email-aliases")
        .map_err(|e| e.to_string())?;
    Ok(alias_pairs(raw))
}

/// Запись словаря в kv аккаунта: JSON-объект с нормальными ключами ядра.
/// Порядок пар не значим — читатель ищет по ключу; ключ и значение уже
/// нормализованы правилом `alias_pairs_after_remember`.
fn write_alias_dictionary(
    db: &Storage,
    account: &str,
    aliases: &[(String, String)],
) -> Result<(), String> {
    let obj: serde_json::Map<String, serde_json::Value> = aliases
        .iter()
        .map(|(from, to)| (from.clone(), serde_json::Value::String(to.clone())))
        .collect();
    db.kv_set(
        account,
        "email-aliases",
        &serde_json::Value::Object(obj).to_string(),
    )
    .map_err(|e| e.to_string())
}

/// Эффективное значение тумблера возможности: чтение kv + правило дефолта.
///
/// ЗАЧЕМ КОМАНДА. До неё дефолт жил в двух местах фронта (`expCalls: false` в
/// data и `=== '1'` при перечитывании), и смена продуктового решения (звонки
/// «по умолчанию включены») требует не забыть ни одной строки; забыл — и кнопка
/// на секунду появляется, потом гаснет. Фронт спрашивает по имени, ответ один.
/// Ошибку чтения БД дефолтом не подменяем: соврать «выключено» хуже, чем
/// вернуть ошибку — фронт тогда сохраняет показанное состояние, а сломанное
/// чтение видно.
#[tauri::command]
fn settings_flag(name: String) -> Result<bool, String> {
    let stored = open_db()?
        .kv_get("anon", &name)
        .map_err(|e| e.to_string())?;
    Ok(vault_core::settings::flag_enabled(&name, stored.as_deref()))
}

/// Записать выбор пользователя (тумблер). Форма записи — у ядра
/// (`flag_stored`), та же, что читает `settings_flag`.
#[tauri::command]
fn settings_flag_set(name: String, enabled: bool) -> Result<(), String> {
    open_db()?
        .kv_set("anon", &name, vault_core::settings::flag_stored(enabled))
        .map_err(|e| e.to_string())
}

/// kv-ключ настройки «каким транспортом отправлять» (аккаунта, не 'anon').
const TRANSPORT_PREFERENCE_KEY: &str = "transport-preference";

/// План доставки для аккаунта: что делать с ОЧЕРЕДНЫМ сообщением/сигналом.
///
/// `relay_available` — факт состояния релея (тумблер пользователя, живой ли
/// ответ, остался ли суточный лимит). Факт знает фронт, а ПРАВИЛО, что с ним
/// делать, — ядро (`vault_core::transport::plan`): в Rust переезжает решение,
/// состояние не переезжает.
///
/// Испорченное значение настройки разбирается в «auto»: доставка не должна
/// зависеть от мусора в kv.
#[tauri::command]
fn transport_plan(
    account: String,
    relay_available: bool,
) -> Result<vault_core::transport::Plan, String> {
    let stored = open_db()?
        .kv_get(&account, TRANSPORT_PREFERENCE_KEY)
        .map_err(|e| e.to_string())?;
    Ok(vault_core::transport::plan(
        vault_core::transport::parse_preference(stored.as_deref()),
        relay_available,
    ))
}

/// Записать выбор транспорта. В kv попадает только нормализованное имя из
/// ядра — написать «что-то постороннее» нельзя.
#[tauri::command]
fn transport_preference_set(account: String, preference: String) -> Result<(), String> {
    let normalized = vault_core::transport::parse(&preference);
    open_db()?
        .kv_set(&account, TRANSPORT_PREFERENCE_KEY, normalized)
        .map_err(|e| e.to_string())
}

/// Что значит отказ публикации: суточный лимит (молчать до полуночи UTC) или
/// вспышка запросов (повторить почти сразу).
///
/// ЗАЧЕМ КОМАНДА. Оба случая приходят одним кодом 429, а для клиента значат
/// противоположное. Пока фронт различал их сам, любой 429 записывался как
/// «лимит дня», и после пачки сигналов звонка (setup + ICE-кандидаты) релей
/// замолкал на сутки. Как читать ОТВЕТ СЕРВЕРА — протокольное решение, оно в
/// ядре (`vault_core::relay::pub_rejection`); фронт передаёт код и тело.
#[tauri::command]
fn relay_pub_rejection(status: u16, body: String) -> vault_core::relay::Rejection {
    vault_core::relay::pub_rejection(status, &body)
}

/// Текущий выбор транспорта (для подписи тумблера во фронте). Возвращается
/// нормализованное имя: «настройки нет» и «в kv мусор» — оба «auto».
#[tauri::command]
fn transport_preference(account: String) -> Result<&'static str, String> {
    let stored = open_db()?
        .kv_get(&account, TRANSPORT_PREFERENCE_KEY)
        .map_err(|e| e.to_string())?;
    Ok(vault_core::transport::parse_preference(stored.as_deref()))
}

/// Сдвинуть выбор (клик по чипу транспорта): порядок и форма значения — у
/// ядра, команда только читает, считает и пишет. Возвращает НОВОЕ имя, чтобы
/// фронт не пересчитывал цикл по своей копии списка.
#[tauri::command]
fn transport_preference_next(account: String) -> Result<&'static str, String> {
    let stored = open_db()?
        .kv_get(&account, TRANSPORT_PREFERENCE_KEY)
        .map_err(|e| e.to_string())?;
    let next =
        vault_core::transport::next(vault_core::transport::parse_preference(stored.as_deref()));
    open_db()?
        .kv_set(&account, TRANSPORT_PREFERENCE_KEY, next)
        .map_err(|e| e.to_string())?;
    Ok(next)
}

/// Права текущего пользователя в группе — один ответ вместо четырёх
/// сравнений адресов во фронте. `None` — группы нет в локальном списке
/// (её ещё не импортировали): это НЕ «не моя», а «не знаю», и фронт обязан
/// различать эти два случая (попап приглашения показывается именно когда
/// группы нет).
#[tauri::command]
fn groups_access(
    group_id: String,
    email: String,
    fingerprint: String,
    aliases: Vec<String>,
) -> Result<Option<groups::GroupAccess>, String> {
    let all = groups::load_groups().map_err(|e| e.to_string())?;
    Ok(all
        .get(&group_id)
        .map(|g| groups::group_access(g, &email, &fingerprint, &aliases)))
}

/// Числится ли адрес в составе группы (с той же формой адреса, что и в
/// `groups.json`: регистр и обрамление не значимы).
#[tauri::command]
fn groups_has_member(group_id: String, email: String) -> Result<bool, String> {
    let all = groups::load_groups().map_err(|e| e.to_string())?;
    let group = all
        .get(&group_id)
        .ok_or_else(|| "Group not found".to_string())?;
    Ok(groups::has_member(group, &email))
}

/// Переименовать адрес во всех группах сразу (переехал на новую почту я сам
/// или собеседник). Возвращает число изменённых групп, чтобы фронт перечитал
/// список только когда это имело смысл.
#[tauri::command]
fn groups_rename_address(old_email: String, new_email: String) -> Result<usize, String> {
    groups::rename_address(&old_email, &new_email).map_err(|e| e.to_string())
}

/// Заполнить СОБСТВЕННЫЙ fingerprint у участников во ВСЕХ группах (ленивая
/// миграция старых groups.json: группы, которые никто не открывал в UI,
/// иначе остаются с пустым fp и не находятся fp-only фильтром groups_load_own).
/// Идемпотентно: непустые fingerprint не затираются; пустой fp — no-op (0).
/// Возвращает число обновлённых участников.
#[tauri::command]
fn groups_backfill_my_fingerprint(email: String, fingerprint: String) -> Result<usize, String> {
    groups::backfill_my_fingerprint(&email, &fingerprint).map_err(|e| e.to_string())
}

/// Отложить приглашение в группу: ключ получателя ещё не получен. Состояние
/// живёт в groups.json (`invited`), решение о снятии — тоже там.
#[tauri::command]
fn groups_mark_invited(group_id: String, email: String) -> Result<groups::Group, String> {
    groups::mark_invited(&group_id, &email).map_err(|e| e.to_string())
}

/// Очередь ожидания ключей: кому и в какие группы ещё не ушло приглашение.
#[tauri::command]
fn groups_pending_invites() -> Result<Vec<groups::PendingInvite>, String> {
    groups::pending_invites().map_err(|e| e.to_string())
}

/// Ключ группы отправлен — ожидание снято.
#[tauri::command]
fn groups_invite_sent(group_id: String, email: String) -> Result<bool, String> {
    groups::invite_sent(&group_id, &email).map_err(|e| e.to_string())
}

#[tauri::command]
fn groups_remove_member(group_id: String, email: String) -> Result<groups::Group, String> {
    groups::remove_member(&group_id, &email).map_err(|e| e.to_string())?;
    groups::load_groups()
        .map(|g| {
            g.get(&group_id)
                .cloned()
                .ok_or_else(|| "Group not found".to_string())
        })
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn groups_set_member_role(
    group_id: String,
    email: String,
    role: String,
) -> Result<groups::Group, String> {
    let role = match role.as_str() {
        "Admin" => groups::GroupRole::Admin,
        "Member" => groups::GroupRole::Member,
        // "Moderator" is a legacy role (removed from the model) — cannot be assigned.
        _ => return Err("Unknown role".to_string()),
    };
    groups::set_member_role(&group_id, &email, role).map_err(|e| e.to_string())?;
    groups::load_groups()
        .map(|g| {
            g.get(&group_id)
                .cloned()
                .ok_or_else(|| "Group not found".to_string())
        })
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn groups_leave(group_id: String, email: String) -> Result<groups::Group, String> {
    groups::remove_member(&group_id, &email).map_err(|e| e.to_string())?;
    groups::load_groups()
        .map(|g| {
            g.get(&group_id)
                .cloned()
                .ok_or_else(|| "Group not found".to_string())
        })
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn groups_delete(group_id: String) -> Result<(), String> {
    groups::delete_group(&group_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn groups_rename(group_id: String, new_name: String) -> Result<groups::Group, String> {
    groups::rename_group(&group_id, &new_name).map_err(|e| e.to_string())
}

// ── Подпись постов канала (ADR-002) ───────────────────────────────────────

/// Ключ подписи владельца канала. Создаётся лениво при первом канале.
/// Наружу отдаётся ТОЛЬКО публичный ключ: приватный живёт в key_store
/// и в JS не уходит никогда (иначе любой XSS в WebView забирает право
/// подписи постов канала).
#[tauri::command]
fn channel_signing_key() -> Result<String, String> {
    if let Some(k) = key_store::load_channel_signing_key().map_err(|e| e.to_string())? {
        return Ok(k.public_key);
    }
    let (priv_hex, pub_hex) = channel_signing::generate().map_err(|e| e.to_string())?;
    key_store::save_channel_signing_key(&key_store::StoredChannelSigningKey {
        public_key: pub_hex.clone(),
        private_key: priv_hex.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
    })
    .map_err(|e| e.to_string())?;
    Ok(pub_hex)
}

/// Подписать конверт поста/мета канала.
///
/// kid передаётся HEX-СТРОКОЙ (16 символов), а не числом: key_id — это u64,
/// а JSON-число после 2^53 теряет точность. Молча подменившийся kid означал бы
/// подпись не того канала — самый опасный вид тихой ошибки здесь.
#[tauri::command]
fn channel_sign_post(kid_hex: String, env_id: String, body: String) -> Result<String, String> {
    let kid_s = kid_hex.trim();
    if kid_s.len() != 16 || !kid_s.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("bad kid: expected 16 hex chars".into());
    }
    let kid = u64::from_str_radix(kid_s, 16).map_err(|e| format!("bad kid: {e}"))?;
    let k = key_store::load_channel_signing_key()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "no channel signing key".to_string())?;
    channel_signing::sign_post(&k.private_key, kid, &env_id, &body).map_err(|e| e.to_string())
}

/// Тело письма (url-safe base64) → текст. Форма тела — правило ЯДРА
/// (`crypto::decode_url_safe_text`: переносы транспорта, QP, алфавит,
/// padding); JS-адаптеры только передают тело и разбирают JSON. Вторая копия
/// правила в JS уже разъезжалась молча (ADR-005, t_7d2c1bb1).
#[tauri::command]
fn vault_decode_url_safe_body(body: String) -> Result<String, String> {
    vault_client::crypto::decode_url_safe_text(&body).map_err(|e| e.to_string())
}

/// key_id канала (первые 8 байт read-токена, big-endian hex). Вывод — в ядре
/// (`crypto::channel_kid_hex`), а не в JS: токен разбирается ровно так же, как
/// его выводит релей, и kid не может молча разъехаться с подписью (ADR-002).
#[tauri::command]
fn channel_kid_hex(token: String) -> Result<String, String> {
    vault_client::crypto::channel_kid_hex(&token).map_err(|e| e.to_string())
}

// ── Broadcast channels (M2, docs/design/channels-protocol.md) ─────────────

/// Пара capability-токенов канала (read/write). Логика — в channels.rs,
/// которая побайтово совпадает с релеем; здесь только мост к JS.
#[tauri::command]
fn channels_tokens(key_hex: String) -> Result<(String, String), String> {
    channels::channel_tokens_cmd(key_hex)
}

#[tauri::command]
fn channels_load() -> Result<Vec<channels::Channel>, String> {
    channels::load_channels()
        .map(|c| c.into_values().collect())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn channels_create(
    name: String,
    owner: String,
    owner_fpr: String,
    about: String,
) -> Result<channels::Channel, String> {
    channels::create_channel(&name, &owner, &owner_fpr, &about).map_err(|e| e.to_string())
}

#[tauri::command]
fn channels_import(
    channel_id: String,
    name: String,
    key: String,
    owner: String,
    owner_fpr: String,
) -> Result<channels::Channel, String> {
    channels::import_channel(&channel_id, &name, &key, &owner, &owner_fpr)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn channels_update(
    channel_id: String,
    patch: channels::ChannelPatch,
) -> Result<channels::Channel, String> {
    channels::update_channel(&channel_id, &patch).map_err(|e| e.to_string())
}

#[tauri::command]
fn channels_add_known_subscriber(channel_id: String, email: String) -> Result<(), String> {
    channels::add_known_subscriber(&channel_id, &email).map_err(|e| e.to_string())
}

#[tauri::command]
fn channels_delete(channel_id: String) -> Result<(), String> {
    channels::delete_channel(&channel_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn groups_get(group_id: String) -> Result<Option<groups::Group>, String> {
    groups::load_groups()
        .map(|g| g.get(&group_id).cloned())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn groups_import(
    group_id: String,
    name: String,
    group_key: String,
    sender: String,
    created_by: Option<String>,
    members: Option<Vec<groups::GroupMember>>,
) -> Result<groups::Group, String> {
    groups::import_group(
        &group_id,
        &name,
        &group_key,
        &sender,
        created_by.as_deref(),
        members.as_deref(),
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn groups_set_key(group_id: String, group_key: String) -> Result<(), String> {
    groups::set_group_key(&group_id, &group_key).map_err(|e| e.to_string())
}

// localStorage/IndexedDB for durable state) ---
// Всё локальное состояние Vault живёт в sqlite (~/.local/share/
// com.vault.vault/vault.db): история чатов, tombstones, IMAP-курсоры,
// кэш тел, key/value.
// квота ~5 МБ (body-cache у Gmail-аккаунтов уже 3–7 МБ) и он ненадёжен
// в WebKitGTK. Никакой зависимости от IndexedDB.

fn open_db() -> Result<Storage, String> {
    Storage::open(None).map_err(|e| e.to_string())
}

#[tauri::command]
fn db_history_save(account: String, chat_key: String, messages_json: String) -> Result<(), String> {
    open_db()?
        .save_history(&account, &chat_key, &messages_json)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn db_history_load(account: String, chat_key: String) -> Result<Option<String>, String> {
    open_db()?
        .load_history(&account, &chat_key)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn db_history_clear(account: String) -> Result<(), String> {
    open_db()?
        .clear_history(&account)
        .map_err(|e| e.to_string())
}

/// Удалить историю ОДНОГО чата (смена почты собеседником: старый chat_key =
/// email пира). Отдельная команда, потому что db_history_clear чистит ВСЮ
/// историю аккаунта — для ренейма это уничтожило бы остальные переписки.
/// Хранилище — sqlite (`chat_history`, см. db_history_save/load): файл под
/// history/<email>/<chat>.json нынешний код ни разу не пишет, поэтому прежняя
/// ссылка на history_store молча НЕ удаляла строку — старый адрес пира
/// оставлял полную копию переписки в БД после ренейма (живые данные 24.10).
#[tauri::command]
fn db_history_clear_chat(account: String, chat_key: String) -> Result<(), String> {
    open_db()?
        .clear_chat_history(&account, &chat_key)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn db_tombstone_add(account: String, msg_id: String, mid: String) -> Result<(), String> {
    eprintln!("[db_tombstone_add] account={account} msg_id={msg_id} mid={mid}");
    open_db()?
        .add_tombstone(&account, &msg_id, &mid)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn db_tombstones_load(account: String) -> Result<Vec<(String, String)>, String> {
    let rows = open_db()?
        .load_tombstones(&account)
        .map_err(|e| e.to_string())?;
    eprintln!("[db_tombstones_load] account={account} rows={}", rows.len());
    Ok(rows)
}

#[tauri::command]
fn db_tombstones_clear(account: String) -> Result<(), String> {
    open_db()?
        .clear_tombstones(&account)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn db_cursors_save(account: String, cursors_json: String) -> Result<(), String> {
    open_db()?
        .save_cursors(&account, &cursors_json)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn db_cursors_load(account: String) -> Result<HashMap<String, u32>, String> {
    open_db()?.load_cursors(&account).map_err(|e| e.to_string())
}

#[tauri::command]
fn db_body_cache_set(account: String, cache_key: String, body: String) -> Result<(), String> {
    open_db()?
        .body_cache_set(&account, &cache_key, &body)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn db_body_cache_get(account: String, cache_key: String) -> Result<Option<String>, String> {
    open_db()?
        .body_cache_get(&account, &cache_key)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn db_body_cache_clear(account: String) -> Result<(), String> {
    open_db()?
        .body_cache_clear(&account)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn db_body_cache_load_all(account: String) -> Result<Vec<(String, String)>, String> {
    open_db()?
        .body_cache_load_all(&account)
        .map_err(|e| e.to_string())
}

/// автоочистка — удалить с устройства всё старше cutoff (ISO).
#[tauri::command]
fn db_autoclean_purge(account: String, keys_json: String) -> Result<usize, String> {
    open_db()?
        .autoclean_purge(&account, &keys_json)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn debug_log(msg: String) {
    eprintln!("[JS] {}", msg);
}

/// RELEASE-PREP: проверка обновлений. GET latest.json с
/// vault-msg.ru (статический файл на нашем nginx, без серверного кода).
/// Возвращает {version, changelog, apk_url, desktop_url} или
/// Err(message) при сетевой недоступности — фронт покажет мягкий текст.
/// HTTP-клиент: native-tls (уже в дереве для lettre) — без новых зависимостей.
/// Хост проверки обновлений (RELEASE-PREP): connect + Host-заголовок в check_app_update.
const UPDATE_ENDPOINT_HOST: &str = "vault-msg.ru";

#[tauri::command]
async fn check_app_update(current_version: String) -> Result<Option<serde_json::Value>, String> {
    const TIMEOUT_SECS: u64 = 10;

    // Сравнение версий — в ядре (`vault_client::vault::semver`): численное по
    // компонентам, не лексикографическое, и под меркой `rust-mutation-gate`.
    let version_gt = vault_client::vault::semver::version_gt;

    let response = t_timeout(std::time::Duration::from_secs(TIMEOUT_SECS), async {
        use std::io::Read;
        use std::net::TcpStream;

        // native-tls handshake + минимальный HTTP/1.1 GET. Сервер — наш nginx
        // со статикой; редиректов и чанков не ожидаем, но обрабатываем оба.
        let connector = native_tls::TlsConnector::new().map_err(|e| e.to_string())?;
        let stream = TcpStream::connect((UPDATE_ENDPOINT_HOST, 443)).map_err(|e| e.to_string())?;
        let mut stream = connector
            .connect(UPDATE_ENDPOINT_HOST, stream)
            .map_err(|e| e.to_string())?;
        let req = format!(
            "GET /latest.json HTTP/1.1\r\nHost: {}\r\nUser-Agent: Vault/{}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
            UPDATE_ENDPOINT_HOST, current_version
        );
        use std::io::Write;
        stream
            .write_all(req.as_bytes())
            .map_err(|e| e.to_string())?;
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        Ok::<String, String>(String::from_utf8_lossy(&buf).to_string())
    })
    .await
    .map_err(|_| "timeout".to_string())??;

    // Выделить тело: после первого пустого-строчного разделителя.
    let body = response
        .split("\r\n\r\n")
        .nth(1)
        .ok_or("bad http response")?;
    let latest: serde_json::Value =
        serde_json::from_str(body.trim()).map_err(|e| format!("bad json: {e}"))?;
    let remote_version = latest
        .get("version")
        .and_then(|v| v.as_str())
        .ok_or("no version field")?
        .to_string();
    if version_gt(&remote_version, &current_version) {
        Ok(Some(latest))
    } else {
        Ok(None)
    }
}

#[tauri::command]
fn db_kv_set(account: String, key: String, value: String) -> Result<(), String> {
    open_db()?
        .kv_set(&account, &key, &value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn db_kv_get(account: String, key: String) -> Result<Option<String>, String> {
    open_db()?.kv_get(&account, &key).map_err(|e| e.to_string())
}

/// Открыть URL системным браузером (Android: ACTION_VIEW через JNI-мост в
/// VaultForegroundService.openUrlCompat — плагин-opener на Android не доходил
/// до браузера; desktop: plugin-shell openExternal-путь не используется, вызов
/// только с мобильных). Возвращает Ok(()) даже если браузер не открылся —
/// фолбэк (anchor-click) уже был сделан во фронте.
#[tauri::command]
fn android_open_url(url: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let url_for_log = url.clone();
        let r = std::panic::catch_unwind(move || {
            let ctx = ndk_context::android_context();
            let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }
                .map_err(|e| format!("vm: {e}"))?;
            let mut env = vm
                .attach_current_thread()
                .map_err(|e| format!("attach: {e}"))?;
            let activity = unsafe { jni::objects::JObject::from_raw(ctx.context().cast()) };
            let jurl = env.new_string(&url).map_err(|e| format!("u: {e}"))?;
            let cls = crate::audio::audio_android::find_app_class(
                &mut env,
                &activity,
                "com.vault.vault.VaultForegroundService",
            )
            .map_err(|e| format!("find class: {e}"))?;
            let call = env.call_static_method(
                &cls,
                "openUrlCompat",
                "(Landroid/content/Context;Ljava/lang/String;)V",
                &[(&activity).into(), (&jurl).into()],
            );
            if let Err(err) = call {
                let _ = env.exception_clear();
                return Err(format!("openUrlCompat: {err}"));
            }
            Ok::<(), String>(())
        });
        match r {
            Ok(Ok(())) => log::info!("[android] openUrl ok: {url_for_log}"),
            Ok(Err(e)) => log::error!("[android] openUrl failed: {e}"),
            Err(_) => log::error!("[android] openUrl panic"),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = url;
        log::info!("[android] openUrl called on non-android — skip");
    }
    Ok(())
}

// ── Duress-защита ──────────────────────────────────────────────
#[tauri::command]
fn duress_get_config() -> Result<duress::DuressConfig, String> {
    Ok(duress::load_config())
}

/// Сохранение конфига: фронт сам хэширует? НЕТ — хэширует Rust (соль внутри).
/// Вход: уже проверенные секреты в открытом виде? НЕТ — принимаем готовые хэши
/// из duress_hash_secret, чтобы секрет не ходил дважды.
#[tauri::command]
fn duress_hash_secret(secret: String) -> Result<String, String> {
    Ok(duress::hash_secret(&secret))
}

#[tauri::command]
fn duress_verify(secret: String, stored_hash: String) -> Result<bool, String> {
    Ok(duress::verify_secret(&secret, &stored_hash))
}

#[tauri::command]
fn duress_save_config(config: duress::DuressConfig) -> Result<(), String> {
    duress::save_config(&config)
}

#[tauri::command]
fn duress_wipe_all() -> Result<(), String> {
    duress::wipe_all_data()
}

#[tauri::command]
fn db_kv_delete(account: String, key: String) -> Result<(), String> {
    open_db()?
        .kv_delete(&account, &key)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn db_kv_get_all() -> Result<Vec<(String, String, String)>, String> {
    open_db()?.kv_get_all().map_err(|e| e.to_string())
}

#[tauri::command]
fn db_kv_set_all(entries: Vec<(String, String, String)>) -> Result<(), String> {
    open_db()?.kv_set_all(&entries).map_err(|e| e.to_string())
}

// --- Account namespace (идентичность = fingerprint публичного ключа).
// Аддитив: существующие db_* команды не меняются, клиент сам пре-федит
// namespace вместо емейла (api.js accountNamespace/ensureAccountNamespace).

#[tauri::command]
fn db_account_namespace(fp: String, email: String) -> Result<String, String> {
    open_db()?
        .resolve_account(fp, email)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn db_account_migrate(
    fromAccount: String,
    toAccount: String,
) -> Result<storage::sqlite::MigrationReport, String> {
    open_db()?
        .migrate_account_namespace(&fromAccount, &toAccount)
        .map_err(|e| e.to_string())
}

// --- Backup: полный экспорт состояния — ключи + kv_store.
// JSON можно сохранить в файл и восстановить на другом устройстве/после
// переустановки.
#[tauri::command]
fn export_backup() -> Result<String, String> {
    let keys = key_store::export_keys().map_err(|e| e.to_string())?;
    let kv = open_db()?.kv_get_all().map_err(|e| e.to_string())?;
    // Сборка формата — в backup_import (обратная операции к parse_backup),
    // чтобы писатель был измерен теми же тестами, что и разбор.
    backup_import::assemble_backup(&keys, &kv).map_err(|e| e.to_string())
}

#[tauri::command]
fn import_backup(json_data: String) -> Result<String, String> {
    // Тонкий делегат: разбор+валидация+атомарное применение в backup_import.
    backup_import::import_backup(&json_data).map_err(|e| e.to_string())
}

/// Удаление аккаунта (RuStore §5.4): полная очистка локальных данных ВНЕ
/// webview — IMAP-сессии, ключи (~/.vault/keys), группы, креды почты и
/// локальная БД. Веб-хранилища (localStorage/IndexedDB) чистит фронт
/// (api.deleteAccount). НЕ трогаем recovery/escrow (12 слов) — ключ
/// восстановления хранится у пользователя, не в приложении.
#[tauri::command]
async fn delete_account_data(state: State<'_, EmailState>) -> Result<(), String> {
    // 1. IMAP-клиенты из всех слотов (как в email_disconnect): иначе фоновые
    //    сессии продолжат ходить в ящик после удаления аккаунта.
    if let Some(mut client) = state.0.lock().await.take() {
        client.disconnect();
    }
    *state.1.lock().await = None;
    if let Some(mut client) = state.2.lock().await.take() {
        client.disconnect();
    }
    if let Some(mut client) = state.3.lock().await.take() {
        client.disconnect();
    }
    // 2. Ключи (~/.vault/keys): peer-ключи отдельным вызовом, затем всё
    //    хранилище целиком — ключевой пары аккаунта на диске не остаётся
    //    (иначе initCrypto после reload восстановил бы ту же идентичность).
    key_store::delete_all_peer_keys().map_err(|e| e.to_string())?;
    key_store::delete_all_keys().map_err(|e| e.to_string())?;
    // 3. Группы (~/.vault/groups.json) и креды почты (зашифрованный пароль).
    groups::delete_all_local().map_err(|e| e.to_string())?;
    let _ = credential_store::delete_credentials();
    // 4. Локальная БД (vault.db): история, kv (профили/контакты/пометки),
    //    тумбстоуны, курсоры, кэш тел писем.
    storage::sqlite::Storage::delete_database().map_err(|e| e.to_string())?;
    Ok(())
}

/// Сохранить резервную копию на диск и вернуть путь к файлу (для показа в UI).
///
/// Зачем команда: в Android-WebView скачивание через `Blob` + `<a download>` не
/// работает (у WebView нет DownloadListener) — «нажал, ничего не произошло».
/// Android: файл пишем нативно в системные «Загрузки» через MediaStore
/// (коллекция Downloads доступна без разрешений с API 29); если MediaStore
/// недоступен (API 24-28 без WRITE_EXTERNAL_STORAGE) — фолбэк в приватный
/// каталог приложения. Desktop: каталог загрузок (~/Downloads).
#[tauri::command]
fn save_backup_to_disk(app: tauri::AppHandle, json: String) -> Result<String, String> {
    let file_name = format!(
        "vault-backup-{}.json",
        chrono::Utc::now().format("%Y-%m-%d")
    );

    #[cfg(target_os = "android")]
    {
        match android_media_store_save(&file_name, &json) {
            Ok(()) => return Ok(format!("Download/{file_name}")),
            Err(e) => log::warn!("[backup] MediaStore save failed: {e} — фолбэк в app dir"),
        }
    }

    let dir = if cfg!(target_os = "android") {
        app.path().app_data_dir().map_err(|e| e.to_string())?
    } else {
        dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(std::env::temp_dir)
    };
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(&file_name);
    std::fs::write(&path, json.as_bytes()).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

/// Android: запись файла в «Загрузки» через MediaStore
/// (ContentResolver.insert → openOutputStream). Нужны только framework-классы
/// (ContentValues/MediaStore/OutputStream): их находит FindClass и с
/// привязанного native-потока (для классов приложения так нельзя — см.
/// audio_android::find_app_class). Любая ошибка (в т.ч. SecurityException на
/// API < 29) возвращается как Err — вызывающий код уходит в фолбэк.
#[cfg(target_os = "android")]
fn android_media_store_save(file_name: &str, json: &str) -> Result<(), String> {
    use jni::objects::JObject;

    let file_name = file_name.to_string();
    let json = json.to_string();
    let result = std::panic::catch_unwind(move || -> Result<(), String> {
        let ctx = ndk_context::android_context();
        let vm =
            unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| format!("vm: {e}"))?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|e| format!("attach: {e}"))?;
        let stage = (|| -> Result<(), String> {
            let activity = unsafe { JObject::from_raw(ctx.context().cast()) };
            let resolver = env
                .call_method(
                    &activity,
                    "getContentResolver",
                    "()Landroid/content/ContentResolver;",
                    &[],
                )
                .map_err(|e| format!("resolver: {e}"))?
                .l()
                .map_err(|e| format!("resolver: {e}"))?;
            // ContentValues: _display_name + mime_type. RELATIVE_PATH не задаём —
            // для коллекции Downloads система по умолчанию кладёт в Download/.
            let values = env
                .new_object("android/content/ContentValues", "()V", &[])
                .map_err(|e| format!("values: {e}"))?;
            let jname = env
                .new_string(&file_name)
                .map_err(|e| format!("name: {e}"))?;
            let jmime = env
                .new_string("application/json")
                .map_err(|e| format!("mime: {e}"))?;
            for (key, value) in [("_display_name", &jname), ("mime_type", &jmime)] {
                let jkey = env.new_string(key).map_err(|e| format!("key: {e}"))?;
                env.call_method(
                    &values,
                    "put",
                    "(Ljava/lang/String;Ljava/lang/String;)V",
                    &[(&jkey).into(), value.into()],
                )
                .map_err(|e| format!("put {key}: {e}"))?;
            }
            // MediaStore.Downloads.EXTERNAL_CONTENT_URI (API 29+).
            let uri = env
                .get_static_field(
                    "android/provider/MediaStore$Downloads",
                    "EXTERNAL_CONTENT_URI",
                    "Landroid/net/Uri;",
                )
                .map_err(|e| format!("uri: {e}"))?
                .l()
                .map_err(|e| format!("uri: {e}"))?;
            let inserted = env
                .call_method(
                    &resolver,
                    "insert",
                    "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;",
                    &[(&uri).into(), (&values).into()],
                )
                .map_err(|e| format!("insert: {e}"))?
                .l()
                .map_err(|e| format!("insert: {e}"))?;
            if inserted.is_null() {
                return Err("file.save_failed|insert: пустой Uri".into());
            }
            let stream = env
                .call_method(
                    &resolver,
                    "openOutputStream",
                    "(Landroid/net/Uri;)Ljava/io/OutputStream;",
                    &[(&inserted).into()],
                )
                .map_err(|e| format!("open stream: {e}"))?
                .l()
                .map_err(|e| format!("open stream: {e}"))?;
            if stream.is_null() {
                return Err("open stream: null".into());
            }
            let bytes = env
                .byte_array_from_slice(json.as_bytes())
                .map_err(|e| format!("bytes: {e}"))?;
            env.call_method(&stream, "write", "([B)V", &[(&bytes).into()])
                .map_err(|e| format!("write: {e}"))?;
            let _ = env.call_method(&stream, "close", "()V", &[]);
            Ok(())
        })();
        // Висящее Java-исключение не должно остаться в потоке: иначе следующий
        // JNI-вызов (аудио/звонки/сервис) в нём же упадёт.
        let _ = env.exception_clear();
        stage
    });
    match result {
        Ok(ok) => ok,
        Err(_) => Err("file.save_failed|MediaStore save: паника в JNI-мосте".into()),
    }
}

// --- Key Recovery: мнемоника 12 слов обёртывает backup.
// Генерация мнемоники (показывается пользователю один раз).
#[tauri::command]
fn recovery_generate_mnemonic() -> Result<String, String> {
    key_escrow::generate_mnemonic()
}

// Проверка введённых слов (валидация контрольной суммы, до расшифровки).
#[tauri::command]
fn recovery_validate_mnemonic(mnemonic: String) -> Result<bool, String> {
    key_escrow::validate_mnemonic(&mnemonic).map(|_| true)
}

// Обернуть ТЕКУЩИЙ backup словами → JSON WrappedBackup (уходит в эскроу-письмо).
#[tauri::command]
fn recovery_wrap_backup(mnemonic: String) -> Result<String, String> {
    let backup = export_backup()?;
    let wrapped = key_escrow::wrap_backup(&backup, &mnemonic)?;
    serde_json::to_string(&wrapped).map_err(|e| e.to_string())
}

// Распаковать WrappedBackup словами → строка backup-JSON (для import_backup).
#[tauri::command]
fn recovery_unwrap_backup(wrapped_json: String, mnemonic: String) -> Result<String, String> {
    let wrapped: key_escrow::WrappedBackup =
        serde_json::from_str(&wrapped_json).map_err(|e| e.to_string())?;
    key_escrow::unwrap_backup(&wrapped, &mnemonic)
}

/// Эскроу-письмо: сохранить/прочитать локальную «метку» о том, что эскроу
/// отправлен (kv_store), и сформировать тело письма.
#[tauri::command]
fn recovery_build_escrow_email(wrapped_json: String) -> Result<String, String> {
    // Тело письма — сам wrapped JSON. Пустая тема, без X-Vault-* заголовков:
    // письмо ищется по содержимому (парс конверта), стелс соблюдён.
    let w: serde_json::Value = serde_json::from_str(&wrapped_json).map_err(|e| e.to_string())?;
    let envelope = serde_json::json!({
        "vault": 1,
        "type": "key_escrow",
        "ts": chrono::Utc::now().timestamp(),
        "payload": w,
    });
    serde_json::to_string(&envelope).map_err(|e| e.to_string())
}

/// Разобрать тело письма в WrappedBackup, если это эскроу-конверт.
#[tauri::command]
fn recovery_parse_escrow_email(body: String) -> Result<Option<String>, String> {
    // fold_lines при отправке рвёт длинные строки на ~76 символов ЖЁСТКИМИ
    // переносами ВНУТРИ JSON (base64 wrapped разорван). decode_quoted_printable
    // восстанавливает только мягкие переносы (=). Поэтому перед парсингом
    // убираем ВСЕ CR/LF — JSON соберётся обратно в одну строку.
    let cleaned: String = body.chars().filter(|c| *c != '\n' && *c != '\r').collect();
    let trimmed = cleaned.trim();
    if !trimmed.contains("\"key_escrow\"") {
        return Ok(None);
    }
    match serde_json::from_str::<serde_json::Value>(trimmed) {
        Ok(v) => {
            if v.get("vault").and_then(|x| x.as_i64()) == Some(1)
                && v.get("type").and_then(|x| x.as_str()) == Some("key_escrow")
            {
                let payload = v.get("payload").cloned().unwrap_or(serde_json::Value::Null);
                return Ok(Some(
                    serde_json::to_string(&payload).map_err(|e| e.to_string())?,
                ));
            }
            Ok(None)
        }
        Err(_) => Ok(None),
    }
}

#[tauri::command]
fn db_emails_save(account: String, emails_json: String) -> Result<(), String> {
    open_db()?
        .save_emails(&account, &emails_json)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn db_emails_load(account: String) -> Result<Vec<storage::sqlite::EmailRow>, String> {
    let rows = open_db()?
        .load_emails(&account)
        .map_err(|e| e.to_string())?;
    eprintln!("[db_emails_load] account={account} rows={}", rows.len());
    Ok(rows)
}

#[tauri::command]
fn db_emails_clear(account: String) -> Result<(), String> {
    open_db()?.clear_emails(&account).map_err(|e| e.to_string())
}

/// Обработчик IPC с гейтом по окну.
///
/// Пустой capability закрывает плагины и core, но СВОИ команды приложения
/// Tauri 2 по умолчанию не гейтит. Поэтому окна апплетов отсекаются здесь:
/// у них нет ни одной легитимной причины вызывать команды Vault, весь их
/// канал — протокол `applet://`.
fn applet_guarded_ipc() -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
    // Аннотация обязательна: макрос выводит тип замыкания из контекста, а
    // `let` контекста не даёт — без неё компилятор просит type annotations.
    let inner: Box<dyn Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync> =
        Box::new(tauri::generate_handler![
            generate_keypair,
            encrypt_message,
            decrypt_message,
            encrypt_vault_message,
            decrypt_vault_message,
            decrypt_vault_letter,
            set_app_icon,
            get_fingerprint,
            save_my_keypair,
            load_my_keypair,
            save_peer_key,
            load_peer_keys,
            remove_peer_key,
            export_keys,
            import_keys,
            get_key_store_metadata,
            delete_all_keys,
            set_close_to_tray,
            set_window_decorations,
            window_decorations_default,
            get_close_to_tray,
            save_credentials,
            load_credentials,
            delete_credentials,
            encrypt_symmetric,
            decrypt_symmetric,
            email_connect,
            email_fetch_messages,
            email_fetch_incremental,
            email_fetch_incremental_fast,
            email_fetch_body,
            email_fetch_bodies,
            email_copy_to_inbox,
            email_idle_wait,
            email_idle_start,
            email_idle_stop,
            email_send,
            email_send_dod,
            recovery_generate_mnemonic,
            recovery_validate_mnemonic,
            recovery_wrap_backup,
            recovery_unwrap_backup,
            recovery_build_escrow_email,
            recovery_parse_escrow_email,
            email_disconnect,
            groups_load,
            groups_create,
            groups_add_member,
            // M2.1: group invite/accept bridge (ADR-001 sync).
            groups_invite,
            groups_accept_invite,
            // M2.2: presence ledger bridge.
            presence_ingest,
            presence_last_seen,
            // M2.3: call-signal parsing bridge.
            call_parse_signal,
            // ADR-005 R1: сборка call-конверта — тоже правило ядра.
            vault_bridge::call_build_signal,
            // M2.8: group-call roster state bridge.
            media::media_call_state,
            // M2.10 (ADR-002): group call fan-out bridge cmd.
            media::media_call_join,
            channel_signing_key,
            channel_sign_post,
            vault_decode_url_safe_body,
            channel_kid_hex,
            channels_tokens,
            channels_load,
            channels_create,
            channels_import,
            channels_update,
            channels_add_known_subscriber,
            channels_delete,
            groups_rename_member,
            groups_load_own,
            groups_contacts_to_pad,
            contacts_drop_own,
            identity_address_variants,
            identity_alias_resolutions,
            identity_alias_remember,
            identity_is_own_address,
            groups_access,
            groups_has_member,
            groups_rename_address,
            groups_backfill_my_fingerprint,
            groups_backfill_member_fingerprints,
            groups_mark_invited,
            groups_pending_invites,
            groups_invite_sent,
            android_open_url,
            duress_get_config,
            duress_hash_secret,
            duress_verify,
            duress_save_config,
            duress_wipe_all,
            // W4: текст SOS собирает ядро — фронт передаёт только данные канала.
            duress::duress_sos_text,
            duress::duress_geo_phrase,
            groups_remove_member,
            groups_set_member_role,
            groups_leave,
            groups_get,
            groups_import,
            groups_set_key,
            groups_delete,
            groups_rename,
            db_history_save,
            db_history_load,
            db_history_clear,
            db_history_clear_chat,
            db_tombstone_add,
            db_tombstones_load,
            db_tombstones_clear,
            db_cursors_save,
            db_cursors_load,
            db_body_cache_set,
            db_body_cache_get,
            db_body_cache_clear,
            db_body_cache_load_all,
            db_autoclean_purge,
            check_app_update,
            debug_log,
            db_kv_set,
            db_kv_get,
            db_kv_delete,
            db_kv_get_all,
            db_kv_set_all,
            settings_flag,
            settings_flag_set,
            transport_plan,
            transport_preference,
            transport_preference_next,
            transport_preference_set,
            relay_pub_rejection,
            db_account_namespace,
            db_account_migrate,
            export_backup,
            import_backup,
            delete_account_data,
            save_backup_to_disk,
            db_emails_save,
            db_emails_load,
            db_emails_clear,
            media::media_start_outgoing,
            media::media_accept_incoming,
            media::media_set_remote,
            media::media_close,
            media::media_set_muted,
            media::media_set_speaker,
            // Видео (шаг 2/3): камера → кадры → локальный VP8-трек звонка.
            media::media_camera_start,
            media::media_camera_stop,
            media::media_video_start,
            media::media_video_stop,
            media::media_video_frame,
            media::media_send_hangup,
            media::media_show_incoming_call,
            media::media_dismiss_incoming_call,
            // Настройки звонков → Android SharedPreferences (нативный рингтон
            // и таймаут при смахнутом приложении). Android — JNI, desktop no-op.
            media::sync_call_prefs,
            media::media_set_ice_servers,
            media::media_set_turn,
            // Рингтон входящего звонка (cpal, не webview — работает и со
            // свёрнутым окном; autoplay-политика WebKitGTK не мешает).
            media::media_ringtone_start,
            media::media_ringtone_stop,
            // Звуки звонка: WAV-ассеты через cpal (desktop) /
            // HTML5 Audio (Android, фронт сам).
            media::media_sound_play,
            media::media_sound_stop,
            // Фаза 3 перепроектирования звонков: JS сообщает решение
            // монитору-владельцу (call_state в monitor.db) — без него монитор
            // ставит missed поверх принятого звонка.
            #[cfg(target_os = "android")]
            service_monitor::call_report_state,
            eco_set,
            push_set,
            voicenote::voicenote_play,
            voicenote::voicenote_stop,
            // M1.9: vault-client core bridge (MessageStore classify + store).
            vault_bridge::vault_classify_incoming,
            // W4: окна фоновой доставки — данными из ядра, не литералами в JS.
            vault_bridge::vault_timings_snapshot,
            // W4: вердикт по отказу входа — из ядра, а не по `includes` во фронте.
            vault_bridge::vault_classify_login_failure,
            // W4: правило состояния звонка — решение в Rust (ADR-005 R1).
            // W4: формат конверта — решение в Rust (ADR-005 R1).
            vault_bridge::vault_build_envelope,
            vault_bridge::vault_parse_envelope,
            // W4: сигнальные форматы (data-письмо, объект конверта) — в Rust.
            vault_bridge::vault_parse_signal,
            vault_bridge::vault_envelope_id,
            vault_bridge::vault_parse_channel_envelope,
            vault_bridge::vault_parse_dod_data,
            vault_bridge::vault_build_dod_data,
            vault_bridge::vault_envelope_object,
            vault_bridge::vault_call_next_state,
            vault_bridge::vault_call_can,
            vault_bridge::vault_call_can_table,
            vault_bridge::vault_call_wire_names,
            vault_bridge::vault_call_can_apply,
            vault_bridge::vault_call_incoming_action,
            vault_bridge::vault_call_hangup_signal_kind,
            vault_bridge::vault_call_can_start,
            vault_bridge::vault_call_ignore_stale_ring_timeout,
            vault_bridge::vault_ephemeral_expire_at,
            vault_bridge::vault_ephemeral_is_expired,
            vault_bridge::vault_ephemeral_remaining_ms,
            vault_bridge::vault_store_incoming_message,
            vault_bridge::vault_download_attachment,
            vault_bridge::vault_save_file,
            sfera_link::vault_sfera_link_bundle,
            // M3.2: конверты мини-приложений — правила в ядре, мост в vault_bridge.
            vault_bridge::vault_miniapp_build_meta,
            vault_bridge::vault_miniapp_parse_meta,
            vault_bridge::vault_miniapp_build_package,
            vault_bridge::vault_miniapp_parse_package,
            vault_bridge::vault_miniapp_build_package_signed,
            vault_bridge::vault_miniapp_trust,
            vault_bridge::applets_signing_fingerprint,
            vault_bridge::applets_trust_list,
            vault_bridge::applets_trust_add,
            vault_bridge::applets_trust_forget,
            vault_bridge::vault_applet_catalog_parse,
            vault_bridge::vault_bot_catalog_parse,
            vault_bridge::applets_catalog_keys,
            vault_bridge::vault_miniapp_sha256,
            vault_bridge::vault_miniapp_build_state,
            vault_bridge::vault_miniapp_build_state_envelope,
            vault_bridge::vault_miniapp_parse_state,
            vault_bridge::vault_miniapp_should_apply,
            vault_bridge::vault_miniapp_is_message,
            vault_bridge::vault_bot_ui_parse,
            vault_bridge::vault_bot_callback_build,
            vault_bridge::vault_bot_is_message,
            vault_bridge::vault_bot_commands_hints,
            vault_bridge::vault_miniapp_is_acceptable_update,
            vault_bridge::vault_translate_detect,
            vault_bridge::vault_translate_text,
            vault_bridge::vault_translate_glossary_load,
            // M3.1: мини-приложения (пакет, окно, мост сообщений).
            applets_host::applets_list,
            applets_host::set_ui_locale,
            applets_host::applet_is_paid,
            applet_grants::applet_permissions_status,
            applet_grants::applet_permissions_grant,
            applet_grants::applet_permissions_revoke,
            applet_receipts_store::applet_receipts_status,
            applet_receipts_store::applet_receipts_add,
            applet_receipts_store::applet_receipts_has,
            applets_host::applets_install,
            applets_host::applets_uninstall,
            applets_host::applets_meta_of_zip,
            applets_host::applets_export_zip,
            applets_host::applet_open,
            applets_host::applet_deliver,
            applets_host::applet_close,
        ]);
    move |invoke: tauri::ipc::Invoke<tauri::Wry>| {
        let label = invoke.message.webview().label().to_string();
        if label.starts_with("applet-") {
            invoke.resolver.reject("апплетам запрещены команды Vault");
            return true;
        }
        inner(invoke)
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // RUST_LOG: без инициализации лога error!/debug! из webrtc/rtc
    // не видны — ICE-gathering падал молча («ICE gathering timed out»).
    let rust_log = std::env::var("RUST_LOG").unwrap_or_else(|_| "info".to_string());
    if std::env::var("VAULT_LOG_INIT").is_err() {
        set_env_safe("VAULT_LOG_INIT", "1");
        let _ = env_logger::Builder::new()
            .filter_level(log::LevelFilter::Info)
            .parse_filters(&rust_log)
            .try_init();
        // Android Rust-логи → logcat.
        #[cfg(target_os = "android")]
        let _ = android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Debug)
                .with_tag("VaultRust"),
        );
    }
    // ── Барьер восстановления на старте (t_12f15e61) ──────────────────
    // ДО Builder: если при прошлом запуске импорт оборвался на середине,
    // доводим/откатываем активный журнал из RAW-резолва путей (без публичных
    // guarded-функций key_store и без Storage::open(None) — рекурсии/дедлока
    // нет). При ошибке восстановления — аварийно останавливаем старт
    // фикс-сообщением (НЕ генерируем ключи, не читаем частичный стор).
    // REGRESSION FIX (10.10, пойман device-приёмкой на эмуляторе): на mobile
    // HOME появляется только в setup() — ранний вызов здесь падал
    // «Cannot determine local data directory» и exit(1) крутил старт в
    // крэш-луп (FORTIFY SIGABRT). На mobile барьер вызывается в setup()
    // сразу после set_var("HOME"); fail-closed семантика не меняется.
    #[cfg(not(mobile))]
    {
        if let Err(e) = backup_import::recover_pending_default() {
            log::error!("vault: recovery import barrier failed on startup: {e:?}");
            eprintln!("vault: не удалось восстановить прерванный импорт. Запуск остановлен.");
            std::process::exit(1);
        }
    }
    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_http::init());
    // Плагин мобильный: весь crate под #![cfg(mobile)] — на desktop init() не существует.
    #[cfg(all(
        feature = "barcode-scanner",
        any(target_os = "android", target_os = "ios")
    ))]
    {
        builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    }
    builder
        // M3.1: мини-приложения — своё состояние (привязка апплета к чату).
        .manage(applets_host::AppletsHostState::default())
        // M3.1: протокол applet://<id>/<файл>. Апплет живёт в своём origin и
        // получает файлы только отсюда; мост __vault/send обрабатывается здесь же,
        // в сеть запрос не уходит.
        // Регистрация АСИНХРОННАЯ, и это не стилистика: синхронный обработчик
        // Tauri исполняет в главном потоке (на Android — гарантированно), а он
        // читает файлы апплета и ходит в состояние. Пока обработчик занят,
        // главный поток не может обслужить IPC: при открытом окне апплета
        // вставали ВСЕ команды (applets_list, applet_is_paid — вечное «Загружаю…»),
        // после перезапуска приложения всё оживало. Воспроизведено на эмуляторе.
        .register_asynchronous_uri_scheme_protocol("applet", |ctx, req, responder| {
            let app = ctx.app_handle().clone();
            std::thread::spawn(move || {
                responder.respond(applets_host::handle_uri(&app, req));
            });
        })
        .manage(CryptoState::default())
        .manage(EmailState::default())
        .manage(IdleMonitor::default())
        .manage(tokio::sync::Mutex::new(media::CallMediaManager::new()))
        // M1.9: vault-client core singleton state.
        .manage(vault_bridge::VaultBridgeState::default())
        .invoke_handler(applet_guarded_ipc())
        .setup(|app| {
            // Декорации окна — по среде, а не «одно на всех».
            //
            // Hyprland — тайловый композитор: он не рисует заголовок и кнопки,
            // а GTK добавляет свой CSD-заголовок, который в тайлинге только
            // мешает. Там декорации выключаем. В KDE, GNOME, XFCE и на Windows
            // кнопки предусмотрены средой — их оставляем, иначе окно нельзя
            // ни свернуть, ни закрыть мышью.
            #[cfg(desktop)]
            {
                let on_hyprland = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some();
                if on_hyprland {
                    if let Some(win) = app.get_webview_window("main") {
                        let _ = win.set_decorations(false);
                    }
                }
            }
            // Отладочный смоук мини-приложений: в DEBUG-сборке при
            // VAULT_APPLETS_SMOKE=<id> окно апплета открывается само. Нужен,
            // чтобы проверить applet:// и CSP в настоящем webview без кликов
            // (в release-сборку этот код не попадает).
            #[cfg(debug_assertions)]
            {
                if let Ok(id) = std::env::var("VAULT_APPLETS_SMOKE") {
                    let handle = app.handle().clone();
                    let id = id.trim().to_string();
                    if !id.is_empty() {
                        std::thread::spawn(move || {
                            std::thread::sleep(std::time::Duration::from_secs(6));
                            match crate::applets_host::open_window(&handle, &id, "smoke") {
                                Ok(()) => eprintln!("[applets-smoke] окно {id} открыто"),
                                Err(e) => eprintln!("[applets-smoke] ОШИБКА: {e}"),
                            }
                        });
                    }
                }
            }
            // Mobile (Android/iOS): dirs::home_dir() returns None without a
            // $HOME env var, so all ~/.vault storage (keys, groups,
            // credentials) would fail with "Cannot determine home directory".
            // Point HOME at the app-private data dir once, before any command
            // (commands run after setup).
            #[cfg(mobile)]
            {
                if let Ok(dir) = app.path().app_data_dir() {
                    set_env_safe("HOME", dir);
                }
                // Барьер восстановления (t_12f15e61): на mobile — ПОСЛЕ HOME
                // (см. регрессию-крэш-луп в run(), пойману device-приёмкой).
                // Команды ещё не зарегистрированы (commands run after setup),
                // fail-closed сохранён: Err → остановка запуска.
                if let Err(e) = backup_import::recover_pending_default() {
                    log::error!("vault: recovery import barrier failed on startup: {e:?}");
                    eprintln!(
                        "vault: не удалось восстановить прерванный импорт. Запуск остановлен."
                    );
                    std::process::exit(1);
                }
            }

            // Try to get the default window icon from bundled resources
            let icon = if let Some(default_icon) = app.default_window_icon() {
                default_icon.clone()
            } else {
                // Fallback: embed icon directly
                let icon_bytes = include_bytes!("../icons/128x128.png");
                tauri::image::Image::from_bytes(icon_bytes).expect("Failed to parse bundled icon")
            };

            // Set window icon on Linux
            #[cfg(target_os = "linux")]
            {
                if let Some(window) = app.get_webview_window("main") {
                    window.set_icon(icon.clone()).ok();
                }
            }

            // Set up system tray (desktop only — нет tray на Android/iOS)
            #[cfg(desktop)]
            let _tray_icon = tauri::tray::TrayIconBuilder::new()
                .tooltip("Vault - E2E Encrypted Messenger")
                .icon(icon)
                .build(app)?;

            // Linux: WebKitGTK по умолчанию отклоняет getUserMedia (микрофон) —
            // без явного обработчика разрешений голосовые сообщения не работают
            // ни у кого. Tauri/wry не подключают сигнал permission-request,
            // поэтому подключаем его напрямую к нативному WebView: разрешаем
            // захват аудио/видео (UserMediaPermissionRequest), остальное
            // оставляем дефолтному поведению (отклонение).
            #[cfg(any(
                target_os = "linux",
                target_os = "dragonfly",
                target_os = "freebsd",
                target_os = "netbsd",
                target_os = "openbsd"
            ))]
            {
                use webkit2gtk::glib::prelude::ObjectExt;
                use webkit2gtk::{PermissionRequestExt, SettingsExt, WebViewExt};
                if let Some(webview_window) = app.get_webview_window("main") {
                    let _ = webview_window.with_webview(|webview| {
                        let wk = webview.inner();
                        // Включаем медиа-захват в настройках WebKit
                        // (enable-media-stream по умолчанию выключен).
                        if let Some(settings) = wk.settings() {
                            settings.set_enable_media_stream(true);
                            settings.set_enable_mediasource(true);
                        }
                        // Собственно выдача разрешений.
                        wk.connect_permission_request(|_view, request| {
                            if request.is::<webkit2gtk::UserMediaPermissionRequest>() {
                                request.allow();
                                true // обработано
                            } else {
                                false // дефолт WebKit (отклонение)
                            }
                        });
                    });
                }
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if CLOSE_TO_TRAY.load(Ordering::Relaxed) {
                    // Duress-замок: окно уходит в трей, процесс живёт.
                    // Вебвью продолжает висеть «visible» — visibilitychange не
                    // сработает при возврате, и relock-флаг разблокировки не
                    // сбрасывался: замок не показывался при возврате из трея.
                    // Сигналим фронту ДО скрытия: фронт сбросит флаг сессии и
                    // поднимет LockScreen заранее — при показе окна замок уже
                    // на экране.
                    use tauri::Emitter;
                    let _ = window.emit("vault://window-hidden", ());
                    window.hide().unwrap();
                    api.prevent_close();
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
    // ОТКАТ prevent_exit: удержание раннера после ExitRequested
    // на Android оставляло живой процесс с УНИЧТОЖЕННОЙ activity —
    // повторный open пересоздавал activity, но wry не перепривязывал
    // поверхность WebView → чёрный экран до полного рестарта. Живучесть
    // процесса для пушей обеспечивает VaultForegroundService; уведомле-
}

// ──────────────────────────────────────────────────────────────────────────
// Проба пункта 11 очереди `t_61bd5090`: разбор kv-словаря `email-aliases`
// (`alias_pairs`, lib.rs:1300 на момент написания проб).
//
// ПРОБЫ ИДУТ ЧЕРЕЗ КОМАНДУ `identity_address_variants`, а не вызывают
// `alias_pairs` напрямую. Причина: вердикт ядру даёт словарь, собранный мостом,
// и без команды не измерялась проводка — чья именно строка kv читается и что
// происходит при ошибке чтения. Мутации `dictionary читается от "anon"` и
// `ошибку подменяем пустым словарём` ловятся только на уровне команды.
//
// Мера до (25.10, прогон `rust-bridge-identity-alias` по существующим 248
// тестам): 0/10 — ни одна проверка не касалась этого кода.
// ──────────────────────────────────────────────────────────────────────────
#[cfg(test)]
mod identity_alias_tests {
    use super::*;
    use std::path::Path;
    use std::sync::atomic::{AtomicU32, Ordering};

    static TMP_SEQ: AtomicU32 = AtomicU32::new(0);

    const ME: &str = "me@post.ru";
    const OTHER: &str = "other@post.ru";
    const DICT_KEY: &str = "email-aliases";

    /// Тестовая БД + редирект каталога ключей, всё под ЕДИНЫМ env-замком
    /// крейта (`crate::env_test_guard`, живучесть мерит `gate:test-isolation`).
    ///
    /// Паника внутри пробы — ПРОВАЛ, а не «тест упал»: команда обязана отвечать
    /// ошибкой, а не ронять мост (на устройстве это выглядит как «тап по
    // контакту не отвечает»).
    fn with_alias_db<T>(setup: impl FnOnce(&Path), f: impl FnOnce(&Path) -> T) -> T {
        let _guard = crate::env_test_guard();
        let seq = TMP_SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("alias_{}-{}", std::process::id(), seq));
        let _ = std::fs::create_dir_all(&dir);
        let db = dir.join("vault.db");
        crate::set_env_safe("VAULT_TEST_DB_FILE", &db);
        crate::set_env_safe("VAULT_TEST_KEYS_DIR", &dir);
        setup(&db);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&db)));
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let _ = std::fs::remove_file(format!("{}{}", db.display(), suffix));
        }
        let _ = std::fs::remove_dir_all(&dir);
        std::env::remove_var("VAULT_TEST_DB_FILE");
        std::env::remove_var("VAULT_TEST_KEYS_DIR");
        match r {
            Ok(v) => v,
            Err(_) => panic!("команда упала паникой вместо ответа"),
        }
    }

    fn open_at(db: &Path) -> Storage {
        Storage::open(Some(&db.to_path_buf())).expect("тестовая база открыта")
    }

    fn dict<'a>(rows: &'a [(&'a str, &'a str)]) -> impl FnOnce(&Path) + 'a {
        move |db: &Path| {
            let s = open_at(db);
            for (account, value) in rows {
                s.kv_set(account, DICT_KEY, value).expect("словарь записан");
            }
        }
    }

    fn variants(account: &str, address: &str) -> Result<Vec<String>, String> {
        identity_address_variants(account.to_string(), address.to_string())
    }

    fn resolutions(account: &str) -> Result<Vec<(String, String)>, String> {
        identity_alias_resolutions(account.to_string())
    }

    fn remember(account: &str, old: &str, new: &str) -> Result<Vec<(String, String)>, String> {
        identity_alias_remember(account.to_string(), old.to_string(), new.to_string())
    }

    fn own(account: &str, own_email: &str, address: &str) -> Result<bool, String> {
        identity_is_own_address(
            account.to_string(),
            own_email.to_string(),
            address.to_string(),
        )
    }

    fn stored(db: &Path, account: &str) -> String {
        open_at(db)
            .kv_get(account, DICT_KEY)
            .expect("словарь читается")
            .unwrap_or_default()
    }

    #[test]
    fn alias_dictionary_absent_reads_as_no_variants() {
        let got = with_alias_db(|_| {}, |_| variants(ME, "Petr@Post.RU"));
        assert_eq!(
            got,
            Ok(vec!["petr@post.ru".to_string()]),
            "без словаря вариант ровно один — нормальная форма адреса"
        );
    }

    #[test]
    fn alias_dictionary_broken_json_fails_soft_to_the_bare_address() {
        // Оборванный JSON — рабочее состояние: строку kv пишет фронт, а запись
        // могла прерваться. Ответ — голый адрес, И НЕ паника.
        let got = with_alias_db(
            dict(&[(ME, r#"{"a@x":"b@x"#)]),
            |_| variants(ME, "a@x"),
        );
        assert_eq!(got, Ok(vec!["a@x".to_string()]));
    }

    #[test]
    fn alias_dictionary_non_object_json_fails_soft_to_the_bare_address() {
        // Не-объект (массив, скаляр) — это не словарь алиасов. Проба pin-ит
        // отсутствие паники и отсутствие вариантов; мутантов у этой ветки нет
        // (эквивалентный класс — см. заголовок набора).
        let got = with_alias_db(
            dict(&[(ME, r#"["a@x","b@x"]"#)]),
            |_| variants(ME, "a@x"),
        );
        assert_eq!(got, Ok(vec!["a@x".to_string()]));
    }

    #[test]
    fn alias_dictionary_walks_two_hops_to_the_fresh_address() {
        // Две смены подряд (A→B→C): ключ лежит под свежим адресом, и порядок
        // вариантов решает быстрый путь фронта.
        let got = with_alias_db(
            dict(&[(ME, r#"{"a@x":"b@x","b@x":"c@x"}"#)]),
            |_| variants(ME, "a@x"),
        );
        assert_eq!(
            got,
            Ok(vec!["a@x".to_string(), "b@x".to_string(), "c@x".to_string()]),
            "цепочка читается по направлению old→new"
        );
    }

    #[test]
    fn alias_dictionary_adds_the_stale_address_of_the_same_peer() {
        // Обратный ход — тот самый регресс 24.10: строка списка осталась
        // СТАРОЙ, ключ переехал. Тап по старому адресу обязан найти ключ.
        let by_new = with_alias_db(
            dict(&[(ME, r#"{"old@x":"new@x"}"#)]),
            |_| variants(ME, "new@x"),
        );
        assert_eq!(by_new, Ok(vec!["new@x".to_string(), "old@x".to_string()]));
        let by_old = with_alias_db(
            dict(&[(ME, r#"{"old@x":"new@x"}"#)]),
            |_| variants(ME, " OLD@X "),
        );
        assert_eq!(by_old, Ok(vec!["old@x".to_string(), "new@x".to_string()]));
    }

    #[test]
    fn alias_dictionary_non_string_value_keeps_other_pairs() {
        // Значение не-строка портит ОДНУ пару, а не весь словарь: строгий
        // типизированный разбор (HashMap<String,String>) потерял бы и живые
        // пары тоже.
        let d = vec![(ME, r#"{"a@x":5,"b@x":"c@x"}"#)];
        let good = with_alias_db(dict(&d), |_| variants(ME, "b@x"));
        assert_eq!(good, Ok(vec!["b@x".to_string(), "c@x".to_string()]));
        let dirty = with_alias_db(dict(&d), |_| variants(ME, "a@x"));
        assert_eq!(dirty, Ok(vec!["a@x".to_string()]));
    }

    #[test]
    fn alias_dictionary_is_read_for_this_account_only() {
        // Словарь лежит в строке аккаунта: прочитать чужой (или 'anon') — это
        // резолв адресов постороннего человека.
        let rows = vec![
            (ME, r#"{"a@x":"b@x"}"#),
            (OTHER, r#"{"c@x":"d@x"}"#),
        ];
        let mine = with_alias_db(dict(&rows), |_| variants(ME, "a@x"));
        assert_eq!(mine, Ok(vec!["a@x".to_string(), "b@x".to_string()]));
        let theirs = with_alias_db(dict(&rows), |_| variants(OTHER, "c@x"));
        assert_eq!(theirs, Ok(vec!["c@x".to_string(), "d@x".to_string()]));
        let cross = with_alias_db(dict(&rows), |_| variants(ME, "c@x"));
        assert_eq!(cross, Ok(vec!["c@x".to_string()]), "чужой словарь не подмешивается");
    }

    #[test]
    fn alias_dictionary_unreadable_value_is_an_error_not_an_empty_dictionary() {
        // Значение, которое нельзя прочесть как текст (BLOB с не-UTF8), —
        // ошибка наверх, а не «алиасов нет». То же решение, что у `settings_flag`:
        // соврать «словарь пуст» хуже, чем вернуть ошибку — фронт при ошибке
        // сохраняет показанное состояние, а пустой словарь молча открывает
        // попап «Добавить контакт».
        let got = with_alias_db(
            |db| {
                // Схема создаётся нашим же открытием БД, дальше строка кладётся
                // в обход `kv_set` (тот принимает только текст): BLOB с не-UTF8
                // — это ровно то, что мост может найти в kv после чужой записи.
                drop(open_at(db));
                let s = rusqlite::Connection::open(db).expect("база открыта напрямую");
                s.execute(
                    "INSERT INTO kv_store(account, key, value) VALUES (?1, ?2, ?3)",
                    rusqlite::params![ME, DICT_KEY, &[0xffu8, 0xfeu8][..]],
                )
                .expect("нечитаемое значение записано");
            },
            |_| variants(ME, "petr@post.ru"),
        );
        assert!(
            got.is_err(),
            "нечитаемая строка kv должна отдаваться ошибкой, получено {got:?}"
        );
    }

    // ── «это письмо от нас?» — один предикат для всех handshake-путей ──
    #[test]
    fn own_address_command_matches_normal_form_and_follows_the_chain() {
        // Своё письмо в другом регистре — всё ещё своё: прежние четыре копии
        // сравнивали строки после резолва регистрозависимо и возвращали наш
        // ключ в контакты.
        let got = with_alias_db(|_| {}, |_| own(ME, "Me@Post.RU", " me@post.ru "));
        assert_eq!(got, Ok(true), "регистр и обрамление не делают письмо чужим");

        let rows = [(ME, r#"{"old@me":"new@me"}"#)];
        let chained = with_alias_db(dict(&rows), |_| own(ME, "New@Me", "OLD@me"));
        assert_eq!(chained, Ok(true), "письмо старого нашего адреса после смены — наше");

        let peer = with_alias_db(|_| {}, |_| own(ME, ME, "anna@post.ru"));
        assert_eq!(peer, Ok(false));
        let empty = with_alias_db(|_| {}, |_| own(ME, ME, ""));
        assert_eq!(empty, Ok(false), "пустой отправитель не адрес");
    }

    #[test]
    fn own_address_command_reads_the_dictionary_of_this_account_only() {
        // Чужой словарь не должен превращать письмо постороннего в наше:
        // решение о «своё» принимается по своему словарю.
        let rows = [
            (ME, r#"{"a@x":"b@x"}"#),
            (OTHER, r#"{"c@x":"me@post.ru"}"#),
        ];
        let mine = with_alias_db(dict(&rows), |_| own(ME, "me@post.ru", "a@x"));
        assert_eq!(mine, Ok(false), "цепочка своего словаря ведёт не к нам");
        let cross = with_alias_db(dict(&rows), |_| own(ME, "me@post.ru", "c@x"));
        assert_eq!(cross, Ok(false), "чужой словарь не подмешивается");
    }

    #[test]
    fn own_address_command_unreadable_dictionary_is_an_error_not_false() {
        // `false` здесь означал бы «письмо чужое» и вернул бы наш ключ в
        // контакты. Ошибка — честный ответ: фронт откатывается к прежнему
        // сравнению, а не решает за нас.
        let got = with_alias_db(
            |db| {
                drop(open_at(db));
                let s = rusqlite::Connection::open(db).expect("база открыта напрямую");
                s.execute(
                    "INSERT INTO kv_store(account, key, value) VALUES (?1, ?2, ?3)",
                    rusqlite::params![ME, DICT_KEY, &[0xffu8, 0xfeu8][..]],
                )
                .expect("нечитаемое значение записано");
            },
            |_| own(ME, ME, "me@post.ru"),
        );
        assert!(
            got.is_err(),
            "нечитаемая строка kv должна отдаваться ошибкой, получено {got:?}"
        );
    }

    // ── словарь, разрешённый ядром (для кэша фронта): резолв строки одним
    // поиском вместо обхода цепочки в JS ──
    #[test]
    fn alias_resolutions_absent_read_as_empty() {
        let got = with_alias_db(|_| {}, |_| resolutions(ME));
        assert_eq!(got, Ok(Vec::new()));
    }

    #[test]
    fn alias_resolutions_walk_the_chain_to_the_fresh_address() {
        let got = with_alias_db(
            dict(&[(ME, r#"{"a@x":"b@x","b@x":"c@x"}"#)]),
            |_| resolutions(ME),
        );
        assert_eq!(
            got,
            Ok(vec![
                ("a@x".to_string(), "c@x".to_string()),
                ("b@x".to_string(), "c@x".to_string()),
            ]),
            "обе старые строки разрешаются в конец цепочки"
        );
    }

    #[test]
    fn alias_resolutions_are_read_for_this_account_only() {
        let rows = vec![(ME, r#"{"a@x":"b@x"}"#), (OTHER, r#"{"c@x":"d@x"}"#)];
        let mine = with_alias_db(dict(&rows), |_| resolutions(ME));
        assert_eq!(mine, Ok(vec![("a@x".to_string(), "b@x".to_string())]));
        let theirs = with_alias_db(dict(&rows), |_| resolutions(OTHER));
        assert_eq!(theirs, Ok(vec![("c@x".to_string(), "d@x".to_string())]));
    }

    // ── запись смены почты: правило ядра + проводка kv ──
    #[test]
    fn alias_remember_writes_the_dictionary_and_returns_resolutions() {
        let (answer, json) = with_alias_db(
            dict(&[(ME, r#"{"x@x":"y@x"}"#)]),
            |db| (remember(ME, " Old@X ", "New@X"), stored(db, ME)),
        );
        assert_eq!(
            answer,
            Ok(vec![
                ("x@x".to_string(), "y@x".to_string()),
                ("old@x".to_string(), "new@x".to_string()),
            ]),
            "ответ — уже разрешённые строки для кэша фронта"
        );
        let saved: serde_json::Value = serde_json::from_str(&json).expect("словарь — JSON");
        assert_eq!(saved["old@x"], "new@x", "ключ и значение нормализованы");
        assert_eq!(saved["x@x"], "y@x", "прежняя пара сохранена");
    }

    #[test]
    fn alias_remember_drops_the_stale_reverse_entry() {
        // Смена B→A, затем A→B: словарь не должен остаться с {A:B, B:A} —
        // такой цикл зацикливал резолв (живые данные 08.10).
        let (answer, json) = with_alias_db(
            dict(&[(ME, r#"{"b@x":"a@x"}"#)]),
            |db| (remember(ME, "a@x", "b@x"), stored(db, ME)),
        );
        assert_eq!(answer, Ok(vec![("a@x".to_string(), "b@x".to_string())]));
        let saved: serde_json::Value = serde_json::from_str(&json).expect("словарь — JSON");
        assert_eq!(saved.as_object().map(|m| m.len()), Some(1));
        assert_eq!(saved["a@x"], "b@x", "направление — только свежее");
    }

    #[test]
    fn alias_remember_is_idempotent() {
        let (first, second, json) = with_alias_db(
            dict(&[(ME, r#"{"a@x":"b@x"}"#)]),
            |db| {
                let first = remember(ME, "a@x", "b@x");
                let second = remember(ME, "a@x", "b@x");
                (first, second, stored(db, ME))
            },
        );
        assert_eq!(first, second, "повторная смена даёт тот же ответ");
        let saved: serde_json::Value = serde_json::from_str(&json).expect("словарь — JSON");
        assert_eq!(saved.as_object().map(|m| m.len()), Some(1), "и не плодит записей");
    }

    #[test]
    fn alias_remember_writes_to_this_account_only() {
        let (answer, mine, theirs) = with_alias_db(
            dict(&[(ME, r#"{"a@x":"b@x"}"#), (OTHER, r#"{"c@x":"d@x"}"#)]),
            |db| (remember(ME, "e@x", "f@x"), stored(db, ME), stored(db, OTHER)),
        );
        assert!(answer.is_ok(), "ответ получен");
        let mine: serde_json::Value = serde_json::from_str(&mine).expect("словарь — JSON");
        let theirs: serde_json::Value = serde_json::from_str(&theirs).expect("словарь — JSON");
        assert_eq!(mine["e@x"], "f@x");
        assert_eq!(theirs["c@x"], "d@x", "чужой словарь не тронут");
        assert!(theirs.get("e@x").is_none());
    }

    #[test]
    fn alias_remember_repairs_a_broken_dictionary() {
        // Оборванный JSON читается как пустой словарь (контракт чтения), а
        // запись чинит строку: живых смен в ней уже не было.
        let (answer, json) = with_alias_db(
            dict(&[(ME, r#"{"a@x":"b@x"#)]),
            |db| (remember(ME, "a@x", "b@x"), stored(db, ME)),
        );
        assert_eq!(answer, Ok(vec![("a@x".to_string(), "b@x".to_string())]));
        let saved: serde_json::Value = serde_json::from_str(&json).expect("теперь JSON валиден");
        assert_eq!(saved["a@x"], "b@x");
    }

    #[test]
    fn alias_remember_read_error_does_not_wipe_the_dictionary() {
        // Один сбой чтения не имеет права затереть все прежние смены одной
        // новой парой: словарь остаётся как был, наверх — ошибка.
        let (answer, raw) = with_alias_db(
            |db| {
                drop(open_at(db));
                let s = rusqlite::Connection::open(db).expect("база открыта напрямую");
                s.execute(
                    "INSERT INTO kv_store(account, key, value) VALUES (?1, ?2, ?3)",
                    rusqlite::params![ME, DICT_KEY, &[0xffu8, 0xfeu8][..]],
                )
                .expect("нечитаемое значение записано");
            },
            |db| {
                let answer = remember(ME, "a@x", "b@x");
                let s = rusqlite::Connection::open(db).expect("база открыта напрямую");
                let raw: Vec<u8> = s
                    .query_row(
                        "SELECT value FROM kv_store WHERE account=?1 AND key=?2",
                        rusqlite::params![ME, DICT_KEY],
                        |row| row.get(0),
                    )
                    .expect("строка на месте");
                (answer, raw)
            },
        );
        assert!(answer.is_err(), "ошибка чтения — ошибка, а не пустой словарь");
        assert_eq!(raw, vec![0xffu8, 0xfeu8], "прежний словарь не затёрт");
    }
}
