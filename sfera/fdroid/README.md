# F-Droid metadata draft for Sfera

`com.vault.sfera.yml` — черновик метаданных для `fdroiddata`. Он НЕ отправлен и
требует проверки на сборочном сервере F-Droid:

1. Доступны ли там Rust/cargo, Node/npm и Android NDK для Tauri-сборки.
2. **Проверено локально 21.12:** прямой `./gradlew :app:assembleUniversalRelease`
   не работает: rust-плагин Tauri вызывает `tauri android android-studio-script`
   и требует запущенный `tauri android build` (`.tauri/cli-options-server.json`).
   Поэтому рецепт использует `build: npx tauri android build --apk --target aarch64`,
   а не `gradle: [assembleUniversalRelease]`. На buildserver нужно проверить
   наличие `@tauri-apps/cli` после `npm ci` и NDK-переменных.
3. Базовый образ buildserver (Debian trixie) не содержит Rust/Node; в Docker-
   образе проверено 21.12: доступны `rustc/cargo 1.85.1`, `nodejs 20.19.2`,
   `npm 9.2.0` через `sudo apt-get`; Android SDK/NDK/Gradle/Java уже есть.
   Нужно установить toolchain в `prebuild`/`sudo` и проверить политику F-Droid.
   **Локально команда рецепта проверена 21.12:** в окружении `android-env.sh`
   `npx tauri android build --apk --target aarch64` завершилась EXIT=0 и собрала
   `app-universal-release-unsigned.apk` (36 МБ). Два последовательных запуска
   дали одинаковый SHA-256 unsigned-APK (`f81bc40a…f00524`) — хороший сигнал
   воспроизводимости, но нужна проверка на чистом кэше/buildserver. Остаётся
   проверить на самом buildserver.
4. Воспроизводимость: `CARGO_TARGET_DIR`, `SOURCE_DATE_EPOCH`, pinned Rust/NDK,
   флаги vendored OpenSSL; цель — upstream-signed APK (см.
   `docs/design/FDROID-PUBLISHING.md`).

Локальная проверка перед отправкой: `cd sfera && npm run foss-check`,
`npm run test:contract`, `npm run build`.

## Toolchain в buildserver

`sudo` в рецепте ставит `rustc/cargo` (1.85.1) и `node/npm` из Debian trixie;
Android SDK/NDK/Gradle/Java уже есть в образе buildserver. Проверить сборку на
настоящем buildserver; при нехватке системных пакетов для Rust/OpenSSL добавить
их в `sudo` (apt-get install ...).

## Важно: Android-таргет Rust в buildserver

Проверено в Docker 21.12: Debian-пакет `rustc` 1.85.1 содержит только
`x86_64-unknown-linux-gnu` (`$sysroot/lib/rustlib`), без
`aarch64-linux-android`. Поэтому одного `apt-get install rustc cargo` НЕ достаточно:
проверено в Docker 21.12: `apt-get install rustup nodejs npm`, затем
`rustup default stable` и `rustup target add aarch64-linux-android` (скачался
rustc 1.100.1); в шаге build PATH=$HOME/.cargo/bin:$PATH. Рецепты уже так и
сделаны; проверить на настоящем buildserver и при необходимости закрепить
версию toolchain для воспроизводимости.

## Системные пакеты для Rust/C-зависимостей

В Docker-образе buildserver отсутствуют make/gcc/clang/pkg-config/perl/cmake; в рецептах `sudo` ставит `build-essential pkg-config perl cmake libssl-dev` вместе с rustup/nodejs/npm. Проверить на настоящем buildserver.

## Docker prebuild 21.12

`npm ci` + `npm run build` в образе buildserver (Debian trixie, node 20.19.2/npm 9.2.0) — EXIT=0; фронт собрался как локально. Полная Tauri-сборка требует NDK (в Docker-образе каталог `ndk/` пуст) и rustup-таргета `aarch64-linux-android`.
