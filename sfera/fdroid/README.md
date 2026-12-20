# F-Droid metadata draft for Sfera

`com.vault.sfera.yml` — черновик метаданных для `fdroiddata`. Он НЕ отправлен и
требует проверки на сборочном сервере F-Droid:

1. Доступны ли там Rust/cargo, Node/npm и Android NDK для Tauri-сборки.
2. Собирается ли `assembleUniversalRelease` с нашим `tauri.build.gradle.kts` и
   окружением NDK; при необходимости — `prebuild`/`build` с явными путями.
3. Воспроизводимость: `CARGO_TARGET_DIR`, `SOURCE_DATE_EPOCH`, pinned Rust/NDK,
   флаги vendored OpenSSL; цель — upstream-signed APK (см.
   `docs/design/FDROID-PUBLISHING.md`).

Локальная проверка перед отправкой: `cd sfera && npm run foss-check`,
`npm run test:contract`, `npm run build`.
