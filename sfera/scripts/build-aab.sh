#!/bin/bash
# Sfera AAB build (Google Play): aarch64, свой keystore, подпись jarsigner.
#
# Зачем отдельный скрипт, а не build-apk: Gradle отдаёт AAB БЕЗ подписи даже при
# настроенном keystore — APK-путь подписывается вручную apksigner, а бандл надо
# подписывать jarsigner. Кроме того, проверять вшитый фронтенд и JNI в AAB
# приходится по другой структуре (base/dex, base/lib), чем в APK.
#
# Использование: VER=0.1.0 bash sfera/scripts/build-aab.sh
set -e
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"     # → ~/whisper/sfera
VER=${VER:-$(python3 -c "import json;print(json.load(open('src-tauri/tauri.conf.json'))['version'])")}
export ANDROID_HOME=${ANDROID_HOME:-$HOME/Android/Sdk}
. "$HOME/whisper/scripts/android-env.sh" >/dev/null 2>&1 || true

KS=$HOME/.local/share/sfera/sfera-release.keystore
PWF=$HOME/.local/share/sfera/keystore-pass.txt
[ -f "$KS" ] || { echo "нет keystore: $KS" >&2; exit 1; }
[ -f "$PWF" ] || { echo "нет файла пароля: $PWF" >&2; exit 1; }

npx tauri android build --aab --target aarch64
python3 "$HOME/scripts/check-apk-assets.py" src-tauri sfera

AAB=$(find src-tauri/gen/android/app/build/outputs/bundle -name 'app-universal-release.aab' | head -1)
[ -f "$AAB" ] || { echo "AAB не найден" >&2; exit 1; }

OUT=/tmp/sfera-$VER.aab
cp "$AAB" "$OUT"
PASS=$(cat "$PWF")
jarsigner -keystore "$KS" -storepass "$PASS" -keypass "$PASS" \
  -sigalg SHA256withRSA -digestalg SHA-256 "$OUT" sfera >/dev/null
jarsigner -verify "$OUT" >/dev/null && echo "подпись: verify ok"

DN=$(jarsigner -verify -verbose -certs "$OUT" 2>/dev/null | grep -m1 'CN=' | sed 's/^ *//')
echo "$DN"
case "$DN" in *CN=Sfera*) ;; *) echo "ПОДПИСЬ НЕ SFERA" >&2; exit 1;; esac

# Проверка содержимого: DEX-классы моста и экспорты Rust в .so (структура AAB).
rm -rf /tmp/sfera-aabchk && mkdir -p /tmp/sfera-aabchk
unzip -q "$OUT" -d /tmp/sfera-aabchk
DEX_N=$(strings /tmp/sfera-aabchk/base/dex/classes*.dex | grep -c -E 'MainActivity|onFirstActivityCreateWry|PermissionHelper' || true)
SO=$(find /tmp/sfera-aabchk/base/lib -name '*.so' | head -1)
JNI_N=$(readelf -sW "$SO" 2>/dev/null | grep -c 'Java_com_vault_sfera' || true)
echo "dex-совпадений: $DEX_N, JNI-экспортов: $JNI_N"
[ "$DEX_N" -ge 3 ] || { echo "в DEX нет классов моста" >&2; exit 1; }
[ "$JNI_N" -ge 1 ] || { echo "в .so нет JNI-экспортов" >&2; exit 1; }

DEST=$HOME/vault-releases/sfera/$VER
mkdir -p "$DEST"
cp "$OUT" "$DEST/sfera-$VER.aab"
(cd "$DEST" && sha256sum "sfera-$VER.aab" > SHA256SUMS)
echo "артефакт: $DEST/sfera-$VER.aab"
cat "$DEST/SHA256SUMS"
