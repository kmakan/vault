//! Персист «тихих» карт релея: привязки FCM-токенов и рингтоны звонка.
//!
//! Историческая боль (задача t_44e210b4): обе карты жили только в памяти
//! (`AppState::topic_fcm` / `topic_ringtone`). Рестарт релея их обнулял:
//!  - FCM: клиент не перерегистрировался (кэш «уже зарегистрированы» в prefs
//!    переживал рестарт), а на проде `VAULT_RELAY_NTFY_URL` не задан — ветка
//!    «нечем будить» молчала, wake-канал был мёртв целиком;
//!  - рингтон: кастомный звук звонка слетал на дефолтный.
//!
//! Формат — один JSON-документ (путь из `VAULT_RELAY_STATE`, дефолт
//! `./vault-relay-state.json` в WorkingDirectory сервиса). Запись атомарная:
//! temp-файл + `rename(2)` — оборванный рестарт/креш не оставит битый файл.
//! Отсутствие или битый файл НЕ фатальны: релей стартует с пустыми картами
//! (как раньше) и чинит их первым же /relay/fcm/register.
//!
//! TTL/чистка по времени НЕ вводится намеренно: запись привязки бессмертна
//! ровно до следующей регистрации того же токена ( Firebase сам ротирует
//! reg_token и клиент перерегистрируется), а «протухшая» привязка безвредна —
//! отправка по ней вернёт ошибку FCM, конверт останется в очереди. Вместо
//! TTL работают два других механизма: (1) фильтрация битых записей при загрузке
//! (sanitize), (2) удаление привязки, когда FCM ответил UNREGISTERED
//! (токен сгорел — хранить его бессмысленно).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::test_codes::{TesterCode, MAX_DAYS, MIN_DAYS};

/// Переменная окружения с путём к файлу состояния.
pub const ENV_STATE_PATH: &str = "VAULT_RELAY_STATE";
/// Файл состояния по умолчанию (WorkingDirectory сервиса).
pub const DEFAULT_STATE_FILE: &str = "vault-relay-state.json";
/// Актуальная версия формата (v=1 — первая).
const STATE_VERSION: u32 = 1;
/// Мягкий потолок числа записей. Карта растёт на РОТАЦИЮ токена/устройства
/// (каждая выдача read-токена = новая тема), то есть медленно; потолок —
/// страховка от бесконечного роста файла при злоупотреблении /relay/register.
const MAX_ENTRIES: usize = 50_000;

/// Что переживает рестарт релея. Всё остальное (очереди конвертов,
/// last_seen) намеренно остаётся in-memory: конверты клиент добудет по
/// почте, а суточный счётчик публикаций персистится отдельно (daily_pub) —
/// иначе рестарт обнулял бы квоты и «1000/сутки» превращались бы в
/// 1000 на каждый деплой.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PersistedState {
    /// Версия формата (на будущее — миграции).
    #[serde(default)]
    pub v: u32,
    /// unix-сек последней записи (диагностика: «релей писал state»).
    #[serde(default)]
    pub saved_at: u64,
    /// hash(read-токен) → FCM reg_token (получатель, которого будим через FCM).
    #[serde(default)]
    pub topic_fcm: HashMap<String, String>,
    /// hash(read-токен) → URL mp3 рингтона входящего звонка.
    #[serde(default)]
    pub topic_ringtone: HashMap<String, String>,
    /// fp аккаунта → выданный ему read-токен. Даёт СТАБИЛЬНОСТЬ адреса
    /// очереди: повторная регистрация с тем же fp возвращает тот же токен.
    #[serde(default)]
    pub fp_tokens: HashMap<String, FpToken>,
    /// ADR-002: kid канала (как строка) → публичный ключ подписи
    /// владельца + hash ЕГО ЛИЧНОГО токена. Пусто = все каналы в
    /// режиме v1 (миграция), поведение прежнее.
    #[serde(default)]
    pub channel_keys: HashMap<String, crate::channel_keys::Entry>,
    /// hash(токена) → fingerprint аккаунта: токен привязан к одному
    /// аккаунту (защита от шаринга платного токена).
    ///
    /// ПЕРСИСТ — НЕ опция, а условие: при in-memory привязке после рестарта
    /// релея токен обнулялся, и первый же использовавший получал его в
    /// собственную привязку. Для бесплатных токенов это терпимо (выдача
    /// возобновляется), для платных — нет: купленный Pro не должен
    /// отвязываться из-за рестарта сервиса.
    #[serde(default)]
    pub token_bindings: HashMap<String, String>,
    /// Подписки: id подписки → оплаченный план. Ключ — внешний идентификатор
    /// покупки (checkout), значение — состояние плана.
    #[serde(default)]
    pub subscriptions: HashMap<String, Subscription>,
    /// Устройства подписки: id подписки → hash'ы выданных ей токенов.
    ///
    /// Один токен — одно устройство, поэтому лимит устройств считается по
    /// ЧИСЛУ ТОКЕНОВ этой подписки. Персист обязателен: рестарт релея не
    /// должен обнулять лимит (иначе после рестарта можно было бы навесить
    /// unlimited устройств на один Pro).
    #[serde(default)]
    pub sub_tokens: HashMap<String, Vec<String>>,
    /// Суточные счётчики публикаций: ключ издателя (`t:<hash>` или
    /// `ip:<addr>`) → (день UTC = now/86400, счётчик).
    ///
    /// ПЕРСИСТ: рестарт релея иначе обнулял бы квоты — free обходил бы
    /// 100/сутки перезапуском, а оплаченный Pro получал бы 1000 заново
    /// на каждом деплое. Записи прошлых суток при загрузке отбрасываются
    /// (sanitize): хранить вчерашние счётчики незачем, а «сегодня» после
    /// полуночи UTC всё равно начинается с нуля.
    #[serde(default)]
    pub daily_pub: HashMap<String, (u64, u32)>,
    /// Персональные тестовые коды тестеров: hash(code) → запись.
    /// Хранится ТОЛЬКО хеш: открытый код показывает один раз при выдаче.
    /// Персист обязателен — иначе рестарт релея забыл бы, кому какой код
    /// выдан, и отзыв «по коду» стал бы невозможен.
    #[serde(default)]
    pub tester_codes: HashMap<String, TesterCode>,
    /// Отозванные токены: hash(read-токена). Токен stateless, поэтому отзыв
    /// возможен только денлистом, который проверяется на каждом чтении.
    /// Персист: рестарт релея не должен воскрешать отозванный безлимит.
    #[serde(default)]
    pub revoked_tokens: std::collections::BTreeSet<String>,
    /// Незавершённые ₽-чекауты: id платежа у провайдера → что нужно, чтобы
    /// выдать Pro, когда деньги придут БЕЗ участия клиента.
    ///
    /// ПЕРСИСТ — не оптимизация, а условие. Сценарий, который терял деньги:
    /// человек оплатил, закрыл приложение, релей перезапустился (деплой,
    /// авария) — в памяти чекаутов нет, а уведомление ЮKassa приходит уже
    /// после рестарта и не находит, кому и какой план выдавать. Ровно поэтому
    /// карта живёт в state.json, а не только в памяти.
    #[serde(default)]
    pub pending_checkouts: HashMap<String, PendingCheckout>,
    /// fingerprint'ы, уже получившие пробный Pro (7 дней). Один триал на
    /// устройство: отмечаем при выдаче, а не при запросе, иначе гонка двух
    /// запросов выдала бы два. Переживает рестарт — иначе триал обнулялся бы.
    #[serde(default)]
    pub trial_fps: std::collections::BTreeSet<String>,
}

/// Незавершённая оплата в рублёвой кассе: минимум полей для выдачи Pro.
///
/// Ключ карты — `provider_ref` (id платежа у провайдера): именно его присылает
/// уведомление, и по нему же можно переспросить провайдера самому.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingCheckout {
    /// id чекаута в релее (`co_…`) — он попадает в metadata платежа.
    #[serde(default)]
    pub checkout_id: String,
    /// Имя провайдера ("yookassa"): по нему решается, кого переспрашивать.
    #[serde(default)]
    pub provider: String,
    /// fingerprint покупателя: чужому аккаунту оплаченный чекаут не выдаётся.
    #[serde(default)]
    pub fp: String,
    /// "pro" | "business".
    #[serde(default)]
    pub plan: String,
    /// Срок оплаты в месяцах.
    #[serde(default)]
    pub months: u32,
    /// unix-сек создания чекаута.
    #[serde(default)]
    pub created_at: u64,
    /// unix-сек, после которого платёж у провайдера заведомо мёртв.
    #[serde(default)]
    pub expires_at: u64,
    /// Сколько раз уже спрашивали провайдера (диагностика «почему не выдано»).
    #[serde(default)]
    pub polls: u32,
    /// Надстройка, оплаченная вместе с тарифом (`bot_profile` или пусто).
    /// Пустое значение = покупка без надстройки (все записи до ADR-011).
    #[serde(default)]
    pub addon: String,
}

impl PendingCheckout {
    /// Запись жива и её можно показывать провайдеру как вопрос «оплачено?».
    fn valid(&self) -> bool {
        !self.checkout_id.is_empty()
            && !self.provider.is_empty()
            && matches!(self.plan.as_str(), "pro" | "business")
            && (1..=12).contains(&self.months)
            && valid_fp(&self.fp)
            && self.created_at > 0
    }
}

/// Состояние оплаченной подписки.
///
/// Поля — контракт с платёжным провайдером и с клиентом: план, до какого
/// оплачено, и не отозвана ли подписка.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    /// Тариф: "free" | "pro" (см. vault_relay::tokens::Plan).
    #[serde(default)]
    pub plan: String,
    /// fingerprint покупателя: по нему проверяется «у этого аккаунта уже есть
    /// активная подписка» (второй чекаут не нужен) и что верифицирующий чекаут
    /// — свой, а не чужой.
    #[serde(default)]
    pub fp: String,
    /// unix-сек, до какого оплачен план (0 = без срока).
    #[serde(default)]
    pub paid_until: u64,
    /// Подписка отозвана (возврат/отмена) — токены подписки не работают.
    #[serde(default)]
    pub revoked: bool,
    /// Докуда оплачена надстройка «бот-профиль» (unix-сек, 0 = не куплена).
    ///
    /// ADR-010/ADR-011: продаётся как add-on к Pro/Business и даёт прибавку к
    /// суточной квоте релея для аккаунта бота. Хранится у ПОДПИСКИ, а не в
    /// токене: формат токена (v2, 63 Б) не меняется, старые клиенты ничего не
    /// замечают, а срок действия надстройки живёт ровно столько, сколько оплачен.
    #[serde(default)]
    pub bot_profile_until: u64,
    /// Токен, выпущенный при оплате. Хранится, потому что выпуск НЕ
    /// детерминирован (в токене случайный dev_nonce): без сохранённого
    /// значения повторная выдача дала бы ДРУГОЙ адрес очереди, и приложение,
    /// забирающее покупку на каждом старте, теряло бы сообщения, отправленные
    /// на прежний адрес. Пусто у записей, созданных до 15.11.2026.
    #[serde(default)]
    pub token: String,
    /// Публичный ключ аккаунта-владельца лицензии (hex, 32 байта).
    ///
    /// Лицензия принадлежит АККАУНТУ, а не устройству: одна оплата — все
    /// приложения человека (Vault и Sfera) и все его устройства. Привязка
    /// появляется при покупке (клиент присылает ключ) или отдельным
    /// подтверждением токеном (`/relay/license/bind`) для лицензий, купленных
    /// до её появления. Пусто — лицензия ещё не привязана к аккаунту.
    #[serde(default)]
    pub account_pub: String,
    /// Докуда оплачено платное размещение в каталоге ботов (unix-сек, 0 = не
    /// куплено). ADR-012: надстройка к подписке; подпись каталога выдаётся по
    /// этому сроку (`GET /admin/featured`), сам каталог остаётся статическим
    /// подписанным JSON.
    #[serde(default)]
    pub featured_until: u64,
}

/// Запись «fp аккаунта → выданный ему read-токен».
///
/// Инцидент 12.10.2026: адрес очереди МЕНЯЛСЯ. Миграция kv на fp-namespace
/// теряла `relay-list` (свой `myToken`), клиент честно перерегистрировался,
/// `/relay/register` выдавал НОВЫЙ токен — и собеседники, знающие старый
/// адрес, молча теряли канал (вызовы уходили в мёртвую очередь). Теперь
/// выдача идемпотентна по fp: повторная регистрация возвращает ТОТ ЖЕ токен.
/// Смена токена возможна только осознанно — выдача тестового (промо) или
/// платного вида.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FpToken {
    /// read-токен = адрес очереди получателя.
    pub token: String,
    /// Вид токена: "install" | "test" | "paid" (vault_relay::tokens::Kind).
    #[serde(default)]
    pub kind: String,
    /// unix-сек истечения записи: протухшую не переиспользуем.
    #[serde(default)]
    pub exp: u32,
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// reg_token в том же словаре, что и на входе /relay/fcm/register.
/// Дублирует нормировку хендлера намеренно (тот живёт в бинарнике): при
/// загрузке мусорный токен обязан отфильтроваться ДО того, как попадёт
/// в FCM-запрос.
fn valid_reg_token(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 4096
        && v
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.' | '~' | '%'))
}

/// URL рингтона — тот же фильтр, что norm_ringtone в main.rs.
fn valid_ringtone(v: &str) -> bool {
    v.trim().starts_with("http")
}

/// Тема = hex(mac) — 64 hex-символа. Ключи не-hex отбрасываем: это защита
/// от мусора в state.json.
fn valid_topic(v: &str) -> bool {
    v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())
}

/// fp аккаунта: hex-байты через ':'. Не пустой, ограниченной длины, без
/// пробелов/управляющих символов (защита от мусора и от ключей-«полотенец»).
fn valid_fp(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 128
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'-' | b'_'))
}

/// read-токен в state.json: base64url (без '='), ограниченной длины.
fn valid_token(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 128
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Ключ издателя суточного счётчика: `t:<64 hex>` (hash токена) или
/// `ip:<адрес>`. Всё прочее — мусор из повреждённого файла.
fn valid_publisher(v: &str) -> bool {
    if let Some(hash) = v.strip_prefix("t:") {
        hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
    } else if let Some(ip) = v.strip_prefix("ip:") {
        ip.parse::<std::net::IpAddr>().is_ok()
    } else {
        false
    }
}
impl PersistedState {
    /// Снимок текущих in-memory карт.
    pub fn snapshot(
        topic_fcm: &HashMap<String, String>,
        topic_ringtone: &HashMap<String, String>,
        fp_tokens: &HashMap<String, FpToken>,
        channel_keys: &HashMap<String, crate::channel_keys::Entry>,
        token_bindings: &HashMap<String, String>,
        subscriptions: &HashMap<String, Subscription>,
        sub_tokens: &HashMap<String, Vec<String>>,
        daily_pub: &HashMap<String, (u64, u32)>,
        tester_codes: &HashMap<String, TesterCode>,
        revoked_tokens: &std::collections::BTreeSet<String>,
        pending_checkouts: &HashMap<String, PendingCheckout>,
    ) -> Self {
        Self {
            v: STATE_VERSION,
            saved_at: now_unix(),
            topic_fcm: topic_fcm.clone(),
            topic_ringtone: topic_ringtone.clone(),
            fp_tokens: fp_tokens.clone(),
            channel_keys: channel_keys.clone(),
            token_bindings: token_bindings.clone(),
            subscriptions: subscriptions.clone(),
            sub_tokens: sub_tokens.clone(),
            daily_pub: daily_pub.clone(),
            tester_codes: tester_codes.clone(),
            revoked_tokens: revoked_tokens.clone(),
            pending_checkouts: pending_checkouts.clone(),
            // Список триалов заполняет вызывающий (persist()): он живёт отдельно
            // от карт и не входит в снимок по значению.
            trial_fps: Default::default(),
        }
    }

    /// Прочитать состояние. Нет файла / битый JSON → пустое состояние + запись
    /// в лог: релей обязан подняться в любом случае.
    pub fn load(path: &Path) -> Self {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                tracing::info!(path = %path.display(), "state: file not found, starting empty");
                return Self::default();
            }
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "state: unreadable, starting empty");
                return Self::default();
            }
        };
        match serde_json::from_str::<Self>(&text) {
            Ok(mut st) => {
                let (f, r) = (st.topic_fcm.len(), st.topic_ringtone.len());
                let fps = st.fp_tokens.len();
                st.sanitize();
                tracing::info!(
                    path = %path.display(), v = st.v, fcm = f, ringtone = r, fp = fps,
                    kept_fcm = st.topic_fcm.len(), kept_ringtone = st.topic_ringtone.len(),
                    kept_fp = st.fp_tokens.len(),
                    "state: loaded"
                );
                st
            }
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "state: broken json, starting empty");
                Self::default()
            }
        }
    }

    /// Отбросить битые записи (тема не hex / токен или URL невалидны) и
    /// ужать до потолка, если карта разрослась.
    fn sanitize(&mut self) {
        self.topic_fcm.retain(|k, v| valid_topic(k) && valid_reg_token(v));
        self.topic_ringtone.retain(|k, v| valid_topic(k) && valid_ringtone(v));
        self.fp_tokens
            .retain(|k, v| valid_fp(k) && valid_token(&v.token));
        // Битая запись о канале хуже, чем её отсутствие: без неё канал
        // работает в режиме v1 (миграция), с ней — публикация падает.
        // Требуем только hex-форму (64 символа): строгую проверку точки
        // делает verify_strict в момент verify (dalek 2.1 принимает почти
        // любую 32-байтовую строку в from_bytes — проверять «кривую» здесь
        // значило бы врать).
        self.channel_keys.retain(|k, v| {
            k.parse::<u64>().is_ok()
                && v.pubkey.len() == 64
                && v.pubkey.chars().all(|c| c.is_ascii_hexdigit())
        });
        for map in [&mut self.topic_fcm, &mut self.topic_ringtone] {
            if map.len() > MAX_ENTRIES {
                let extra = map.len() - MAX_ENTRIES;
                let drop: Vec<String> = map.keys().take(extra).cloned().collect();
                for k in drop {
                    map.remove(&k);
                }
                tracing::warn!(dropped = extra, "state: entries over cap dropped");
            }
        }
        if self.fp_tokens.len() > MAX_ENTRIES {
            let extra = self.fp_tokens.len() - MAX_ENTRIES;
            let drop: Vec<String> = self.fp_tokens.keys().take(extra).cloned().collect();
            for k in drop {
                self.fp_tokens.remove(&k);
            }
            tracing::warn!(dropped = extra, "state: fp entries over cap dropped");
        }
        // Новые карты (платные токены) — под тем же потолком: растут медленно
        // (одна привязка на выданный токен), но «медленно» не значит «никогда»,
        // и файл состояния не должен расти без предела.
        if self.token_bindings.len() > MAX_ENTRIES {
            let extra = self.token_bindings.len() - MAX_ENTRIES;
            let drop: Vec<String> = self.token_bindings.keys().take(extra).cloned().collect();
            for k in drop {
                self.token_bindings.remove(&k);
            }
            tracing::warn!(dropped = extra, "state: token bindings over cap dropped");
        }
        if self.sub_tokens.len() > MAX_ENTRIES {
            let extra = self.sub_tokens.len() - MAX_ENTRIES;
            let drop: Vec<String> = self.sub_tokens.keys().take(extra).cloned().collect();
            for k in drop {
                self.sub_tokens.remove(&k);
            }
            tracing::warn!(dropped = extra, "state: subscription devices over cap dropped");
        }
        // Незавершённые чекауты: битая запись хуже отсутствующей (по ней
        // выдали бы Pro не тому или не тот план), а просроченная старше суток
        // уже не оплатится — платёж у провайдера к тому времени мёртв.
        let stale_before = now_unix().saturating_sub(86_400);
        self.pending_checkouts
            .retain(|_, p| p.valid() && p.created_at >= stale_before);
        if self.pending_checkouts.len() > MAX_ENTRIES {
            let extra = self.pending_checkouts.len() - MAX_ENTRIES;
            let drop: Vec<String> = self.pending_checkouts.keys().take(extra).cloned().collect();
            for k in drop {
                self.pending_checkouts.remove(&k);
            }
            tracing::warn!(dropped = extra, "state: pending checkouts over cap dropped");
        }
        // Счётчики прошлых суток бесполезны: лимит считается по дню UTC,
        // и после полуночи запись всё равно сбросилась бы первым же pub.
        // Устаревшие записи не должны переживать рестарт (иначе файл рос бы
        // вечно на каждого когда-либо писавшего издателя).
        let today = now_unix() / 86_400;
        let before = self.daily_pub.len();
        self.daily_pub
            .retain(|k, (day, _)| valid_publisher(k) && *day == today);
        if before != self.daily_pub.len() {
            tracing::info!(
                dropped = before - self.daily_pub.len(),
                "state: stale or invalid daily counters dropped"
            );
        }
        if self.daily_pub.len() > MAX_ENTRIES {
            let extra = self.daily_pub.len() - MAX_ENTRIES;
            let drop: Vec<String> = self.daily_pub.keys().take(extra).cloned().collect();
            for k in drop {
                self.daily_pub.remove(&k);
            }
            tracing::warn!(dropped = extra, "state: daily counters over cap dropped");
        }
        // Тестовые коды: ключ — sha256 hex, срок в границах, хеш токена —
        // hex-тема. Битая запись хуже отсутствия: по ней нельзя ни выдать,
        // ни отозвать безлимит.
        self.tester_codes.retain(|k, v| {
            valid_topic(k)
                && (MIN_DAYS..=MAX_DAYS).contains(&v.days)
                && v.label.len() <= 256
                && v.fp.as_deref().map(valid_fp).unwrap_or(true)
                && v.token_hash.as_deref().map(valid_topic).unwrap_or(true)
        });
        self.revoked_tokens.retain(|h| valid_topic(h));
        if self.tester_codes.len() > MAX_ENTRIES {
            let extra = self.tester_codes.len() - MAX_ENTRIES;
            let drop: Vec<String> = self.tester_codes.keys().take(extra).cloned().collect();
            for k in drop {
                self.tester_codes.remove(&k);
            }
            tracing::warn!(dropped = extra, "state: tester codes over cap dropped");
        }
        if self.revoked_tokens.len() > MAX_ENTRIES {
            let extra = self.revoked_tokens.len() - MAX_ENTRIES;
            let drop: Vec<String> = self.revoked_tokens.iter().take(extra).cloned().collect();
            for k in drop {
                self.revoked_tokens.remove(&k);
            }
            tracing::warn!(dropped = extra, "state: revoked tokens over cap dropped");
        }
    }

    /// Сохранить атомарно: пишем `<path>.tmp`, fsync, затем `rename` в
    /// `<path>` (rename атомарен в пределах ФС → читатель видит либо старый,
    /// либо новый файл, но не половину). Каталог тоже fsync'им, иначе после
    /// креша может «потеряться» сам rename.
    pub fn save_atomic(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            if !dir.as_os_str().is_empty() {
                std::fs::create_dir_all(dir).map_err(|e| format!("create_dir_all: {e}"))?;
            }
        }
        let json = serde_json::to_string(self).map_err(|e| format!("serialize: {e}"))?;
        let mut tmp = path.as_os_str().to_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&tmp).map_err(|e| format!("create tmp: {e}"))?;
            f.write_all(json.as_bytes()).map_err(|e| format!("write tmp: {e}"))?;
            f.sync_all().map_err(|e| format!("fsync tmp: {e}"))?;
            // 0600: в файле лежат reg_token'ы (адреса доставки).
            set_private_mode(&tmp);
        }
        std::fs::rename(&tmp, path).map_err(|e| format!("rename: {e}"))?;
        if let Some(dir) = path.parent() {
            if !dir.as_os_str().is_empty() {
                if let Ok(d) = std::fs::File::open(dir) {
                    let _ = d.sync_all(); // лучше с ошибкой, чем потерянный rename
                }
            }
        }
        Ok(())
    }
}

fn set_private_mode(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Путь к файлу состояния: `VAULT_RELAY_STATE` (пусто/unset → дефолт рядом
/// с WorkingDirectory). Явное «off»/«none»/«0» — персист выключен (тесты,
/// dev-машины без диска): тогда `None`.
pub fn state_path_from_env() -> Option<PathBuf> {
    match std::env::var(ENV_STATE_PATH) {
        Ok(v) => state_path_from_raw(Some(&v)),
        Err(_) => state_path_from_raw(None),
    }
}

/// Чистое ядро разбора пути (вынесено отдельно, чтобы юниты не дёргали
/// общий env процесса — cargo test гоняет их параллельно).
pub fn state_path_from_raw(v: Option<&str>) -> Option<PathBuf> {
    match v {
        None => Some(PathBuf::from(DEFAULT_STATE_FILE)),
        Some(v) => {
            let v = v.trim();
            if v.is_empty() {
                Some(PathBuf::from(DEFAULT_STATE_FILE))
            } else if matches!(v, "off" | "none" | "0" | "disabled") {
                None
            } else {
                Some(PathBuf::from(v))
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// ПРИВЯЗКА ТОКЕНА ПЕРЕЖИВАЕТ РЕСТАРТ.
    ///
    /// Это не «красиво», а условие: купленный Pro-токен не должен
    /// отвязываться из-за рестарта релея (иначе первый же использовавший
    /// перехватил бы его в свою привязку — тихо, без ошибки).
    #[test]
    fn test_token_bindings_survive_restart() {
        let path = tmp_path("bindings");
        let mut bindings = HashMap::new();
        bindings.insert("hash-token-1".to_string(), "fp-alice".to_string());
        let mut subs = HashMap::new();
        subs.insert(
            "checkout-77".to_string(),
            Subscription {
                plan: "pro".to_string(),
                fp: "fp-alice".to_string(),
                paid_until: 1_800_000_000,
                bot_profile_until: 0,
                revoked: false,
                token: String::new(),
                account_pub: String::new(),
                featured_until: 0,
            },
        );
        let st = PersistedState::snapshot(
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &bindings,
            &subs,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &BTreeSet::new(),
            &HashMap::new(),
        );
        st.save_atomic(&path).expect("state saved");
        let loaded = PersistedState::load(&path);
        assert_eq!(
            loaded.token_bindings.get("hash-token-1").map(|s| s.as_str()),
            Some("fp-alice"),
            "привязка токена обязана пережить рестарт релея"
        );
        let sub = loaded.subscriptions.get("checkout-77").expect("подписка сохранена");
        assert_eq!(sub.plan, "pro");
        assert_eq!(sub.paid_until, 1_800_000_000);
        assert!(!sub.revoked);
        let _ = std::fs::remove_file(&path);
    }

    /// Старый файл состояния (без новых полей) читается без паники: поля
    /// помечены serde(default), поэтому рестарт релея после деплоя не теряет
    /// остальное состояние.
    #[test]
    fn test_old_state_file_without_new_fields_loads() {
        let path = tmp_path("oldstate");
        std::fs::write(&path, r#"{"v":1,"saved_at":1}"#).expect("старый файл записан");
        let loaded = PersistedState::load(&path);
        assert!(loaded.token_bindings.is_empty());
        assert!(loaded.subscriptions.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    /// НЕЗАВЕРШЁННАЯ ОПЛАТА ПЕРЕЖИВАЕТ РЕСТАРТ — иначе деньги теряются.
    ///
    /// Сценарий, ради которого это поле появилось: человек оплатил и закрыл
    /// приложение, релей перезапустили (деплой), уведомление ЮKassa пришло уже
    /// после рестарта. Если бы карта ожиданий жила только в памяти, Pro не
    /// выдался бы никому: платёж есть, а кому и какой план — забыто.
    #[test]
    fn test_pending_checkouts_survive_restart() {
        let path = tmp_path("pending");
        let mut pending = HashMap::new();
        pending.insert(
            "pay-abc".to_string(),
            PendingCheckout {
                checkout_id: "co_1".to_string(),
                provider: "yookassa".to_string(),
                fp: "fp:alice".to_string(),
                plan: "pro".to_string(),
                months: 3,
                created_at: now_unix(),
                expires_at: now_unix() + 1800,
                polls: 2,
                addon: String::new(),
            },
        );
        PersistedState::snapshot(
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &BTreeSet::new(),
            &pending,
        )
        .save_atomic(&path)
        .expect("state saved");
        let loaded = PersistedState::load(&path);
        let got = loaded.pending_checkouts.get("pay-abc").expect("ожидание на месте");
        assert_eq!(got.checkout_id, "co_1");
        assert_eq!(got.fp, "fp:alice");
        assert_eq!(got.plan, "pro");
        assert_eq!(got.months, 3);
        let _ = std::fs::remove_file(&path);
    }

    /// Битая запись ожидания не переживает загрузку: по ней выдали бы Pro не
    /// тому человеку или не за тот срок. Просроченная старше суток тоже
    /// снимается — платёж у провайдера к тому времени мёртв.
    #[test]
    fn test_broken_and_stale_pending_are_dropped() {
        let path = tmp_path("pending-broken");
        // Час назад, а не «сейчас»: запись, созданная в ту же секунду, не
        // отличает «сутки» от «ноль» — обе границы её пропускают.
        let good = PendingCheckout {
            checkout_id: "co_ok".to_string(),
            provider: "yookassa".to_string(),
            fp: "fp:ok".to_string(),
            plan: "pro".to_string(),
            months: 1,
            created_at: now_unix().saturating_sub(3_600),
            expires_at: now_unix() + 1800,
            polls: 0,
            addon: String::new(),
        };
        let mut bad_plan = good.clone();
        bad_plan.plan = "business-plus".to_string();
        let mut bad_months = good.clone();
        bad_months.months = 0;
        let mut bad_fp = good.clone();
        bad_fp.fp = "fp with space".to_string();
        let mut stale = good.clone();
        stale.created_at = now_unix().saturating_sub(3 * 86_400);
        let pending = HashMap::from([
            ("pay-ok".to_string(), good),
            ("pay-plan".to_string(), bad_plan),
            ("pay-months".to_string(), bad_months),
            ("pay-fp".to_string(), bad_fp),
            ("pay-stale".to_string(), stale),
        ]);
        // Файл пишем НАПРЯМУЮ, минуя snapshot/save: иначе отбраковка
        // случилась бы ещё при записи, и тест не отличил бы «фильтр на
        // загрузке» от его отсутствия (битый файл приносят именно извне —
        // рестарт после аварии, старая версия, ручная правка).
        let st = PersistedState {
            v: STATE_VERSION,
            saved_at: now_unix(),
            pending_checkouts: pending,
            ..Default::default()
        };
        std::fs::write(&path, serde_json::to_string(&st).expect("json")).expect("state written");
        let loaded = PersistedState::load(&path);
        let left: Vec<&String> = loaded.pending_checkouts.keys().collect();
        assert_eq!(left, vec!["pay-ok"], "осталась только годная запись");
        let _ = std::fs::remove_file(&path);
    }

    /// Отозванная подписка остаётся отозванной после перезагрузки — отзыв не
    /// должен «смываться» рестартом.
    #[test]
    fn test_revoked_subscription_stays_revoked() {
        let path = tmp_path("revoked");
        let mut subs = HashMap::new();
        subs.insert(
            "checkout-9".to_string(),
            Subscription {
                plan: "pro".to_string(),
                fp: "fp-alice".to_string(),
                paid_until: 1_800_000_000,
                bot_profile_until: 0,
                revoked: true,
                token: String::new(),
                account_pub: String::new(),
                featured_until: 0,
            },
        );
        let st = PersistedState::snapshot(
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &subs,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &BTreeSet::new(),
            &HashMap::new(),
        );
        st.save_atomic(&path).expect("state saved");
        let loaded = PersistedState::load(&path);
        assert!(loaded.subscriptions["checkout-9"].revoked, "отзыв обязан пережить рестарт");
        let _ = std::fs::remove_file(&path);
    }

    fn tmp_path(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir()
            .join(format!("vault-relay-state-{}-{tag}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        dir.join(DEFAULT_STATE_FILE)
    }

    fn topic(seed: char) -> String {
        // 64 hex-символа = настоящий вид темы (hex(mac)).
        std::iter::repeat(seed).take(64).collect()
    }

    fn cleanup(path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn bindings_survive_restart() {
        let path = tmp_path("restart");
        let t = topic('a');
        let st = PersistedState::snapshot(
            &HashMap::from([(t.clone(), "reg-token-abc:123".to_string())]),
            &HashMap::from([(
                t.clone(),
                "https://vault-msg.ru/ring_incoming_pulse.mp3".to_string(),
            )]),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &BTreeSet::new(),
            &HashMap::new(),
        );
        st.save_atomic(&path).expect("save");

        // «Рестарт релея»: читаем файл заново — обе карты должны быть на месте.
        let loaded = PersistedState::load(&path);
        assert_eq!(
            loaded.topic_fcm.get(&t).map(String::as_str),
            Some("reg-token-abc:123")
        );
        assert_eq!(
            loaded.topic_ringtone.get(&t).map(String::as_str),
            Some("https://vault-msg.ru/ring_incoming_pulse.mp3")
        );
        assert_eq!(loaded.v, STATE_VERSION);
        assert!(loaded.saved_at > 0);
        cleanup(&path);
    }

    #[test]
    fn save_is_atomic_and_leaves_no_temp() {
        let path = tmp_path("atomic");
        PersistedState::default().save_atomic(&path).expect("save");
        assert!(path.exists());
        let mut tmp = path.as_os_str().to_os_string();
        tmp.push(".tmp");
        assert!(
            !PathBuf::from(tmp).exists(),
            "temp file must be renamed away"
        );
        // Второй save перезаписывает (не дописывает) — файл остаётся валидным.
        let t = topic('b');
        PersistedState::snapshot(
            &HashMap::from([(t.clone(), "tok".to_string())]),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &BTreeSet::new(),
            &HashMap::new(),
        )
        .save_atomic(&path)
        .expect("save 2");
        assert_eq!(
            PersistedState::load(&path)
                .topic_fcm
                .get(&t)
                .map(String::as_str),
            Some("tok")
        );
        cleanup(&path);
    }

    #[test]
    fn missing_file_is_empty_not_panic() {
        let path = tmp_path("missing").with_file_name("nope-does-not-exist.json");
        let st = PersistedState::load(&path);
        assert!(st.topic_fcm.is_empty() && st.topic_ringtone.is_empty());
        cleanup(&path);
    }

    #[test]
    fn broken_json_is_ignored() {
        let path = tmp_path("broken");
        std::fs::write(&path, b"{not json at all").expect("write");
        let st = PersistedState::load(&path);
        assert!(st.topic_fcm.is_empty() && st.topic_ringtone.is_empty());
        cleanup(&path);
    }

    #[test]
    fn broken_entries_are_filtered_on_load() {
        let path = tmp_path("filter");
        // Вручную подсовкиваем мусор: не-hex тема, пустой reg_token,
        // «рингтон» не http, битый fp/токен. Всё это обязано исчезнуть,
        // валидное — остаться.
        let raw = format!(
            r#"{{"v":1,"topic_fcm":{{"{}":"good-token","{}":"","zz":"tok"}},"topic_ringtone":{{"{}":"ftp://x/y.mp3","{}":"https://ok/r.mp3"}},"fp_tokens":{{"c7:3c:e5:5a:9f:7b:46:6f":{{"token":"AbC-123_xyz","kind":"install","exp":99}},"":{{"token":"x"}},"bad fp":{{"token":"y"}},"aa:bb":{{"token":"not a token"}}}}}}"#,
            topic('1'),
            topic('2'),
            topic('3'),
            topic('4')
        );
        std::fs::write(&path, raw.as_bytes()).expect("write");
        let st = PersistedState::load(&path);
        assert_eq!(st.topic_fcm.len(), 1);
        assert_eq!(
            st.topic_fcm.get(&topic('1')).map(String::as_str),
            Some("good-token")
        );
        assert_eq!(st.topic_ringtone.len(), 1);
        assert_eq!(
            st.topic_ringtone.get(&topic('4')).map(String::as_str),
            Some("https://ok/r.mp3")
        );
        // fp: остаётся только корректная запись (непустой fp, base64url-токен).
        assert_eq!(st.fp_tokens.len(), 1);
        let rec = st.fp_tokens.get("c7:3c:e5:5a:9f:7b:46:6f").expect("fp kept");
        assert_eq!(rec.token, "AbC-123_xyz");
        assert_eq!(rec.kind, "install");
        cleanup(&path);
    }

    #[test]
    fn fp_tokens_survive_restart() {
        // Главное свойство фикса: адрес очереди переживает рестарт релея,
        // т.е. повторная выдача по тому же fp вернёт тот же токен.
        let path = tmp_path("fprestart");
        let fp = "2b:e1:c9:30:d1:b9:1b:85".to_string();
        let rec = FpToken {
            token: "Tok_abc-123".to_string(),
            kind: "install".to_string(),
            exp: 4102444800,
        };
        PersistedState::snapshot(
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::from([(fp.clone(), rec.clone())]),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &BTreeSet::new(),
            &HashMap::new(),
        )
        .save_atomic(&path)
        .expect("save");
        let loaded = PersistedState::load(&path);
        assert_eq!(loaded.fp_tokens.get(&fp), Some(&rec));
        cleanup(&path);
    }

    /// СУТОЧНЫЙ СЧЁТЧИК ПЕРЕЖИВАЕТ РЕСТАРТ.
    ///
    /// Без этого рестарт/деплой релея обнулял квоты: free обходил бы
    /// 100 конвертов простым перезапуском, а оплаченный Pro получал бы
    /// свои 1000 заново на каждом деплое.
    #[test]
    fn daily_counters_survive_restart_within_the_day() {
        let path = tmp_path("dailyrestart");
        let today = now_unix() / 86_400;
        let hash_key = format!("t:{}", topic('c'));
        let ip_key = "ip:10.0.0.2".to_string();
        let counters = HashMap::from([
            (hash_key.clone(), (today, 7_u32)),
            (ip_key.clone(), (today, 3_u32)),
        ]);
        PersistedState::snapshot(
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &counters,
            &HashMap::new(),
            &BTreeSet::new(),
            &HashMap::new(),
        )
        .save_atomic(&path)
        .expect("save");
        let loaded = PersistedState::load(&path);
        assert_eq!(loaded.daily_pub.get(&hash_key), Some(&(today, 7)));
        assert_eq!(loaded.daily_pub.get(&ip_key), Some(&(today, 3)));
        cleanup(&path);
    }

    /// Вчерашние счётчики и мусорные ключи не переживают загрузку: лимит
    /// считается по дню UTC, а «позавчерашний» счётчик после полуночи
    /// обнулился бы при первой же публикации — хранить его незачем.
    #[test]
    fn stale_daily_counters_and_junk_are_dropped_on_load() {
        let path = tmp_path("dailystale");
        let today = now_unix() / 86_400;
        let good = topic('a');
        let yesterday = topic('b');
        let raw = format!(
            r#"{{"v":1,"daily_pub":{{"t:{good}":[{today},5],"t:{yesterday}":[{},5],"junk":[{today},1],"ip:10.0.0.2":[{today},2],"ip:not-an-ip":[{today},1]}}}}"#,
            today.saturating_sub(1)
        );
        std::fs::write(&path, raw.as_bytes()).expect("write");
        let st = PersistedState::load(&path);
        assert_eq!(st.daily_pub.len(), 2, "остались только сегодняшние валидные: {:?}", st.daily_pub);
        assert_eq!(st.daily_pub.get(&format!("t:{good}")), Some(&(today, 5)));
        assert_eq!(st.daily_pub.get("ip:10.0.0.2"), Some(&(today, 2)));
        cleanup(&path);
    }

    /// ПРОВЕРКА ФОРМЫ — НЕ «ДЛИНА 64», А ИМЕННО hex.
    ///
    /// Тема = hex(mac), ключ издателя = `t:` + тот же hex. Строка той же
    /// длины, но не из hex-алфавита — мусор повреждённого/подправленного
    /// файла: push уйдёт в несуществующий адрес, а чужой «publisher»
    /// обнулит чужую суточную квоту.
    #[test]
    fn sixty_four_chars_but_not_hex_is_dropped_on_load() {
        let path = tmp_path("nothex");
        let hex_topic = topic('a');
        let junk_topic = topic('g'); // 64 символа, но не hex
        let today = now_unix() / 86_400;
        let raw = format!(
            r#"{{"v":1,"topic_fcm":{{"{hex_topic}":"tok","{junk_topic}":"tok2"}},"daily_pub":{{"t:{hex_topic}":[{today},1],"t:{junk_topic}":[{today},1],"{hex_topic}":[{today},1]}}}}"#
        );
        std::fs::write(&path, raw.as_bytes()).expect("write");
        let st = PersistedState::load(&path);
        assert_eq!(
            st.topic_fcm.len(),
            1,
            "не-hex тема того же размера выжила: {:?}",
            st.topic_fcm
        );
        assert_eq!(
            st.daily_pub.len(),
            1,
            "мусорный ключ издателя выжил: {:?}",
            st.daily_pub
        );
        assert_eq!(st.daily_pub.get(&format!("t:{hex_topic}")), Some(&(today, 1)));
        cleanup(&path);
    }

    /// ПРАВА 0600. В state.json лежат reg_token'ы — адреса доставки устройств.
    #[test]
    fn state_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let path = tmp_path("mode");
        PersistedState::default().save_atomic(&path).expect("save");
        let mode = std::fs::metadata(&path)
            .expect("meta")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "права файла состояния: {:o}", mode & 0o777);
        cleanup(&path);
    }

    #[test]
    fn state_path_from_raw_rules() {
        // Явный путь — как есть; off/none — персист выключен; пусто/unset —
        // дефолт рядом с WorkingDirectory.
        assert_eq!(
            state_path_from_raw(Some("/home/maksim/vault-relay/state.json")),
            Some(PathBuf::from("/home/maksim/vault-relay/state.json"))
        );
        assert_eq!(state_path_from_raw(Some("off")), None);
        assert_eq!(state_path_from_raw(Some(" none ")), None);
        assert_eq!(
            state_path_from_raw(Some("")),
            Some(PathBuf::from(DEFAULT_STATE_FILE))
        );
        assert_eq!(
            state_path_from_raw(None),
            Some(PathBuf::from(DEFAULT_STATE_FILE))
        );
    }
}