# Публикация Vault и Sfera в F-Droid (проверено по первоисточникам)

Дата: 21.12.2026. Проверено: `https://f-droid.org/en/docs/Inclusion_Policy/` и
`https://f-droid.org/en/docs/Submitting_to_F-Droid_Quick_Start_Guide/`.

Это **дополнительный канал** рядом с RuStore, NashStore и сайтом, а не замена и не
обязательный переход для пользователей. F-Droid — репозиторий **свободного ПО,
которое он собирает из исходников**, а не зеркало готовых APK из других магазинов.

## Что требует F-Droid (Inclusion Policy)

- **Только FLOSS**: приложение должно быть свободным/открытым (GPL/Apache и т.п.);
  F-Droid проверяет лицензию, доступность исходников и собирает из исходников.
- **Запрещены проприетарные трекеры и сервисы**: Google Play Services, Firebase,
  Crashlytics, проприетарные рекламные/аналитические SDK. Для зависимостей вроде
  push нужен FLOSS-вариант или отдельная сборка (build flavor) без них.
- **Сборка из исходников**: нужны рецепт сборки (metadata в `fdroiddata`) и
  воспроизводимость; F-Droid подписывает APK своим ключом. Это значит, что
  F-Droid-сборка — **отдельная подпись** с тем же package name: она не встанет
  поверх версии из RuStore/NashStore/сайта без переустановки. Это нормально для
  дополнительного канала: пользователь выбирает один источник, RuStore/NashStore/
  сайт продолжают работать как раньше.
- **Минимум данных и прозрачность**: проприетарные сервисы и скрытая телеметрия
  несовместимы с политикой.

## Vault

- Лицензия репозитория: **AGPL-3.0** (`LICENSE`) — FLOSS-требование выполнено.
- **Блокер**: Android-сборка использует `com.google.gms.google-services` и
  `com.google.firebase:firebase-messaging` (FCM push), а также Firebase
 MessagingService/MainActivity. Это запрещено политикой F-Droid.
- Что нужно: отдельный **foss build flavor** без google-services/Firebase и без
  FCM; push-уведомления через UnifiedPush/ntfy (уже поддерживается в приложении)
  либо работа без системного push; проверить, что APK flavor не содержит
  `com.google.firebase`/`com.google.android.gms` в зависимостях и DEX.
- После этого — рецепт сборки в `fdroiddata` (Tauri + Gradle + Rust/NDK),
  отдельный package/подпись F-Droid.

## Sfera

- Firebase/Play Services в Android-части **не обнаружены** (Material Components —
  Apache-2.0).
- **Лицензия**: `sfera/Cargo.toml` и `sfera/src-tauri/Cargo.toml` переведены с
  `Proprietary` на `AGPL-3.0-or-later` (как корневой `LICENSE`); осталось проверить
  отсутствие проприетарных crate/плагинов и подготовить `fdroiddata`.
- Сборка: Tauri 2 + Rust/NDK (`openssl` vendored), Gradle; нужен рецепт
  `fdroiddata` и проверка на сборочном сервере F-Droid (в т.ч. доступен ли там
  Rust/cargo для Tauri; при необходимости — шаг `prebuild` с cargo/NDK). Метаданные:
  описание, скриншоты, категория, анти-фичи, changelog.
- Видео и криптография остаются в Rust-крейтах; сервер не требуется, что
  соответствует F-Droid-модели «приложение без обязательного сервиса».

## Практический порядок (как дополнительный канал)

1. Sfera: лицензия обновлена (AGPL-3.0-or-later), `fastlane/metadata/android/{ru-RU,en-US}` добавлены; собрать чистый релиз и подготовить
   `fdroiddata`-метаданные; после проверки — заявка в F-Droid.
2. Vault: сделать `foss` flavor без Firebase/Google Services, затем рецепт
   `fdroiddata`.
3. RuStore/NashStore/сайт остаются основными каналами; в приложениях добавлены
   кнопки «Установить Sfera»/«Установить Vault» со ссылками на сайт/магазины.
   F-Droid добавляется рядом, когда будет готова FOSS-сборка.

## Черновик метаданных fdroiddata

- `sfera/fdroid/com.vault.sfera.yml` — черновик рецепта для `fdroiddata`
  (`RepoType: git`, `subdir: sfera/src-tauri/gen/android`,
  `gradle: [assembleUniversalRelease]`, `prebuild` ставит npm-зависимости и
  собирает фронт). Требует проверки на сборочном сервере F-Droid: наличие
  Rust/cargo, Node/npm, Android NDK и воспроизводимость.
- `sfera/fdroid/README.md` — что проверить до отправки.

## Автопроверка Sfera

- `cd sfera && npm run foss-check` — проверяет FLOSS-лицензию, отсутствие
  Firebase/GMS/MLKit в Android-конфиге и наличие fastlane-метаданных.
- `npm run test:contract` и `npm run build` остаются обязательными.

## Выбор пользователя и уведомления (решение 21.12.2026)

Google-уведомления (FCM) остаются в основных каналах: RuStore, NashStore, Google
Play и APK с сайта. F-Droid не может включать FCM/Google Play Services в основной
репозиторий, поэтому выбор строится так:

1. **Основная сборка (FCM + возможность без Google):** в настройках уведомлений
   пользователь выбирает «Google (FCM)» или «Без Google (ntfy/UnifiedPush)»;
   по умолчанию — FCM, если на устройстве есть Google Play Services, иначе ntfy.
   Оба пути уже есть в Android-коде (FCM-сервис и ntfy-поток foreground-сервиса);
   нужно оформить явный переключатель, проверку доступности и статус.
2. **F-Droid-сборка (FOSS flavor):** только ntfy/UnifiedPush, без Firebase/GMS;
   пользователь, которому нужны Google-пуши, ставит основную сборку из
   RuStore/NashStore/Play/сайта. Пользователь F-Droid сознательно выбирает
   полностью свободный вариант.
3. **Наш APK/сайт при желании:** можно выложить обе сборки (обычную и FOSS), чтобы
   выбор был и вне магазинов; основной канал продаж и массовый пользователь не
   теряют FCM.

Совместимость обновлений: package/applicationId/versionCode и ключ подписи общие;
при одинаковой подписи переход между вариантами установкой APK поверх сохраняет
данные (пути `~/.vault`/`filesDir` не меняются). F-Droid-сборка с собственной
подписью F-Droid потребует переустановки при переходе с других каналов; для
бесшовности — reproducible upstream-signed APK.

Вывод: F-Droid не заменяет FCM и не делается основным каналом; это дополнительный
FOSS-вариант для тех, кто сам выбирает жизнь без Google. Основная конкурентоспособность
(включая быстрые фоновые уведомления) сохраняется в RuStore/NashStore/Play/сайте.

## Проверка артефактов 21.12.2026

- Sfera 0.2.0 APK (`sfera-0.2.0.apk`) не содержит классов/строк
  `firebase`, `gms`, `play-services`, `mlkit` — по этому признаку FOSS-сборка
  чистая (Metal/Material — Apache-2.0).
- Vault Android использует `google-services` + `firebase-messaging`; без
  отдельного `foss` flavor APK для F-Droid не подходит.
- Точка отката до F-Droid-экспериментов: tag `pre-fdroid-2026-12-21`,
  ветка `backup/pre-fdroid-2026-12-21`, notice
  `~/Notes/Projects/mailcipher/ROLLBACK-PRE-FDROID-2026-12-21.md`.

## Решение 21.12.2026: монетизация, усилия, обновления

### Поможет ли монетизации

- F-Droid — **не основной канал продаж**: в основном репозитории нет биллинга/платежей,
  а аудитория ориентирована на свободное ПО и приватность; конверсия в платные
  функции здесь ожидаемо ниже, чем в RuStore/NashStore/Play.
- Но аудитория **хорошо совпадает с позиционированием** Vault/Sfera (без
  обязательного сервера, ключи у пользователя, без рекламы и трекеров) — F-Droid
  даёт доверие и дополнительный приток пользователей, а не быстрый доход.
- Ограничения для оплаты: платёжные/облачные сервисы могут получить пометку
  anti-feature (Non-Free Network Services), а ссылки на RuStore/Play в FOSS-сборке
  лучше заменять на сайт/F-Droid; поэтому касса остаётся на сайте/релее, как сейчас.

### Стоит ли усилий

- **Да, но как дополнительный канал и не в ущерб RuStore/NashStore/сайту.** Начать
  со **Sfera** (нет Firebase/Play Services, меньше зависимостей): сменить лицензию
  на FLOSS (AGPL-3.0-or-later), подготовить `fdroiddata`-метаданные и проверить
  сборку Tauri/Rust на сборочном сервере F-Droid.
- **Vault** — вторым этапом: нужен отдельный `foss` flavor без
  `google-services`/`firebase-messaging` (push через UnifiedPush/ntfy) и проверка,
  что в APK нет Firebase/GMS. Это заметная инженерная работа, но она не блокирует
  текущие магазины/сайт.
- Критерий продолжения: после публикации Sfera измерить установки/отзывы/переходы
  на сайт; если канал не даёт пользователей — не тратить силы на Vault FOSS flavor.

### Обновления и совместимость

- Требования к обновлениям внутри канала те же, что уже закреплены правилом №9:
  тот же `applicationId`, монотонный `versionCode`, стабильные пути данных
  (`~/.vault`, `filesDir`, `shared_prefs`) — тогда обновление сохраняет данные.
- **Если F-Droid подписывает своим ключом**: это отдельная подпись с тем же
  package; обновления внутри F-Droid работают, но переход RuStore/NashStore/сайт →
  F-Droid требует переустановки (подписи не совпадают). Это допустимо как
  отдельный канал, но пользователю нужно явно объяснить.
- **Предпочтительный путь для бесшовных обновлений**: reproducible build + публикация
  upstream-signed APK (F-Droid Reproducible Builds: `Binaries`/`binary`,
  `AllowedAPKSigningKeys`; можно публиковать developer-signed или оба варианта).
  Тогда F-Droid отдаёт APK с нашей release-подписью, и обновление совместимо с
  RuStore/NashStore/сайтом. Цена — добиться бит-в-бит воспроизводимости
  Tauri/Rust-сборки (pinned Rust/NDK, `CARGO_TARGET_DIR`, `SOURCE_DATE_EPOCH`,
  флаги vendored OpenSSL, одинаковые пути; см. F-Droid Reproducible Builds docs).
- Практическое решение: сначала F-Droid-канал Sfera с F-Droid-подписью (быстрее
  проверить спрос), параллельно — работа над воспроизводимостью; при успехе
  перейти на upstream-signed APK, чтобы обновления были едиными для всех каналов.
