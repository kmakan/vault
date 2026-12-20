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
- **Блокер лицензии**: `sfera/Cargo.toml` сейчас `license = "Proprietary"`;
  для F-Droid нужно сменить на FLOSS (например, `AGPL-3.0-or-later`, как корневой
  `LICENSE`) и проверить отсутствие проприетарных crate/плагинов.
- Сборка: Tauri 2 + Rust/NDK (`openssl` vendored), Gradle; нужен рецепт
  `fdroiddata` и проверка на сборочном сервере F-Droid (в т.ч. доступен ли там
  Rust/cargo для Tauri; при необходимости — шаг `prebuild` с cargo/NDK). Метаданные:
  описание, скриншоты, категория, анти-фичи, changelog.
- Видео и криптография остаются в Rust-крейтах; сервер не требуется, что
  соответствует F-Droid-модели «приложение без обязательного сервиса».

## Практический порядок (как дополнительный канал)

1. Sfera: решить лицензию (AGPL-3.0-or-later), собрать чистый релиз и подготовить
   `fdroiddata`-метаданные; после проверки — заявка в F-Droid.
2. Vault: сделать `foss` flavor без Firebase/Google Services, затем рецепт
   `fdroiddata`.
3. RuStore/NashStore/сайт остаются основными каналами; в приложениях добавлены
   кнопки «Установить Sfera»/«Установить Vault» со ссылками на сайт/магазины.
   F-Droid добавляется рядом, когда будет готова FOSS-сборка.
