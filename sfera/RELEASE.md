# Sfera — релиз

Порядок для десктопа и будущих мобильных сборок. Общие правила репозитория —
`docs/RELEASE-RUNBOOK.md`; здесь только отличия Sfera.

## Версия и тег

- Версия: `sfera/src-tauri/tauri.conf.json` (и `package.json`, если меняется UI).
- Тег: **`sfera-vX.Y.Z`** (у мессенджера — `vX.Y.Z`, чтобы теги не путались).
- Тег ставится на коммит, а не на «хвост» ветки; после push проверить, что
  `sfera-vX.Y.Z` на обоих ремоутах указывает на один коммит.

## Десктоп

```bash
cd ~/whisper/sfera
./scripts/build-desktop.sh
```

Скрипт прогоняет контрактные гейты, собирает фронтенд и Tauri. Артефакты:

```
sfera/src-tauri/target/release/bundle/
```

Копировать в `/home/maksim/vault-releases/sfera/<версия>/` вместе с SHA256.
Публиковать только сборку, прошедшую ручную проверку по чек-листу
`docs/DESKTOP-ACCEPTANCE.md`.

## Android

`gen/android` инициализирован (партия 06.12), package id `com.vault.sfera`,
**свой** keystore (не мессенджера): `~/.local/share/sfera/sfera-release.keystore`,
alias `sfera`, пароль в `~/.local/share/sfera/keystore-pass.txt` (600).

| Артефакт | Куда | Команда |
|---|---|---|
| APK | RuStore, прямой канал | `VER=<v> bash ~/scripts/build-sfera-apk.sh` |
| AAB | Google Play | `VER=<v> bash sfera/scripts/build-aab.sh` |

Оба скрипта заканчиваются проверкой содержимого, а не кода возврата:

- гейт фронтенда (`check-apk-assets.py`) — без вшитых ассетов APK открывается
  пустым окном;
- подпись: `CN=Sfera, OU=Nous, O=Nous, L=Moscow, C=RU`;
- JNI/DEX: в APK — `lib/arm64-v8a/*.so` и `classes.dex`, в AAB — `base/lib/...`
  и `base/dex/...`; должно быть 40+ экспортов `Java_com_vault_sfera_*`;
- **AAB от Gradle приходит НЕПОДПИСАННЫМ** — подпись `jarsigner` с
  `-sigalg SHA256withRSA -digestalg SHA-256`, иначе Play отклонит (SHA-1).

`versionCode` вычисляется из `version` в `tauri.conf.json`
(`major*1e6 + minor*1e3 + patch`: 0.1.0 → 1000) и пишется в автогенерируемый
`src-tauri/gen/android/app/tauri.properties`. Готовые артефакты —
`~/vault-releases/sfera/<версия>/` + `SHA256SUMS`. Подробности и разбор
грабель — `docs/android-build.md`.

## Магазины

- Один магазин — один листинг на продукт. Vault и Sfera не объединяются.
- Название: **Sfera**; описание и скриншоты — `sfera/store/`.
- Категория: «Социальные сети». Возрастной рейтинг — по контенту, не ниже
  мессенджера.
- В описании честно указать: контент хранится у пользователя или в хранилище
  Vault; приватные посты E2E; публичные страницы — публичны по выбору владельца.

## Перед публикацией

1. `cargo test --workspace` в `sfera` — зелёный.
2. `npm run test:contract` — зелёный.
3. `npm run build` — зелёный.
4. Ручной чек-лист десктопа пройден.
5. `kernel-consumers` в CI — зелёный (мессенджер не сломан).
