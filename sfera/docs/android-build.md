# Sfera: сборка Android-приложения

Короткая памятка: как из этого репозитория получается подписанный APK и на что
смотреть, если сборка «прошла», а приложение ведёт себя странно.

## Что подготовлено один раз

- Android-проект: `npx tauri android init` (создаёт `src-tauri/gen/android`).
- Свой ключ подписи — **отдельный от Vault**: `~/.local/share/sfera/sfera-release.keystore`,
  alias `sfera`, RSA 4096, 10000 дней, пароль в `~/.local/share/sfera/keystore-pass.txt`
  (права `600`). Разные ключи у разных приложений означают, что компрометация
  одного проекта не даёт выпустить обновление другого.

## Сборка

```bash
cd ~/whisper/sfera
VER=0.1.0 bash ~/scripts/build-sfera-apk.sh
```

Скрипт делает: кросс-сборку aarch64 (NDK 27), `tauri android build --apk`,
проверку вшитого фронтенда, `zipalign`, подпись, копию в `~/Downloads`.

## Две вещи, которые ломают сборку молча

1. **`openssl-sys` при кросс-компиляции.** Проект тянет `native-tls` (через
   `lettre`), а системного OpenSSL под aarch64-android нет. В `src-tauri/Cargo.toml`
   поэтому стоит `openssl = { version = "0.10", features = ["vendored"] }` —
   OpenSSL собирается из исходников. Без этой строки сборка падает на
   `failed to run custom build command for openssl-sys`.
2. **Точка входа мобильного рантайма.** Атрибут
   `#[cfg_attr(mobile, tauri::mobile_entry_point)]` обязан стоять на `run()`.
   Если его нет, Tauri CLI отказывается: «library does not include required
   runtime symbols». Если он стоит на другой функции, сборка проходит, но
   WebView не создаётся — приложение открывается пустым чёрным окном.

## Проверка готового APK

```bash
# пакет и подпись
aapt dump badging ~/Downloads/sfera-0.1.0.apk | head -1
apksigner verify --print-certs ~/Downloads/sfera-0.1.0.apk | grep DN

# JNI-мост на месте (символы Rust_*)
unzip -o -q ~/Downloads/sfera-0.1.0.apk 'lib/*' -d /tmp/sfera-apk
readelf --dyn-syms -W /tmp/sfera-apk/lib/arm64-v8a/libsfera_app.so | grep -c Java_com_vault_sfera_

# классы приложения в DEX
unzip -p ~/Downloads/sfera-0.1.0.apk classes.dex | strings | grep -oE 'Lcom/vault/sfera/[A-Za-z]+;' | sort -u

# фронтенд вшит (иначе окно пустое)
python3 ~/scripts/check-apk-assets.py src-tauri sfera
```

Последний пункт — не формальность: гейт смотрит каталог
`target/<target>/release/build/sfera-*/out/tauri-codegen-assets`. Именно его
пустота дала в Vault «успешную» сборку с пустым окном.

## AAB для Google Play (и RuStore, если попросит бандл)

Бандл собирается тем же CLI, отдельным флагом:

```bash
cd ~/whisper/sfera
. ~/whisper/scripts/android-env.sh
npx tauri android build --aab --target aarch64
# → src-tauri/gen/android/app/build/outputs/bundle/universalRelease/app-universal-release.aab
```

**Gradle отдаёт его БЕЗ подписи** — это главное отличие от APK-пути, где подпись
ставится вручную `apksigner`. Проверка и подпись:

```bash
jarsigner -verify app-universal-release.aab      # → «jar is unsigned»
KS=~/.local/share/sfera/sfera-release.keystore; PWF=~/.local/share/sfera/keystore-pass.txt
cp app-universal-release.aab /tmp/sfera-<VER>.aab
jarsigner -keystore "$KS" -storepass "$(cat "$PWF")" -keypass "$(cat "$PWF")" \
  -sigalg SHA256withRSA -digestalg SHA-256 /tmp/sfera-<VER>.aab sfera
jarsigner -verify /tmp/sfera-<VER>.aab           # → «jar verified»
jarsigner -verify -verbose -certs /tmp/sfera-<VER>.aab | grep 'CN='   # CN=Sfera
```

`-sigalg SHA256withRSA -digestalg SHA-256` обязательны: без них jarsigner берёт
SHA-1, и Play такой бандл не примет.

Внутри AAB лежит `base/dex/classes.dex` и `base/lib/arm64-v8a/*.so` — проверять
мост надо по ним, структура отличается от APK:

```bash
unzip -q /tmp/sfera-<VER>.aab -d /tmp/aabchk
strings /tmp/aabchk/base/dex/classes.dex | grep -c -E 'MainActivity|onFirstActivityCreateWry|PermissionHelper'
readelf -sW /tmp/aabchk/base/lib/arm64-v8a/libsfera_app.so | grep -c Java_com_vault_sfera
```

`versionCode` НЕ задаётся в `tauri.conf.json`: он генерируется в
`src-tauri/gen/android/app/tauri.properties` из `version` (`0.1.0` → `1000`,
формула `major*1e6 + minor*1e3 + patch`, как в Vault). Файл автогенерируемый —
не править руками, а поднимать версию в `tauri.conf.json`.

Готовые артефакты складывать в `~/vault-releases/sfera/<версия>/` вместе с
`SHA256SUMS` — как для Vault; из `target/` и `gen/android/app/build/` ничего не
публиковать (эти каталоги не в git и пересобираются).
