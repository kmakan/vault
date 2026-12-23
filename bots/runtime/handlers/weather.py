"""Погода: текущая погода и прогноз на день по названию города.

Данные — открытые API Open-Meteo (geocoding + forecast), без ключа и без
аккаунта: боту не нужен сервер-посредник, он сам ходит в сеть со своей машины.
"""
from __future__ import annotations

from . import common

BOT_NAME = "Погода"
START_TEXT = (
    "Я показываю погоду. Напишите название города — например «Москва» — "
    "или /weather Berlin."
)
HELP_EXTRA = "Можно просто написать название города одним сообщением."
COMMANDS = [
    {
        "cmd": "weather",
        "desc": "Погода в городе",
        "descriptions": {"ru": "Погода в городе", "en": "Weather in a city", "zh": "城市天气"},
    }
]
COMMAND_ALIASES = ["/w"]

GEO_URL = "https://geocoding-api.open-meteo.com/v1/search?count=1&language=ru&format=json&name="
FORECAST_URL = (
    "https://api.open-meteo.com/v1/forecast"
    "?current=temperature_2m,apparent_temperature,weather_code,wind_speed_10m"
    "&daily=temperature_2m_max,temperature_2m_min,precipitation_probability_max"
    "&timezone=auto&forecast_days=1&latitude={lat}&longitude={lon}"
)

# Коды WMO (weather_code из Open-Meteo) — коротко по-русски.
WMO = {
    0: "ясно",
    1: "почти ясно",
    2: "переменная облачность",
    3: "пасмурно",
    45: "туман",
    48: "туман с изморозью",
    51: "слабая морось",
    53: "морось",
    55: "сильная морось",
    56: "ледяная морось",
    57: "сильная ледяная морось",
    61: "небольшой дождь",
    63: "дождь",
    65: "сильный дождь",
    66: "ледяной дождь",
    67: "сильный ледяной дождь",
    71: "небольшой снег",
    73: "снег",
    75: "сильный снег",
    77: "снежная крупа",
    80: "небольшие ливни",
    81: "ливни",
    82: "сильные ливни",
    85: "снежные заряды",
    86: "сильные снежные заряды",
    95: "гроза",
    96: "гроза с градом",
    99: "сильная гроза с градом",
}


def _fmt_temp(v) -> str:
    try:
        x = float(v)
    except (TypeError, ValueError):
        return "?"
    return ("%+.0f°C" % x) if abs(x) >= 0.5 else "0°C"


def _lookup_city(city: str):
    data = common.http_get_json(GEO_URL + common.urlquote(city))
    results = (data or {}).get("results") or []
    return results[0] if results else None


def _forecast(lat, lon):
    url = FORECAST_URL.format(lat=lat, lon=lon)
    return common.http_get_json(url)


def handle(text: str, ctx):
    cmd, arg = common.split_command(text)
    if cmd and cmd not in ("/weather", "/w"):
        return [{"text": "Не знаю такой команды. /help"}]
    city = arg if cmd else (text or "").strip()
    if not city:
        return [{"text": "Напишите город, например: /weather Москва"}]
    if len(city) > 80:
        return [{"text": "Слишком длинное название города."}]
    try:
        place = _lookup_city(city)
    except Exception:
        return [{"text": "Сервис погоды сейчас недоступен — попробуйте позже."}]
    if not place:
        return [{"text": "Не нашёл город «%s». Проверьте написание." % city}]
    try:
        fc = _forecast(place.get("latitude"), place.get("longitude"))
    except Exception:
        return [{"text": "Город нашёл, а прогноз не получил — сервис недоступен. Попробуйте позже."}]
    cur = (fc or {}).get("current") or {}
    daily = (fc or {}).get("daily") or {}
    title = place.get("name") or city
    extra = ", ".join(x for x in (place.get("admin1"), place.get("country")) if x)
    lines = ["Погода: %s%s" % (title, (" (" + extra + ")") if extra else "")]
    if cur:
        desc = WMO.get(int(cur.get("weather_code") or -1), "")
        line = "Сейчас: %s" % _fmt_temp(cur.get("temperature_2m"))
        if cur.get("apparent_temperature") is not None:
            line += " (ощущается %s)" % _fmt_temp(cur.get("apparent_temperature"))
        if desc:
            line += ", " + desc
        lines.append(line)
        wind = cur.get("wind_speed_10m")
        if wind is not None:
            lines.append("Ветер: %.0f м/с" % float(wind))
    tmax = (daily.get("temperature_2m_max") or [None])[0]
    tmin = (daily.get("temperature_2m_min") or [None])[0]
    if tmax is not None or tmin is not None:
        line = "Сегодня: от %s до %s" % (_fmt_temp(tmin), _fmt_temp(tmax))
        rain = (daily.get("precipitation_probability_max") or [None])[0]
        if rain is not None:
            line += ", осадки %d%%" % int(rain)
        lines.append(line)
    return [{"text": "\n".join(lines)}]
