# Изолированный preview, не production cutover

Всё работает в каталоге `~/sfera-preview` на loopback-портах 8000, 3100, 8095.
Production nginx, systemd-сервисы, DNS, релей, ЮKassa и feedback не меняются.

## Зависимости

На VPS с Python ниже 3.12 системный интерпретатор не менять:

```bash
~/.local/bin/uv python install 3.12
cd ~/sfera-preview/site
~/.local/bin/uv venv --python 3.12 .venv
~/.local/bin/uv pip install --python .venv/bin/python -r requirements.txt gunicorn
```

Rust-бинарь для старой Ubuntu собирать не локальным glibc-target, а musl:

```bash
rustup target add x86_64-unknown-linux-musl
cd /home/maksim/whisper/sfera
cargo build --release -p social-public --bin social-public-serve --target x86_64-unknown-linux-musl
```

## Конфигурация

Секреты только в root-закрытых `run/django.env` и `run/public.env`, не в git:

```text
DJANGO_DEBUG=0
DJANGO_SECURE_SSL_REDIRECT=0
DJANGO_ALLOWED_HOSTS=localhost,127.0.0.1,vault-msg.ru,vault-msg.tech
DJANGO_SECRET_KEY=<сгенерированное случайное значение>
```

```text
SFERA_PUBLIC_ROOT=%h/sfera-preview/public-root
SFERA_PUBLIC_BIND=127.0.0.1:8095
SFERA_PUBLIC_UPLOAD_TOKEN=<сгенерированное случайное значение>
```

`%h` в env не раскрывается: для реального файла нужен абсолютный `/home/maksim/...`.
В `PublicChannelSource` в preview-БД задаётся только
`http://127.0.0.1:8095`. Django не проверяет подписи сам: это делает
`social-public`; Django только проксирует подтверждённый JSON.

## User-systemd

Шаблоны в этом каталоге устанавливаются в
`~/.config/systemd/user/sfera-preview-*.service`. Это не системные unit-файлы.
До `systemctl --user enable --now` остановить ручные процессы по явным PID,
чтобы не получить два слушателя одного порта. На текущем VPS linger=no:
preview живёт во время активной user-session; автозапуск после перезагрузки
без отдельного решения по linger не обещается.

Проверка:

```bash
systemctl --user is-active sfera-preview-django sfera-preview-ssr sfera-preview-public
curl -fsS -H 'X-Site-Host: vault-msg.ru' http://127.0.0.1:8000/api/v1/health/
curl -fsS http://127.0.0.1:8095/health
curl -fsS -H 'X-Site-Host: vault-msg.ru' http://127.0.0.1:3100/sfera/channels
```

После приёмки preview можно выключить без влияния на production:

```bash
systemctl --user disable --now sfera-preview-django sfera-preview-ssr sfera-preview-public
```

Фактические версии preview: Python 3.12.16, Django 6.0.10, gunicorn 27.0.1.
