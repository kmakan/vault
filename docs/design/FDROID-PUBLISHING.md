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

## Глубокое исследование 21.12.2026: сборка, уведомления, выбор

### Сборочный сервер F-Droid (первоисточники)

- `f-droid/fdroidserver/buildserver/Dockerfile` (Debian trixie) ставит Android
  SDK/NDK и Gradle, но **не ставит Rust/cargo и Node/npm**; в
  `Submitting_to_F-Droid_Quick_Start_Guide` сказано, что при отсутствии готовых
  рецептов шаги можно описать вручную через `sudo`/`prebuild`/`build`.
  Проверено в Docker-образе `registry.gitlab.com/fdroid/fdroidserver:buildserver`
  (21.12): `rustc`, `cargo`, `node`, `npm` отсутствуют; Java/Gradle/sdkmanager
  и Android SDK/NDK есть; в Debian trixie доступны `rustc/cargo 1.85.1`,
  `nodejs 20.19.2`, `npm 9.2.0` (через `sudo apt-get`).
  **Важно:** Debian `rustc 1.85.1` содержит только host-target
  `x86_64-unknown-linux-gnu`; `aarch64-linux-android` в нём нет. Проверено в Docker
  21.12: `apt-get install rustup nodejs npm` + `rustup default stable` (скачал
  rustc 1.100.1) + `rustup target add aarch64-linux-android` работают; PATH во
  время сборки — `$HOME/.cargo/bin:$PATH`. Рецепты переведены на этот вариант;
  `apt-get install rustc cargo` самого по себе недостаточно. Для воспроизводимости
  версию Rust стоит закрепить (toolchain pin) после проверки на buildserver.
  В базовом образе также нет `make/gcc/clang/pkg-config/perl/cmake`; в `sudo`
  рецептов добавлены `build-essential pkg-config perl cmake libssl-dev` для
  C-зависимостей Rust (openssl-src, opus, cc).
  Дополнительно в Docker-образе: `/etc/profile.d/bsenv.sh` задаёт только
  `ANDROID_HOME=/opt/android-sdk` и `LC_ALL=C.UTF-8`, а каталоги
  `/opt/android-sdk/{build-tools,platforms,ndk}` пусты; `NDK_HOME` не задан.
  Настоящий buildserver должен предоставить NDK (или рецепт/шаг сборки должен
  выставить `ANDROID_NDK_HOME`/`NDK_HOME` на установленный NDK); в
  `sfera/scripts/build-fdroid.sh` и `vault-desktop/scripts/build-vault-foss.sh`
  добавлено автоопределение NDK (`$ANDROID_HOME/ndk/<версия>`) и PATH
  `$HOME/.cargo/bin`; проверить на настоящем buildserver. `LC_ALL=C.UTF-8` также подтвердил необходимость правок,
  независимых от локали (formatTimeLabel, портативные смоуки).
  Значит для Tauri-приложения (Sfera/Vault) рецепт должен сам обеспечить
  Rust/Node-тулчейн (и NDK-переменные), а сборка — быть проверена на настоящем
  buildserver. Это главный технический риск F-Droid-канала, а не лицензия.
- Tauri Gradle-проект содержит rust-плагин (`id("rust")`), но версия
  `tauri.properties` и фронтенд-ассеты должны быть собраны до `assembleRelease`.
  **Локальная проверка 21.12:** прямой `./gradlew :app:assembleUniversalRelease`
  падает: плагин запускает `npm run tauri android android-studio-script ...` и
  требует `.tauri/cli-options-server.json`, т.е. активный `tauri android build`.
  Черновик рецепта Sfera теперь использует `build: npx tauri android build --apk
  --target aarch64` (не `gradle:`), `subdir: sfera`; на buildserver остаётся
  проверить Rust/Node/NDK и `@tauri-apps/cli`. Локально эта команда рецепта уже
  проверена 21.12: EXIT=0, собран `app-universal-release-unsigned.apk` (36 МБ),
  два последовательных запуска дали одинаковый SHA-256 (`f81bc40a…` — сигнал
  воспроизводимости, проверить на чистом кэше/buildserver).
- F-Droid Reproducible Builds поддерживает `Binaries`/`binary` и
  `AllowedAPKSigningKeys`: можно публиковать upstream-signed APK (или оба
  варианта), если сборка воспроизводима бит-в-бит. Это единственный способ
  сохранить единые обновления между F-Droid и RuStore/NashStore/сайтом при
  разных подписях; при собственной подписи F-Droid переход между каналами —
  переустановка.

### Уведомления: FCM, ntfy, UnifiedPush

- **FCM** работает только при наличии Google Play Services; в основном
  репозитории F-Droid `google-services`/`firebase-messaging` запрещены
  (проприетарные зависимости). Поэтому F-Droid-сборка Vault не может содержать
  FCM-код.
- **ntfy**: в Vault уже есть два пути — внешний ntfy-клиент по ссылке
  `ntfy://ntfy.vault-msg.ru/<topic>` (после регистрации на релее) и ntfy-поток
  в `VaultForegroundService` (`pushModeStart`) для работы без FCM. ntfy —
  свободный клиент/сервер; на Android для фоновых пушей нужен установленный
  ntfy-клиент или foreground-сервис, что расходует батарею и может зависеть от
  ограничений Doze/OEM.
- **UnifiedPush**: стандарт для пушей без Google; приложение не держит свой
  стрим, а просит «дистрибьютор» (например ntfy) доставить пуш. Требует
  установленного дистрибьютора; FOSS-совместим; даёт пользователю выбрать
  транспорт (свой ntfy/другой дистрибьютор), но не является частью FCM.
- Вывод по уведомлениям: FCM остаётся основным в коммерческих сборках; ntfy/
  UnifiedPush — осознанный выбор для F-Droid/FOSS-сборки и для пользователей без
  GMS. В основной сборке имеет смысл переключатель «Google (FCM) / без Google
  (ntfy/UnifiedPush)» с проверкой доступности и честным статусом; в F-Droid
  сборке — только второй режим.

### Матрица сборок

| Сборка | Канал | Push | FCM | FOSS |
|---|---|---|---|---|
| Основная | RuStore/NashStore/Play/сайт | FCM по умолчанию + ntfy-переключатель | да | нет (Firebase) |
| FOSS flavor | F-Droid/сайт | ntfy/UnifiedPush | нет | да |
| Сайт (опционально) | сайт | обе по выбору пользователя | зависит от flavor | — |

### Что это значит для конкурентоспособности

- Массовый пользователь в RuStore/NashStore/Play получает быстрый FCM и не
  теряет ничего; выбор FOSS — для тех, кто сам отказывается от Google, и не
  ухудшает основной продукт.
- F-Droid-канал не должен блокировать руStore/NashStore/сайт и не является
  основным источником монетизации; сначала Sfera (её FOSS-сборка проще), затем по
  спросу — Vault FOSS flavor.

### Портативность сборки (проверено в Docker 21.12)

- Скрипты смоуков `vault-desktop/scripts/*-smoke.mjs` переведены с абсолютных
  путей `/home/maksim/whisper/...` на `import.meta.dirname`/`URL(..., import.meta.url)` —
  иначе на buildserver `npm run build` падал с ENOENT.
- `build-vault-foss.sh` ищет `android-env.sh` относительно себя, а не по
  абсолютному пути.
- `formatTimeLabel` теперь использует `hour12: false` — в окружении с LANG=C
  прежний `toLocaleTimeString([], ...)` давал `HH:MM AM/PM` и валил смоук
  `message-format`; локально `npm run build` и `LANG=C` смоук зелёные, а
  `LC_ALL=C.UTF-8 npm run build` для Vault и Sfera — EXIT=0.
- Docker-проверка Sfera: `npm ci` + `npm run build` на Node 20.19.2/npm 9.2.0 —
  EXIT=0 (и при `LC_ALL=C.UTF-8`); фронт собрался идентично локальному. Docker-проверка Vault: `npm ci` проходит; `npm run build` требует
  полный монорепозиторий (`vault-client`, `vault-relay`, `vault-core`, `sfera`...)
  и доступный `cargo` для rust-смоуков — это нормальный шаг перед Tauri-сборкой
  в рецепте.

### Черновик fdroiddata для Vault

- В оба черновика (`sfera/fdroid`, `vault-desktop/fdroid`) добавлен `sudo`-шаг
  `apt-get install -y rustc cargo nodejs npm` (Debian trixie) — иначе Tauri не
  соберётся в базовом образе buildserver; проверить на настоящем buildserver.
- `vault-desktop/fdroid/com.vault.vault.yml` — черновик рецепта Vault
  (`subdir: vault-desktop`, `build: bash scripts/build-vault-foss.sh`, unsigned
  APK без `VAULT_KEYSTORE`). Учтены все находки: barcode-scanner вне default,
  `src/foss`, FOSS-сборка без Firebase/GMS/MLKit.
- `vault-desktop/fdroid/README.md` — ограничения (QR-сканер отключён до zxing)
  и чек-лист проверки на buildserver.
- `vault-desktop/fastlane/metadata/android/{ru-RU,en-US}` — название, описания и
  changelog 1320; в `ru-RU/images/phoneScreenshots` — скриншоты из релиза 0.1.320; в описании честно указаны отличия FOSS-сборки (ntfy/классика,
  QR через выбор изображения).

### Следующие шаги (после этой фиксации)

1. Проверить `sfera/fdroid/com.vault.sfera.yml` на buildserver/Docker-образе
   F-Droid, зафиксировать `sudo`/`prebuild` для Rust/Node, добиться
   воспроизводимости и upstream-подписи.
2. Для Vault: отдельный `foss` flavor (без google-services/firebase), ntfy/
   UnifiedPush, общий `applicationId`/ключ подписи/versionCode; основной flavor
   оставить с FCM и добавить переключатель push-режима.
3. Гейт: сборки с FCM не попадают в F-Droid-ветку; FOSS-сборка проходит
   `foss-check`; проверить обновление между flavor при одной подписи.

## FOSS-сборка Vault (реализовано 21.12.2026)

- `vault-desktop/src-tauri/Cargo.toml`: `barcode-scanner` вынесен из `default`
  features; обычная Android-сборка передаёт его явно
  (`build-android-apk.sh --features barcode-scanner`), desktop-скрипт тоже.
- `VAULT_FOSS=1` (или `-PvaultFoss`) в `app/build.gradle.kts`: не применяется
  `google-services`, не подключается `firebase-messaging`, исходники
  `VaultFirebaseMessagingService` берутся из `src/foss` (заглушка без Firebase)
  вместо `src/fcm`; без `VAULT_KEYSTORE` release собирается unsigned.
- `scripts/build-vault-foss.sh`: на время сборки убирает
  `barcode-scanner:default` из `capabilities/android.json` (Tauri не принимает
  разрешение отключённого плагина), запускает
  `VAULT_FOSS=1 npx tauri android build --apk --target aarch64`, затем
  восстанавливает файл. QR-сканер в FOSS-сборке пока отключён; для него нужен
  FOSS-вариант (zxing).
- Проверено 21.12: FOSS-APK 25 МБ не содержит `firebase`, `gms`,
  `play-services`, `mlkit` (в dex — заглушка `FCM disabled in FOSS build`);
  обычная сборка с `--features barcode-scanner` по-прежнему содержит FCM и
  barcode-scanner. `update-compat-gate` обновлён под опциональную подпись, но
  по-прежнему требует release-ключ для обычных магазинных сборок.
- `vault-desktop/scripts/foss-check.mjs` (`npm run foss-check`) — исходная
  проверка FOSS-режима: barcode-scanner не в default features, gradle-переключатель
  `VAULT_FOSS`, заглушка `src/foss` без Firebase, наличие скриптов сборки/гейта.
- `scripts/check-foss-apk.py` — автогейт FOSS-APK: запрещает записи/классы
  `firebase`/`play-services`/`gms`/`mlkit` и требует заглушку
  `FCM disabled in FOSS build`; вызывается из `build-vault-foss.sh`.
- Проверено 21.12: две последовательные FOSS-сборки без ключа дали одинаковый
  SHA-256 unsigned-APK (`37c99c10…`) — ещё один сигнал воспроизводимости
  (нужна проверка на чистом кэше/buildserver).

## Порядок подачи

Краткий чек-лист подачи и обновлений — `docs/design/FDROID-SUBMISSION-GUIDE.md`.

## Отпечатки release-ключей (публичные сертификаты)

Для `AllowedAPKSigningKeys`/проверки upstream-signed APK:

- Vault release: `CN=Vault, OU=Nous, O=Nous, L=Moscow, C=RU`,
  SHA-256 сертификата `5e4a02bc137cba706f00c04d533d692ab1e8d5a0a7e903df281820286c4eed08`;
- Sfera release: `CN=Sfera, OU=Nous, O=Nous, L=Moscow, C=RU`,
  SHA-256 сертификата `cd24a849d19eff9bb1efe51cd4bf7d73daa09275b26676d356e6d4088a2225f6`.

Это не секреты (открытые сертификаты APK); приватные ключи не покидают
`~/.local/share/...` и в документацию/чат не попадают.
