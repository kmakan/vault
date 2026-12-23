"""Проверки скриптовых ботов: обработчики без сети (HTTP подменяется).

Запуск: python3 -m unittest discover -s bots/runtime/tests -v
"""
from __future__ import annotations

import os
import sys
import tempfile
import unittest
from datetime import datetime, timedelta, timezone

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

from handlers import calc, common, notes, passgen, poll, quotes, rates, remind, weather  # noqa: E402
from botrunner import Store  # noqa: E402


class FakeStore(Store):
    def __init__(self):
        self.path = os.path.join(tempfile.mkdtemp(), "state.json")
        self._lock = __import__("threading").Lock()
        self.data = {}
        self.saves = 0

    def save(self):
        self.saves += 1


def ctx(store=None, sender="user@example.org", now=None):
    return {
        "from": sender,
        "now": now or datetime(2026, 12, 23, 12, 0, tzinfo=timezone(timedelta(hours=3))),
        "store": store or FakeStore(),
    }


def texts(out):
    return [x["text"] for x in out]


class WeatherTest(unittest.TestCase):
    def setUp(self):
        self._orig = common.http_get_json

    def tearDown(self):
        common.http_get_json = self._orig

    def test_city_forecast(self):
        calls = []

        def fake(url, timeout=8.0):
            calls.append(url)
            if "geocoding" in url:
                return {"results": [{"name": "Москва", "latitude": 55.75, "longitude": 37.62, "country": "Россия"}]}
            return {
                "current": {"temperature_2m": 3.2, "apparent_temperature": -1.0, "weather_code": 3, "wind_speed_10m": 4.2},
                "daily": {"temperature_2m_max": [5.0], "temperature_2m_min": [-2.0], "precipitation_probability_max": [30]},
            }

        common.http_get_json = fake
        out = texts(weather.handle("Москва", ctx()))
        self.assertEqual(len(out), 1)
        self.assertIn("Москва", out[0])
        self.assertIn("+3°C", out[0])
        self.assertIn("пасмурно", out[0])
        self.assertIn("осадки 30%", out[0])
        self.assertIn("name=%D0%9C%D0%BE%D1%81%D0%BA%D0%B2%D0%B0", calls[0])

    def test_not_found(self):
        common.http_get_json = lambda url, timeout=8.0: {"results": []}
        self.assertIn("Не нашёл город", texts(weather.handle("/weather Атлантида", ctx()))[0])

    def test_api_down(self):
        def boom(url, timeout=8.0):
            raise RuntimeError("down")

        common.http_get_json = boom
        self.assertIn("недоступен", texts(weather.handle("Москва", ctx()))[0])

    def test_empty_city_hint(self):
        self.assertIn("/weather", texts(weather.handle("/weather", ctx()))[0])


RATES_SAMPLE = {
    "Date": "2026-12-23T11:30:00+03:00",
    "Valute": {
        "USD": {"Nominal": 1, "Value": 78.5, "Previous": 78.1, "Name": "Доллар США"},
        "EUR": {"Nominal": 1, "Value": 92.25, "Previous": 91.9, "Name": "Евро"},
        "CNY": {"Nominal": 1, "Value": 10.85, "Previous": 10.85, "Name": "Китайский юань"},
    },
}


class RatesTest(unittest.TestCase):
    def setUp(self):
        self._orig = common.http_get_json

    def tearDown(self):
        common.http_get_json = self._orig

    def test_table(self):
        common.http_get_json = lambda url, timeout=8.0: RATES_SAMPLE
        t = texts(rates.handle("/rates", ctx()))[0]
        self.assertIn("23.12.2026", t)
        self.assertIn("USD: 78.5000 ₽", t)
        self.assertIn("+0.4000", t)
        self.assertIn("EUR: 92.2500 ₽", t)
        self.assertIn("CNY: 10.8500 ₽", t)  # без изменений — без стрелки, но строка есть
        self.assertNotIn("CNY: 10.8500 ₽ (", t)

    def test_alias_single(self):
        common.http_get_json = lambda url, timeout=8.0: RATES_SAMPLE
        self.assertEqual(texts(rates.handle("/rates евро", ctx()))[0], "EUR: 92.2500 ₽ (+0.3500)")

    def test_unknown_currency(self):
        common.http_get_json = lambda url, timeout=8.0: RATES_SAMPLE
        self.assertIn("Не знаю валюту", texts(rates.handle("/rates XYZ", ctx()))[0])

    def test_down(self):
        def boom(url, timeout=8.0):
            raise RuntimeError("x")

        common.http_get_json = boom
        self.assertIn("недоступен", texts(rates.handle("/rates", ctx()))[0])

    def test_plain_kursy(self):
        common.http_get_json = lambda url, timeout=8.0: RATES_SAMPLE
        out = texts(rates.handle("курсы", ctx()))[0]
        self.assertIn("Курсы ЦБ РФ", out)
        self.assertIn("USD: 78.5000 ₽", out)


class NotesTest(unittest.TestCase):
    def test_crud_and_isolation(self):
        st = FakeStore()
        c1, c2 = ctx(st, "a@x"), ctx(st, "b@x")
        self.assertIn("#1", texts(notes.handle("/note купить молоко", c1))[0])
        self.assertIn("#2", texts(notes.handle("/note позвонить", c1))[0])
        self.assertIn("1. купить молоко", texts(notes.handle("/notes", c1))[0])
        self.assertIn("Заметок пока нет", texts(notes.handle("/notes", c2))[0])
        self.assertIn("Удалена заметка #1", texts(notes.handle("/del 1", c1))[0])
        self.assertNotIn("купить молоко", texts(notes.handle("/notes", c1))[0])
        self.assertIn("Все заметки удалены", texts(notes.handle("/clear", c1))[0])

    def test_bad_index_and_empty(self):
        st = FakeStore()
        c = ctx(st)
        self.assertIn("Напишите текст", texts(notes.handle("/note", c))[0])
        self.assertIn("Укажите номер", texts(notes.handle("/del abc", c))[0])
        self.assertIn("Нет заметки", texts(notes.handle("/del 5", c))[0])


class RemindTest(unittest.TestCase):
    def test_relative_and_poll(self):
        st = FakeStore()
        c = ctx(st, "u@x")
        out = texts(remind.handle("/remind 10m выключить духовку", c))[0]
        self.assertIn("Напомню 23.12 12:10", out)
        self.assertIn("№1", out)
        # до срока — тишина
        self.assertEqual(remind.poll({"now": c["now"] + timedelta(minutes=5), "store": st}), [])
        due = remind.poll({"now": c["now"] + timedelta(minutes=11), "store": st})
        self.assertEqual(due, [{"to": "u@x", "text": "Напоминание: выключить духовку"}])
        # повторно не приходит
        self.assertEqual(remind.poll({"now": c["now"] + timedelta(minutes=12), "store": st}), [])

    def test_time_today_and_tomorrow(self):
        st = FakeStore()
        c = ctx(st)
        self.assertIn("23.12 18:30", texts(remind.handle("/remind 18:30 Встреча", c))[0])
        self.assertIn("24.12 09:00", texts(remind.handle("/remind 09:00 Завтра", c))[0])

    def test_date(self):
        st = FakeStore()
        c = ctx(st)
        self.assertIn("25.12 10:00", texts(remind.handle("/remind 25.12 10:00 Купить билет", c))[0])
        self.assertIn("10.01 10:00", texts(remind.handle("/remind 10.01 Билет", c))[0])

    def test_bad(self):
        st = FakeStore()
        c = ctx(st)
        self.assertIn("Не понял время", texts(remind.handle("/remind когда-нибудь спать", c))[0])
        self.assertIn("Добавьте текст", texts(remind.handle("/remind 10m", c))[0])
        self.assertIn("такой даты нет", texts(remind.handle("/remind 32.13 10:00 X", c))[0])

    def test_list_and_forget(self):
        st = FakeStore()
        c = ctx(st)
        remind.handle("/remind 10m раз", c)
        remind.handle("/remind 20m два", c)
        self.assertIn("1. 23.12 12:10 — раз", texts(remind.handle("/reminders", c))[0])
        self.assertIn("Отменено напоминание #1", texts(remind.handle("/forget 1", c))[0])
        self.assertEqual(len(st.data["reminders"]["user@example.org"]), 1)

    def test_other_user_does_not_get_reminder(self):
        st = FakeStore()
        a, b = ctx(st, "a@x"), ctx(st, "b@x")
        remind.handle("/remind 1m тайна", a)
        self.assertEqual(remind.poll({"now": a["now"] + timedelta(minutes=2), "store": st}),
                         [{"to": "a@x", "text": "Напоминание: тайна"}])
        self.assertEqual(remind.handle("/reminders", b), [{"text": "Активных напоминаний нет."}])


class CalcTest(unittest.TestCase):
    def test_arithmetic(self):
        self.assertEqual(texts(calc.handle("/calc 2+2", ctx()))[0], "2+2 = 4")
        self.assertEqual(texts(calc.handle("(1250*0.13+50)/2", ctx()))[0], "(1250*0.13+50)/2 = 106.25")
        self.assertEqual(texts(calc.handle("/calc 2^10", ctx()))[0], "2^10 = 1024")
        self.assertEqual(texts(calc.handle("/calc sqrt(81)", ctx()))[0], "sqrt(81) = 9")

    def test_rejects_code(self):
        out = texts(calc.handle("/calc __import__('os').system('id')", ctx()))[0]
        self.assertIn("Не понял выражение", out)

    def test_too_big(self):
        out = texts(calc.handle("/calc 9**99999", ctx()))[0]
        self.assertIn("Слишком большое", out)

    def test_units(self):
        self.assertIn("100 км = 62.137119 мили", texts(calc.handle("100 км в мили", ctx()))[0])
        self.assertIn("36.6 c = 97.88", texts(calc.handle("36.6 c в f", ctx()))[0])
        self.assertIn("разного рода", texts(calc.handle("5 кг в км", ctx()))[0])
        self.assertIn("Не знаю таких единиц", texts(calc.handle("5 кг в попугаях", ctx()))[0])

    def test_empty(self):
        self.assertIn("/calc", texts(calc.handle("", ctx()))[0])


class PassgenTest(unittest.TestCase):
    def test_default_four(self):
        lines = texts(passgen.handle("/pass", ctx()))[0].split("\n")
        self.assertEqual(len(lines), 4)
        for p in lines:
            self.assertGreaterEqual(len(p), 16)

    def test_length_and_count(self):
        lines = texts(passgen.handle("/pass 24 3", ctx()))[0].split("\n")
        self.assertEqual(len(lines), 3)
        self.assertTrue(all(len(p) == 24 for p in lines))
        one = texts(passgen.handle("/pass 20", ctx()))[0]
        self.assertEqual(len(one), 20)

    def test_class_coverage(self):
        import re

        for _ in range(20):
            p = texts(passgen.handle("/pass 12", ctx()))[0]
            self.assertRegex(p, r"[a-z]")
            self.assertRegex(p, r"[A-Z]")
            self.assertRegex(p, r"[0-9]")
            self.assertRegex(p, r"[!@#$%^&*\-_=+?]")

    def test_phrase(self):
        p = texts(passgen.handle("/phrase 4", ctx()))[0]
        parts = p.split("-")
        self.assertEqual(len(parts), 5)  # 4 слова + число


class QuotesTest(unittest.TestCase):
    def test_random(self):
        t = texts(quotes.handle("/quote", ctx()))[0]
        self.assertTrue(t.startswith("«"))
        self.assertIn("—", t)

    def test_author(self):
        t = texts(quotes.handle("/quote Сенека", ctx()))[0]
        self.assertIn("Сенека", t)
        t2 = texts(quotes.handle("/quote пословица", ctx()))[0]
        self.assertIn("Пословица", t2)

    def test_list_and_unknown(self):
        self.assertIn("Авторы:", texts(quotes.handle("/quote list", ctx()))[0])
        self.assertIn("нет цитат", texts(quotes.handle("/quote НетТакогоАвтора", ctx()))[0])


class PollTest(unittest.TestCase):
    def test_create_vote_results(self):
        st = FakeStore()
        c = ctx(st, "a@x")
        out = texts(poll.handle("/poll Встречу в 18 или 19? | 18:00 | 19:00", c))[0]
        self.assertIn("Опрос #1", out)
        self.assertIn("1) 18:00", out)
        self.assertIn("/vote 1 номер_варианта", out)
        self.assertIn("Голос учтён", texts(poll.handle("/vote 1 2", ctx(st, "a@x")))[0])
        self.assertIn("Голос учтён", texts(poll.handle("/vote 1 1", ctx(st, "b@x")))[0])
        res = texts(poll.handle("/results 1", ctx(st, "a@x")))[0]
        self.assertIn("1) 18:00 — 1 (50%)", res)
        self.assertIn("2) 19:00 — 1 (50%)", res)
        self.assertIn("Всего голосов: 2", res)

    def test_vote_change(self):
        st = FakeStore()
        c = ctx(st, "a@x")
        poll.handle("/poll Q | A | B", c)
        poll.handle("/vote 1 1", c)
        poll.handle("/vote 1 2", c)
        res = texts(poll.handle("/results 1", c))[0]
        self.assertIn("1) A — 0", res)
        self.assertIn("2) B — 1", res)

    def test_errors(self):
        st = FakeStore()
        c = ctx(st)
        self.assertIn("Формат", texts(poll.handle("/poll только вопрос", c))[0])
        self.assertIn("Нужно минимум два", texts(poll.handle("/poll Q | A | ", c))[0])
        self.assertIn("Нет опроса", texts(poll.handle("/vote 9 1", c))[0])
        poll.handle("/poll Q | A | B", c)
        self.assertIn("варианты 1..2", texts(poll.handle("/vote 1 5", c))[0])
        self.assertIn("Формат", texts(poll.handle("/vote x", c))[0])


if __name__ == "__main__":
    unittest.main()
