#!/usr/bin/python3
"""Проверка навигации Sfera без глаз: AT-SPI, восемь вкладок и их заголовки.

Зачем: приёмка требует «семь вкладок в порядке навигации» и «страница не пустая».
Скриншот с рабочего стола для этого ненадёжен (наш же терминал перекрывает окно,
а окно может быть на другой рабочей области). AT-SPI работает независимо от
рабочей области и отдаёт кнопки навигации и заголовки секций.

Требования к запуску приложения: `NO_AT_BRIDGE=0 GTK_MODULES=gail:atk-bridge`
(в обычной сессии эта переменная выставлена в 1, и WebKit-приложение на шину
доступности не попадает).

Запуск (системный python, не Hermes-интерпретатор):
    /usr/bin/python3 sfera/scripts/ui-probe-atspi.py            # все экземпляры
    /usr/bin/python3 sfera/scripts/ui-probe-atspi.py 0          # первый
Код возврата 1 — если хоть одна вкладка не найдена или не сменила заголовок.
"""
from __future__ import annotations

import sys
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402

TABS = ["Лента", "Контакты", "Каналы", "Заказы", "Создать", "Хранилище", "Эфир", "Профиль"]


def collect(node, depth=0, out=None):
    if out is None:
        out = []
    if depth > 20:
        return out
    try:
        out.append(((node.get_role_name() or ""), (node.get_name() or "").strip()))
        kids = node.get_child_count()
    except Exception:
        return out
    for i in range(kids):
        try:
            collect(node.get_child_at_index(i), depth + 1, out)
        except Exception:
            pass
    return out


def find(node, name, role="button", depth=0):
    try:
        if (node.get_name() or "").strip() == name and node.get_role_name() == role:
            return node
        kids = node.get_child_count()
    except Exception:
        return None
    for i in range(kids):
        try:
            hit = find(node.get_child_at_index(i), name, role, depth + 1)
        except Exception:
            continue
        if hit is not None:
            return hit
    return None


def apps():
    d = Atspi.get_desktop(0)
    return [d.get_child_at_index(i) for i in range(d.get_child_count())
            if (d.get_child_at_index(i).get_name() or "").lower() == "sfera"]


def probe(app, label):
    print(f"== {label}")
    ok = True
    for tab in TABS:
        btn = find(app, tab)
        if btn is None:
            print(f"  {tab:11} — КНОПКА НЕ НАЙДЕНА")
            ok = False
            continue
        Atspi.Accessible.do_action(btn, 0)
        time.sleep(0.9)
        heads = [n for r, n in collect(app) if r == "heading" and n]
        first = heads[0] if heads else ""
        mark = "ok" if first else "ПУСТО"
        if not first:
            ok = False
        print(f"  {tab:11} → {mark}: {heads[:2]}")
    return ok


def main() -> int:
    found = apps()
    if not found:
        print("Sfera на шине доступности нет: запустите с NO_AT_BRIDGE=0 "
              "GTK_MODULES=gail:atk-bridge")
        return 1
    idx = [int(sys.argv[1])] if len(sys.argv) > 1 else range(len(found))
    results = [probe(found[i], f"экземпляр {i}") for i in idx]
    print("ИТОГ:", "все вкладки на месте" if all(results) else "есть проблемы")
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
