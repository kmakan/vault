# Аккаунты проектов в Vault/Sfera: почта и ключи (план, 16.12.2026)

Цель: у каждого сайта (medauto / медавто.москва, office-pereezdi.ru, Vault+Sfera)
есть **настоящий аккаунт Vault** (почтовый ящик + ключ) и **та же личность в Sfera**
(один seed → один отпечаток). Ссылки на Vault/Sfera соцсетей ведут на эти личности.

## 0. Что уже есть

- Sfera: открытые страницы в витрине (seed-ы в `~/.secrets/sfera-project-accounts.json`):
  - `medauto` — МедАвто Москва (@medauto), fp 35:b3:38:2f:…;
  - `office_pereezdi` — Office Переезды (@office_pereezdi), fp c0:3d:df:44:…;
  - `vault_sfera` — Vault и Sfera (@vault_sfera), fp 28:b9:be:2d:….
  Аватар/обложка — с сайтов в блоб-хранилище (SHA-256), профили подписаны `sfera-profile:v2`.
  Файлы: `~/.local/share/com.vault.sfera/keys/public/accounts/*.json`,
  стенд `~/sfera-showcase/accounts/`.
- Почта: свой сервер `server` (185.180.199.x), MX `mail.vault-msg.tech`,
  ящики на `@vault-msg.tech` (support@ и др.). Домены сайтов имеют собственные
  почтовые записи у провайдера/на своих серверах.
- Сайты: ссылки Vault → https://vault-msg.ru/, Sfera → https://vault-msg.ru/sfera
  добавлены и выложены: office-pereezdi.ru, медавто.москва (RU), medauto.moscow (EN).

## 1. Решение по адресам почты (выбрать один домен для ящиков проектов)

Вариант A (рекомендуется, не зависит от чужих провайдеров):
на нашем домене `vault-msg.tech` (почта уже работает):
- `medauto@vault-msg.tech`
- `office@vault-msg.tech`
- `vault@vault-msg.tech` (или `sfera@vault-msg.tech`)

Вариант B (адреса на доменах сайтов, например `info@медавто.москва`,
`info@office-pereezdi.ru`): требует доступа к DNS/панели почты этих доменов
(провайдер) — MX/пересылка на наш сервер или создание ящика на их стороне.
Делается владельцем домена (как договорено для переносов доменов).

Для обоих вариантов: подпись отправителя и reply-to настраиваются, SPF/DKIM/DMARC
домена должны разрешать наш почтовый сервер (для варианта B — если MX остаётся у
провайдера, достаточно пересылки на наш ящик, а отправка идёт с нашего адреса).

## 2. Создание ящиков на нашем сервере (вариант A) — по шагам

1. Зайти: `ssh server`, посмотреть домен/виртуальных пользователей почты
   (Postfix `virtual_mailbox_maps`/Dovecot `passwd-file` — найти по конфигам).
2. Добавить записи `medauto@vault-msg.tech`, `office@vault-msg.tech`,
   `vault@vault-msg.tech` с паролями (генерировать случайные 24+ символа, хранить в
   `~/.secrets/site-mailboxes.json`, 600, в чат не выводить).
3. Применить конфиг, перезапустить Postfix/Dovecot, проверить IMAP-вход
   и приём/отправку письма (SMTP).
4. Записать «пароль для внешнего приложения» (Vault логинится по IMAP/SMTP) в тот же
   файл секретов.

## 3. Ключ Vault = seed Sfera (одна личность)

Для каждого сайта уже есть 32-байтный seed Sfera (64 hex) — он и есть
`private_key` ключевой пары Vault:
- `public_key` = ed25519 публичный ключ из seed (тот же, что в `Author.pub_key`
  профиля Sfera → fp совпадает);
- файл `<HOME>/.vault/keys/keypair.json`: `{public_key, private_key, created_at}`;
- PQ-часть (ML-KEM-768) сгенерируется Vault при первом входе, как у обычных аккаунтов;
- в Sfera профиль уже подписан этим ключом — связка Vault↔Sfera получается сразу
  (как `seed_at` в `sfera/src-tauri`: `~/.vault/keys/keypair.json` → `identity.json`).

## 4. Подключение в приложениях (Vault + Sfera)

- Vault desktop/Android: «Добавить аккаунт» → email (например `medauto@vault-msg.tech`),
  провайдер `vault-msg.tech` (или custom IMAP `mail.vault-msg.tech`), пароль
  приложения; профиль подхватит `keypair.json` с тем же seed.
- Sfera: при входе подставляет тот же seed (на Android — «Войти в аккаунт Vault»),
  страница открытого аккаунта уже в витрине.
- Проверка: отправить письмо с сайта-ящика на тестовый аккаунт; убедиться, что Vault
  видит отправителя, а Sfera показывает профиль; проверить, что ссылки на сайтах
  (`vault-msg.ru`, `vault-msg.ru/sfera`) не вызывают 404.

## 5. Чек-лист задач (канбан)

- [ ] Переименование страницы `medavto` → `medauto` (сделано 16.12: файл, username @medauto, секрет).
- [ ] Выбрать домен ящиков (A: @vault-msg.tech — рекомендуется; B: домены сайтов).
- [ ] Создать ящики на сервере, пароли в `~/.secrets/site-mailboxes.json` (600).
- [ ] Проверить IMAP/SMTP каждого ящика (без вывода паролей).
- [ ] Собрать `keypair.json` для каждого сайта из seed Sfera; проверить fp == Sfera fp.
- [ ] Подключить аккаунты в Vault (desktop) и проверить приём/отправку.
- [ ] (Опционально) Вариант B: DNS/MX или пересылка с доменов сайтов на ящики.
- [ ] Обновить страницы Sfera: ссылка на сайт/почту, при необходимости — аватарки/контакты.
- [ ] Записать статус в `next.md` и канбан.
