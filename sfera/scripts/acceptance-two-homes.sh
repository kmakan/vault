#!/bin/bash
# Две изолированные среды Sfera для приёмки (два «живых» профиля).
#
# Зачем: приёмка требует двух аккаунтов, но личный ~/.vault и koanmak@ya.ru
# трогать нельзя. В ~/vault-test лежат готовые тестовые HOME, у каждого свой
# .vault с собственным ключом — приложения не видят друг друга.
#
# Использование:
#   bash sfera/scripts/acceptance-two-homes.sh --check    # проверить среды
#   bash sfera/scripts/acceptance-two-homes.sh            # запустить обе
#   bash sfera/scripts/acceptance-two-homes.sh --stop     # закрыть обе
#
# Ничего не пишет в ~/.vault: HOME подменяется на тестовый каталог целиком.
set -u
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"       # → ~/whisper/sfera

BIN=src-tauri/target/release/sfera
BASE=$HOME/vault-test
H1=${H1:-icemaksim-home}
H2=${H2:-kmakan-home}

key_of() { python3 - "$1" <<'PY'
import json,sys
try: d=json.load(open(sys.argv[1]+'/.vault/keys/keypair.json'))
except Exception: print(''); raise SystemExit
print(str(d.get('public_key') or d.get('public') or '')[:16])
PY
}

check() {
  local ok=0
  [ -x "$BIN" ] || { echo "нет бинарника $BIN — соберите: bash scripts/build-desktop.sh"; ok=1; }
  for h in "$H1" "$H2"; do
    if [ ! -d "$BASE/$h/.vault/keys" ]; then
      echo "нет среды: $BASE/$h/.vault/keys"; ok=1; continue
    fi
    local k; k=$(key_of "$BASE/$h")
    if [ -z "$k" ]; then echo "$h: нет ключа устройства"; ok=1; else echo "$h: ключ $k…"; fi
  done
  local k1 k2
  k1=$(key_of "$BASE/$H1"); k2=$(key_of "$BASE/$H2")
  if [ -n "$k1" ] && [ "$k1" = "$k2" ]; then
    echo "ОШИБКА: у обеих сред один ключ — это один и тот же профиль"; ok=1
  fi
  [ -e "$HOME/.vault/keys/keypair.json" ] && echo "личный ~/.vault не используется (HOME подменяется)"
  return $ok
}

running() { pgrep -x sfera | wc -l; }

stop_all() {
  if pgrep -x sfera >/dev/null; then
    pkill -x sfera && echo "закрыла процессы Sfera: $(pgrep -x sfera | wc -l) осталось"
  else
    echo "процессов Sfera не было"
  fi
}

start() {
  local n; n=$(running)
  if [ "$n" -gt 0 ]; then echo "уже запущено процессов: $n — сначала --stop"; return 0; fi
  for h in "$H1" "$H2"; do
    HOME="$BASE/$h" nohup "$BIN" > "/tmp/sfera-$h.log" 2>&1 &
    echo "$h: pid $! , лог /tmp/sfera-$h.log"
  done
  sleep 6
  echo "процессов: $(running)"
  if command -v hyprctl >/dev/null 2>&1; then
    hyprctl clients -j 2>/dev/null | grep -c '"class": "sfera"' | xargs -I{} echo "окон Sfera на экране: {}"
  fi
}

case "${1:---start}" in
  --check) check ;;
  --stop)  stop_all ;;
  --start|"") check || { echo "среды не готовы"; exit 1; }; start ;;
  *) echo "использование: $0 [--check|--stop]"; exit 1 ;;
esac
