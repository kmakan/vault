#!/bin/bash
# Приёмка Sfera на Android-эмуляторе: установка APK и чтение UI через CDP.
#
# Зачем: uiautomator НЕ видит содержимое WebView (дерево пустое), скриншоты без
# vision бесполезны, а WebView отдаёт полноценный Chrome DevTools Protocol —
# из него берётся document.body.innerText: текст точнее OCR и не зависит от
# разрешения экрана.
#
# Использование:
#   bash sfera/scripts/android-acceptance.sh            # поднять/переиспользовать AVD, поставить APK, прогнать 8 вкладок
#   bash sfera/scripts/android-acceptance.sh --stop     # выключить эмулятор
#   APK=~/Downloads/sfera-0.1.0.apk bash ...            # свой APK
set -u
cd "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export ANDROID_HOME=${ANDROID_HOME:-$HOME/Android/Sdk}
export PATH=$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH
AVD=${AVD:-sfera-test}
SER=${SER:-emulator-5556}
PKG=com.vault.sfera
APK=${APK:-$HOME/Downloads/sfera-0.1.0.apk}
PORT=${PORT:-9333}

if [ "${1:-}" = "--stop" ]; then
  adb -s "$SER" emu kill 2>/dev/null && echo "эмулятор выключен" || echo "эмулятор не запущен"
  exit 0
fi

if ! adb devices | grep -q "^$SER[[:space:]]*device"; then
  echo "запускаю $AVD (headless)…"
  nohup "$ANDROID_HOME/emulator/emulator" -avd "$AVD" -no-window -no-audio -no-boot-anim \
    -gpu swiftshader_indirect -no-snapshot -accel auto -port "${SER##*-}" >/tmp/sfera-emulator.log 2>&1 &
  adb wait-for-device
fi
for i in $(seq 1 60); do
  [ "$(adb -s "$SER" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = "1" ] && break
  sleep 2
done
echo "boot_completed=$(adb -s "$SER" shell getprop sys.boot_completed | tr -d '\r')"

[ -f "$APK" ] || { echo "нет APK: $APK (соберите ~/scripts/build-sfera-apk.sh)"; exit 1; }
adb -s "$SER" logcat -c 2>/dev/null
adb -s "$SER" install -r "$APK" | tail -1
adb -s "$SER" shell am start -n "$PKG/.MainActivity" >/dev/null
sleep 12

PID=$(adb -s "$SER" shell pidof $PKG | tr -d '\r')
echo "процесс: $PID"
echo -n "крэши в logcat: "
adb -s "$SER" logcat -d 2>/dev/null | grep -cE 'FATAL EXCEPTION|NoSuchMethodError|UnsatisfiedLinkError' || true

# Сокет берём ПО PID приложения: в системе живут и другие WebView (stale-сокеты
# от прежних запусков), и `head -1` уводит forward на мёртвый сокет — CDP тогда
# отваливается по таймауту.
SOCK=webview_devtools_remote_${PID}
adb -s "$SER" shell cat /proc/net/unix 2>/dev/null | grep -q "$SOCK" || {
  SOCK=$(adb -s "$SER" shell cat /proc/net/unix 2>/dev/null | grep -o 'webview_devtools_remote_[0-9]*' | head -1)
}
[ -n "$SOCK" ] || { echo "WebView devtools не найден (release-сборка без setWebContentsDebuggingEnabled?)"; exit 1; }
adb -s "$SER" forward --remove tcp:$PORT 2>/dev/null
adb -s "$SER" forward tcp:$PORT localabstract:$SOCK >/dev/null

PORT=$PORT python3 - <<'PY'
import json, asyncio, os, urllib.request
import websockets
PORT=int(os.environ['PORT'])
TABS=['Лента','Контакты','Каналы','Заказы','Создать','Хранилище','Эфир','Профиль']
def target():
    for t in json.load(urllib.request.urlopen(f'http://127.0.0.1:{PORT}/json',timeout=5)):
        if t.get('type')=='page': return t
    raise SystemExit('нет page в CDP')
async def main():
    t=target()
    async with websockets.connect(t['webSocketDebuggerUrl'], max_size=20_000_000) as ws:
        n=[0]
        async def cmd(method, **params):
            n[0]+=1; mid=n[0]
            await ws.send(json.dumps({'id':mid,'method':method,'params':params}))
            while True:
                m=json.loads(await ws.recv())
                if m.get('id')==mid: return m
        async def ev(expr):
            r=await cmd('Runtime.evaluate', expression=expr, returnByValue=True, awaitPromise=True)
            return r.get('result',{}).get('result',{}).get('value')
        print('страница:', await ev('location.href'))
        for tab in TABS:
            await ev(f"(()=>{{const b=[...document.querySelectorAll('button')].find(x=>x.innerText.trim()==='{tab}');if(b)b.click();return !!b}})()")
            await asyncio.sleep(0.8)
            txt=(await ev("document.body.innerText.replace(/\\n+/g,' ')") or '')
            print(f"  {tab:11} {txt[:130]}")
        await ev("(()=>{const b=[...document.querySelectorAll('button')].find(x=>x.innerText.trim()==='Хранилище');b&&b.click()})()")
        await asyncio.sleep(0.8)
        print('  хранилище:', await ev("JSON.stringify({noFileSelected:document.body.innerText.includes('no file selected'), rows:[...document.querySelectorAll('.row,.chip')].map(e=>e.innerText.replace(/\\n/g,'|'))})"))
asyncio.run(main())
PY
