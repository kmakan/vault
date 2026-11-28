#!/usr/bin/env bash
# Free only explicitly owned preview processes. No system service changes.
set -euo pipefail
BASE="$HOME/sfera-preview"
for name in public-server ssr django; do
  pidfile="$BASE/run/$name.pid"
  if [ -s "$pidfile" ]; then
    pid="$(cat "$pidfile")"
    case "$pid" in (*[!0-9]*|'') echo "invalid pidfile $pidfile" >&2; exit 1;; esac
    if kill -0 "$pid" 2>/dev/null; then
      kill "$pid" 2>/dev/null || true
    fi
    rm -f "$pidfile"
  fi
done
sleep 1
for port in 8000 3100 8095; do
  if ss -ltnH "sport = :$port" | grep -q .; then
    echo "preview port $port still occupied" >&2
    exit 1
  fi
done
