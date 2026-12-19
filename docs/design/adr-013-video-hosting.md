# ADR-013: Распределённый видеохостинг и права владельца видео

**Дата:** 19.12.2026
**Статус:** принято для реализации (Phase 0–1)
**Связано:** ADR-006 (социальное ядро local-first, `VAULTBLOB1`, аудитории/эпохи), ADR-005 (границы сервисов), `docs/design/MONETIZATION-AND-COMPETITIVENESS.md`, план `.hermes/plans/2026-12-19_150224-video-hosting-plan.md`.

## Контекст

Sfera уже умеет хранить шифрованные файлы чанками `VAULTBLOB1` (`sfera/crates/social-media`),
выдавать ключи аудиториям с эпохами (`social-audience`) и адресно доставлять их PQ-hybrid
конвертами (`social-delivery`), а также проверять прав доступа чистой функцией
(`social-rights`). `feature-service-map` называет `videohost` вторым будущим сервисом и
требует, чтобы решения о формате видео жили в Rust до появления сервиса.

Аналоги (исследование 19.12.2026, первичные источники):

- **PeerTube**: `VideoPrivacy` = PUBLIC/UNLISTED/PRIVATE/INTERNAL/PASSWORD_PROTECTED;
  отдельная таблица паролей на видео с ротацией; `VideoEmbedPrivacyPolicy` =
  ALL_ALLOWED/ALLOWLIST/REMOTE_RESTRICTIONS/DISABLED + список доменов; при смене
  приватности файлы физически переносятся между private/public-каталогами/меняются ACL;
  HLS + WebTorrent P2P + зеркала-инстансы через ActivityPub.
- **MediaCMS**: public/private/unlisted + прямые `MediaPermission` (Viewer/Editor/Owner) +
  RBAC по категориям; порядок public → owner → direct → RBAC; «default to private».
- **LBRY SDK / Odysee**: контент-адресуемые блобы, blob exchange с оплатой, DHT; подписанные
  claim'ы (STREAM/CHANNEL/COLLECTION/REPOST), но блокчейн-реестр избыточен для приватных видео.
- **Mux / Cloudflare Stream / Bunny Stream**: signed playback (JWT/signing keys, expiration,
  Referer/User-Agent/origin ограничения, отзыв ключей), отдельные права на скачивание и embed;
  DRM — отдельный продукт, несовместимый с E2E по умолчанию.
- **YouTube / Vimeo**: понятные Public/Unlisted/Private + выбранные люди + password/domain
  embed/SSO/revoke; но серверная ACL доверяет серверу и требует центрального хранения.

Вывод: копировать серверную ACL нельзя — наш сервер не должен видеть контент. Доступ должен
быть **криптографическим**: ключ видео + подписанный грант владельца; сервер/релей/чужое
облако видят только шифроблоки.

## Решение

1. **Контент:** видео шифруется на устройстве владельца чанками `VAULTBLOB1`; каждый
   рендишен/сегмент — отдельный шифроблок с Range-доступом. Хранилище — устройство владельца,
   его WebDAV/S3/Яндекс или платный Sfera Storage. Сервер контента не хранит.
2. **Манифест:** подписанный владельцем `VaultVideoManifestV1` описывает рендишены, сегменты,
   миниатюры, субтитры, главы и `policy_hash`; `video_id` — хеш канонического манифеста.
3. **Права:** чистая функция `video-policy::evaluate` (Rust, без I/O) решает по
   `VideoPolicy` + `ViewerContext`; JS только показывает результат.
   Видимость: `public`, `unlisted` (ссылка), `contacts`, `spheres`, `selected`, `private`.
   Возможности: `view/download/embed/comment/react/share_link`; роли владельца/редактора —
   отдельно. Ограничения: пароль, платный entitlement, срок, allowlist origin для embed.
4. **Грант:** доступ выдаётся `VideoGrantV1`: ключ рендишена/файла заворачивается через
   PQ-hybrid (`social-delivery`) адресату, через Argon2id для пароля, через link-HKDF для
   unlisted-ссылки или через entitlement для оплаты. Релей только подтверждает оплату и
   подписывает entitlement; ключ выдаёт устройство владельца.
5. **Отзыв:** смена политики/пароля/состава ротирует ключ/эпоху и инвалидирует старые гранты
   для новых выдач. Уже скачанную копию отозвать нельзя — это честно пишется в UI и оферте.
   DRM (Widevine/FairPlay/PlayReady) для приватного E2E-контента не используется.
6. **Транскод:** по умолчанию локальный (FFmpeg на устройстве владельца); удалённый
   «доверенный транскодер» — только явный opt-in с предупреждением, что ключ на время задачи
   покидает устройство. На Android без транскода публикуется оригинал.
7. **Доставка:** сначала HTTP Range из хранилища через `sfera-media://video/...` (Rust
   расшифровывает и отдаёт Range), затем — опционально релейный кеш шифрованных сегментов,
   зеркала и P2P (WebRTC) с проверкой SHA-256. Live — позже через существующий `room_sfu`.
8. **Публичный каталог** — только opt-in, после готовности жалоб/blocklist/правил; веб-зритель
   без установки получает ключ только для public/unlisted/password/paid (в браузере ключ у
   клиента — это честно), приватные E2E-видео — только в приложении.
9. **Монетизация:** платный доступ/аренда/подписка через существующий веб-чекаут ЮKassa и
   claim; без подписок с привязкой карты; комиссия/выплаты третьим лицам — после ИП/ООО.

## Последствия и границы

- Новые Rust-крейты: `video-policy` (сейчас), затем `video-manifest`, `video-grant`,
  `video-transcode`. FFI/UI — после них; JS-фичи объявляются в `feature-service-map` только
  вместе с файлами (гейт не терпит «призраков»).
- Гейты: `cargo test -p video-policy`, мутационный набор `scripts/rust-mutations/sets/video-policy.mjs`
  (в `gate:rust-mutations`), `npm run test:contract`, `npm run build` Sfera; Vault-гейты — если
  меняется Vault.
- Риск/цена: локальный транскод медленный на телефоне; публичный каталог требует модерации;
  отзыв не абсолютен; веб-плеер не даёт E2E-гарантии. Всё это фиксируется в UI/документации,
  а не замалчивается.

## План реализации

См. `.hermes/plans/2026-12-19_150224-video-hosting-plan.md` (Phase 0–8, тесты, команды,
клиентский план привлечения). Текущий срез: Phase 0 (этот ADR) + Phase 1 (`video-policy`).

## Градация доступа (дополнено 19.12)

В `video-policy` есть все уровни: `public` (всем), `unlisted` (по ссылке), `contacts` (все контакты), `spheres` (выбранные сферы), `selected` (выбранные контакты по fp), `subscribers` (подписчики канала `channel_id`, контекст `ViewerContext.subscribed_channels`), `private` (только владелец). Поверх видимости — ограничения: пароль, оплата/entitlement, срок; capability-права view/download/embed/comment/react/share_link; блокировка сильнее любой видимости. `VideoPolicy::hash()` связывает манифест и гранты с точной политикой; смена правил меняет хеш и закрывает старые гранты для будущих выдач.
