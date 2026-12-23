"""Опросы в чате: создать, проголосовать, посмотреть итоги.

Кнопок нет намеренно: у скриптового бота нет серверного колбэка, а нажатие
кнопки — отдельный конверт, который `vault --listen` обрабатывает как сигнал,
а не как текст. Поэтому голос — обычная команда `/vote номер вариант`.

    /poll Встречу в 18:00 или в 19:00? | 18:00 | 19:00
    /vote 1 2
    /results 1
"""
from __future__ import annotations

from . import common

BOT_NAME = "Опросы"
START_TEXT = (
    "Создам опрос: /poll Вопрос | вариант 1 | вариант 2. "
    "Голос: /vote номер опроса номер варианта. Итоги: /results номер."
)
HELP_EXTRA = "Опрос создаёт автор; голосовать можно один раз, но можно передумать (голос перезаписывается)."
COMMANDS = [
    {"cmd": "poll", "desc": "Создать опрос", "descriptions": {"ru": "Создать опрос", "en": "Create a poll", "zh": "创建投票"}},
    {"cmd": "vote", "desc": "Проголосовать", "descriptions": {"ru": "Проголосовать", "en": "Vote", "zh": "投票"}},
    {"cmd": "results", "desc": "Итоги опроса", "descriptions": {"ru": "Итоги опроса", "en": "Poll results", "zh": "投票结果"}},
]
MAX_POLLS = 50
MAX_OPTIONS = 10


def _polls(ctx):
    return ctx["store"].data.setdefault("polls", {})


def _render(pid: str, p: dict) -> str:
    opts = p.get("opts") or []
    votes = p.get("votes") or {}
    counts = [0] * len(opts)
    for idx in votes.values():
        if isinstance(idx, int) and 0 <= idx < len(opts):
            counts[idx] += 1
    total = sum(counts)
    lines = ["Опрос #%s: %s" % (pid, p.get("q", ""))]
    for i, o in enumerate(opts):
        c = counts[i]
        pct = (100 * c // total) if total else 0
        lines.append("%d) %s — %d (%d%%)" % (i + 1, o, c, pct))
    lines.append("Всего голосов: %d" % total)
    if total == 0:
        lines.append("Голосуйте: /vote %s номер_варианта" % pid)
    return "\n".join(lines)


def handle(text: str, ctx):
    cmd, arg = common.split_command(text)
    polls = _polls(ctx)
    if cmd == "/poll":
        parts = [x.strip() for x in arg.split("|")]
        if len(parts) < 3 or not parts[0]:
            return [{"text": "Формат: /poll Вопрос | вариант 1 | вариант 2"}]
        q, opts = parts[0], [o for o in parts[1:] if o]
        if len(opts) < 2:
            return [{"text": "Нужно минимум два варианта."}]
        if len(opts) > MAX_OPTIONS:
            return [{"text": "Слишком много вариантов (максимум %d)." % MAX_OPTIONS}]
        if len(q) > 150 or any(len(o) > 60 for o in opts):
            return [{"text": "Вопрос до 150 символов, вариант — до 60."}]
        if len(polls) >= MAX_POLLS:
            # старые опросы не копим: убираем самый ранний
            oldest = sorted(polls.keys(), key=lambda k: int(k) if k.isdigit() else 0)[0]
            polls.pop(oldest, None)
        pid = str(int(ctx["store"].data.get("poll_next", 1)))
        ctx["store"].data["poll_next"] = int(pid) + 1
        polls[pid] = {"q": q, "opts": opts, "votes": {}, "from": str(ctx["from"]).lower()}
        ctx["store"].save()
        return [{"text": _render(pid, polls[pid])}]
    if cmd == "/vote":
        parts = arg.split()
        if len(parts) != 2 or not all(x.isdigit() for x in parts):
            return [{"text": "Формат: /vote номер_опроса номер_варианта"}]
        pid, variant = parts[0], int(parts[1])
        p = polls.get(pid)
        if not p:
            return [{"text": "Нет опроса #%s." % pid}]
        if variant < 1 or variant > len(p.get("opts") or []):
            return [{"text": "В опросе #%s варианты 1..%d." % (pid, len(p.get("opts") or []))}]
        p.setdefault("votes", {})[str(ctx["from"]).lower()] = variant - 1
        ctx["store"].save()
        return [{"text": "Голос учтён: опрос #%s, вариант %d.\n\n%s" % (pid, variant, _render(pid, p))}]
    if cmd == "/results":
        pid = arg.strip().split()[0] if arg.strip() else ""
        if not pid:
            if not polls:
                return [{"text": "Опросов ещё нет. Создайте: /poll Вопрос | да | нет"}]
            return [{"text": "Опросы: " + ", ".join("#%s" % k for k in sorted(polls, key=lambda x: int(x) if x.isdigit() else 0)) + ". Итоги: /results номер"}]
        p = polls.get(pid)
        if not p:
            return [{"text": "Нет опроса #%s." % pid}]
        return [{"text": _render(pid, p)}]
    return [{"text": "Команды: /poll Вопрос | вариант 1 | вариант 2, /vote номер вариант, /results номер."}]
