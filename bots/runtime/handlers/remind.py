"""Напоминания: бот сам присылает сообщение в назначенное время.

Время считается по МСК (UTC+3). Состояние — в state.json бота; фоновая
проверка — `poll` (раз в 10 секунд).

Форматы:
    /remind 10m Позвонить маме      — через 10 минут (m/м, h/ч, d/д)
    /remind 18:30 Встреча           — сегодня в 18:30 (если уже прошло — завтра)
    /remind 25.12 10:00 Купить билет — дата и время
    /reminders                      — список активных
    /forget 2                       — отменить напоминание #2
"""
from __future__ import annotations

import re
from datetime import datetime, timedelta

from . import common

BOT_NAME = "Напоминания"
START_TEXT = (
    "Напомню о деле в нужное время. Пример: /remind 10m выключить духовку.\n"
    "Подробнее — /help."
)
HELP_EXTRA = (
    "Форматы времени: 10m / 2h / 1d, 18:30, 25.12 10:00. "
    "Список — /reminders, отменить — /forget номер."
)
COMMANDS = [
    {"cmd": "remind", "desc": "Напомнить (время и текст)", "descriptions": {"ru": "Напомнить: время и текст", "en": "Remind me: time and text", "zh": "提醒：时间与内容"}},
    {"cmd": "reminders", "desc": "Мои напоминания", "descriptions": {"ru": "Мои напоминания", "en": "My reminders", "zh": "我的提醒"}},
    {"cmd": "forget", "desc": "Отменить напоминание по номеру", "descriptions": {"ru": "Отменить напоминание по номеру", "en": "Cancel reminder by number", "zh": "按编号取消提醒"}},
]
MAX_ACTIVE = 20
REL_RE = re.compile(r"^(?:через\s+)?(\d{1,4})\s*([mмhчdд])(?:\s+|$)", re.IGNORECASE)
TIME_RE = re.compile(r"^(\d{1,2}):(\d{2})(?:\s+|$)")
DATE_RE = re.compile(r"^(\d{1,2})\.(\d{1,2})(?:\s+(\d{1,2}):(\d{2}))?(?:\s+|$)")


def _all(ctx):
    bucket = ctx["store"].data.setdefault("reminders", {})
    return bucket.setdefault(str(ctx["from"]).lower(), [])


def parse_when(arg: str, now: datetime):
    """'10m текст' / '18:30 текст' / '25.12 10:00 текст' → (due, text) | (None, причина)."""
    s = arg.strip()
    m = REL_RE.match(s)
    if m:
        n = int(m.group(1))
        unit = m.group(2).lower()
        if n <= 0:
            return None, "интервал должен быть больше нуля"
        delta = timedelta(minutes=n) if unit in ("m", "м") else timedelta(hours=n) if unit in ("h", "ч") else timedelta(days=n)
        return now + delta, s[m.end() :].strip()
    m = DATE_RE.match(s)
    if m:
        day, month = int(m.group(1)), int(m.group(2))
        hh = int(m.group(3)) if m.group(3) else 10
        mm = int(m.group(4)) if m.group(4) else 0
        try:
            due = now.replace(month=month, day=day, hour=hh, minute=mm, second=0, microsecond=0)
        except ValueError:
            return None, "такой даты нет"
        if due <= now:
            try:
                due = due.replace(year=due.year + 1)
            except ValueError:
                return None, "дата уже прошла"
        return due, s[m.end() :].strip()
    m = TIME_RE.match(s)
    if m:
        hh, mm = int(m.group(1)), int(m.group(2))
        if hh > 23 or mm > 59:
            return None, "такого времени нет"
        due = now.replace(hour=hh, minute=mm, second=0, microsecond=0)
        if due <= now:
            due = due + timedelta(days=1)
        return due, s[m.end() :].strip()
    return None, "не понял время"


def _fmt(dt: datetime) -> str:
    return dt.strftime("%d.%m %H:%M")


def handle(text: str, ctx):
    cmd, arg = common.split_command(text)
    now = ctx["now"]
    if cmd == "/remind":
        if not arg:
            return [{"text": "Пример: /remind 10m выключить духовку"}]
        due, rest = parse_when(arg, now)
        if due is None:
            return [{"text": "Не понял время (%s). Пример: /remind 10m текст, /remind 18:30 текст, /remind 25.12 10:00 текст" % rest}]
        if not rest:
            return [{"text": "Добавьте текст напоминания: /remind 10m что напомнить"}]
        lst = _all(ctx)
        if len(lst) >= MAX_ACTIVE:
            return [{"text": "Уже %d активных напоминаний — отмените лишние (/reminders)." % MAX_ACTIVE}]
        item = {"text": rest[:300], "due": int(due.timestamp()), "created": int(now.timestamp())}
        lst.append(item)
        ctx["store"].save()
        return [{"text": "Напомню %s: %s (№%d)" % (_fmt(due), item["text"], len(lst))}]
    if cmd == "/reminders":
        lst = [x for x in _all(ctx) if x.get("due", 0) > int(now.timestamp())]
        if not lst:
            return [{"text": "Активных напоминаний нет."}]
        lines = ["Активные напоминания:"]
        for i, x in enumerate(lst, 1):
            lines.append("%d. %s — %s" % (i, datetime.fromtimestamp(x["due"], now.tzinfo).strftime("%d.%m %H:%M"), x.get("text", "")))
        lines.append("Отменить: /forget номер")
        return [{"text": "\n".join(lines)}]
    if cmd == "/forget":
        try:
            num = int(arg.strip().split()[0])
        except Exception:
            return [{"text": "Укажите номер: /forget 1"}]
        lst = _all(ctx)
        if num < 1 or num > len(lst):
            return [{"text": "Нет напоминания #%d (всего %d)." % (num, len(lst))}]
        removed = lst.pop(num - 1)
        ctx["store"].save()
        return [{"text": "Отменено напоминание #%d: %s" % (num, removed.get("text", ""))}]
    return [{"text": "Команды: /remind время текст, /reminders, /forget номер."}]


def poll(ctx):
    """Просроченные напоминания → сообщения. Вызывается рантаймом раз в 10 с."""
    now_ts = int(ctx["now"].timestamp())
    bucket = ctx["store"].data.get("reminders") or {}
    out = []
    changed = False
    for user, lst in list(bucket.items()):
        keep = []
        for x in lst or []:
            if int(x.get("due", 0)) <= now_ts:
                out.append({"to": user, "text": "Напоминание: %s" % x.get("text", "")})
                changed = True
            else:
                keep.append(x)
        bucket[user] = keep
    if changed:
        ctx["store"].save()
    return out
