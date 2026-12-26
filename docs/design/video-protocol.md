# Vault Sfera — протокол видео (Phase 8 docs)

Дата: 20.12.2026. Источник правды: крейты `sfera/crates/video-*` и FFI
`sfera/crates/social-ffi/src/video.rs`.

## 1. Принципы

- Логика и ключи — только Rust; JS получает DTO без ключей, путей и секретов.
- Сервер видит только шифроблобы `VAULTBLOB1` и минимум транспортных метаданных;
  ключ файла генерируется на устройстве и не покидает Rust.
- Доступ — криптографический: грант подписан владельцем и содержит ключ файла,
  завёрнутый под право/получателя/пароль/ссылку/публичный доступ.
- Видео смотрится только в приложении (`sfera://video/<video_id>[#secret]`),
  веб-просмотр не предоставляется.
- Юридическая модель: разработчик даёт техническую возможность, не модерирует
  контент централизованно и не хранит его открытым; жалобы и blocklist локальны.

## 2. Крейты и границы

| Крейт | Ответственность |
|---|---|
| `video-policy` | `VideoVisibility` (Public/Unlisted/Contacts/Spheres/Selected/Subscribers/Private), `VideoCapabilities`, ограничения (пароль/оплата/срок/канал), `evaluate`, `hash()` |
| `video-manifest` | подписанный манифест (`vault-video-manifest:v1\0`), `video_id` (`vault-video-manifest-id:v1\0`) |
| `video-grant` | подпись гранта (`vault-video-grant:v1\0`), wrap/unwrap ключа (public/link/password/PQ/entitlement), проверка срока |
| `video-issue` | выдача грантов (public/link/password/recipient/entitlement), срок аренды/подписки |
| `video-transcode` | лестница качеств 240p–2160p, no-upscale, чётные размеры, портрет/поворот 90/270, прогрессивный MP4 + HLS-сегменты |
| `video-runner` | локальный прогон ffmpeg по плану, шифрование блобов |
| `video-pipeline` | оркестрация план → FFmpeg → блобы |
| `video-delivery` | чтение диапазона, MIME, HLS/MP4, проверка прав |
| `video-store` | записи `videos.json`, гранты, позиции `positions.json`, locators, SKU `skus.json`, blocklist, reports, replicas, grant_recipients; всё 0600 |
| `video-inbox` | входящие пакеты доступа `video-inbox.json`, фильтр blocklist |
| `video-storage` | настройки хранилища видео (`storage.json`, секрет в keychain) |
| `video-sku` | подписанный SKU цены/срока (`vault-video-sku:v1\0`) |
| `video-moderation` | локальный blocklist и подписанные жалобы (`vault-video-report:v1\0`) |
| `video-replica` | подписанное разрешение реплик шифроблобов (`vault-video-replica:v1\0`) |

Граница проверяется `scripts/video-boundary-check.mjs` в `npm run test:contract`.

## 3. Форматы и домены подписи

- Манифест: `MANIFEST_VERSION=1`, `KIND="vault_video_manifest"`, домен `vault-video-manifest:v1\0`.
- `video_id`: SHA-256 канонического манифеста с доменом `vault-video-manifest-id:v1\0` (усечён для ссылок).
- Грант: `GrantSubjectKind` = Public | UnlistedLink | Password | Fingerprint | Entitlement; `subject` для адресных — fp или id права/заказа; `expires_at` — минимум политики и срока аренды/подписки.
- `BlobId` = SHA-256 всего зашифрованного файла `VAULTBLOB1`.
- Пакет доступа: `VideoAccessPackage { manifest, policy, grant, locators }`, `PACKAGE_KIND="vault_video_access"`.
- Ссылка: `sfera://video/<video_id>#<link_secret>`.
- Оффер покупки: `sfera://video/<video_id>?offer=<owner_fp>:<price_kopecks>:<days>`; цену/срок всё равно сверяет владелец по SKU.
- Медиа-протокол: `sfera-media://localhost/video/<video_id>/<blob_id>` (Range 206/416/404).
- `VAULTBLOB1`: зашифрованный блоб; расшифровывается только Range-диапазон в Rust.

## 4. Права

- `Public` — грант `Public` (ключ открыт осознанно); `Unlisted` — link grant; `Password` — Argon2id-обёртка; `Contacts/Spheres/Selected/Subscribers` — адресные PQ-гранты.
- `paid_required`/`Subscribers` — paid entitlement: грант выдаётся только по действующему праву или оплаченному заказу; ключ упаковывается адресно.
- Смена видимости/пароля/срока после публикации → новый `video_id` (`previous_policy_hash`), старые гранты/ссылки инвалидируются, блобы остаются, SKU и locators переносятся.
- Политика полученной записи неизменяема (`received video policy cannot be changed`).
- Отзыв: `revoke_grant`/`revoke_subject` убирает будущие выдачи; уже скачанное не отзывается (честная граница E2E).

## 5. Платный доступ (Phase 5.3)

1. Владелец задаёт SKU (`social_video_sku_set`): цена в копейках, срок в днях (0 — навсегда).
2. Витрина (`social_video_offers`) отдаёт свои видео с активным SKU и offer-ссылку.
3. Покупатель создаёт заказ по ссылке (`social_video_order_from_offer`): позиция `video:<id>:<days>`, заказ доставляется владельцу.
4. Фоновая задача владельца раз в 30 с (`auto_grant_video_orders`): принимает и выставляет счёт по цене SKU; после `Paid` + принятой квитанции выдаёт адресный PQ-грант (`subject=order_id`, срок `now + days*86400`) и ставит доставку в outbox.
5. Повторный claim идемпотентен (`grant_by_subject`): один платёж/право — один грант.
6. Отзыв/возврат: `social_video_revoke_order` убирает гранты с `subject=order_id`; возвращённый заказ не признаётся покупкой.

## 6. Модерация и закон

- Blocklist авторов/видео — локально (`blocklist.json`), входящие от заблокированных скрываются.
- Жалоба `VideoReportV1` подписывается репортёром и уходит владельцу шифрованным конвертом (или JSON вручную); общий inbox проверяет подпись и владельца.
- Владелец может отклонить жалобу или удалить своё видео (`social_video_report_moderate`).
- Централизованной очереди жалоб, сканирования контента и серверного удаления чужих видео нет.

## 7. Реплики (Phase 6.3)

- Владелец подписывает `ReplicaPermissionV1` (список fp/`sfera-storage`); разрешение уходит контактам шифрованным конвертом, реплика сохраняет его в `replicas.json`.
- Реплика получает только шифротекст; ключ и права — через обычный грант.

> Эфиры (live-стриминг) — отдельный протокол и план: `docs/design/video-streaming.md` (Phase L0–L7); VOD-крейты и формат этого документа он не меняет.

## 8. Хранение и офлайн

- Настройки видео-хранилища отдельно от общего store (`video-storage`): устройство / API пользователя / Sfera Storage / релейный кеш «relay» (Pro).
- Пресет `relay` (26.12.2026): адаптер `storage-relay` (крейт `sfera/crates/storage-relay`, `BlobStore` поверх `/relay/video/*`: тикеты put/get/delete на каждую операцию, PUT/GET/DELETE чанка, Range, `stat` через `Range: bytes=0-0`), проходит `storage-conformance::run` на in-process заглушке релея. Каталог (`storage-providers`: `StoreKind::Vault`, `AuthKind::Token`, range=true, max 32 МиБ) + фабрика (`build_store("relay", …)`) + `video-storage` (validate требует url, needs_secret=true). Секрет — read-токен подписки: `social_video_storage_set` при пустом секрете берёт `LicenseGrant.token` активной лицензии (руками токен не копируют); явный секрет главнее.
- Фоновая репликация раз в 30 с догружает недостающие блобы и locators; удаление видео удаляет запись, блобы, locators, позицию, SKU, реплики.
- Прогрессивный MP4 (`<профиль>-mp4`) играется через Range; позиция просмотра сохраняется на `pause`/`ended`.

## 9. Локальная статистика и обслуживание

- `VideoOwnerItemDto` отдаёт `grants_count` и `active_grants` (не истёкшие по `expires_at`); UI показывает «доступов: активных/всего».
- Локальный счётчик просмотров и досмотров: `video-store` держит `views.json` (0600, `video_id → {views, completions}`; старый формат «число» читается как `views` и при записи обновляется); `social_video_play`/`inbox_play` увеличивают `views` при открытии плеера (ошибка записи не мешает показу), `social_video_view_complete` (событие `ended` плеера) увеличивает `completions`; `VideoOwnerItemDto.views/completions` отдают значения, UI показывает «просмотров: N · досмотров: M». При смене политики оба счётчика переносятся на новый `video_id`, при удалении видео — удаляются. ПДн нет: только счётчики на устройстве.
- Сводка аналитики: `video_store::totals_for` складывает счётчики по списку видео; команда `social_video_stats` отдаёт `VideoStatsDto {videos, views, completions}` (только свои локальные записи), UI показывает строку «Сводка: видео N · просмотров X · досмотров Y».
- Мост UI↔Rust: `videoPositionGet/videoPositionSet/videoViewComplete` объявлены в `src/ui/bridge.js` (раньше позиции вызывались из `app.js`, но в мосту отсутствовали — сохранение/восстановление позиции молча не работало; исправлено 23.12.2026).
- Полнота моста (23.12.2026): в `src/ui/bridge.js` добавлены 32 отсутствовавшие видео-команды, которые `app.js` уже вызывал (`videoOffers/videoOrders/videoOrderInvoice/videoOrderFromOffer/videoGrantForOrder/videoGrantPaidOrders/videoRevokeOrder/videoSkuSet/videoSkuGet/videoSkuClear/videoIssueEntitlement/videoStorageGet/videoStorageSet/videoCatalog/videoUpdateVisibility/videoReplica*/videoBackup*/videoBlock*/videoReport*`); до этого вызовы падали `TypeError` в рантайме (моки UI-тестов этого не видели). Тест `tests/ui/bridge.mjs` теперь сверяет: (1) каждый `bridge.*` из `src/ui/*.js` есть в мосте; (2) каждая команда из `COMMANDS` есть в Rust (`fn <name>`).
- Сводка владельца в UI считается локально из DTO: видео/входящие/офферы/заказы/доступы/жалобы; серверных счётчиков и ПДн нет.
- UI раздела видео обновляет списки раз в 30 с; таймер снимается при размонтировании.
- Удаление видео удаляет запись, блобы, locators, позицию, SKU, реплики, оффер реплики, жалобы и `grant_recipients`; если у видео были реплики — им отправляется неактивное разрешение.
- Обновление оффера после фоновой репликации: `social_video_replicate_pending` при `uploaded > 0` пересобирает и пересылает оффер (`build_replica_offer_at` → `send_replica_offer`) всем своим видео с активным разрешением на реплики (`replica_offer_refresh_ids`: только `!received`, `active`); иначе держатель реплики не догрузит новые/заменённые шифроблобы.
- `social_video_sku_clear` убирает SKU (видео уходит из витрины); `social_video_block_video/unblock_video` — локальный blocklist видео.

## 10. Проверки

- `cd sfera && npm run test:contract` (включая `video-boundary-check.mjs`, UI-смоуки `tests/ui/video*.mjs`).
- `cd sfera && npm run build`.
- Rust: `cargo test -p video-*`, `cargo test -p social-ffi video::`.
- Наборы мутаций Vault: `node scripts/rust-mutation-gate.mjs --set rust-video-<name>`.


## 11. Реплики: детали реализации

- Владелец: `social_video_replica_set` подписывает `ReplicaPermissionV1`, собирает
  `ReplicaOfferV1` (разрешение + манифест + политика + locators) и отправляет
  конвертом каждому разрешённому связанному контакту; `sfera-storage` — без конверта.
- Реплика принимает оффер только если её отпечаток есть в `allowed` (или
  `sfera-storage`), проверяет подписи/политику/manifest_id, сохраняет
  `replica_offers.json`.
- `social_video_replica_fetch` тянет только шифроблобы через `BlobStore`,
  проверяет `SHA-256(bytes) == blob_id`, складывает в локальные `video/blobs`,
  сохраняет locators; ключа и прав не получает.
- Отзыв: владелец шлёт неактивное `ReplicaPermissionV1`; реплика удаляет
  скачанные шифроблобы, locators, оффер и разрешение.


## 12. Релейный кеш шифрованных сегментов (Phase 6.1)

- Крейт `vault-relay::video_chunks` + роуты релея: `POST /relay/video/ticket`,
  `PUT|GET|DELETE /relay/video/chunk/<blob_id>?ticket=…`. Сервер видит только
  шифроблобы (`VAULTBLOB1`) и их адрес — SHA-256 зашифрованного файла; ключа
  видео на сервере нет.
- Тикет выписывается по read-токену (`Authorization: VaultRelay <токен>`),
  канальные токены отклоняются. TTL 120 с; `put` одноразовый, `get` можно
  повторять в пределах TTL (плеер делает несколько Range).
- Удаление (`delete`, 26.12.2026): одноразовый тикет `delete`; блоб и запись
  квоты удаляются, ответ `{ok, blob_id, freed}`; отсутствующий блоб — 404,
  повторный тикет — 409. Нужно для клиентского провайдера хранилища «relay»
  (контракт `BlobStore`: после `delete` блоб не находится, квота вернулась).
- Загрузка (`put`): сервер сверяет `SHA-256(тело) == blob_id` (иначе 400),
  лимит сегмента 32 МиБ (413), общая квота кеша 1 ГиБ по умолчанию (507),
  запись атомарная (tmp + rename), файлы 0600. Повторная загрузка того же
  блоба идемпотентна и квоту не удваивает.
- Выдача (`get`): 200 целиком или 206 Range (`bytes=start-end`, `start-`,
  `-N`), 416 на неверный диапазон, 404 если блоба нет; без тикета или с
  тикетом на другой blob — 403; просроченный тикет — 410; использованный
  put-тикет — 409.
- Включение: `VAULT_RELAY_VIDEO_CACHE=<каталог>` (без него роуты отвечают
  503), `VAULT_RELAY_VIDEO_CACHE_BYTES` — квота. **26.12.2026 включён на проде**:
  каталог `~/vault-relay/video-cache` (0700), квота 1 ГиБ; без тикета DELETE
  отвечает 403 (роут живой).
- Клиентский locator «relay»: адаптер и пресет есть (см. §8); осталось — выбор
  пресета в APK-сборке и приёмка на устройстве (0.2.0 на модерации RuStore).
- Проверки: `cd vault-relay && cargo test` (юниты `video_chunks` + HTTP-тесты
  релея: тикет обязателен, чужой blob не отдаётся, Range, лимиты).
