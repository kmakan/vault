"""Заметки: короткие личные записи в чате с ботом.

Состояние — только в каталоге бота (state.json): ни сервера, ни облака. Ключ
заметок — адрес собеседника, так что у каждого свой список.
"""
from __future__ import annotations

from . import common

BOT_NAME = "Заметки"
START_TEXT = (
    "Я сохраняю короткие заметки: /note купить молоко — добавить, "
    "/notes — показать список."
)
HELP_EXTRA = "Заметки хранятся у бота на устройстве владельца, не в облаке."
COMMANDS = [
    {"cmd": "note", "desc": "Добавить заметку", "descriptions": {"ru": "Добавить заметку", "en": "Add a note", "zh": "添加笔记"}},
    {"cmd": "notes", "desc": "Список заметок", "descriptions": {"ru": "Список заметок", "en": "List notes", "zh": "笔记列表"}},
    {"cmd": "del", "desc": "Удалить заметку по номеру", "descriptions": {"ru": "Удалить заметку по номеру", "en": "Delete note by number", "zh": "按编号删除"}},
    {"cmd": "clear", "desc": "Удалить все заметки", "descriptions": {"ru": "Удалить все заметки", "en": "Clear my notes", "zh": "清空笔记"}},
]
MAX_NOTES = 100
MAX_NOTE_CHARS = 500


def _notes(ctx):
    bucket = ctx["store"].data.setdefault("notes", {})
    return bucket.setdefault(str(ctx["from"]).lower(), [])


def handle(text: str, ctx):
    cmd, arg = common.split_command(text)
    if not cmd:
        return [{"text": "Команды: /note текст, /notes, /del номер, /clear. Подробнее — /help."}]
    if cmd in ("/note", "/add"):
        body = arg.strip()
        if not body:
            return [{"text": "Напишите текст заметки: /note купить молоко"}]
        if len(body) > MAX_NOTE_CHARS:
            return [{"text": "Заметка длиннее %d символов — сократите." % MAX_NOTE_CHARS}]
        lst = _notes(ctx)
        if len(lst) >= MAX_NOTES:
            return [{"text": "Уже %d заметок — удалите лишние (/notes, /del номер)." % MAX_NOTES}]
        lst.append(body)
        ctx["store"].save()
        return [{"text": "Заметка #%d сохранена." % len(lst)}]
    if cmd == "/notes":
        lst = _notes(ctx)
        if not lst:
            return [{"text": "Заметок пока нет. Добавьте: /note текст"}]
        lines = ["Ваши заметки:"]
        for i, n in enumerate(lst, 1):
            lines.append("%d. %s" % (i, n))
        return [{"text": "\n".join(lines)}]
    if cmd in ("/del", "/delete"):
        try:
            num = int(arg.strip().split()[0])
        except Exception:
            return [{"text": "Укажите номер: /del 2"}]
        lst = _notes(ctx)
        if num < 1 or num > len(lst):
            return [{"text": "Нет заметки #%d (всего %d)." % (num, len(lst))}]
        removed = lst.pop(num - 1)
        ctx["store"].save()
        return [{"text": "Удалена заметка #%d: %s" % (num, removed)}]
    if cmd == "/clear":
        bucket = ctx["store"].data.setdefault("notes", {})
        bucket[str(ctx["from"]).lower()] = []
        ctx["store"].save()
        return [{"text": "Все заметки удалены."}]
    return [{"text": "Не знаю такой команды. /help"}]
