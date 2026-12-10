#!/usr/bin/env bash
# Включает новый сайт (Django + Vue SSR) на боевых доменах ТОЛЬКО для префиксов
# /sfera, /vault/docs и /assets/ — статика, latest.json, releases/, pay/relay
# остаются нетронутыми. Идемпотентно; при неудаче nginx -t всё откатывает.
set -euo pipefail

STAMP=$(date +%Y%m%d%H%M%S)
BAK=/root/nginx-backup-$STAMP
mkdir -p "$BAK"
cp -a /etc/nginx/sites-enabled/vault-msg.conf "$BAK/" 2>/dev/null || true

SNIP=/etc/nginx/snippets/sfera-site.conf
cat > "$SNIP" <<'NGINX'
# Новый сайт проекта (Django + Vue SSR) на 127.0.0.1:3010.
# Подключается только для /sfera, /vault/docs и /assets/: остальные адреса
# по-прежнему обслуживает статика из /home/maksim/sites/vault-msg/<ru|en>.
location ^~ /sfera {
    proxy_pass http://127.0.0.1:3010;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Site-Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto https;
    proxy_read_timeout 60s;
    proxy_connect_timeout 5s;
}
location ^~ /vault/docs {
    proxy_pass http://127.0.0.1:3010;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Site-Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto https;
    proxy_read_timeout 60s;
    proxy_connect_timeout 5s;
}
location ^~ /assets/ {
    proxy_pass http://127.0.0.1:3010;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Site-Host $host;
    proxy_set_header X-Forwarded-Proto https;
    proxy_read_timeout 30s;
}
NGINX

CONF=/etc/nginx/sites-enabled/vault-msg.conf
python3 - "$CONF" <<'PY'
import sys, re
path = sys.argv[1]
text = open(path, encoding='utf-8').read()
if 'snippets/sfera-site.conf' in text:
    print('включение уже есть в конфиге')
    sys.exit(0)
needles = ['    root /home/maksim/sites/vault-msg/ru;',
           '    root /home/maksim/sites/vault-msg/en;']
added = 0
for n in needles:
    if text.count(n) != 1:
        print(f'ОШИБКА: ожидалась ровно одна строка {n!r}, найдено {text.count(n)}')
        sys.exit(2)
    text = text.replace(n, '    include snippets/sfera-site.conf;\n' + n, 1)
    added += 1
open(path, 'w', encoding='utf-8').write(text)
print(f'включено в {added} server-блока')
PY

if ! nginx -t 2>/tmp/nginx-test.err; then
    echo "nginx -t не прошёл — откат:"
    cat /tmp/nginx-test.err
    cp -a "$BAK/vault-msg.conf" "$CONF"
    rm -f "$SNIP"
    exit 1
fi

systemctl reload nginx
echo "nginx перезагружен"

# --- systemd-юниты, чтобы сервисы жили после перезагрузки и падений ---
cat > /etc/systemd/system/sfera-site-web.service <<'UNIT'
[Unit]
Description=Sfera/Vault site (Django, gunicorn 8010)
After=network.target

[Service]
User=maksim
Group=maksim
WorkingDirectory=/home/maksim/sites/sfera-site
EnvironmentFile=/home/maksim/sites/sfera-site/.env
ExecStart=/home/maksim/sites/sfera-site/.venv/bin/gunicorn config.wsgi:application \
    --bind 127.0.0.1:8010 --workers 2 --timeout 60 \
    --access-logfile /home/maksim/sites/sfera-site/gunicorn.access.log \
    --error-logfile /home/maksim/sites/sfera-site/gunicorn.error.log
Restart=always
RestartSec=3

[Install]
WantedBy=multi-user.target
UNIT

cat > /etc/systemd/system/sfera-site-ssr.service <<'UNIT'
[Unit]
Description=Sfera/Vault site SSR (Node, 3010)
After=network.target sfera-site-web.service
Wants=sfera-site-web.service

[Service]
User=maksim
Group=maksim
WorkingDirectory=/home/maksim/sites/sfera-site/frontend
Environment=PORT=3010
Environment=API_ORIGIN=http://127.0.0.1:8010
Environment=SITE_HOST=vault-msg.ru
Environment=NODE_ENV=production
ExecStart=/usr/bin/node server.mjs
Restart=always
RestartSec=3

[Install]
WantedBy=multi-user.target
UNIT

# старые процессы, поднятые вручную, освобождают порты
pkill -f "sfera-site/.venv/bin/gunicorn" 2>/dev/null || true
pkill -f "node server.mjs" 2>/dev/null || true
sleep 2

systemctl daemon-reload
systemctl enable --now sfera-site-web.service sfera-site-ssr.service >/dev/null
sleep 6

for p in 8010 3010; do
    if ss -ltn | grep -q ":$p "; then echo "порт $p слушает"; else echo "ПОРТ $p НЕ СЛУШАЕТ"; fi
done
systemctl is-active sfera-site-web.service sfera-site-ssr.service
