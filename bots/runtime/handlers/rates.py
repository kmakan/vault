"""Курсы валют: официальные курсы ЦБ РФ на сегодня (cbr-xml-daily.ru).

API — открытый JSON-снимок ежедневных данных ЦБ, без ключа.
"""
from __future__ import annotations

from datetime import datetime

from . import common

BOT_NAME = "Курсы валют"
START_TEXT = "Пришлите /rates — покажу официальные курсы ЦБ РФ на сегодня."
HELP_EXTRA = "Можно уточнить валюту: /rates USD или /rates евро."
COMMANDS = [
    {
        "cmd": "rates",
        "desc": "Курсы ЦБ РФ на сегодня",
        "descriptions": {"ru": "Курсы ЦБ РФ на сегодня", "en": "CBR exchange rates", "zh": "今日央行汇率"},
    }
]
COMMAND_ALIASES = ["/rate", "/курс", "/курсы"]

URL = "https://www.cbr-xml-daily.ru/daily_json.js"

# Короткие подписи для частых валют (остальные — Name из ответа ЦБ).
SHOW = ("USD", "EUR", "CNY", "GBP", "CHF", "TRY", "KZT", "BYN")
ALIASES = {
    "доллар": "USD",
    "доллары": "USD",
    "бакс": "USD",
    "доллар сша": "USD",
    "евро": "EUR",
    "юань": "CNY",
    "фунт": "GBP",
    "франк": "CHF",
    "лира": "TRY",
    "тенге": "KZT",
    "белорусский рубль": "BYN",
}


def _rate_line(code: str, v: dict) -> str:
    nominal = int(v.get("Nominal") or 1)
    value = float(v.get("Value") or 0)
    prev = float(v.get("Previous") or value)
    arrow = ""
    if prev and abs(value - prev) > 1e-9:
        arrow = " (%s%.4f)" % ("+" if value > prev else "−", abs(value - prev))
    if nominal != 1:
        return "%s: %.4f ₽ за %d" % (code, value, nominal)
    return "%s: %.4f ₽%s" % (code, value, arrow)


def handle(text: str, ctx):
    cmd, arg = common.split_command(text)
    t = (text or "").strip().lower()
    if not cmd and "курс" not in t:
        return [{"text": "Пришлите /rates — покажу курсы валют ЦБ РФ."}]
    try:
        data = common.http_get_json(URL)
    except Exception:
        return [{"text": "Сервис курсов сейчас недоступен — попробуйте позже."}]
    valute = (data or {}).get("Valute") or {}
    if not valute:
        return [{"text": "Курсы не получены: пустой ответ сервиса."}]
    want = (arg or "").strip() if cmd else ""
    if want:
        code = want.upper()
        code = ALIASES.get(want.lower(), code)
        if code in valute:
            return [{"text": _rate_line(code, valute[code])}]
        return [{"text": "Не знаю валюту «%s». Например: /rates USD" % want}]
    date = (data or {}).get("Date") or ""
    try:
        date = datetime.strptime(date[:10], "%Y-%m-%d").strftime("%d.%m.%Y")
    except Exception:
        pass
    lines = ["Курсы ЦБ РФ%s:" % ((" на " + date) if date else "")]
    for code in SHOW:
        v = valute.get(code)
        if v:
            lines.append(_rate_line(code, v))
    return [{"text": "\n".join(lines)}]
