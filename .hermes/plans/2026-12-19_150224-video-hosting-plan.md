# Распределённый видеохостинг Vault/Sfera + привлечение клиентов — Implementation Plan

> **For Hermes:** Use subagent-driven-development skill to implement this plan task-by-task.

**Goal:** добавить в Sfera профессиональный распределённый видеохостинг с E2E-шифрованием и гранулярными правами доступа, которые владелец видео выдаёт сам (публично, по контактам/сферам, избранным, по паролю, по платной подписке/оплате, по ссылке/embed-домену, с ограничениями на скачивание/срок), и одновременно построить измеримый план привлечения первых платящих клиентов Vault/Sfera/Video.

**Architecture:** контент не живёт на нашем сервере. Видео шифруется на устройстве владельца чанками `VAULTBLOB1` (уже есть `social-media`), транскодируется и упаковывается в подписанный `VaultVideoManifestV1`; каждый рендишен и сегмент — независимый шифроблок с Range-доступом. Доступ — это не «запись в таблице прав на сервере», а **ключ + подписанный грант**: ключ видео заворачивается в PQ-hybrid конверт Vault/Sfera только тем, кому владелец выдал грант; отзыв действует на будущие гранты/новые эпохи, уже скачанное честно не отзывается. Сервер (релей) — только транспорт/сигналинг/платёжный claim и, опционально, SFU для живых комнат; хранение — устройство владельца, его облако (WebDAV/S3/Яндекс) или платный Sfera Storage.

**Tech Stack:** Rust (`social-media`, `social-audience`, `social-delivery`, `social-rights`, `social-paid`, `social-orders`, `sfera-billing`, `storage-*`, `social-ffi`, `vault-relay`), Tauri 2 + Vue 3 + тонкий JS-адаптер, FFmpeg/libav (локальный транскод), WebMedia/MSE-плеер, существующий `sfera-media://` Range-протокол, ЮKassa через релей для платного доступа.

---

## 0. Решение в одном абзаце

Не делаем «ещё один YouTube» и не строим серверное хранилище видео. Делаем **приватный/платный видеоархив и каналы для своих**: «видео лежит у вас или в вашем облаке, смотреть могут только те, кому вы выдали доступ; сервер не видит ни байта видео». Это прямо продолжает позиционирование Sfera («лента для своих») и уже существующую криптографию Sfera (блочный формат, ключи аудиторий с эпохами, PQ-доставка ключей, роли/права). Фиче-паритет с YouTube/Vimeo делаем в первую очередь по **правам и плееру**, а не по рекомендациям и рекламе; массовый публичный видеохостинг — отдельный поздний этап и отдельная экономика модерации.

---

## 1. Исследование аналогов (первичные источники, 19.12.2026)

### 1.1 Сравнительная таблица

| Проект | Тип | Где хранится/как доставляется | Модель прав | Что берём |
|---|---|---|---|---|
| **PeerTube** | федеративный открытый видеохостинг (TypeScript/Express + Angular) | origin-инстанс отдаёт HTTP/HLS; WebTorrent tracker + P2P-сегменты среди зрителей; инстансы-зеркала (redundancy) кешируют чужие видео; ActivityPub-федерация | `VideoPrivacy`: PUBLIC / UNLISTED / PRIVATE / INTERNAL / PASSWORD_PROTECTED; отдельная таблица паролей (несколько паролей на видео, замена инвалидирует старые); `embedPrivacyPolicy`: ALL_ALLOWED / ALLOWLIST (домены) / REMOTE_RESTRICTIONS / DISABLED; `downloadEnabled`, `commentsPolicy`, `nsfw`, канал, лицензия; приватные файлы/ACL в object storage | Разделение «видимость» и «право на действие»; отдельные пароли; allowlist доменов для embed; HLS-профили и P2P-раздача; зеркала-реплики как отдельный слой |
| **MediaCMS** | открытая медиа-CMS (Django + React) | сервер + ffmpeg + HLS; Celery-очередь транскодирования | public / private / unlisted; `MediaPermission` (Viewer/Editor/Owner) на пользователя; RBAC-группы по категориям (Member/Contributor/Manager); порядок проверки: public → owner → direct → RBAC; рекомендуют private по умолчанию | Явный порядок разрешения конфликтов; разграничение閲覧/редактирование/владение; дефолт «private»; приоритеты транскодирования |
| **LBRY SDK / Odysee** | P2P-протокол публикации контента (Python) | блокчейн — глобальный namespace/метаданные/идентичности/права; blob exchange между peer'ами; Kademlia DHT для поиска сидов; возможна оплата за блобы; reflector | claim-типы STREAM / CHANNEL / COLLECTION / REPOST; подписанные claim'ы; fee/purchase-схемы; права/доступ в метаданных claim'а; де-факто публичный контент | Контент-адресуемые блобы, DHT/peer discovery как поздний слой; подпись метаданных владельцем; разделение «метаданные/права» и «данные» |
| **Owncast** | self-hosted live-стриминг (Go) | RTMP-вход → HLS-выход; встроенный чат/модерация | по сути один владелец трансляции; доступ к инстансу на уровне сети/прокси | Простой live-путь через RTMP/SFU; не брать за основу VOD и прав |
| **YouTube** | массовый популярный | центральный сервер/CDN | Public / Unlisted (ссылка; не в поиске/канале, пока не добавят в публичный плейлист) / Private (только вы и выбранные люди; комментарии недоступны); Members-only контент через платные членства с перками/уровнями | Понятные пользователю три состояния + «выбранные люди» + платные членства; но не копировать централизацию и обязательность аккаунта |
| **Vimeo** | профессиональный популярный | центральный сервер/CDN | granular access для команд/людей; real-time revoke across devices; пароль на видео; domain-level embed restrictions; unlisted-ссылки с privacy hash; private team workspaces; SSO (SAML/SCIM/Okta/Azure) на Enterprise; private review pages | UX-матрица прав для команд; отдельная «ссылка с хешем»; доменные ограничения embed; отзыв доступа как явное действие с объяснением последствий |
| **Mux** | коммерческий video API | облако Mux + CDN | signed playback policy: signed playback ID + JWT-токен, signing keys, expiration, playback restrictions (Referer/User-Agent), DRM; сценарии membership/paid live | Токен/подпись как capability; expiration и ограничения по контексту; ключи можно отзывать; DRM — отдельный флаг для публичного контента, не смешивать с E2E |
| **Cloudflare Stream** | коммерческий video API | облако Cloudflare + CDN | signed URLs/tokens; restricted playback (logged-in members, limited time, geo); accessRules; allowed origins; hotlinking protection; revocable signing keys; downloadable flag | `allowedOrigins` и срок как отдельные ограничения; ключи подписи с отзывом; «скачивание» — отдельное право |
| **Bunny Stream** | коммерческий video CDN | Bunny CDN | два слоя токенов: embed view token (iframe/плеер) и CDN token (прямые URL в своём плеере); control over who/where/how long | Двухуровневая защита: плеер/embed отдельно от CDN-URL; даже при своём плеере нужен отдельный токен |

### 1.2 Что именно видно в коде продвинутых проектов

**PeerTube** (github.com/Chocobozzz/PeerTube, ветка `develop`):
- `packages/models/src/videos/video-privacy.enum.ts`: ровно пять режимов — `PUBLIC=1, UNLISTED=2, PRIVATE=3, INTERNAL=4, PASSWORD_PROTECTED=5`.
- `server/core/models/video/video-password.ts`: отдельная таблица `videoPassword` с уникальностью `(videoId, password)`, **несколько паролей на видео**; `replacePasswords` возвращает признак, что старый пароль перестал действовать. Пароль — не поле видео, а отдельная сущность с ротацией.
- `packages/models/src/videos/embed-privacy/video-embed-privacy-policy.enum.ts`: `ALL_ALLOWED / ALLOWLIST / REMOTE_RESTRICTIONS / DISABLED`; модель `VideoEmbedPrivacy` хранит `policy` и список `domains`.
- `server/core/lib/video-privacy.ts`: приватные режимы (`PRIVATE`, `INTERNAL`, `PASSWORD_PROTECTED`) держат файлы в приватном каталоге; при смене приватности файлы **перемещаются** между private/public или меняются ACL в object storage; HLS-файлы обновляются отдельно. Это серверная ACL-модель — важный урок: если сервер хранит контент, смена прав требует физического перемещения/ACL и всё равно доверяет серверу.
- `server/core/models/video/video.ts`: у видео есть `privacy`, `password`, `commentsPolicy`, `downloadEnabled`, `embedPrivacyPolicy`, `waitTranscoding`, `support`, `licence`, `category`, `tags`, `nsfw`, `isLive`, `channelId`, `originallyPublishedAt` — то есть права/политики являются полями доменной модели, а не UI-состоянием.
- Архитектура (docs.joinpeertube.org/contribute/architecture): TypeScript/Express + PostgreSQL + Redis/BullMQ + WebTorrent tracker; origin-инстанс отдаёт HLS/HTTP, а трекер позволяет брать сегменты у других зрителей; федерация через ActivityPub; redundancy между инстансами (CacheFile) — отдельный слой доступности.

**MediaCMS** (github.com/mediacms-io/mediacms):
- `docs/media_permissions.md`: три базовых состояния (public/private/unlisted), прямые `MediaPermission` (Viewer/Editor/Owner) и RBAC по категориям/группам (Member/Contributor/Manager). Порядок: public → owner → direct → RBAC → deny. Рекомендация «default to private».
- `files/permissions.py` — тонкий DRF-permission, а основная логика в методах модели пользователя/queryset; транскодирование — celery-очередь с приоритетами и несколькими профилями (144p…1080p, h264/h265/vp9), HLS-адаптивность.

**LBRY SDK** (github.com/lbryio/lbry-sdk):
- README: блокчейн — глобальный namespace и база метаданных/идентичностей/прав/правил доступа; сеть данных — peer'ы-сидеры и DHT для поиска; blob exchange передаёт **зашифрованные блобы** и умеет договариваться об оплате.
- `lbry/blob_exchange/server.py`: запрос availability/price/download по blob hash; `lbry/schema/claim.py`: типы claim STREAM/CHANNEL/COLLECTION/REPOST, поля Source/Playable/Fee/Image/Video/Audio/Language/Location. Урок: адресуемость по хешу и подписанные метаданные — основа P2P; но глобальный блокчейн-реестр для приватных семейных видео избыточен и противоречит «нет публичного каталога по умолчанию».

**Mux / Cloudflare Stream / Bunny Stream**:
- Mux: signed playback ID + JWT, signing keys, expiration, Playback Restriction через Referer/User-Agent; DRM отдельным продуктом. Токен — capability, который проверяется на границе плеера/CDN.
- Cloudflare Stream: «requires signed URL» — без signed URL/token видео недоступно даже по video id; ограничения: logged-in members, limited time, geo; `allowedOrigins`; hotlinking protection; revocable signing keys; отдельное право `downloadable`.
- Bunny Stream: два независимых слоя — embed view token (защита iframe/плеера) и CDN token (защита прямых URL), то есть нельзя строить безопасность только на скрытии ссылки.

### 1.3 Выводы для Vault/Sfera

1. **Брать:** разделение «видимость» × «возможности» × «ограничения»; отдельные пароли и их ротацию; allowlist embed-доменов; «скачать» как отдельное право; пароль/ссылка/подписка как разные способы выдать доступ; явный порядок разрешения; дефолт private; отдельный слой реплик/зеркал; P2P только как транспорт сегментов, не как способ контроля доступа.
2. **Не брать:** серверную ACL как единственный барьер (у нас сервер не должен видеть контент и не может быть точкой отказа прав); централизованный каталог по умолчанию; DRM как обязательное условие (он ломает E2E и не защищает от записи экрана); блокчейн-реестр для приватных видео.
3. **Наш дифференциатор:** даже сервер/релей/чужое облако не могут посмотреть видео или выдать доступ — ключ есть только у владельца и у получателей grant'а. Это сильнее, чем «privacy setting на сервере» у YouTube/Vimeo/PeerTube, и честно продаётся как «ваш видеоархив, а не наш».

---

## 2. Что уже есть в коде (фундамент, не начинать с нуля)

- `sfera/crates/social-media/src/format.rs`: `VAULTBLOB1`, независимые чанки XChaCha20-Poly1305, `blob_id = SHA-256(ciphertext)`, `encrypt_blob/decrypt_blob/decrypt_range`; комментарий прямо говорит: «чанки независимы: Range-запрос расшифровывает только нужный кусок — фундамент стриминга и будущего видеохостинга».
- `sfera/crates/social-media/src/thumb.rs`: шифрованная миниатюра с ключом, выведенным HKDF из ключа файла (провайдер видит два несвязанных блоба).
- `sfera/crates/social-audience`: `AudienceKeys` с эпохами и ротацией при изменении состава; старые ключи — только для истории.
- `sfera/crates/social-delivery`: `wrap_audience_key/unwrap_audience_key` через PQ-hybrid конверт Vault; обёртка только текущему участнику.
- `sfera/crates/social-rights`: чистая `evaluate(viewer, relation, role, overrides, audience, viewer_spheres)`; `Role`/`PermissionSet`; блокировка сильнее публичности.
- `sfera/crates/social-upload`, `social-library`, `social-public`, `social-ffi`: загрузка шифрованных блобов, каталог, публичные вложения, Range-серв `serve_range`.
- `sfera/src-tauri/src/lib.rs`: `sfera-media://` асинхронный протокол уже отдаёт Range для `<video>`; ключи остаются в `social-library`.
- `sfera/crates/social-order`/`social-paid`/`sfera-billing`/`social-license`: заказы, платежи, лицензии, права доступа к платному — фундамент для `VideoEntitlementV1`.
- `sfera/crates/storage-api` + `storage-local/webdav/s3/yandex/factory/keychain`: абстракция хранения, пригодная для видео-блобов.
- `vault-relay/src/room_sfu.rs` + `/relay/room-ws`: SFU/комнаты для будущего live-видео; сейчас не VOD.
- `docs/design/feature-service-map.md`: видеохостинг уже назван вторым сервисом после social; правило — «решения о формате видео — в Rust ДО появления сервиса». Сейчас `videohost` — 2 JS-фичи, владельцев 0.

**Чего нет (настоящие пробелы):** манифест видео и его подпись; политика/гранты на уровне видео; ключи на рендишен/сегмент и их ротация; транскодирование (локальное и/или удалённый runner); адаптивный плеер и выбор качества; `VideoStudio` (загрузка/права/обложка/субтитры/главы); публичная веб-страница видео для зрителя без установки; поиск/каталог; платный доступ к видео; модерация/жалобы/блок-листы; P2P/релейный кеш сегментов; live-видео; аналитика просмотров.

---

## 3. Продукт: что именно делаем (P0 / P1 / P2)

**P0 (MVP, продаваемое ядро):**
- Загрузка видео (файл или камера), шифрование на устройстве, докачка, пауза/возобновление.
- Локальный транскод в адаптивную лестницу (доступно на десктопе; на телефоне — фон/зарядка или «без транскода»).
- Плеер: воспроизведение, перемотка, выбор качества, скорость, полноэкранный, продолжить с места, постер/превью-миниатюра, субтитры (SRT/WebVTT), главы.
- Права владельца: public / unlisted (ссылка) / contacts / sphere(s) / selected fingerprints / private; пароль; «скачать» отдельно; комментарии/реакции отдельно; embed-allowlist (P1); срок действия (P1).
- Управление грантами: выдать/отозвать будущие гранты, видеть кому выдано, заменить пароль, сменить политику; честное предупреждение «уже скачанные копии не отзываются».
- Хранение: локально/WebDAV/S3/Яндекс/платный Sfera Storage; несколько локаций; fallback при недоступном источнике.
- Платный доступ: видео/канал с ценой или подпиской; entitlement через существующий checkout/claim; после оплаты ключ выдаётся покупателю; без подписок с привязкой карты.

**P1 (конкурентоспособность):**
- Каналы/плейлисты, публичные страницы и каталог (opt-in), поиск по заголовкам/тегам/каналам.
- Embed-плеер с `allowedOrigins` + «смотреть на Sfera»; link с privacy hash; пароль на видео; доменные ограничения.
- Платные каналы/членства, аренда (rental) на срок, пожизненный доступ (Founder-механика).
- Аналитика владельца: просмотры/досмотры/источники без передачи ПДн; агрегированные подписанные квитанции.
- P2P-раздача сегментов среди зрителей (WebRTC) и релейный кеш шифрованных сегментов; зеркала/реплики (как redundancy у PeerTube, но только шифроблоки).
- Субтитры/транскрипты, storyboard-превью при перемотке, водяной знак с fp зрителя (опционально для платного/приватного контента).
- Модерация: жалобы, скрытие/блокировка, подписанные blocklist, возрастные ограничения, правила публичного каталога.

**P2 (позже):**
- Live-стриминг (переиспользовать `vault-relay` SFU/комнаты), запись эфира в VOD, одновременные зрители/тарифы.
- Командные пространства/роли (owner/editor/moderator/viewer), SSO/внешние identity для бизнеса.
- Отдельное приложение/микросервис «Vault Video» с общими контактами и ключом Vault↔Sfera.
- Публичный массовый хостинг с рекомендациями/рекламой — только если экономика модерации и трафика это оправдает; не раньше.

---

## 4. Модель прав: владелец выдаёт доступ сам

### 4.1 Оси модели

1. **Видимость (кто входит):**
   - `public` — всем, включая анонимных зрителей (публичная страница/каталог).
   - `unlisted` — только по ссылке с случайным `link_secret` (hash в манифесте; ссылка не индексируется).
   - `contacts` — всем принятым контактам.
   - `spheres` — участникам выбранных сфер.
   - `selected` — перечисленным fingerprint.
   - `private` — только владельцу и со-владельцам/редакторам.
2. **Способ получить ключ (grant):**
   - `audience_epoch` — ключ эпохи аудитории (как посты Sfera; ротация при изменении состава).
   - `direct_fp` — адресный grant на fingerprint (заворачивается PQ-hybrid ключом получателя).
   - `link_secret` — ссылка; ключ в URL-фрагменте/по паролю (не светится в query, не попадает в логи).
   - `password` — ключ, завёрнутый Argon2id-производным ключом от пароля; пароль можно менять/отзывать.
   - `paid_entitlement` — подписанный `VideoEntitlementV1` после оплаты; ключ выдаётся только по нему.
   - `embed_token` — краткоживущий токен для веб-плеера с ограничением Origin/домена и срока.
3. **Возможности (что можно):** `view`, `download`, `embed`, `comment`, `react`, `share_link`, `manage_grants`, `edit`, `delete`, `view_stats`.
4. **Ограничения:** `expires_at`, `max_views`/`max_devices` (если нужно), `allowed_origins` для embed, `geo` (позже, только как UX/лицензия, не как крипто-барьер), `watermark`, `no_download`, `live_only`.

### 4.2 Матрица владельца (итог для UI)

| Режим | Кто смотрит | Ключ | Скачивание | Embed | Комментарии | Отзыв |
|---|---|---|---|---|---|---|
| public | все | через публичный манифест + grant | отдельно | allowlist/домены | отдельно | смена политики/версии |
| unlisted | у кого ссылка | link_secret | отдельно | по токену | по желанию | смена link_secret |
| contacts | контакты | audience epoch/direct | по роли | запрещён/по токену | по роли | удалить из контактов/сменить эпоху |
| spheres | участники сфер | audience epoch | по роли | запрещён | по роли | ротация эпохи |
| selected | выбранные fp | direct_fp | по гранту | запрещён | по гранту | удалить грант (новые сегменты/версии — новый ключ) |
| password | знающие пароль | Argon2id + wrapped key | отдельно | по токену | по желанию | сменить пароль |
| paid | оплатившие/подписчики | entitlement + direct | по тарифу | по токену | по тарифу | истечение/отзыв entitlement |
| private | владелец/редакторы | локальный ключ | да | нет | внутренние | — |

**Честные границы (писать в UI и документации, не обещать невозможное):**
- Ключ, выданный зрителю, у него уже есть; отзыв останавливает **новые** выдачи и новые эпохи/версии, но не удаляет уже скачанную копию. Это та же честная модель, что в `social-audience` для истории.
- Скриншот/запись экрана не блокируются; водяной знак — сдерживание, не DRM.
- Ограничение по домену (embed) действует в веб-плеере/браузере; нативное приложение может обойти — это UX-контроль, не криптографическая защита.
- Пароль защищает ключ, но если зритель передал пароль, он передал и доступ; владелец может сменить пароль.
- Для настоящего DRM (Widevine/FairPlay) нужен отказ от E2E и централизованная выдача лицензий — не делаем это для приватного контента; опционально для публичного/платного массового — отдельным решением позже.

---

## 5. Архитектура и протоколы

### 5.1 Границы сервисов и новые crate'ы

В workspace `sfera/Cargo.toml` добавляем:
- `crates/video-policy` — чистые правила: `VideoAccessMode`, `VideoAction`, `ViewerContext`, `VideoPolicy`, `VideoGrant`, `evaluate(policy, viewer, grant, now) -> VideoAccess` (без I/O, без ключей; как `social-rights`). Тесты на все сочетания; JS не дублирует.
- `crates/video-manifest` — `VaultVideoManifestV1`, каноническая JSON-сериализация, подпись/проверка ключом владельца (использовать существующую идентичность Sfera/Vault), `video_id = SHA-256(canonical manifest)`; ссылки на renditions/segments, thumbnails/storyboards, captions, chapters, policy hash.
- `crates/video-grant` — подписанные гранты, wrap/unwrap ключа (через `social-delivery`/PQ-hybrid), link-secret, password KDF, entitlement↔grant, revocation/epoch logic.
- `crates/video-transcode` — чистый план транскодирования (лестница профилей/битрейтов/аудио/сегменты/проверки), БЕЗ вызова ffmpeg; исполнение — локальный runner (`sfera/src-tauri/src/video_transcode.rs` или отдельный CLI) с FFmpeg; тот же план можно отдать удалённому runner'у.
- `crates/video-delivery` (или расширение `social-delivery`) — адресная доставка грантов/ключей по почте/релею, outbox/retry, конверт `VAULTVIDEO1`.
- Расширить `social-ffi`/`social-ffi-extra`/`src-tauri/src/lib.rs` командами и протоколом; фронт — `sfera/src/ui/video-*.js`, `sfera/src/components/VideoPlayer.vue`, `sfera/src/views/VideoStudioView.vue`, `sfera/src/views/VideoView.vue`.
- `vault-relay`: позже `video_chunks`/`video_embed` — выдача временных тикетов на шифрованные сегменты/embed-токены; сервер видит только `blob_id`/шифротекст.

Правило из `feature-service-map`: новые JS-фичи `video-player.js`, `video-studio.js`, `video-policy.js` сначала объявляются в `feature-service-map.json` как сервис `videohost`; все решения формата — в crate'ах выше; `audit:arch`/гейты обязательны.

### 5.2 Ключи и криптография

- Один видеофайл = один случайный `file_key` (32 байта) и `nonce_prefix`; каждое шифрование — `VAULTBLOB1` (уже есть).
- Рендишен (например, 720p) = отдельный `blob_id` со своим `file_key` (или HKDF `rendition_key = HKDF(file_key, "vaultvideo:rendition:v1" || profile)`), чтобы можно было выдать только нужное качество/сегмент.
- Сегменты: каждый сегмент — независимый шифроблок/чанк; `range` по смещению; плеер запрашивает только нужные байты/сегменты. Для адаптивности манифест перечисляет rendition'ы и их `blob_id`/размеры; переключение качества — смена источника.
- Доставка ключа: `VideoGrantV1` содержит `video_id`, `policy_hash`, `subject` (fp/ссылку/ entitlement id), `capabilities`, `constraints`, `wrapped_key` (PQ-hybrid конверт для fp; password-wrapped для пароля; link-secret-derived для ссылки), `issued_at`, `expires_at`, подпись владельца.
- Публичный контент: ключ может быть в манифесте/публичном grant'е (публичность = ключ доступен всем); это осознанный выбор владельца, UI показывает «видно всем».
- Ротация: при смене политики/состава/пароля владелец создаёт новую версию манифеста (новый `video_id`? лучше `video_id` стабильный, `manifest_version`/`policy_hash` растёт; старые grant'ы не проходят проверку по `policy_hash`) и новые ключи/эпохи; старые сегменты остаются у тех, у кого уже есть ключ. Для полного отзыва статического видео — перешифровать/перепаковать рендишены (дорого; показывать предупреждение).
- Ключи никогда не попадают в JS/логи/тему; FFI отдаёт только «льзя/нельзя + DTO манифеста», а расшифровка идёт в Rust через `sfera-media://` (как уже сделано для `serve_range`).
- Пароль: Argon2id (параметры фиксировать в протоколе; соль из manifest_id), производный ключ разворачивает `password_wrapped_key`; после успеха ключ живёт в памяти Rust сессии, не пишется в localStorage.

### 5.3 Черновик форматов (JSON, канонический порядок полей фиксируется тестом)

`VideoPolicyV1`:
```json
{
  "v": 1,
  "video_id": "sha256:…",
  "owner_fp": "aa:bb:…:****",
  "visibility": "spheres",
  "spheres": ["family"],
  "selected_fps": [],
  "capabilities": {"view": true, "download": false, "embed": false, "comment": true, "react": true},
  "constraints": {"expires_at": null, "allowed_origins": [], "password_required": false, "watermark": "none"},
  "paid": {"enabled": false, "price_kopecks": 0, "period_days": 0},
  "updated_at": 1798…,
  "previous_policy_hash": "sha256:…"
}
```
`VaultVideoManifestV1`: `v`, `video_id`, `owner_fp`, `title`, `description`, `created_at`, `duration_ms`, `width/height`, `renditions[]` (`name`, `blob_id`, `file_key_id?` нет — ключ только в grant), `thumbnail_blob_id`, `storyboard_blob_id`, `captions[]`, `chapters[]`, `policy_hash`, `signature` (отдельно или в конверте подписи), `prev_manifest_hash`.

`VideoGrantV1`: `v`, `grant_id`, `video_id`, `policy_hash`, `subject_kind` (`fp|link|password|entitlement|public`), `subject`, `capabilities`, `constraints`, `key_wrap` (`alg`: `pq-hybrid|x25519|password-argon2id|link-hkdf`, `wire`, `header`/`salt`), `issued_at`, `expires_at`, `signature`.

`VideoEntitlementV1`: `v`, `order_id`/`checkout_id`, `video_id`/`channel_id`, `buyer_fp`, `plan`, `valid_until`, `relay_signature` — проверяется по публичному ключу релея; связывает оплату и выдачу grant'а.

### 5.4 Загрузка и транскодирование

- **Локальный first:** пользователь выбирает видео → приложение читает метаданные (ffprobe/локальный парсер) → предлагает качество/размер → шифрует и пишет чанки в выбранное хранилище; одновременно/фоном строит renditions.
- **Без транскода:** если пользователь не хочет ждать/на телефоне — публикуем оригинал как единственный rendition (плеер играет как есть); UI честно пишет «без адаптивного качества».
- **Транскод:** FFmpeg на устройстве/владельцем (десктоп — сразу; Android — по Wi-Fi/зарядке или ручной запуск); удалённый runner — только по явному opt-in владельца (ключ на время задачи уходит в runner; UI предупреждает, что это уже не E2E-режим, а «доверенный транскодер»); профили: 240p/360p/480p/720p/1080p (+1440/2160 при исходнике и ресурсах), H.264/AAC обязательны, AV1/HEVC опционально; сегменты 2–6 с (fMP4/CMAF-подобные), ключи per-rendition; превью-миниатюра/стрип для seek; субтитры/главы из файла или вводом.
- **Хранение:** каждый шифроблок — объект в `storage-*`; ключ — только в Rust; манифест подписан и может лежать в хранилище + в посте/каталоге; upload resumable (уже есть `social-upload`; добавить очередь и прогресс).
- **Версии:** замена файла = новый manifest_version/новые blob_id; старый manifest сохраняется для уже выданных grant'ов, пока владелец не отзовёт.

### 5.5 Доставка и воспроизведение

- **Путь 1 (базовый):** `sfera-media://video/<video_id>/<rendition>/<segment|range>` в Tauri; Rust проверяет grant/политику, тянет диапазон из storage (или релея/кеша), расшифровывает чанк, отдаёт байты в MSE/`<video>`; перемотка = Range без полной загрузки.
- **Путь 2 (веб-зритель без установки, для public/unlisted/password/paid):** лёгкая веб-страница `vault-msg.ru/watch/<id>` (или sfera site) + подписанный embed-токен; JavaScript плеер запрашивает сегменты через релей (шифротекст), а ключ получает только после проверки пароля/оплаты/гранта (в браузере ключ неизбежно у клиента — это честно, как у любого DRM-less плеера); для E2E-приватных видео веб-версия только через «открыть в приложении», без выдачи ключа серверу.
- **Плеер:** Vue-компонент `VideoPlayer.vue` + `video-player.js` (адаптер); поддержка качеств/скорости/субтитров/глав/постера/превью; `MediaSource`/нативный `<video>` с кастомным протоколом Tauri; на веб — MSE/обычный HLS-совместимый поток только для публичного/подписанного контента.
- **Офлайн:** разрешённое скачивание сохраняет зашифрованный блоб + grant локально; воспроизведение из локального кеша; отзыв не стирает уже сохранённое (честно).
- **Replica/P2P:** каждый сегмент — шифроблок с `blob_id`; релей/квитанция может указать доступных сидов; зритель скачивает у владельца/облака/релея/других зрителей (WebRTC data channel/WebTransport), проверяя SHA-256; ключ не зависит от источника. Начать с HTTP Range, потом релейный кеш, потом P2P.

### 5.6 Платный доступ

- `sfera-billing`/`social-orders` уже умеют заказы/лицензии; добавляем `VideoSku` (video_id/канал/плейлист, цена, срок/навсегда) и `VideoEntitlementV1`.
- Оплата — существующий веб-чекаут ЮKassa + claim по fp/ключу; после подтверждения релей подписывает entitlement; устройство владельца (или релей по поручению владельца? для E2E ключ не должен уходить на релей) — **важно:** ключ выдаёт устройство владельца/его доверенный агент, а не релей; релей только подтверждает оплату и выдаёт entitlement. Если владелец офлайн — ключ не выдаётся, честное «продавец офлайн, попробуйте позже» либо заранее созданные ключи для подписчиков (партия wrapped-ключей, зашифрованных ключом релея? это уже доверие релею — не по умолчанию).
- Комиссия платформы (5–10%) и выплаты — после ИП/ООО; на старте — только товары самого владельца/самозанятого, без обещаний выплат третьим лицам.
- Никаких подписок с привязкой карты; триал 7 дней через существующий механизм; аренда/разовый доступ/пожизненный Founder — понятными кнопками.

### 5.7 Модерация, право, безопасность

- Публичный каталог и публичные страницы — только opt-in; жалоба на видео/комментарий/канал, скрытие/блокировка, подписанные blocklist-ы (как `social-public` уже умеет жалобы/блокировки); владелец может удалить/скрыть, зритель — пожаловаться/заблокировать.
- Возрастные метки/12+, правила публичного каталога, запрет противоправного контента; для публичного хостинга — понятный порядок ответа на жалобы и требования РФ (без сервера хранения контента оператор не хранит файлы, но публичный каталог/релей — точка входа; юридическую схему проверить с юристом до публичного запуска).
- Шифрование: ключи только в Rust, `Debug` скрывает секреты, в логи не попадают; гранты/пароли не логировать; фикстуры без реальных ключей; отдельный security-review перед публичным каталогом.
- Телеметрия/аналитика — только агрегированные события; не отправлять содержимое/заголовки на сервер; владелец видит статистику локально/через подписанные квитанции.

---

## 6. План работ (bite-sized tasks)

### Phase 0 — ADR, контракты, границы (2–3 дня)

**Task 0.1: ADR-013 «Распределённый видеохостинг»**
- Files: Create `docs/design/adr-013-video-hosting.md`; обновить `docs/design/feature-service-map.json` + `.md` (сервис `videohost`: `video-player.js`, `video-studio.js`, `video-policy.js`).
- Content: решение §0/§4/§5, границы E2E vs доверенный транскодер, честные ограничения отзыва/DRM/embed.
- Test: `cd vault-desktop && npm run audit:arch` — OK; `npm run gate:service-boundary` — карта полна (после добавления фич).

**Task 0.2: Протокольные фикстуры**
- Files: Create `sfera/tests/fixtures/video-manifest-v1.json`, `video-policy-v1.json`, `video-grant-v1.json` (без секретов; ключи — тестовые hex).
- Test: `cd sfera && cargo test -p video-manifest --test fixtures` (после Task 1.1).

### Phase 1 — `video-policy` (чистые права)

**Task 1.1: Каркас crate и типы**
- Files: Create `sfera/crates/video-policy/Cargo.toml`, `src/lib.rs`; Modify `sfera/Cargo.toml` (member).
- Test: `cargo test -p video-policy` — 1 passing (пустой тест-каркас существующей структуры).

**Task 1.2: Visibility/actions/constraints + evaluate**
- Files: `sfera/crates/video-policy/src/lib.rs`, `src/policy.rs`, `src/evaluate.rs`, tests в `tests/evaluate.rs`.
- Tests (сначала failing): public view; unlisted without link → deny; unlisted with link → allowed if view; contacts blocked → deny; sphere member → allowed; selected fp only; password_required без grant → deny; expired grant → deny; download без capability → deny; owner/editor всегда; blocked сильнее public.
- Test: `cargo test -p video-policy` — все passing; затем mutation-набор `scripts/rust-mutations/sets/video_policy.mjs` (5 мутаций: public bypass, expiry ignore, blocked override, sphere ignore, download capability), прогнать и убить все.

**Task 1.3: FFI DTO (только решение, без ключей)**
- Files: `sfera/crates/social-ffi/src/video.rs` (DTO `VideoAccessDto`), `src/lib.rs` re-export; `sfera/src-tauri/src/lib.rs` — команда `video_access_evaluate` (пока для теста).
- Test: `cargo test -p social-ffi video::`; smoke JS `sfera/tests/ui/video-policy.mjs` (мок bridge).

### Phase 2 — манифест и гранты

**Task 2.1: `video-manifest` формат/канонизация/хэш**
- Files: Create `sfera/crates/video-manifest/{Cargo.toml,src/lib.rs,src/manifest.rs}`; тесты `tests/manifest.rs`.
- Tests: roundtrip; канонический JSON стабилен; изменение поля меняет `video_id`; `policy_hash` входит в подпись; неизвестная версия `v` отвергается.
- Test: `cargo test -p video-manifest`.

**Task 2.2: Подпись/проверка манифеста**
- Files: `video-manifest/src/sign.rs`; использовать существующий Ed25519/PQ-ключ идентичности (найти `social-keys`/`social-account` API; не изобретать новый ключ).
- Tests: валидная подпись; подмена score/рендишена; чужой ключ; канонизация после перестановки полей.
- Test: `cargo test -p video-manifest`.

**Task 2.3: `video-grant` wrap/unwrap + link/password/entitlement**
- Files: Create `sfera/crates/video-grant/{Cargo.toml,src/lib.rs,src/wrap.rs,src/password.rs,src/link.rs}`; зависимости `social-delivery`, `social-audience`, `argon2` (или уже используемый KDF; проверить lockfile).
- Tests: wrap для участника/не-участника; unwrap правильным ключом; link_secret → key; password KDF → key; неверный пароль; истёкший grant; смена policy_hash инвалидирует старый grant; entitlement подпись релея.
- Test: `cargo test -p video-grant`; mutation-набор ≥5 мутаций.

### Phase 3 — транскод/загрузка (без сервера)

**Task 3.1: `video-transcode` pure plan**
- Files: Create `sfera/crates/video-transcode/{Cargo.toml,src/lib.rs}`; тесты: лестница профилей по исходнику/лимитам; вертикальное видео; аудио-only; запрет апскейла; сегменты/ключевые кадры; план детерминирован.
- Test: `cargo test -p video-transcode`.

**Task 3.2: локальный runner + шифрование**
- Files: `sfera/src-tauri/src/video_transcode.rs` (вызов ffmpeg/ffprobe, прогресс, отмена), `sfera/src-tauri/Cargo.toml` (зависимость); `social-media` использовать как есть.
- Tests: unit на разбор ffprobe JSON (без реального ffmpeg) + integration на маленьком тестовом mp4 (генерируется ffmpeg в тесте/фикстуре) → рендишен шифруется, `decrypt_blob` возвращает исходник.
- Command: `cd sfera && cargo test -p sfera --test video_transcode` (или соответствующий test target).

**Task 3.3: загрузка/докачка в хранилище**
- Files: `sfera/crates/social-upload/src/video.rs` (или расширение `upload_encrypted`), `sfera/src/ui/video-studio.js` (адаптер), `sfera/src/views/VideoStudioView.vue` (форма).
- Tests: smoke `sfera/tests/ui/video-upload.mjs`: выбор файла → прогресс → пауза/продолжение → запись manifest; ошибка хранилища не теряет черновик.

### Phase 4 — плеер и Range/FFI

**Task 4.1: `sfera-media://video/...` протокол**
- Files: `sfera/crates/social-ffi/src/video_stream.rs` (маршрутизация video_id/rendition/segment, проверка access через `video-policy`, расшифровка Range через `social-media`), `sfera/src-tauri/src/lib.rs` (регистрация протокола/команды), `social-ffi/src/lib.rs`.
- Tests: Rust unit: Range первого/последнего/пересекающего чанк; без grant → 403; истёкший grant → 403; подмена blob_id → отказ; диапазон не тянет весь файл (счётчик storage).
- Command: `cargo test -p social-ffi video_stream::`.

**Task 4.2: `VideoPlayer.vue` + `video-player.js`**
- Files: Create `sfera/src/components/VideoPlayer.vue`, `sfera/src/ui/video-player.js`; Modify `sfera/src/views/FeedView.vue`/`ChannelsView.vue` для видео-постов.
- Tests: `sfera/tests/ui/video-player.mjs` (мок `<video>`/MSE): выбор rendition, перемотка просит Range, смена качества, продолжение с места, субтитры/главы, ошибка доступа показывает «нет доступа».
- Command: `cd sfera && npm run test:contract` (добавить `test:video-player`).

### Phase 5 — права, шаринг, пароль, платный доступ

**Task 5.1: экран «Доступ» в `VideoStudioView`**
- Files: `sfera/src/views/VideoStudioView.vue`, `sfera/src/ui/video-policy.js`, `sfera/src/ui/video-grant.js`; DTO/команды `social-ffi`.
- Tests: UI smoke: выбор public/unlisted/contacts/spheres/selected/password; выдача/отзыв grant; смена пароля; предупреждение о необратимости уже скачанного; владелец видит список грантов.
- Command: `cd sfera && npm run test:contract` + `npm run build`.

**Task 5.2: пароль и ссылка**
- Files: `video-grant/src/password.rs`, `video-manifest` поле policy; UI `VideoView.vue` (ввод пароля), web page `site/watch`.
- Tests: неверный пароль не расшифровывает; верный — открывает; смена пароля инвалидирует старый; ссылка без секрета → deny; с секретом → allow; hash не в логах.

**Task 5.3: платный доступ**
- Files: `sfera-billing`/`social-orders` `VideoSku`, `social-paid/src/video.rs`, `social-ffi` команды `video_entitlement_*`; UI цена/доступ; checkout на сайте/в приложении.
- Tests: без entitlement ключ не выдаётся; после оплаты claim выдаёт entitlement; истёкший rental → deny; один платёж — одна выдача; повторный claim возвращает тот же entitlement.

### Phase 6 — распространение, реплики, live (после MVP)

- **6.1 (сделано 23.12.2026)** Релейный кеш шифрованных сегментов: `vault-relay/src/video_chunks.rs` + `/relay/video/ticket` + `/relay/video/chunk/:blob_id` с короткоживущим тикетом; тесты: нельзя получить чужой blob без тикета; сервер не видит ключ. Включение — `VAULT_RELAY_VIDEO_CACHE`; клиентский locator «relay» — следующий шаг.
- **6.2** P2P-сегменты: WebRTC data channel/сигналинг через релей; тесты на мок-пире; проверка SHA-256; запрет раздачи приватного blob без grant-контекста (сид видит только шифротекст; доступ проверяетkey).
- **6.3** Реплики/зеркала: владелец может выдать «разрешение на копию шифроблобов» контакту/своему второму устройству/платному Sfera Storage; UI «доступность: устройство/облако/зеркало».
- **6.4** Live: переиспользовать `room_sfu`/`room_ws`, добавить запись эфира в VOD; отдельный тариф/лимит.

### Phase 7 — публичный каталог, веб-плеер, модерация

- **7.1** Публичная страница `watch` на сайте (SSR/статика), embed-код с `allowedOrigins`, `link_secret` hash; тесты: embed с чужого Origin → отказ, разрешённый → успех.
- **7.2 (сделано 20.12.2026; план обновлён 23.12)** Жалобы/скрытие/blocklist для видео/каналов: `video-moderation` (жалобы, очередь владельца, действия модерации, blocklist видео и авторов, очистка при удалении), FFI/UI, жалобы доставляются конвертом в inbox владельца; правила каталога закреплены ADR-013 + terms/privacy (сервер только релей/шифроблобы, жалобы/блокировки локальны).
- **7.3 (сделано локально 23.12.2026; источники трафика — нет)** Аналитика владельца: счётчики просмотров и досмотров (`views.json` → `{views, completions}`, `VideoOwnerItemDto.views/completions`, ended → `social_video_view_complete`; перенос при смене политики, чистка при удалении) и UI-отчёт — `social_video_stats`/`VideoStatsDto`, строка «Сводка: видео N · просмотров X · досмотров Y». Всё локально на устройстве владельца, без ПДн. Источники трафика у распределённого приложения без сервера возможны только через подписанные квитанции просмотра от зрителя — отдельный дизайн (не в 7.3).

### Phase 8 — релиз и упаковка

- `npm run test:contract` + `npm run build` Sfera; Vault `npm run quality`; `update-compat-gate` (Sfera/Vault) — обновления поверх сохраняют данные.
- Сборки APK/AAB/desktop; приёмка на эмуляторе/устройстве (без боевого телефона); RuStore/NashStore: Sfera 0.2.x с видео; сайт/листинг.
- Документация: `docs/design/video-protocol.md`, пользовательская инструкция, обновление `docs/design/feature-service-map` и `MODULARITY-DEPS-PROGRESS.md`.

---

## 7. Тесты и проверки (обязательные для каждого этапа)

- Rust: `cd sfera && cargo test --workspace` (кроме `src-tauri`), новые crate'ы — unit + property/мутации; `cargo test -p video-policy`, `-p video-manifest`, `-p video-grant`, `-p video-transcode`.
- JS Sfera: `cd sfera && npm run test:contract` (добавлять `tests/ui/video-*.mjs` в `package.json` и `scripts/order-contract-check.mjs`), `npm run build`.
- Vault: если затрагиваем `vault-desktop`/`vault-relay` — `npm run build` + `npm run quality`, `rust-errors-gate`, `gate:service-boundary`, `gate:mutation-density`; новые Rust-модули обязаны иметь набор мутаций (0 дыр).
- Безопасность: тесты на отказ доступа без grant, подмену blob_id, истёкший grant, повтор claim, утечку ключа в JSON/Debug; фикстуры без реальных ключей; `secret-leak-prevention`.
- Приёмка: воспроизведение на Android/desktop (эмулятор/тестовые профили), Range/seek, переключение качества, офлайн-кеш, смена прав на лету, отзыв нового гранта, обновление поверх версии без потери данных.

---

## 8. Риски, компромиссы, открытые вопросы

- **Транскод на телефоне** — долго/греет/ест батарею: P0 честно даёт оригинал без адаптива; P1 — фон/зарядка/удалённый доверенный runner с явным opt-in. Не делать вид, что облачный транскод бесплатен и E2E одновременно.
- **Отзыв доступа** — нельзя отозвать уже скачанное; UI и оферта должны это говорить. Для платного контента — водяной знак/лимиты как сдерживание, не гарантия.
- **Публичный каталог** — сразу тянет модерацию, жалобы, юридические требования и расходы; начинать с private/paid-ниш, публичный каталог — после готовности жалоб/blocklist.
- **Веб-зритель** — в браузере ключ у клиента; для публичного/платного без установки это приемлемо, для приватного E2E — только приложение/доверенное устройство.
- **Платежи третьим лицам** — комиссия/выплаты требуют ИП/ООО; до этого продавать только доступ владельца/самозанятого.
- **Совместимость плееров** — MSE/кодеки на Android WebView и десктопе разные; H.264/AAC — обязательный базовый профиль; тестировать на реальном Android/desktop.
- **Открытые вопросы к владельцу:** (1) разрешаем ли опциональный доверенный облачный транскод (с предупреждением) или только локальный? (2) какой стартовый бесплатный лимит видео/ГБ? (3) публичный каталог запускаем сразу или после первых 20 платных креаторов? (4) нужен ли embed на чужих сайтах в MVP?

---

## 9. План привлечения клиентов (Vault + Sfera + Video)

### 9.1 Позиционирование и сегменты (ICP)

Не «видеохостинг как YouTube», а **«ваш личный/закрытый видеоархив и платный кинозал, который не хранит ваши видео на чужом сервере»**.

Приоритетные сегменты (в порядке скорости денег):
1. **Семьи/близкие круги** — архив семейных видео, доступ по сферам/контактам; платят за Sfera Storage/Pro, если видео должно быть доступно всегда.
2. **Эксперты/репетиторы/коучи/онлайн-школы** — закрытые видеоуроки и разборы по подписке/разовой оплате; готовы платить за контроль доступа и отсутствие комиссии платформ; ключевой сегмент для платного видео.
3. **Малый бизнес/услуги** (примеры уже есть: office-pereezdi, medauto) — приватные видеоинструкции, презентации, приём заявок; нужен бренд/кабинет и предсказуемость.
4. **Авторы/сообщества, которым важен контроль и резерв** (клубы, небольшие сообщества, журналисты/активисты) — приватность и распределённость как страховка от блокировок/изменения правил.
5. **Open-source/self-hosted аудитория** — сама ставит, приносит контакты и контент; не основной платящий сегмент на старте, но источник доверия/фидбека.

### 9.2 Оффер и упаковка (без подписочных ловушек)

- **Free:** приложение, обмен, свои видео на своём устройстве/облаке, 1 сфера/базовые права, 100 действий релея/сутки.
- **Pro 149 ₽/мес или 1 490 ₽/год:** релей 1 000 действий/сутки, 3 устройства, приоритетная доставка, расширенные права/аналитика; **7 дней бесплатно без карты** (уже реализовано на сайте) — главный CTA для новых.
- **Founder 1 990 ₽ навсегда:** первые 100 человек; ограничение честно показывать, не давить таймером.
- **Business 499 ₽/мес:** 10 устройств, 10 000 действий, карточка/каталог/несколько сотрудников; продавать через кейсы (office-pereezdi/medauto).
- **Sfera Storage:** облачная копия за ГБ/пакет (точную цену определить после замера себестоимости; не обещать «безлимит»).
- **Платный доступ к видео/каналам автора:** комиссия 5–10% после ИП/ООО; на старте — продажа своего контента через релей/ЮKassa без обещаний выплат третьим лицам.
- **Обещание:** «Видео не лежит на нашем сервере; доступ выдаёте вы; обновления из магазинов сохраняют данные; отменить доступ — одна кнопка (для будущих выдач)». Никаких «мы не собираем данные» без пояснения, что видит почтовый провайдер/релей.

### 9.3 Воронка и метрики (сначала измерить, потом платить за трафик)

События (Метрика/локальная аналитика, без ПДн): `landing_view → install/download_click → app_first_open → vault_linked → contact_added → first_video_uploaded → first_video_shared → viewer_watched_30s → limit_banner_seen → trial_started → paid_started → founder_paid`.

Целевые ориентиры-гипотезы (проверять, не выдавать за факт):
- landing → установка/регистрация: 3–5%;
- установка → первый загруженный видео/контакт: 20–30%;
- пользователь с видео → поделился хотя бы раз: 35–45%;
- просмотр ссылки → установка приложения: 8–12% (зависит от CTA);
- просмотр ссылки → оплата/триал (для платного контента): 2–5%;
- бесплатный → триал: 4–8%; триал → платный: 20–30% (цель);
- D7 retention после первого видео/контакта: ≥30%.
Считать CAC/LTV по каналам после накопления ≥30 конверсий на канал; до этого — только качественные интервью и мелкие эксперименты.

### 9.4 Каналы и конкретные действия по фазам

**0–30 дней (фундамент + первые продажи, бюджет ~0–5 тыс. ₽):**
- Починить/довести сайт: страницы `/video` (лендинг видео), `/watch` (демо-видео без установки), `/pay` (уже есть, триал 7 дней), SEO-заголовки под запросы «частный видеохостинг», «семейный видеоархив», «закрытый видеокурс без платформы», «видео без YouTube», «хранение видео у себя».
- Добавить в приложение «пригласить»: публичная ссылка на видео/канал с кнопкой «смотреть в Sfera» и QR; для платного — «пример открытого урока».
- 10–15 личных интервью с потенциальными сегментами (репетиторы, небольшие школы, семьи, office/medauto) — выяснить, за что заплатят; записать 3–5 отзывов/кейсов.
- Запустить кейс office-pereezdi/medauto: «как мы сделали приватные видео для клиентов без YouTube» на сайте и в соцсетях.
- Обновить листинги RuStore/NashStore: упоминание видео/приватного доступа; ASO-заголовок/скриншоты с правами.
- Настроить Метрику/цели на pay.html и `/watch`; UTM-таблица для всех каналов.

**31–90 дней (платные ниши, SEO, партнёры):**
- Запустить 2 «якорных» продукта: «Семейный видеоархив» (гайд + шаблон сфер) и «Закрытый видеокурс/клуб» (гайд + демо + калькулятор комиссии).
- Контент-план: 8–12 статей/видео-обзоров (свои видео на Sfera как демонстрация): сравнение с YouTube/Vimeo/PeerTube по приватности; как перенести видео; что видит сервер; как отозвать доступ; почему нет рекламы; кейсы.
- Партнёры: 3–5 онлайн-школ/репетиторов/клубов на пилот с бесплатным Pro на 3 месяца за обратную связь/кейс; 2–3 небольших сообщества.
- Реферальная механика: пригласивший получает +30 дней Pro/бонус к Sfera Storage, приглашённый — триал 7 дней; без карт и скрытых списаний, условия просты.
- SEO: sitemap/robots, публичные страницы видео/каналов с разметкой VideoObject (только для публичных, с явным opt-in), скорость загрузки, локали ru/en.
- Попробовать точечный платный трафик (Яндекс Директ) только на 1–2 узкие страницы с UTM и лимитом бюджета 100–300 ₽/день; остановить, если CAC выше целевого после 100 кликов.
- Разместить демо/обзоры в тематических сообществах (не спам; отвечать по делу), GitHub README с понятным «What is Sfera Video», ссылка на демо.

**91–180 дней (масштабирование того, что сработало):**
- Партнёрская программа для авторов/агентств: % с продаж или бесплатные месяцы, после юридической настройки выплат.
- Публичный каталог opt-in и страницы каналов; «смотреть на Sfera» на embed; кнопка «создать свой закрытый канал» у зрителя.
- Кейсы и отзывы в магазины; обновление карточек RuStore/NashStore; возможно — RuStore «промо»/подборка.
- A/B тесты лендинга/оффера: «7 дней без карты» vs «Founder 1990» на первом экране; «приватный архив» vs «платный клуб»; CTA «Получить ссылку на видео» vs «Установить».
- Ретеншн-кампании: письма/уведомления только по делу (видео обработалось, место заканчивается, подписка истекает через 3 дня — без тёмных паттернов).
- Не наращивать платный трафик, пока D7 retention <25% или CAC/LTV не сходится хотя бы в одном сегменте.

### 9.5 Приоритеты каналов (что даёт деньги быстрее)

1. **Прямые продажи/пилоты через существующие сети** (office/medauto, знакомые предприниматели, онлайн-репетиторы) — самый короткий путь к первым 10–30 платящим.
2. **SEO под нишу «приватный/закрытый видеохостинг»** — дешёвый долгий канал; контент на русском + английском.
3. **Product-led рост через шаринг публичных/платных видео** — каждый viewer видит ненавязчивый CTA (не ломая приватность).
4. **Магазины RuStore/NashStore** — бесплатный трафик и доверие; карточки должны продавать «приватный видеоархив», а не абстрактный мессенджер.
5. **Партнёры/рефералы** — после первых кейсов.
6. **Платный трафик** — только как эксперимент с жёстким лимитом и измерением.

### 9.6 Что не делать в привлечении

- Не обещать «полную анонимность» и «невозможность скачать» — говорить правду о модели угроз.
- Не покупать массовые установки/ботов и не гнаться за охватом ради охвата.
- Не продавать подписки с привязкой карты и автопродлением; только явная оплата/триал без карты.
- Не запускать публичный каталог с пользовательским контентом без жалоб/модерации/правил.
- Не размывать продукт: один экран — одна понятная задача (видео для своих / платный видеоурок), остальное — вторично.

---

## 10. Первые шаги (что делать в следующем рабочем срезе)

1. Создать ADR-013 и обновить карту сервисов (Task 0.1).
2. Реализовать `video-policy` с тестами/мутациями (Phase 1).
3. Зафиксировать форматы манифеста/гранта в `video-manifest`/`video-grant` с тестовыми фикстурами (Phase 2).
4. Собрать сквозной вертикальный срез: загрузить короткое тестовое видео → зашифровать → локальный транскод/без транскода → манифест → grant владельцу → `sfera-media://video/...` Range-плеер на десктопе/эмуляторе (Phase 3–4).
5. После зелёного вертикального среза — экран прав и шаринг (Phase 5), затем платный доступ и публичный `/watch` (Phase 5–7).
6. Параллельно (не блокируя код): 10 интервью и 2 пилота из §9.4, лендинг `/video`, демо-видео, цели Метрики.

**Проверка готовности плана:** каждый Task имеет точные пути файлов, тест и команду; новые решения — в Rust; сервер не получает ключи/открытый контент; права владельца проверяются чистой функцией и криптографически; клиентский план измеряет воронку до платного трафика.


> Уточнение владельца 19.12.2026: видео хостинг — только в приложении (включая public), без веб-просмотра; хранение: устройство / API хранилища пользователя / аренда Sfera Storage. Веб-страницу watch не делаем; ссылка `sfera://video/<id>#<secret>`.

## Дополнение 21.12.2026: следующие пункты для профессионального запуска

- **Task 5.3a (сделано 26.12.2026):** E2E-проверка платного видео в Rust —
  `paid_video_offer_order_auto_grant_delivery_import_play_end_to_end` в
  `sfera/crates/social-ffi/src/lib.rs`: SKU → offer-ссылка → заказ → авто-счёт →
  квитанция → авто-грант → доставка конвертом → импорт пакета получателем → play.
  Тест сразу нашёл дефект: `video_grant_for_order_impl` собирал пакет по записи,
  загруженной ДО выдачи гранта — `prepare_grant_delivery_to` отвечал «video grant
  not found», авто-выдача считала заказ `failed` (грант оставался в store), а
  повторный проход видел «already» и пакет получателю не уходил никогда.
  Исправлено: запись перечитывается перед сборкой пакета.
- **Task 5.3b:** веб-касса/checkout для video-оффера через релей/ЮKassa по
  аналогии с Vault/Sfera (создание заказа, оплата, автоматический claim);
  при этом сервер видит только шифротекст и сумму, без ключей/контента.
- **Task 6.5:** обновление оффера реплики при изменении locators после фоновой
  репликации (чтобы реплика могла догрузить новые/заменённые шифроблобы).
- **Task 8.1:** сборка Sfera 0.2.0 с видео, приёмка на эмуляторе/тестовом HOME
  (без боевого телефона), проверка обновления поверх 0.1.3 без потери данных.
- **Task 7.4:** экспорт/импорт локальной резервной копии видео-метаданных
  (записи, SKU, права, blocklist) без ключей/блобов — для переноса устройства.

- **Task 8.2:** F-Droid-публикация как дополнительный канал (не замена RuStore/
  NashStore/сайту): Sfera первой — лицензия FLOSS (AGPL-3.0-or-later), `fdroiddata`
  и проверка Tauri/Rust-сборки; Vault вторым — `foss` flavor без Firebase/GMS
  (UnifiedPush/ntfy). Обновления: сначала F-Droid-подпись (переустановка при смене
  канала), затем reproducible upstream-signed APK для единых обновлений со всеми
  магазинами. Решение/риски — `docs/design/FDROID-PUBLISHING.md` §«Решение».
- **Task 7.5:** кросс-приложение: если пользователь хочет открыть Sfera/Vault, но
  второго приложения нет — предложить установку со страницы сайта или магазина
  (кнопки «Установить Sfera» в Vault и «Установить Vault» в Sfera; страница
  `/install-sfera.html`).
