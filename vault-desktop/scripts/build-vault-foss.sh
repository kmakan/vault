#!/bin/bash
# FOSS-сборка Vault для F-Droid: без Firebase/GMS/MLKit.
# Убирает barcode-scanner:default из android-способностей на время сборки
# (QR-сканер в FOSS-сборке пока не подключён; вместо MLKit нужен FOSS zxing).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
CAP="src-tauri/capabilities/android.json"
BAK="$(mktemp)"
cp "$CAP" "$BAK"
restore() { cp "$BAK" "$CAP"; rm -f "$BAK"; }
trap restore EXIT
python3 - "$CAP" <<'PY'
import json, pathlib, sys
p = pathlib.Path(sys.argv[1])
d = json.loads(p.read_text(encoding='utf-8'))
d['permissions'] = [x for x in d.get('permissions', []) if x != 'barcode-scanner:default']
p.write_text(json.dumps(d, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')
PY
if [ -f /home/maksim/whisper/scripts/android-env.sh ]; then
  # shellcheck disable=SC1091
  . /home/maksim/whisper/scripts/android-env.sh >/dev/null || true
fi
export VAULT_FOSS=1
npx tauri android build --apk --target aarch64
APK="$(ls -t "$ROOT/src-tauri/gen/android/app/build/outputs/apk/universal/release/"*.apk 2>/dev/null | head -1)"
if [ -n "$APK" ]; then
  python3 "$ROOT/scripts/check-foss-apk.py" "$APK"
fi
