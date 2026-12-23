"""Общие помощники обработчиков: HTTP с таймаутом, разбор команд, формат."""
from __future__ import annotations

import json
import urllib.parse
import urllib.request

USER_AGENT = "VaultBot/1.0 (+https://vault-msg.ru/bots.html)"


def http_get_json(url: str, timeout: float = 8.0):
    """GET → JSON. Таймаут обязателен: бот не должен висеть из-за чужого API."""
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT, "Accept": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        if resp.status != 200:
            raise RuntimeError("http %s" % resp.status)
        raw = resp.read(2 * 1024 * 1024)
    return json.loads(raw.decode("utf-8", errors="replace"))


def http_get_text(url: str, timeout: float = 8.0):
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        if resp.status != 200:
            raise RuntimeError("http %s" % resp.status)
        return resp.read(2 * 1024 * 1024).decode("utf-8", errors="replace")


def split_command(text: str):
    """'/cmd аргументы' → ('/cmd', 'аргументы'); обычный текст → ('', текст)."""
    t = (text or "").strip()
    if not t.startswith("/"):
        return "", t
    parts = t.split(None, 1)
    return parts[0].lower(), (parts[1].strip() if len(parts) > 1 else "")


def urlquote(s: str) -> str:
    return urllib.parse.quote(s, safe="")


def user_list(ctx, key: str, limit: int, item: dict) -> list:
    """Список записей одного собеседника в состоянии бота (с потолком)."""
    store = ctx["store"]
    bucket = store.data.setdefault(key, {})
    lst = bucket.setdefault(str(ctx["from"]).lower(), [])
    if item is not None:
        lst.append(item)
        if len(lst) > limit:
            del lst[0 : len(lst) - limit]
        store.save()
    return lst
