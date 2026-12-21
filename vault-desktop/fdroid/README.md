# F-Droid metadata draft for Vault

`com.vault.vault.yml` — черновик для `fdroiddata` (FOSS flavor). Не отправлен.

## Что учтено

- `scripts/build-vault-foss.sh` собирает **без** Firebase/GMS/MLKit:
  `VAULT_FOSS=1`, `src/foss`-заглушка вместо FCM, `barcode-scanner` отключён.
- `barcode-scanner` вынесен из default features Cargo; обычная Android-сборка
  передаёт его явно, поэтому F-Droid-рецепт его не тянет.
- Без `VAULT_KEYSTORE` APK собирается unsigned — его подписывает F-Droid
  (или upstream-key при reproducible build).
- FOSS-APK проверен: 25 МБ, без `firebase/gms/play-services/mlkit`.

## Ограничения FOSS-сборки

- QR-сканер работает через FOSS-фолбэк (MLKit недоступен в F-Droid); нужен FOSS-вариант
  (zxing) — отдельная задача.
- FCM отсутствует: уведомления через ntfy/классический путь; пользователь
  выбирает FOSS-сборку сознательно.

## Проверить на buildserver F-Droid

1. Rust/cargo, Node/npm, Android NDK и `@tauri-apps/cli`.
2. `bash scripts/build-vault-foss.sh` без `VAULT_KEYSTORE` (unsigned APK).
3. Воспроизводимость и upstream-подпись (`Binaries`/`AllowedAPKSigningKeys`).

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
