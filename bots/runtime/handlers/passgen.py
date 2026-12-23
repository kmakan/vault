"""Генератор паролей и парольных фраз (локально, без сети и без состояния)."""
from __future__ import annotations

import secrets
import string

from . import common

BOT_NAME = "Пароли"
START_TEXT = (
    "Генерирую пароли: /pass — 4 пароля по 16 символов, /pass 24 — один на 24, "
    "/pass 20 3 — три по 20. Фразы: /phrase 4."
)
HELP_EXTRA = "Пароли создаются на устройстве бота через secrets (криптослучайность). Никуда не сохраняются."
COMMANDS = [
    {"cmd": "pass", "desc": "Сгенерировать пароль(и)", "descriptions": {"ru": "Сгенерировать пароль", "en": "Generate password", "zh": "生成密码"}},
    {"cmd": "phrase", "desc": "Парольная фраза из слов", "descriptions": {"ru": "Парольная фраза из слов", "en": "Passphrase from words", "zh": "词组口令"}},
]

LOWER = "abcdefghijkmnopqrstuvwxyz"  # без l
UPPER = "ABCDEFGHJKLMNPQRSTUVWXYZ"  # без I, O
DIGITS = "23456789"  # без 0, 1
SYMBOLS = "!@#$%^&*-_=+?"
ALPHABET = LOWER + UPPER + DIGITS + SYMBOLS
WORDS = (
    "калитка сосна туман берег роза маяк шапка медведь река тополь закат вьюга "
    "камень молоко облако парус песня ручей свеча тропа фонарь холодец яблоко зима "
    "горка дым лиса мост окно плед сарай тучка утро чайка шишка ящик веник гром "
    "дуб ёлка жасмин зонт изюм йогурт капля липа мышь нить орех парта рюкзак"
).split()


def _gen(length: int) -> str:
    # Гарантируем все четыре класса символов (иначе «пароль без цифры»).
    chars = [
        secrets.choice(LOWER),
        secrets.choice(UPPER),
        secrets.choice(DIGITS),
        secrets.choice(SYMBOLS),
    ]
    chars += [secrets.choice(ALPHABET) for _ in range(max(0, length - 4))]
    secrets.SystemRandom().shuffle(chars)
    return "".join(chars)


def _phrase(words: int) -> str:
    picked = [secrets.choice(WORDS) for _ in range(max(3, min(words, 8)))]
    return "-".join(picked) + "-" + str(secrets.randbelow(90) + 10)


def handle(text: str, ctx):
    cmd, arg = common.split_command(text)
    if cmd == "/pass" or (not cmd and "парол" in (text or "").lower()):
        parts = arg.split()
        try:
            length = int(parts[0]) if parts else 16
            count = int(parts[1]) if len(parts) > 1 else (1 if parts else 4)
        except Exception:
            return [{"text": "Формат: /pass 20 3 (длина и сколько штук)."}]
        length = max(8, min(length, 64))
        count = max(1, min(count, 10))
        lines = [_gen(length) for _ in range(count)]
        return [{"text": "\n".join(lines)}]
    if cmd in ("/phrase", "/passphrase"):
        try:
            n = int(arg.strip().split()[0]) if arg.strip() else 4
        except Exception:
            n = 4
        return [{"text": _phrase(n)}]
    return [{"text": "Команды: /pass [длина] [сколько], /phrase [слов]."}]
