# F-Droid: порядок подачи Sfera и Vault

Короткий рабочий чек-лист. Все технические детали — в `FDROID-PUBLISHING.md`.

## 1. Что подаём

- `sfera/fdroid/com.vault.sfera.yml` → `metadata/com.vault.sfera.yml` в форке
  `fdroiddata`.
- `vault-desktop/fdroid/com.vault.vault.yml` →
  `metadata/com.vault.vault.yml`.
- Оба рецепта: `RepoType: git` (публичный репозиторий Vault), `subdir`/`build`
  на `scripts/build-fdroid.sh` (Sfera) и `scripts/build-vault-foss.sh` (Vault),
  `sudo` ставит rustup/node/npm/build-essential/pkg-config/perl/cmake/libssl-dev,
  `prebuild` ставит rustup stable + `aarch64-linux-android` + `npm ci`.

## 2. До открытия MR

1. Проверить на настоящем buildserver F-Droid:
   - Android NDK доступен и `NDK_HOME`/`ANDROID_NDK_HOME` выставлен (wrapper
     автоопределяет `$ANDROID_HOME/ndk/<версия>`);
   - Rust/Node toolchain и Tauri CLI собирают APK без ошибок;
   - у Vault нет `firebase/gms/play-services/mlkit/barcode-scanner` в APK
     (`scripts/check-foss-apk.py`), QR работает через capture/jsQR fallback;
   - у Sfera `npm run foss-check` — `ok`.
2. Проверить воспроизводимость:
   - Sfera: две сборки дали одинаковый SHA-256 `f81bc40a…` (локально);
   - Vault FOSS: две сборки без ключа дали одинаковый SHA-256 `37c99c10…`
     (локально);
   - на чистом кэше/buildserver подтвердить; для upstream-signed APK
     использовать `Binaries`/`AllowedAPKSigningKeys` и SHA-256 сертификатов
     из `FDROID-PUBLISHING.md`.
3. Зафиксировать точку отката: тег `pre-fdroid-2026-12-21`, ветка
   `backup/pre-fdroid-2026-12-21`, bundle и
   `~/Notes/Projects/mailcipher/ROLLBACK-PRE-FDROID-2026-12-21.md`.

## 3. Подача

1. Форк `fdroiddata` на GitLab, ветка `add-vault-sfera`.
2. Скопировать оба YAML в `metadata/`; запустить `fdroid lint` локально/в CI
   F-Droid; исправить замечания.
3. Открыть MR с описанием: FOSS-сборка, отличия от магазинов (FCM → ntfy/
   классика, QR через capture/jsQR), лицензия AGPL-3.0-or-later, ссылки на
   воспроизводимость и upstream-ключи.
4. После принятия: проверить сборку F-Droid, установить APK на чистое
   устройство/эмулятор, проверить обновление из F-Droid-клиента и отсутствие
   потери данных.

## 4. Обновления и подпись

- Обычные магазины/сайт используют release-ключ Vault/Sfera; F-Droid строит
  FOSS-вариант.
- Если F-Droid подписывает своим ключом — переход с другого канала требует
  переустановки; внутри F-Droid обновления работают.
- Для единых обновлений — reproducible upstream-signed APK (предпочтительно):
  package/applicationId/versionCode/пути данных не меняются; проверить
  установку поверх соседнего канала с тем же ключом.
- Правило №9 `AGENTS.md` и `update-compat-gate` остаются обязательными.

## 5. Откат

Если F-Droid-эксперимент неудачен: вернуться на
`backup/pre-fdroid-2026-12-21` / `git reset --hard a5d547f6` в отдельной
ветке; прогнать `sfera npm run test:contract && npm run build` и
`vault-desktop npm run build`.
