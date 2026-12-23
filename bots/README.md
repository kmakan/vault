# Боты Vault: каталог и рантайм

Бот в Vault — **обычный аккаунт**: свой почтовый ящик, свой ключ, свой контакт
у собеседника. Сервер не знает, что это бот, и не даёт ему привилегий: нет
бот-API, нет доверенного домена, нет серверной логики. Поэтому «каталог
ботов» — это статический **подписанный JSON** (`bots/catalog/index.json`),
который можно положить на любой https-хостинг: доверие даёт подпись издателя
(ключ вшит в приложение), а не адрес. Подробности протокола —
`docs/design/bots.md`, `docs/design/adr-010-monetization-bots.md`.

## Что здесь лежит

| Путь | Что это |
|---|---|
| `catalog/entries.json` | список ботов (id, адрес, ключ, названия/описания ru/en/zh, docs, api) |
| `catalog/index.json` | подписанный каталог (его скачивает приложение: `https://vault-msg.ru/bots/index.json`) |
| `runtime/botrunner.py` | хост скриптового бота: запускает `vault --listen`, разбирает NDJSON, зовёт обработчик, шлёт ответ |
| `runtime/handlers/*.py` | сами боты (по модулю на бота): `weather`, `rates`, `notes`, `remind`, `calc`, `passgen`, `quotes`, `poll` |
| `runtime/tests/` | проверки обработчиков без сети (`python3 -m unittest discover -s bots/runtime/tests`) |

## Каталог в приложении

Пользователь открывает «Каталог ботов» → «В контакты». Приложение:

1. проверяет подпись каталога ядром (`vault_bot_catalog_parse`);
2. берёт из записи **адрес и ключ** — ключ под заверенной подписью издателя,
   поэтому первое письмо боту шифруется без ручного обмена ключами;
3. отправляет боту контактный `invite` (base64url JSON) — по нему бот узнаёт
   ключ человека в `vault --listen` и может ответить.

Без шага 3 бот получал бы шифрованные конверты, которые нечем открыть
(«нет ключа отправителя») — поэтому invite обязателен и его сбой не ломает
добавление контакта.

## Как это работает на сервере (наш показ)

8 ботов живут на нашем почтовом сервере: ящики `weather@…`, `rates@…`,
`notes@…`, `remind@…`, `calc@…`, `passgen@…`, `quotes@…`, `poll@…` на
`vault-msg.tech`. У каждого:

* `HOME=/home/maksim/vault-bots/bots/<id>` — `.vault/keys/keypair.json`
  (X25519; формат `StoredKeyPair`, `created_at` — строка ISO 8601),
  `contacts.json` (выученные собеседники), `state.json` (заметки/напоминания/опросы);
* `password.txt` (600) — пароль ящика, в аргументы команд не передаётся;
* systemd --user unit `vault-bot-<id>.service`, `Restart=always`.

Перезапуск после смены кода/бинарника: обновить файлы и перезапустить unit
(`systemctl --user restart vault-bot-<id>`). `botrunner` сам перезапускает
`vault --listen` при обрыве (backoff до 60 с).

Живая проверка бота (invite → письмо → ответ) — скрипт `bot-e2e.py`
(пример: `/usr/bin/python3 /tmp/bot-e2e.py weather "Москва"`).

## Ограничения, которые нельзя терять

* **Бот читает только зашифрованные Vault-конверты.** Обычное письмо на его
  адрес игнорируется — это протокол.
* **Контактный handshake (invite) изучается, но ответа-accept бот не шлёт:**
  человеку ключ бота уже дал каталог.
* **Кнопки `bot_ui`/`bot_callback` скриптовому боту пока не доступны:** нажатие
  приходит служебным конвертом (без `text`), а `vault --listen` такие конверты
  не эмитит. Поэтому опросы — текстовыми командами.
* **Ключи ботов — legacy X25519** (без ML-KEM-768): PQ-пара в `keypair.json`
  не сгенерирована. PQ-миграция ботов — отдельный шаг.
* Боты не отвечают ботам (`bot: true`) и сами себе — иначе два бота зациклятся.

## Свой бот

```bash
# 1. Ящик + ключ (пример — на своём сервере/домене), затем паспорт бота:
python3 ~/vault-agent-bridge/skills/shared/bot_factory.py \
  --name "Мой бот" --email bot@example.org --desc-ru "…" --desc-en "…" \
  --docs https://vault-msg.ru/bots.html --agent hermes --entry-out /tmp/bot-entry.json

# 2. Подписать каталог (ключ издателя платформы):
python3 scripts/bot_catalog_key.py sign bots/catalog/entries.json bots/catalog/index.json
python3 scripts/bot_catalog_key.py verify bots/catalog/index.json
```

Мост к агенту (Hermes/OpenCode/OpenClaw) — репозиторий `vault-agent-bridge`;
скриптовый бот без LLM — `bots/runtime/`.
