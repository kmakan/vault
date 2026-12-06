#!/usr/bin/env python3
"""Аудит безопасных зон Android на подключённом устройстве.

ЗАЧЕМ. Приложение идёт edge-to-edge: WebView рисует под статус-баром и под
системной навигацией. Любой интерактивный элемент, попавший в эти полосы,
для человека недоступен (палец попадает по жесту или по шторке), хотя для
скрипта он «есть» — `element.click()` перекрытия не проверяет. Так уже уехали
крестик настроек и кнопка «Войти».

ЧТО ДЕЛАЕТ. Открывает CDP к WebView приложения, снимает `--safe-top/--safe-bottom`
и прямоугольники всех видимых кнопок/полей. Элемент считается нарушителем,
если он виден на экране, но выходит за безопасную зону.

ИСПОЛЬЗОВАНИЕ (устройство уже подключено по adb):
    # 1) проброс порта к WebView
    ADB=~/Android/Sdk/platform-tools/adb
    SOCK=$($ADB -s "$DEV" shell cat /proc/net/unix | grep -o 'webview_devtools_remote_[0-9]*' | tail -1)
    $ADB -s "$DEV" forward tcp:9455 localabstract:$SOCK

    # 2) аудит текущего экрана
    python3 scripts/device-safe-area-audit.py 9455

Проверять нужно КАЖДЫЙ экран, который видит человек: вход, список чатов, чат,
настройки (список разделов и открытый раздел), окна ключей/шифратора/QR,
панель апплетов. Прокрутка проверяется свайпом: `adb shell input swipe`,
после — повторный аудит.

Выход 1 — есть нарушения; 0 — чисто; 2 — не удалось подключиться к CDP.
"""
import json
import subprocess
import sys

CDP = "/home/maksim/.hermes/cache/scratch/cdp_eval.py"

AUDIT_JS = """(()=>{
  const cs = getComputedStyle(document.documentElement), px = v => parseFloat(v) || 0;
  const st = px(cs.getPropertyValue('--safe-top')), sb = px(cs.getPropertyValue('--safe-bottom'));
  const sl = px(cs.getPropertyValue('--safe-left')), sr = px(cs.getPropertyValue('--safe-right'));
  const vw = innerWidth, vh = innerHeight, bad = [];
  document.querySelectorAll('button,input,a,select,textarea,[role=button]').forEach(el => {
    const r = el.getBoundingClientRect();
    if (!r.width || !r.height) return;
    const v = getComputedStyle(el);
    if (v.visibility === 'hidden' || v.display === 'none') return;
    // вне экрана — это прокрутка, а не перекрытие
    if (r.bottom < 0 || r.top > vh) return;
    if (r.top >= st - 1 && r.bottom <= vh - sb + 1 && r.left >= sl - 1 && r.right <= vw - sr + 1) return;
    bad.push({
      label: (el.getAttribute('title') || el.getAttribute('aria-label') || el.innerText || el.type || el.tagName).trim().slice(0, 30),
      top: Math.round(r.top), bottom: Math.round(r.bottom),
      left: Math.round(r.left), right: Math.round(r.right),
    });
  });
  return JSON.stringify({ safeTop: st, safeBottom: sb, safeLeft: sl, safeRight: sr, vw, vh, bad });
})()"""


def main():
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 9455
    out = subprocess.run(["python3", CDP, str(port), AUDIT_JS], capture_output=True, text=True, timeout=120)
    text = out.stdout.strip()
    if not text or not text.startswith("{"):
        print("не удалось прочитать DOM через CDP:", (out.stderr or text)[:200])
        return 2
    data = json.loads(text)
    limit_y = data["vh"] - data["safeBottom"]
    print(f"экран {data['vw']}×{data['vh']} css-px | безопасная зона: top {data['safeTop']:.0f}, "
          f"bottom {data['safeBottom']:.0f} (предел y={limit_y:.0f}), "
          f"left {data['safeLeft']:.0f}, right {data['safeRight']:.0f}")
    if not data["bad"]:
        print("нарушений нет: все видимые элементы внутри безопасной зоны")
        return 0
    print(f"нарушений: {len(data['bad'])}")
    for b in data["bad"]:
        print(f"  · «{b['label']}» y {b['top']}..{b['bottom']}, x {b['left']}..{b['right']}")
    return 1


if __name__ == "__main__":
    sys.exit(main())
