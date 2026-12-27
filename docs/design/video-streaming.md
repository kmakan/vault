# Vault Sfera — план видео-стриминга (эфиры) в распределённой архитектуре

**Дата:** 26.12.2026  
**Статус:** план; **L0–L6 (26–27.12.2026) выполнены (эфир, запись→VOD, жалобы, кеш/реплики и локальный кеш-мост), кеш эфиров включён на прод-релее; L7: код, тесты и UI комнаты (`room-video`, `/relay/video-room-ws` на проде, `social_room_video_*`, WebCodecs VP8 + JPEG fallback, мультиплитки) завершены 27.12.2026, осталась только живая приёмка на устройствах.**  
**Связано:** ADR-013 (распределённый видеохостинг), `docs/design/video-protocol.md` (VOD-протокол),
ADR-005 (логика в Rust, JS — фронт), ADR-004 (модульная архитектура), ADR-006 (local-first, `VAULTBLOB1`).

## 0. Решение в одном абзаце

Эфир (live) — это **сегментный E2E-стриминг без серверного медиа-плоскости**: устройство ведущего
кодирует короткие (2 с) fMP4-сегменты, шифрует каждый сегмент ключом эпохи (`VAULTLIVE1`),
загружает шифроблобы в **отдельный namespace релея** `/relay/live/*` по короткоживущим тикетам.
Зритель получает подписанный `LiveManifestV1` и `LiveGrantV1` (ключ, завёрнутый под
PQ-конверт/ссылку/пароль/подписку/оплату), опрашивает новые сегменты, расшифровывает их в Rust
и играет через MSE в приложении. Задержка 2–6 с, сервер видит только шифротекст и минимум
метаданных (id эфира, номера сегментов, размеры). Запись эфира делается **локально** у ведущего
и публикуется в VOD существующим путём — VOD-крейты не меняются. Интерактивные видео-комнаты
(малые комнаты/SFU) — отдельный опциональный этап L7, не часть MVP эфира.

## 1. Границы: «стриминг» — это два разных контура

| Контур | Что это | Где в проекте | В этом плане |
|---|---|---|---|
| **VOD-поток** | воспроизведение записанных видео: прогрессивный MP4/HLS, Range, выбор рендишена, кеш/реплики/P2P | ADR-013, `video-protocol.md`, крейты `video-*`, `storage-*`, `vault-relay::video_chunks` | не переделываем; только ссылки и этап L5 (запись эфира → VOD) |
| **Эфир (live)** | одно-ко-многим в реальном времени, подписанный манифест, ключи по эпохам, DVR-окно, запись | этого плана | **основной предмет** |

Почему нельзя взять готовый образец: публичные решения (RTMP→HLS у Owncast, HLS+P2P у PeerTube,
SFU у LiveKit/Jitsi) предполагают **доверенный сервер**, который декодирует/перекодирует/хранит
открытое медиа и ведёт центральный каталог. У нас сервер — только релей без ключей, каталога нет,
источник — устройство пользователя. Поэтому берём только идеи (короткие сегменты, эпохальные
ключи, подписанные манифесты, PQ-границы), а транспорт и доверие строим свои.

**Не входит в план:** видеозвонки 1:1 (Vault `calls.js`/M3 — отдельная фича), серверный транскод,
веб-просмотр эфира без приложения (по решению владельца видео смотрится только в приложении),
CDN, центральная модерация.

## 2. Инварианты модульности (ADR-005, ADR-004)

1. **Логика — только Rust.** JS не содержит ветвлений по протоколу, не видит ключи, пути и
   секреты: он вызывает команды FFI и рисует DTO.
2. **Фича владеет своими файлами.** У эфира свои крейты, свой префикс команд
   (`social_video_live_*`), свой файл состояния (`video-live/lives.json`), свой namespace релея
   (`/relay/live/*`), свои каталоги кеша на сервере (`video-live-cache/`), свои UI-модули.
   Ни один существующий файл состояния (`videos.json`, `positions.json`, `skus.json`,
   `replicas.json`, `reports.json`, `views.json`, `vault-relay-state.json`, …) не меняется.
3. **Зависимости — только по стабильным контрактам.** Новые крейты не импортируют внутренности
   VOD-крейтов и комнат (`video-policy`, `video-manifest`, `video-grant`, `video-store`,
   `video-transcode`, `video-runner`, `video-pipeline`, `social-media::room_audio`,
   `room_sfu`). Видимость/гранты/ключи эфира — **свои** типы в `video-live` (семантика
   повторяет уровни VOD, но исходников не делит). Общие вещи (PQ-конверт `social-delivery`,
   `BlobStore`-порт, транспорт outbox) используются как библиотечные контракты без правок их логики.
4. **Точки касания — только аддитивные и перечисленные** (см. §5.4): регистрация workspace-члена,
   маршруты в `vault-relay/src/main.rs`, команды в `bridge.js`/`COMMANDS`, один импорт в оболочке UI.
   Каждая — отдельный маленький коммит с прогоном существующих тестов.
5. **Обратная совместимость:** новые виды шифрованных конвертов (payload — непрозрачные байты)
   снабжены собственным kind-тегом; старый клиент их игнорирует, новый — понимает; DTO несут
   `v: 1`; ошибки имеют свой код-префикс `live_*`.
6. **Правка одной фичи не ломает другие.** Это проверяется не обещанием, а набором гейтов:
   `scripts/video-live-boundary-check.mjs` (что можно импортировать/трогать) + полный прогон
   существующих тестов VOD/комнат/звонков при каждом этапе (§8).

## 3. Модель угроз и криптография

Сервер (релей) видит: `live_id`, номера сегментов, размеры, время загрузки, SHA-256 шифроблобов,
свой счётчик трафика. Сервер **не видит**: ключей, кодека/содержимого, заголовков манифеста,
личности зрителей, прав.

- **Ключи.** У эфира случайный 32-байтный `root_key` (генерируется на устройстве ведущего и не
  покидает Rust). Ключ эпохи: `K_e = HKDF-SHA256(root_key, salt=live_id, info="vault-video-live-key:v1" || epoch_be32)`.
  Эпоха = группа сегментов (по умолчанию 10 сегментов ≈ 20 с). Эпоха меняется, `root_key` ротируется
  решением ведущего (новый `key_gen` в заголовке сегмента и в гранте).
- **Сегмент.** Контейнер `VAULTLIVE1`: magic, version, `epoch`, `seq`, flags, nonce, шифротекст
  ChaCha20-Poly1305; AAD = `vault-video-live-seg:v1\0 || live_id || epoch || seq`. Адрес блоба =
  SHA-256(контейнер). Получатель отклоняет сегмент с чужим `live_id`/`epoch`, немонотонный или
  повторный `seq`; пропуск `seq` = пауза/потеря, а не тихий сдвиг.
- **Гранты.** `LiveGrantV1` подписан ключом владельца (домен `vault-video-live-grant:v1\0`):
  `live_id`, вид субъекта (`Public`, `UnlistedLink`, `Password`, `Contacts`, `Selected`,
  `Subscribers`, `Entitlement`), `subject`, `root_key` (завёрнут: PQ-hybrid через
  `social-delivery` для адресата; link-HKDF для ссылки; Argon2id для пароля; entitlement — через
  существующий платёжный claim), `key_gen`, `expires_at`, ограничения (`max_viewers` — мягкое).
- **Манифест.** `LiveManifestV1` (домен `vault-video-live:v1\0`), `live_id` = SHA-256 канонического
  манифеста с доменом `vault-video-live-id:v1\0`. Подписан владельцем; ротация политики/пароля
  после старта не допускается (остановить и запустить новый эфир) — это сильно упрощает ключи и
  честную границу отзыва.
- **Отзыв.** Уже выданный `root_key` «не отозвать» (как и скачанное видео — честная E2E-граница).
  Практический отзыв — ротация `key_gen`: новые сегменты шифруются новым `root_key`, который
  рассылается только оставшимся зрителям; отозванный зритель видит обрыв после эпохи ротации.
- **Платный/подписной эфир** — не в MVP: сначала базовые уровни видимости; платёж (если нужно)
  переиспользует существующий оффер/заказ/квитанцию без правки платёжного кода (этап L5).
- **Юридически:** сервер не декодирует и не индексирует контент; жалобы/blocklist — локальные,
  как у VOD; запись и ретрансляция публичных эфиров — ответственность ведущего (условия и
  политика уже это фиксируют).

## 4. Форматы и контракты (владение — Rust)

### 4.1 Подписанные документы

```
LiveManifestV1 {
  v: 1, kind: "vault_video_live_manifest", live_id, owner_fp,
  title, started_at_ms, segment_ms: 2000, epoch_segments: 10,
  visibility, constraints { password: bool, paid: bool, expires_at? },
  renditions:[{ name: "src" | "480p", codec: "avc1.42E01F+mp4a.40.2", fps, width, height }],
  dvr_seconds: 120, recording: bool, relay_store_id: "relay",
  prev_manifest_hash?: hex, signature
}
LiveGrantV1 {
  v: 1, kind: "vault_video_live_grant", live_id, owner_fp, subject_kind, subject,
  key_gen, root_key_wrapped, expires_at?, issued_at_ms, signature
}
Сегмент VAULTLIVE1: magic "VAULTLIVE1" | ver u8 | epoch u32 | seq u64 | flags u16 | nonce[12] | ct+tag
```

### 4.2 Маршруты релея (новый namespace, отдельный кеш)

| Маршрут | Назначение | Правила |
|---|---|---|
| `POST /relay/live/ticket` | тикет на действие `put`/`watch` | read-токен `VaultRelay ***`; `put` привязан к `(live_id, blob_id, seq)` и одноразовый (TTL 120 с); `watch` привязан к `live_id` (TTL 300 с, можно листать/читать сегменты этого эфира) |
| `PUT /relay/live/chunk/:blob_id?ticket=…` | загрузка сегмента | SHA-256(тело) == blob_id; лимит сегмента 8 МиБ; квота на live и общая; атомарная запись 0600; идемпотентно по blob_id |
| `GET /relay/live/chunk/:blob_id?ticket=…` | выдача сегмента | 200/206 Range; 403 чужой live/тикет, 404 нет блоба, 410 просрочен |
| `GET /relay/live/session/:live_id?ticket=…` | метаданные эфира | `{init?:{seq,blob_id,size,uploaded_at_ms}, segments:[{seq, blob_id, size, uploaded_at_ms}], latest_seq, ttl_ms}` — без контента и ключей |
| `GET /relay/live/metrics` (или `/metrics`) | аддитивные поля `live_sessions`, `live_bytes` | не меняет существующие поля |

Init-сегмент едет тем же транспортом: `PUT /relay/live/chunk/:blob_id` с `seq = LIVE_INIT_SEQ` (`u64::MAX`)
ложится в `init.blob` и в `session` отдаётся отдельным полем `init` (в `segments`/`latest_seq` не входит,
окон DVR не вытесняет, пока живы свежие сегменты); `GET chunk` отдаёт его по `watch`-тикету.

Включение: `VAULT_RELAY_LIVE_CACHE=<каталог>` (по умолчанию выключено → 503), `VAULT_RELAY_LIVE_CACHE_BYTES`
(квота, дефолт 2 ГиБ), `VAULT_RELAY_LIVE_MAX_SEGMENT_BYTES` (8 МиБ), GC по TTL/DVR (сегменты старше
окна удаляются; последний `ended_at` метаданных — короткий хвост). Релей не меняет
`vault-relay-state.json` и `video_chunks`; код тикетов/хеша переиспользует **чистые функции**
`vault_relay::video_chunks` как библиотеку (без изменения их семантики).

### 4.3 Конверты (доставка — существующий outbox/транспорт)

Свои kind-теги payload внутри обычного шифрованного конверта: `vault-video-live-manifest`,
`vault-video-live-grant`, `vault-video-live-rotate`, `vault-video-live-end`, `vault-video-live-report`.
Транспорт не знает, что внутри. Спайк L0 подтверждает, что новый kind не требует правок логики
`social-delivery`; если общий enum всё же расширяется — только аддитивный вариант + тест «старый
клиент игнорирует неизвестный kind».

## 5. Компоненты, файлы и точки касания

### 5.1 Новые Rust-крейты Sfera

| Крейт / модуль | Ответственность | Не зависит от |
|---|---|---|
| `sfera/crates/video-live` | чистые правила: `LiveVisibility`/`LivePolicy`/`evaluate`, `LiveManifestV1` (sign/verify/id), `LiveGrantV1` (wrap/unwrap: PQ/link/password/entitlement), HKDF-ключи эпох, контейнер `VAULTLIVE1`, конечный автомат `LiveState` (Created→Live→Ended→Expired), правила DVR/seq/epoch | VOD-крейтов, сети, ФС |
| `sfera/crates/video-live-net` | HTTP-клиент релея `/relay/live/*` (тикеты, PUT/GET/list, Range), ретраи/таймауты, разбор ошибок; авторизация read-токеном из лицензии | UI, VOD |
| `sfera/crates/video-live-pipeline` | локальный конвейер ведущего: запуск ffmpeg-сегментатора (desktop), нарезка fMP4 2 с, шифрование сегментов через `video-live`, локальная запись (для VOD-публикации), загрузчик в `video-live-net`; позже — Android-источник (MediaCodec) отдельным модулем | `video-transcode`/`video-runner`/`video-pipeline` (VOD) |
| `sfera/crates/social-ffi/src/video_live.rs` | FFI-оркестрация и DTO: `social_video_live_start/stop/publish_segment/rotate/state/manifest/grant/join/list/watch/next/record/block/report`; свой store `video-live/`; проверка blocklist эфира; выдача грантов | `video-store` |
| `vault-relay/src/video_live.rs` | только транспорт: тикеты live, сегменты, листинг, квоты, GC, метрики; новый namespace `/relay/live/*` | `room_sfu`, `video_chunks` семантика |

### 5.2 Sfera FFI / мост / UI

- `social-ffi/src/lib.rs`: только регистрация новых команд в `COMMANDS` (аддитивно) и `mod video_live;`.
- `src/ui/bridge.js`: аддитивные обёртки `liveStart/liveStop/liveState/liveManifest/liveGrant/liveJoin/liveWatch/liveNext/...`
  (гейт `tests/ui/bridge.mjs` сверяет полноту автоматически).
- `src/ui/video-live.js` — адаптер (таймеры опроса, загрузка/воспроизведение через MSE), `src/ui/video-live-section.js` —
  контроллер секции, компонент `src/components/VideoLiveSection.vue` — UI (свой пункт навигации).
  Плеер эфира — свой `src/ui/video-live-player.js` (MSE/fMP4, буфер 2–3 сегмента, догон при отставании,
  индикатор задержки); существующий `video-player.js` не трогаем.
- Протокол Tauri для сегментов: **новый** `sfera-live://localhost/live/<live_id>/<seq>` (регистрация —
  аддитивная строка в `sfera/src-tauri/src/lib.rs`, отдельный handler); существующий
  `sfera-media://video/...` не меняем.

### 5.3 Файлы состояния (все — новые, 0600)

`<keys_dir>/video-live/lives.json` (свои эфиры: live_id, manifest, состояние, время, запись),
`grants.json` (выданные гранты), `inbox.json` (принятые манифесты), `blocked.json`,
`dvr.json` (окно воспроизведения), `stats.json` (локальные счётчики). Ни один из них не читается
и не пишется VOD-фичами; VOD-файлы эфиром не открываются.

### 5.4 Точки касания (полный список; всё остальное — запрещено без отдельного ревью)

1. `sfera/Cargo.toml` — добавить workspace-члены (одна строка на крейт).
2. `sfera/crates/social-ffi/src/lib.rs` — `mod video_live;` + список `COMMANDS` (аддитивно).
3. `sfera/src/ui/bridge.js` — аддитивные команды.
4. `sfera/src-tauri/src/lib.rs` — регистрация нового протокола/команд (аддитивно).
5. `vault-relay/src/main.rs` — `mod video_live;` + маршруты `/relay/live/*` + чтение env (аддитивно).
6. Регистрация пункта навигации в оболочке UI (одна аддитивная строка/файл навигации).
7. `docs/design/feature-service-map.md` — строка `video-live` (без правки существующих строк).

**Нельзя менять в этапах L0–L5:** `video-policy`, `video-manifest`, `video-grant`, `video-issue`,
`video-transcode`, `video-runner`, `video-pipeline`, `video-delivery`, `video-store`, `video-inbox`,
`video-storage`, `video-sku`, `video-moderation`, `video-replica`, `social-media/src/room_audio.rs`,
`social-model/src/room.rs`, `vault-relay/src/room_sfu.rs`, `vault-relay/src/video_chunks.rs`
(только чтение/вызов чистых функций). Нарушение = стоп-ревью.

## 6. Как это работает (последовательности)

**Ведущий:** `liveStart` → Rust создаёт `LiveManifestV1`, подписывает, получает `live_id`, генерирует
`root_key` и эпоху 0 → локальный ffmpeg выдаёт fMP4-сегменты 2 с → Rust шифрует → `video-live-net`
берёт `put`-тикет и грузит сегмент → по прошедшим 10 сегментам эпоха сменяется (HKDF).
При `liveStop`: ffmpeg останавливается, в релей пишется `end`-метаданные (опционально), локальная
запись остаётся файлом; публикация в VOD — существующей командой VOD-раздела из UI («Опубликовать
запись», этап L5) — VOD-крейты не меняются.

**Зритель:** получает манифест+грант (конверт из контактов/подписок, ссылка `sfera://live/<live_id>#secret`,
пароль или подписка) → Rust проверяет подпись, политику по `ViewerContext`, срок, разворачивает
`root_key` → `video-live-net` берёт `watch`-тикет → `GET /relay/live/session/:live_id` →
начинает с `latest_seq - 2` (live edge) → для каждого `seq` вычисляет `epoch = seq / epoch_segments`,
ключ `K_e`, получает блоб тикетом (`GET chunk`), проверяет SHA-256/заголовок/AAD, расшифровывает →
`<video>`/MSE (init-сегмент + media-сегменты). Отставание > 2 сегментов → догон без перемотки назад
(если `dvr_seconds > 0`); при обрыве — пауза/повтор с того же `seq`, без дублей.

**Позднее подключение:** грант даёт `root_key` и `key_gen`; зритель стартует с live edge (DVR —
если разрешено политикой). Ротация `key_gen` рассылает новый грант активным зрителям.

**Запись:** делается у ведущего (источник и так на устройстве), сервер ничего не записывает и не
хранит запись сверх DVR-окна.

## 7. План работ (L0–L7)

Оценки — рабочие дни одного разработчика с ИИ; каждая задача заканчивается коммитом, тестами и
прогоном регрессий.

### L0 — Решение, границы, спайки (1–2 дня) — **сделано 26.12.2026**

- Утвердить этот документ; завести карточку-эпик и задачи L0–L5 в канбане (`vault`).
- Спайк 1: **MSE + H.264/AAC в целевых WebView** (Tauri WebKitGTK на Linux, Android WebView):
  короткий локальный fMP4 проигрывается через `MediaSource`? Если WebKitGTK не тянет H.264 —
  зафиксировать обход (VP8/VP9 WebM или нативный декодер) до L4; открытый вопрос №1 §10.
- Спайк 2: latency/CPU ffmpeg-сегментации 2 с на десктопе (какой GOP/параметры, буферизация).
- Спайк 3: новый kind конверта через существующий outbox без правок `social-delivery`.
- Написать `scripts/video-live-boundary-check.mjs` (правила зависимостей/запрещённых файлов,
  красный на демо-нарушении) и добавить в `npm run test:contract` Sfera (аддитивно).
- **Гейт L0:** существующие `npm run test:contract`, `cargo test` зелёные; boundary-check зелёный.
- **Итог L0 (26.12.2026):** спайки проведены, `scripts/video-live-boundary-check.mjs` написан
  (selftest 5/5: пустое дерево зелёное, нарушения ловятся) и подключён в `npm run test:contract`.
  Результаты спайков:
  - *кодек/MSE:* локально `webkit2gtk-4.1` 2.54.6, gstreamer-плагины `avdec_h264`, `h264parse`,
    `qtdemux`, `mp4mux`, `appsrc` на месте → путь fMP4 H.264/AAC в WebKitGTK возможен; окончательная
    проверка живого MSE — на этапе L4 (pre-check в окне Tauri), Android WebView — на устройстве/эмуляторе.
  - *ffmpeg:* 6 с `testsrc` 640×360@30 + AAC → fMP4 2 с: 3 сегмента 125–172 КБ (600 кбит/с),
    wall 0.26 с, CPU 0.76 с (libx264 ultrafast, GOP 60) — сегментатор на десктопе дешёвый.
  - *outbox:* `enqueue_envelope` хранит `wire` строкой, `seal_payload` принимает произвольный
    JSON-текст → новый kind эфира не требует правок логики `social-delivery`.

### L1 — `video-live`: чистые правила (3–5 дней) — **сделано 26.12.2026**

- Манифест/грант/подписи/`live_id`/канонизация; `LiveVisibility` + `evaluate` (уровни как у VOD,
  свои типы); HKDF эпох; контейнер `VAULTLIVE1` (encrypt/decrypt, отклонение чужого live/повтора/разрыва);
  автомат состояния; политика DVR/окна; валидация лестницы (только `src` и, опционально, `480p`).
- Тесты: ≥ 35 юнитов (подписи, домены, ротация, отзыв через `key_gen`, repeat/rollback/чужой
  live_id, границы `seq`/`epoch`, пароль/link/PQ-grant round-trip);
  мутационный набор `scripts/rust-mutations/sets/video-live.mjs` (≥ 25 мутаций) в `gate:rust-mutations`.
- **Гейт L1:** `cargo test -p video-live`, мутационный набор убит 100%, density-gate без дыр.
- **Итог L1 (26.12.2026):** крейт `sfera/crates/video-live` создан: `LivePolicy`/`evaluate`
  (8 уровней видимости + пароль/оплата/срок/блокировка), `LiveManifestV1` (подпись, `live_id`,
  валидация рендишенов/границ), `LiveGrantV1` (Public/PQ/Password/LinkHkdf, `key_gen`, отзыв
  ротацией), `derive_epoch_key`/`epoch_for_seq`, контейнер `VAULTLIVE1`
  (`seal_segment`/`open_segment`/`open_segment_at`, AAD live_id+epoch+seq, проверка монотонности),
  автомат `LiveSession`. Тесты: **36 passed** (`tests/live.rs`); набор `rust-video-live` —
  **36/36 мутаций поймано**; `video-boundary-check` и `video-live-boundary-check` зелёные;
  `npm run test:contract` зелёный; `cargo fmt -p video-live` применён только к новому крейту.

### L2 — Локальный эфир (loopback, без релея и UI) (4–6 дней) — **сделано 27.12.2026**

- `video-live-pipeline`: desktop ffmpeg-сегментатор (testsrc/реальный файл/камера) → fMP4 2 с →
  шифрование `video-live` → сегменты в каталог; локальный движок записи (для VOD-публикации);
  CLI/тест-харнесс `video-live-demo` (запуск 10 с, проверка N сегментов, декодирование всех).
- Тесты без ffmpeg — на фикстуре-сегменте (как в VOD E2E), с ffmpeg — при наличии.
- **Гейт L2:** тесты зелёные; `video-*` (VOD) тесты не изменились и зелёные.
- **Итог L2 (27.12.2026):** крейт `sfera/crates/video-live-pipeline` создан (зависит только от
  `video-live`, без VOD/комнат):
  - `ffmpeg.rs` — `LiveSource` (`TestPattern` / `File` / `Camera` v4l2), детерминированные
    аргументы fMP4-HLS (`-hls_segment_type fmp4`, `init.mp4`, `seg_%05d.m4s`, `live.m3u8`),
    выравнивание GOP по границе сегмента (`fps*segment_ms % 1000 == 0`), `force_key_frames`,
    чистка старых выходов, `run_segmenter`;
  - `playlist.rs` — строгий разбор `live.m3u8` (порядок строк = `seq`, `#EXT-X-MAP` + `#EXT-X-ENDLIST`
    обязательны, имя сегмента = `seg_<номер>.m4s`, без path traversal) и проверка raw-файлов на диске;
  - `sealing.rs` — шифрование `VAULTLIVE1` ключом эпохи `HKDF(root_key, live_id, epoch)`: init-блоб
    (epoch 0, флаг `INIT`) и медиасегменты (`flags 0`), `index.json` (0600); `open_init` проверяет
    заголовок init (`flags` не входит в AAD контейнера);
  - `recording.rs` — `LocalRecorder` (init + сегменты строго `0,1,2,…`, лимит 4 ГиБ, атомарный
    `rename`, `0600`, временный файл убирается в `Drop`) — playable fMP4 для будущей публикации в VOD;
  - `lib.rs` — `LoopbackLive`: манифест `video-live` → `live_id` → init-блоб → публикация сегментов
    через автомат `LiveSession` → `index.json`; каталоги `0700`, файлы `0600`.
  - Харнесс `video-live-demo` (10 с, testsrc 640×360@30 → 5 сегментов по 2 с): ~810 КБ шифроблобов,
    `recording.mp4` декодируется `ffmpeg` (длительность 10.04 с), круговая расшифровка всех
    сегментов и init совпадает с исходниками; JSON-сводка в stdout.
  - Тесты: **11 passed** (`tests/pipeline.rs`; 2 — только при наличии ffmpeg/ffprobe); набор
    `rust-video-live-pipeline` — **31/31 мутаций поймано**; `npm run test:contract` зелёный
    (video-live-boundary-check: 2 крейта video-live*, нарушений 0); все `video-*` (VOD) крейты и
    `video-live` — тесты зелёные, файлы VOD не изменены. `cargo fmt -p video-live-pipeline` применён
    только к новому крейту.

### L3 — Релей `/relay/live/*` и `video-live-net` (3–5 дней) — **сделано 27.12.2026**

- `vault-relay/src/video_live.rs`: тикеты `put`/`watch`, PUT/GET chunk (Range), `session`-листинг,
  лимиты 8 МиБ/сегмент, квоты, TTL-GC, опциональный `end`; свои env; отдельный каталог.
- `video-live-net`: клиент + conformance на in-process заглушке (тикеты, 409/403/404/410, Range,
  листинг, ретраи).
- Тесты релея: юниты + HTTP-интеграция; мутационный набор `rust-relay-video-live` (≥ 12 мутаций);
  существующие `video_chunks`/`room_sfu` тесты прогнать без изменений.
- Деплой: выкладка кода с выключенным `VAULT_RELAY_LIVE_CACHE`; включение — отдельным решением
  после приёмки L4.
- **Гейт L3:** `cargo test` vault-relay; `--check-patterns`; density-gate; `/health` и старые
  роуты не изменились.
- **Итог L3 (27.12.2026):**
  - **Релей, `vault-relay/src/video_live.rs`** (`LiveCache`, только транспорт; `video_chunks`
    используется как библиотека чистых функций без правок): тикет `put` привязан к
    `(live_id, blob_id, seq)`, одноразовый, TTL 120 с; `watch` привязан к `live_id`,
    многоразовый (листинг + Range-чтения), TTL 300 с; `PUT chunk` — SHA-256(тело)==blob_id,
    лимит 8 МиБ, квоты 2 ГиБ общая / 256 МиБ на live, идемпотентность по `(seq, blob)`, 409 на
    чужой blob в том же `seq`, атомарная запись `seg_<seq:010>.blob` (0600, каталоги 0700) +
    `session.json` (персист между рестартами, сироты вычищаются), `.tmp-*` убираются; GC по
    окну удержания (DVR, TTL 120 с, на каждом put/get/session + `gc()`), освобождает квоту и
    удаляет пустые эфиры. Ошибки: 400/403/404/409/410/413/416/507/503.
  - **`main.rs` (аддитивно):** `AppState.live_cache` из `VAULT_RELAY_LIVE_CACHE` (по умолчанию
    выключено → `/relay/live/*` отвечают 503), env `VAULT_RELAY_LIVE_CACHE_BYTES` (2 ГиБ),
    `VAULT_RELAY_LIVE_PER_LIVE_BYTES` (256 МиБ), `VAULT_RELAY_LIVE_MAX_SEGMENT_BYTES` (8 МиБ),
    `VAULT_RELAY_LIVE_TTL_SECS` (120 с); маршруты `POST /relay/live/ticket`,
    `GET/PUT /relay/live/chunk/:blob_id`, `GET /relay/live/session/:live_id`,
    `GET /relay/live/metrics` (алиас `/metrics`); в `/metrics` — аддитивные строки
    `live_sessions` и `live_bytes` (существующие строки не тронуты).
  - **Клиент, `sfera/crates/video-live-net`** (`LiveNet`): `ticket_put`, `ticket_watch`,
    `put_segment` (свежий `put`-тикет на каждую попытку — идемпотентность спасает от потери
    ответа), `session`, `get_segment`, `get_segment_range`; ретраи только на транспорт и 5xx
    (500/502/503/504) до `retries` (по умолчанию 2), 4xx окончательны; таймаут; сверка
    `live_id`/`action`/`blob_id`/`seq`/`Content-Range`; разбор 401/402→Unauthorized,
    403→Forbidden, 404→NotFound, 409→Conflict, 410→TicketExpired, 413→TooLarge,
    416→RangeNotSatisfiable, 503→Disabled, 507→QuotaExceeded.
  - **Проверки:** `cargo test -p vault-relay` — 175 lib + 8 + 138 тестов зелёные (в т.ч. 9
    юнитов `video_live` и 4 handler-теста `live_*`); `video_chunks`/`room_sfu` не изменены и
    зелёные; `cargo test -p video-live-net` — 7 conformance-тестов на in-process заглушке;
    мутационные наборы `rust-relay-video-live` 30/30 и `rust-video-live-net` 20/20
    (`--check-patterns`: 1618 мутаций в 131 наборе); `mutation-density-gate` 243/2658/0;
    `npm run test:contract` Sfera зелёный (`video-live*`: 3 крейта, нарушений 0).
  - **Деплой:** релиз релея собран на сервере и выложен с **выключенным**
    `VAULT_RELAY_LIVE_CACHE`; `vault-relay` active, `/health` ok, старые роуты и `/metrics`
    прежние (плюс нулевые `live_sessions`/`live_bytes`), `/relay/live/*` без токена → 401.
    Включение — отдельным решением после приёмки L4.

### L4 — FFI, UI эфира, приёмка MVP (6–9 дней)

- `social-ffi/src/video_live.rs`: команды + DTO + свой store (`video-live/`); выдача/приём грантов
  через существующий транспорт; лицензионный read-токен для релея (как у `storage-relay`).
- `bridge.js` (аддитивно), `video-live-section.js`, `VideoLiveSection.vue`, `video-live-player.js`,
  протокол `sfera-live://`; раздел «Эфир» в навигации; ссылка `sfera://live/<id>#secret`.
- Сценарии: запуск эфира (contacts/selected/unlisted-link/password), вход зрителя, поздний вход,
  DVR-перемотка в пределах окна, обрыв/возобновление, stop → запись; UI-смоук `tests/ui/video-live.mjs`
  (моки bridge, как в video.mjs); ручная приёмка desktop ×2 + Android ×1 (эмулятор) — вне продакшн-аккаунта.
- **Гейт L4:** `npm run test:contract` (включая новый смоук и boundary), `npm run build` Sfera;
  все VOD/комнатные тесты зелёные; приёмка записана в notes/канбан.
- **Итог L4 (27.12.2026):**
  - `sfera/crates/social-ffi/src/video_live.rs` — DTO + свой store `<keys_dir>/video-live/`
    (`lives.json`, `grants.json`, `inbox.json`, `blocked.json`; 0600/0700, атомарный rename):
    `start_at` (подпись манифеста, `live_id`, root_key только в Rust), `stop_at`, `state_at`,
    `manifest_at`, `grant_at` (public/link/password; `sfera://live/<id>#<secret>`),
    `join_at` (verify манифеста/гранта, `check_grant`, blocklist, `evaluate`, `unlock_grant_key`,
    inbox; init-base64 опционально), `list_at`, `block_at`, `watch_at` (тикет `watch` + `session`,
    read-токен из лицензии, `DEFAULT_RELAY_URL`), `serve_live_segment`/`serve_live_part`
    (`session` → `GET chunk` → `open_segment_at` → открытый fMP4; `init` из store).
    9 юнит-тестов (start/stop/state/manifest, public/link/password гранты, contacts/selected
    флаги, подмена/истёкший грант/блокировка, init/отсутствие эфира).
  - `social-ffi/src/lib.rs`: `mod video_live` + 9 команд `social_video_live_{start,stop,state,
    manifest,grant,join,list,block,watch}` в `handles()` и `generate_handler`.
  - `src-tauri/src/lib.rs`: схема `sfera-live` (`/live/<live_id>/<seq|init>`) → `serve_live_part`.
  - UI: `video-live-player.js` (MSE: init один раз, `pump`/`missingSequences` с лимитом
    `maxBufferSegments`, `seek` в пределах буфера), `video-live-section.js` (контроллер),
    `VideoLiveSection.vue`, `LiveView.vue`, вкладка `live` (`nav_live`, 8 вкладок, Ctrl+1…8),
    9 команд в `bridge.js` и 9 методов `app.js`, локали ru/en/zh (53 ключа `video_live_*`).
  - Смоук `tests/ui/video-live.mjs` (контроллер + MSE-плеер на fakes + сверка команд в Rust)
    в `npm run test:contract`; `cargo check -p social-ffi --lib --tests` и
    `src-tauri` check — ok; `npm run build` Sfera — 79 модулей.
  - **Пробелы MVP закрыты и приняты (27.12.2026):**
    - **init через релей:** `LIVE_INIT_SEQ = u64::MAX` (`vault-relay/src/video_live.rs`), `init.blob`,
      поле `init` в `SessionView` (не в `segments`/`latest_seq`, DVR не вытесняет); `video-live-net`
      получил `LIVE_INIT_SEQ`, `SessionInfo.init`, `put_init`; FFI `serve_live_part("init")` берёт init
      из store или из релея (`serve_live_init` → `open_init`). Тесты: релей 10/10, net 8/8 (включая init).
    - **PQ/Entitlement-гранты:** `grant_addressed_at` (Fingerprint/Entitlement через `wrap_key_pq`
      с ключами получателя из `LinkedContact`), `grant_audience_at` (Contacts/Selected/Subscribers
      по политике, отчёт issued/skipped), `join_with_keys` (развёртка PQ приватными ключами
      `EncryptionIdentity`, `has_entitlement` для Entitlement, подписки из `load_paid_book`).
      Команды `social_video_live_grant_addressed`, `social_video_live_grant_audience`.
    - **Фоновый публикатор:** `start_publish_at`/`publish_worker` — `run_segmenter` (test/file/camera)
      → `seal_init_at`/`seal_media_at` → `put_init` + `put_segment` с пейсингом реального времени →
      `LocalRecorder` (`recording.mp4`) + `index.json`, `stop_at` прерывает по флагу; команда
      `social_video_live_publish`; `VideoLiveStateDto.publishing`/`publish_error`.
    - **UI:** реальный `playLive` (MSE, опрос `watch` и догрузка `pump`), кнопки вещания, гранты
      аудитории/адресату, подстановка манифеста+гранта в поля подключения; стили форм
      (зазоры, `focus-visible` с `outline-offset`).
    - **Приёмка:** E2E на локальном релее (start → publish testsrc 8 с → link-грант → join →
      init 1356 Б + 3 сегмента 452 928 Б → `stream.mp4` и `recording.mp4` декодируются ffmpeg;
      password-эфир: неверный пароль отказ, верный вход) — `E2E_OK`, метрики `live_sessions 1 /
      live_bytes 632120`; Android-эмулятор 0.2.1 (CDP): 8 вкладок, вкладка Live, через UI выполнены
      start/grant/stop, 0 крэшей и 0 JS-исключений; desktop ×2 (два тестовых HOME): оба экземпляра
      открывают 8 вкладок, «Эфир» → «Эфиры / Запустить эфир» (AT-SPI). Остаток: ввод текста в
      поле на десктопе через AT-SPI не автоматизируется (у WebKit entry без EditableText) —
      ручная проба на десктопе.
    - **Прод:** обновлённый `vault-relay` выложен по runbook 6а 27.12.2026 (PID 2500670, active);
      в `~/vault-relay/env` добавлены `VAULT_RELAY_LIVE_CACHE=/home/maksim/vault-relay/live`,
      `VAULT_RELAY_LIVE_CACHE_BYTES=2147483648`; `/health` ok, `/metrics` `live_sessions 0 /
      live_bytes 0`, `session` с плохим тикетом → 403 (кеш включён), `ticket` без токена → 401,
      state загружен без потерь (fcm=19, ringtone=21, fp=9/8).

### L5 — Запись → VOD, DVR-политика, подписки/оплата, модерация (4–6 дней)

- Кнопка «Опубликовать запись»: берёт локальную запись эфира и вызывает существующий VOD-путь
  (без правок VOD-крейтов; при необходимости — новая команда-обёртка в `video_live.rs`).
- DVR: серверное окно + клиентский буфер; лимит бесплатного окна/квоты; Pro-лимиты релея.
- Платный/подписной доступ: `Subscribers` (каналы) и `Entitlement` через существующий оффер/заказ/
  квитанцию (без правок платёжного кода; если нужна новая команда — своя, `live_*`).
- Локальная модерация: blocklist эфиров, жалоба `LiveReportV1` шифрованным конвертом владельцу.
- **Гейт L5:** тесты новых правил + существующие тесты оплаты/заказов зелёные.

**Сделано (27.12.2026):**
- **Запись → VOD:** `video_live::vod_recording_at` (владелец, эфир завершён, запись включена,
  `recording.mp4` не пуст) + команда `social_video_live_publish_to_vod` — вызывает существующий
  `video::publish_at` (VOD-крейты не менялись; по умолчанию видимость `Unlisted`, заголовок
  «… (запись эфира)»); `VideoLiveStateDto.has_recording` + кнопка «Опубликовать запись в VOD»
  в списке своих эфиров.
- **DVR/квоты по тарифу:** `video-live`: `FREE_DVR_SECONDS=120`, `MAX_DVR_SECONDS=3600`,
  `FREE_RELAY_QUOTA_BYTES=256 МиБ`, `PRO_RELAY_QUOTA_BYTES=2 ГиБ`, `dvr_limit_seconds`,
  `clamp_dvr_seconds`, `relay_quota_bytes`; `start_with_plan_at` (в команде `social_video_live_start`
  Pro определяется `license_active(now)`) урезает DVR бесплатного до 120 с, `dvr_seconds > MAX` —
  ошибка; в `VideoLiveStartDto` добавлено `relay_quota_bytes`. Квоты релея — существующие
  `per_live_quota_bytes` (256 МиБ) / `quota_bytes` (2 ГиБ) из env.
- **Подписки/оплата:** путь L4 (`Subscribers` через `grant_audience_at` по `load_paid_book`,
  `Entitlement`/`has_entitlement` в `join_with_keys`, платёжные крейты не менялись) подтверждён
  тестами `video_live::` (15/15).
- **Модерация:** `video-live::LiveReportV1` (свой домен `vault-video-live-report:v1\0`,
  `sign_report`/`verify_report`), `report_at` (только принятый в inbox чужой эфир),
  `import_report_at`/`reports_at`/`moderate_report_at("dismiss")` со своим файлом
  `video-live/complaints.json`; команда `social_video_live_report` при связанном контакте-владельце
  отправляет жалобу шифрованным конвертом (как VOD), иначе возвращает подписанный JSON;
  blocklist эфиров/владельцев — из L4. UI раздела «Эфир»: кнопка «Пожаловаться» у принятого
  эфира (причина/подробности → подписанный JSON), у владельца — очередь «Жалобы на мои эфиры»
  (N), вставка JSON и «Отклонить»; в bridge/app — `videoLiveReport*`. Проверено в эмуляторе на
  APK 0.2.1: раздел отрисован (`display:flex; gap:8px`), 0 крэшей.
- **Гейт L5:** `cargo test -p video-live` — 38/38, `cargo test -p social-ffi --lib` — 98/98
  (в т.ч. `video_live::` 15/15, VOD `video::` без изменений), `video-policy`/`video-moderation`/
  `video-sku` — зелёные, `npm run test:contract` и `npm run build` зелёные, мутационный набор
  `rust-video-live` — 46/46.
- **E2E записи → VOD (27.12.2026, локальный релей):** `examples/video_live_e2e.rs` после эфира 8 с
  публикует `recording.mp4` через `vod_recording_at` + `video::publish_at`: в `video/videos.json`
  запись «Приёмка эфира (запись эфира)» `duration_ms=8021`, рендишены `240p/360p/360p-mp4`,
  `list_owner_at` — 1, `play_at` — `video/mp4`, `E2E_OK`.

### L6 — P2P и реплики сегментов (опционально, 5–8 дней)

- Зрители кешируют просмотренные зашифрованные сегменты и отдают их другим (WebRTC data channel /
  локальный кеш-мост), проверка SHA-256, без ключей и прав; реплика-хранитель по `ReplicaPermission`
  VOD-уровня не требуется — свой `LiveReplicaPermissionV1` (домен свой) или хранитель = обычный
  зритель. Цель — снизить исходящий трафик ведущего. Приватные эфиры: сид получает только шифротекст,
  доступ проверяет ключ; запрет раздачи сегментов вне контекста гранта.
- **Гейт L6:** тесты мок-пира, хеш-проверка, старые тесты не задеты.

**Сделано (27.12.2026 — ядро и локальный кеш; сетевой P2P-транспорт — следующий шаг):**
- **Правила (`video-live`):** `LiveReplicaPermissionV1` (свой домен `vault-video-live-replica:v1\0`,
  `sign_replica_permission`/`verify_replica_permission`/`check_replica_permission`: эфир, пир,
  срок, `max_bytes` до 2 ГиБ), `replica_blob_ok` (не пуст, ≤ 8 МиБ, SHA-256(bytes) == `blob_id`).
  Документ не даёт ключей и прав на расшифровку.
- **Кеш шифротекста (FFI):** `video-live/replica/<live_id>/blobs/<blob_id>` + `index.json` (0600,
  атомарная запись), только в контексте гранта (свой эфир или вход в inbox); SHA-256 проверяется
  при каждой записи и чтении, битый файл удаляется. `serve_live_segment`/`serve_live_init` сначала
  читают кеш, иначе релей → кеш; `replica_put_at`/`replica_get_at` (base64 шифротекста) и команды
  `social_video_live_replica_put/get` (bridge/app).
- **Тест мок-пира:** A кладёт шифротекст → B принимает его от A и отдаёт расшифрованные сегмент
  и init из кеша с заведомо мёртвым адресом релея; подмена файла и чужой `blob_id` отклоняются,
  вне контекста гранта реплика запрещена.
- **Транспорт L6 — локальный кеш-мост (27.12.2026):** `video-live-net`: HTTP-мост
  (`start_bridge_server`, `BridgeServer::stop`) на `bind` с общим секретом `x-vault-live-bridge`
  (16..=128 символов) и `GET /live-replica/<live_id>/<blob_id>`; отдаёт только блобы с верным
  SHA-256 и ≤ 8 МиБ (`check_replica_bytes`, `replica_blob_id`, `valid_bridge_id/token`).
  Клиент: `PeerEndpoint`, `fetch_from_bridge`, `fetch_from_peers` (пиры по порядку, мёртвый
  пропускается, SHA-256 проверяется на клиенте — злой пир отклоняется). FFI: `bridge_start_at`/
  `bridge_stop_at`/`bridge_status_at` (слушает `127.0.0.1:0` по умолчанию, отдаёт только кеш своего
  store в контексте гранта), пиры в `video-live/peers.json` (секрет остаётся в Rust, DTO — только
  url, лимит 8), `serve_live_segment`/`serve_live_init` после кеша спрашивают пиров, затем релей;
  команды `social_video_live_bridge_start/stop/status`, `social_video_live_peer_add/list/remove`;
  UI «Раздача сегментов (мост)»: bind/секрет, старт/стоп, URL моста, добавление/удаление пиров.
- **Гейт L6:** `cargo test -p video-live` 40/40, `cargo test -p video-live-net` 11/11,
  `cargo test -p social-ffi --lib` 101/101 (в т.ч. `video_live::` 18/18), мутационные наборы
  `rust-video-live` — 60/60 и `rust-video-live-net` — 31/31, `npm run test:contract`/`npm run build`
  зелёные; APK 0.2.1 пересобран, эмулятор: секция моста отрисована (`display:flex; gap:8px`),
  0 крэшей; старые тесты не задеты. WebRTC data channel (NAT-to-NAT) остаётся опциональным
  расширением поверх этого же протокола.

### L7 — Интерактивные видео-комнаты (опционально, 8–12 дней)

- Отдельная фича, не эфир: малые комнаты ≤ 4 (mesh, бесплатно) и SFU (платно) с видео-дорожкой;
  собственный крейт `room-video` (контейнер кадров, AAD-домен `sfera-room-video:v1\0`, ключ комнаты
  из `RoomKeyV1` как библиотечного контракта), отдельный WS-маршрут `/relay/video-room-ws` или
  аддитивный kind в существующем — только после регрессии звонков и голосовых комнат.
- **Гейт L7:** тесты голосовых комнат/звонков (Vault M3, `room_audio`) без изменений зелёные.

**Сделано (27.12.2026 — ядро крейта; транспорт/WS и UI — следующие шаги):**
- **Крейт `room-video`:** контейнер кадра `SFVIDEO1` (magic ‖ ver ‖ flags ‖ seq ‖ ts_ms ‖
  sender_len ‖ sender ‖ ChaCha20-Poly1305), nonce = `sha256(sender)[..4] ‖ seq`, AAD =
  `sfera-room-video:v1\0` ‖ `room_id` ‖ 0 ‖ заголовок; `seal_video_frame`/`open_video_frame`
  (`OpenedVideoFrame {seq, ts_ms, keyframe, sender, payload}`), лимит 256 КиБ, флаг ключевого
  кадра; подмена заголовка/обрезка/чужая комната/ключ отклоняются.
- **Ключ комнаты:** `key_from_room_key(&RoomKeyV1, room_id, now_ms)` — та же комната, не истёк,
  32 ненулевых байта hex; **лимиты:** `room_video_mode`/`check_room_video_plan` — бесплатно `mesh`
  ≤ 4 участников, Pro `sfu` ≤ 32; `SeqWindow` (окно 256) — защита от повторов и старых кадров.
- **Транспорт L7 (`vault-relay`):** отдельный WS-маршрут `/relay/video-room-ws` и отдельный
  хаб `VIDEO_ROOM_HUB` (голосовые `/relay/room-ws` и `ROOM_HUB` не тронуты); вход по read-токену,
  кадры непрозрачны и рассылаются остальным участникам через `SfuRooms`. Потолок — в
  `room_sfu::video_room_cap(paid_plan, request_paid, cap)`: бесплатно mesh ≤ 4 (запрос больше →
  400), платный SFU ≤ 32 только с тарифом `Pro`/`Business` (иначе 402), `cap=0` → 4/32, SFU
  урезается до 32.
- **Гейт L7 (ядро и транспорт):** `cargo test -p room-video` — 4/4, `cargo test -p vault-relay
  --lib room_sfu` — 4/4, мутационные наборы `rust-room-video` — 18/18 и `rust-room-sfu` — 10/10,
  `cargo check --bin vault-relay` ок; существующие `room_audio` и тесты звонков не менялись.
- **FFI/JS комнаты (27.12.2026):** `social-ffi/src/room_video.rs` — команды
  `social_room_video_seal` (base64 payload → `SFVIDEO1`), `social_room_video_open`
  (расшифровка/проверка → payload base64) и `social_room_video_plan` (режим/лимит по тарифу,
  `{mode, allowed, error}`); ключ комнаты в DTO не возвращается. В bridge: `roomVideoSeal/Open/Plan`,
  в `social.js`: `roomVideoSeal/Open/Plan` (только вызовы Rust); `rooms.mjs` проверяет команды в
  Rust и передачу полей (`room-video: ok`). Тесты `social-ffi --lib` — 105/105 (`room_video::`
  3/3). Прод-релей обновлён 27.12.2026 (PID 2857788): `/relay/video-room-ws` и `/relay/room-ws`
  с WS-заголовками без токена → 401 `token required`, `/health` ok, state загружен (fcm=19,
  ringtone=21, fp=9/8), `live_sessions 0 / live_bytes 0`.
- **UI видеокомнаты (27.12.2026):** адаптер `sfera/src/ui/room_video.js` (`createRoomVideo`:
  WS `/relay/video-room-ws`, камера → canvas JPEG → `api.roomVideoSeal` → WS; приём → `open` →
  событие кадра; закрытие гасит трек без утечек); контроллер `rooms-section.js` (`joinVideoRoomNow`/
  `leaveVideoRoom`/`drawRemoteFrame`) и секция в `RoomsSection.vue` — кнопки «Войти в
  видеокомнату»/«Выйти из видео», локальное `<video muted playsinline autoplay>` и дальний
  `<canvas>`; локали ru/en/zh (+5 ключей, паритет 711), стили `.room-video-local/remote`; смоук
  `tests/ui/room-video.mjs` (`room-video: ok`, включён в `test:contract`). APK **0.2.2**
  (versionCode 2002, `CN=Sfera`) собран и проверен на эмуляторе `sfera-test`: 8 вкладок, 0
  крэшей; CDP-проба Профиля: секция `rooms-section`, заголовок видеокомнаты, кнопка «Join video
  room», `<video>` и `<canvas>` 355×200, `muted/playsInline/autoplay=true`; копия в
  `~/vault-releases/sfera-0.2.2/` + `SHA256SUMS.txt`.
- **Живой E2E L7 (27.12.2026, локальный релей 127.0.0.1:18091, ключ/токены из scratch, в
  вывод не печатались):** три клиента в `/relay/video-room-ws` (mesh, `cap=4`): кадр A дошёл до B
  и C, A без эха; кадр B дошёл до A, B без эха; HTTP-статусы до апгрейда: `cap=4` → 101,
  `cap=5` → 400, `paid=1` с бесплатным read-токеном → 402, без токена → 401; с платным
  Pro-токеном SFU `cap=8`/`cap=33` → 101 (потолок 32 урезает сервер). Два тестовых
  desktop-аккаунта запущены в фоне (`icemaksim-home` pid 2688522, `kmakan-home` pid 2688523,
  `acceptance-two-homes.sh`, лог `/tmp/sfera-*.log`): AT-SPI у обоих 8 вкладок, в «Профиле»
  видны «Видеокомната (L7)» и кнопка «Войти в видеокомнату», крэшей/ошибок в логах нет.
- **L7 без живого тестирования (27.12.2026):**
  - **Отдельный ключ видео-дорожки:** `room-video` выводит ключ шифрования видео как
    `SHA-256("sfera-room-video-key:v1\0" ‖ ключ комнаты ‖ room_id)`; аудио использует ключ
    комнаты напрямую; стабильный байтовый вектор кадра фиксирует вывод/nonce/AAD (тест
    `video_frame_stable_vector`), мутации `rust-room-video` — **20/20**, `--check-patterns` —
    1678 в 132 наборах.
  - **WebCodecs VP8 (порт подхода видеозвонка Vault) + JPEG fallback:** `room_video.js`:
    `getUserMedia(video)` → `VideoFrame` → `VideoEncoder('vp8')` → чанк → `seal` → WS; приём →
    `open` → `VideoDecoder('vp8')` → `VideoFrame` → canvas; ключевой кадр раз в 2 с (поздний
    участник восстанавливается без сигналов), delta до key пропускается, ошибка декодера
    сбрасывает его до следующего key; движки без WebCodecs — JPEG через canvas. Первый байт
    payload — кодек (`0` JPEG, `1` VP8), контейнер кадра непрозрачен для крипто-ядра.
  - **Несколько аккаунтов в реальном времени:** адаптер держит отдельный декодер и холст на
    каждого отправителя (`attachCanvas/detachCanvas/dropPeer`), UI — сетка плиток
    `.room-video-grid` (локальное превью + плитка на пира с подписью и кодеком), чистка
    отключившихся через 15 с; при входе в видеокомнату параллельно подключается голос
    (`createRoomAudio`, `/relay/room-ws`), недоступность микрофона не отменяет видео.
  - **Гейты:** `tests/ui/room-video.mjs` (JPEG-ветка) и `tests/ui/room-video-vp8.mjs` (VP8:
    keyframe, приём, мульти-отправители, пропуск delta, ошибка декодера, JPEG у другого
    отправителя, закрытие) в `test:contract`; `npm run test:contract` + `npm run build` —
    зелёные; `cargo test -p room-video` — 5/5, `social-ffi --lib room_video::` — 3/3.
- Остаток L7: только живая приёмка — камера/звук между двумя реальными устройствами и
  SFU-комната с платным токеном.

## 8. Тесты, гейты и мутации

| Уровень | Команды/файлы | Что доказывает |
|---|---|---|
| Чистые правила | `cargo test -p video-live`; набор `video-live` | формат/ключи/права/автомат, мутации убиты |
| Сеть релея | `cargo test -p video-live-net` (conformance, mock); `cargo test` в `vault-relay`; набор `rust-relay-video-live` | тикеты, Range, лимиты, чужой доступ, GC |
| FFI/оркестрация | `cargo test -p social-ffi video_live::` | расшифровка/права/повторы/запись через mock relay |
| Контракт Sfera | `cd sfera && npm run test:contract` (включая `video-live-boundary-check.mjs`, `tests/ui/video-live.mjs`) | JS не содержит логики, мост полон, границы соблюдены |
| Сборка | `cd sfera && npm run build` | фронт собирается с новыми модулями |
| Регрессии VOD | `cargo test -p video-*`, `npm run test:contract` (video-смоуки), мутационные наборы `rust-video-*` | правка эфира не сломала VOD |
| Регрессии звонков/комнат | существующие наборы `room_sfu`, Vault `calls`/`call-*` (если затронуты) | голос и звонки не изменились |
| Density | `node scripts/mutation-density-gate.mjs` | нет непокрытых модулей под ратчетом |
| Живая приёмка | desktop ×2 (ведущий/зритель) + Android-эмулятор | задержка, качество, обрыв/возобновление |

**Правило изоляции в ревью:** PR эфира не должен менять файлы из запрещённого списка §5.4;
если без этого невозможно — выносится отдельным PR с явным объяснением и полным регрессионным
прогоном (VOD + комнаты + звонки).

## 9. Риски и открытые вопросы

| Риск | Митигация |
|---|---|
| MSE/кодеки в WebView (особенно WebKitGTK) | спайк L0 до L4; базовый профиль H.264/AAC; запасной вариант — VP8/VP9 WebM или нативный декодер в Rust; для Android — тот же WebView Chrome |
| Исходящий канал телефона, нагрев, фон | MVP — desktop-ведущий; телефон — после спайка MediaCodec/foreground service; 480p ≤ 800 кбит/с; предупреждение в UI |
| Задержка vs масштаб | сегментный путь 2–6 с; < 1 с — только SFU (L7), это другая фича |
| Злоупотребление релеем (диск/трафик) | квоты на токен/live, лимит сегмента 8 МиБ, TTL-GC, rate limit листинга, env-выключатель |
| Утечка метаданных | сервер видит только live_id/seq/размеры/время; в манифесте нет ПДн; в документации честно |
| Отзыв доступа | честная граница: уже выданный ключ не отзывается; ротация `key_gen` для новых сегментов |
| Запись/батарея/диск | запись только локально, опция выключена по умолчанию; для VOD — существующий транскод |
| Правки VOD/комнат «по пути» | запрещённый список + boundary-check + полный регрессионный прогон |

**Открытые вопросы (решения по умолчанию, можно менять до L4):**
1. Целевой WebView/кодек для десктопа (спайк L0).
2. Бесплатный DVR-хвост (по умолчанию 120 с; Pro — больше) и квота релея на эфир (2 ГиБ общий кеш).
3. Кто может вести эфир: все с read-токеном (по умолчанию) или только Pro (лимит квоты).
4. Платный доступ к эфиру — после L5, по существующей схеме (без подписок с привязкой карты).
5. «Эфир с гостями» — не делать в MVP (гости — через звонки/комнаты, L7).

## 10. Первый рабочий срез (сразу после утверждения)

L0 (спайки + boundary-check + карточки) и L1 (`video-live` + тесты + мутации) — их можно делать
параллельно с текущими блокерами RuStore: они не требуют модерации, продакшн-аккаунтов и
сторонних сервисов. L0–L5, закрытие пробелов MVP (init через релей, PQ/Entitlement-гранты,
фоновый публикатор, MSE-плеер), запись → VOD, DVR/квоты по тарифу и жалобы сделаны
26–27.12.2026; кеш эфиров включён на прод-релее 27.12.2026. Остаток — ручная desktop-проба
ввода; L6 (кеш/реплики шифротекста + локальный HTTP кеш-мост с секретом и проверкой SHA-256,
UI раздачи и пиров) сделан 27.12.2026; L7 (room-video, `/relay/video-room-ws` на проде,
FFI/JS, WebCodecs VP8 + JPEG fallback, мультиплитки, отдельный видео-ключ) — код и тесты
завершены 27.12.2026; осталась живая приёмка на устройствах.
