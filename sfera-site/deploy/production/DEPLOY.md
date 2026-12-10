# Боевое включение сайта проекта (Django + Vue SSR)

Состояние на 11.12.2026: сайт живёт на VPS в `/home/maksim/sites/sfera-site`
и обслуживает **только** префиксы `/sfera`, `/vault/docs` и `/assets/`.
Остальное по-прежнему отдаёт статика `/home/maksim/sites/vault-msg/{ru,en}`
(`latest.json`, `releases/`, `pay.html`, `pricing.html`, `offer.html`,
`rustore.html`, `yandex_*.html`, `pay-return/`, `relay/`, `api/feedback`).

## Почему не «весь сайт разом»

В статике лежат вещи, которые ломать нельзя: приложение ходит за
`https://vault-msg.ru/latest.json`, скачивание APK идёт из `releases/`, оплата —
через `/pay-return/` и `/relay/`. Перевод `location /` на SSR сломал бы
обновления и продажи. Поэтому включение точечное, а перенос лендинга — отдельный
шаг после ручной сверки.

## Что где на сервере

| Что | Путь |
|---|---|
| код сайта | `/home/maksim/sites/sfera-site` |
| python | `~/.local/share/uv/python/cpython-3.13-*` (rootless uv, системный 3.8/3.11 не трогаем) |
| venv | `/home/maksim/sites/sfera-site/.venv` |
| окружение | `/home/maksim/sites/sfera-site/.env` (600) |
| web | `sfera-site-web.service` → gunicorn `127.0.0.1:8010` |
| рендер | `sfera-site-ssr.service` → `node server.mjs` `127.0.0.1:3010` |
| nginx-вставка | `/etc/nginx/snippets/sfera-site.conf` |
| бэкап конфига | `/root/nginx-backup-<stamp>/` |

## Обновление контента

`db.sqlite3` — источник правды для статей, страниц и навигации. Контент правится
локально и переносится целиком, чтобы не расходиться:

```bash
cd ~/whisper/sfera-site
npm --prefix frontend run build
rsync -az --exclude '.venv' --exclude 'node_modules' --exclude '__pycache__' \
  -e ssh ./ server:sites/sfera-site/
ssh server 'sudo -S systemctl restart sfera-site-web sfera-site-ssr'
```

После импорта статей **обязательно** прогнать `scripts/fill_sfera_page.py`:
`import_sfera_docs` перезаписывает лендинг `/sfera` короткой версией.

## Грабля, которая уже стоила часа

При `DJANGO_DEBUG=0` Django включает `SECURE_SSL_REDIRECT` и отвечает `301` на
внутренний запрос без `X-Forwarded-Proto`. SSR шёл по редиректу на публичный
адрес и **вставал намертво** — страницы висели до таймаута, в логах gunicorn
ровный поток `GET /api/v1/site/ 301`. Лечение: SSR передаёт
`X-Forwarded-Proto: https`, `X-Forwarded-Host` и `X-Forwarded-For` (см.
`frontend/src/entry-server.js`), а nginx — свой `X-Forwarded-Proto https`.

## Откат за минуту

```bash
ls /root/nginx-backup-*            # найти свежий
sudo cp /root/nginx-backup-<stamp>/vault-msg.conf /etc/nginx/sites-enabled/vault-msg.conf
sudo rm -f /etc/nginx/snippets/sfera-site.conf
sudo nginx -t && sudo systemctl reload nginx
```

Сервисы при этом можно оставить запущенными: без `location` они просто не
получают трафик.

## Проверка после любого изменения

```bash
curl -s -o /dev/null -w '%{http_code}\n' https://vault-msg.ru/sfera
curl -s --compressed https://vault-msg.tech/sfera/docs | grep -o 'Sfera guide'
curl -s -o /dev/null -w '%{http_code}\n' https://vault-msg.ru/latest.json
curl -s -o /dev/null -w '%{http_code}\n' https://vault-msg.ru/pricing.html
```

Ожидаемо: `200`, `Sfera guide`, `200 application/json`, `200` — то есть новый
сайт работает, а старые адреса живы.
