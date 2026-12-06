#!/usr/bin/env bash
# build-desktop.sh — сборка Sfera Desktop (Tauri 2).
# Логика и контракты проверяются до сборки; артефакты Tauri кладёт сам.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

# NODE_ENV из окружения ломает установку: при NODE_ENV=production `npm ci`
# не ставит devDependencies, и `vite` (он в devDeps) исчезает — сборка падает
# с «vite: command not found». Скрипт не должен зависеть от того, что осталось
# в оболочке, поэтому окружение нейтрализуем явно.
env -u NODE_ENV npm ci --no-audit --no-fund
env -u NODE_ENV npm run test:contract
env -u NODE_ENV npm run build
env -u NODE_ENV npm run tauri build

echo
echo "Готово. Артефакты:"
echo "  $ROOT/src-tauri/target/release/bundle"
