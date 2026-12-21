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
нужно поставить rustup (например, через `sudo`/`curl sh.rustup.rs` в `/opt/...` или
другой разрешённый buildserver способ) и выполнить
`rustup target add aarch64-linux-android` (при необходимости также
`armv7-linux-androideabi`/`x86_64-linux-android`), а PATH/CARGO_HOME/RUSTUP_HOME
пробросить в шаг сборки. Проверить на настоящем buildserver.
