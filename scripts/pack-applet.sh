#!/usr/bin/env bash
# Упаковка апплета в ZIP: manifest.json обязан быть в корне архива.
# Использование: scripts/pack-applet.sh applets/polls [out.zip]
set -euo pipefail

src="${1:?укажите каталог апплета, например applets/polls}"
out="${2:-$(basename "$src").zip}"

[ -f "$src/manifest.json" ] || { echo "нет $src/manifest.json" >&2; exit 1; }

# -X: без лишних атрибутов (uid/gid/время) — пакет должен быть воспроизводимым.
(cd "$src" && zip -qrX - . -x '.*' -x '__MACOSX/*') > "$out"
size=$(stat -c%s "$out")
if [ "$size" -gt 2097152 ]; then
  echo "пакет больше 2 МиБ: $size байт" >&2
  exit 1
fi
echo "готово: $out ($size байт)"
