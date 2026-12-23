"""Калькулятор: арифметика и простые конвертации единиц.

Выражение считается через `ast` (никакого `eval`): только числа, + − * / // %
** и функции sqrt/abs/round, плюс конвертация «X единица в единицу».
"""
from __future__ import annotations

import ast
import math
import operator
import re

from . import common

BOT_NAME = "Калькулятор"
START_TEXT = (
    "Считаю выражения: /calc (1250*0.13+50)/2. Конвертирую единицы: "
    "«100 км в мили», «36.6 c в f»."
)
HELP_EXTRA = "Единицы: мм/см/м/км/дюйм/фут/миля, г/кг/фунт/унция, c/f/k, мл/л, кб/мб/гб."
COMMANDS = [
    {"cmd": "calc", "desc": "Посчитать выражение", "descriptions": {"ru": "Посчитать выражение", "en": "Evaluate expression", "zh": "计算表达式"}},
]

BIN = {
    ast.Add: operator.add,
    ast.Sub: operator.sub,
    ast.Mult: operator.mul,
    ast.Div: operator.truediv,
    ast.FloorDiv: operator.floordiv,
    ast.Mod: operator.mod,
    ast.Pow: operator.pow,
}
FUNCS = {"sqrt": math.sqrt, "abs": abs, "round": round, "min": min, "max": max, "sin": math.sin, "cos": math.cos}
CONSTS = {"pi": math.pi, "e": math.e}
MAX_POW = 10 ** 6

# (коэффициент к базовой единице) — база: метр, грамм, литр, байт.
UNITS = {
    # длина → метр
    "мм": ("len", 0.001), "миллиметр": ("len", 0.001), "миллиметров": ("len", 0.001),
    "см": ("len", 0.01), "сантиметр": ("len", 0.01), "сантиметров": ("len", 0.01),
    "м": ("len", 1.0), "метр": ("len", 1.0), "метров": ("len", 1.0),
    "км": ("len", 1000.0), "километр": ("len", 1000.0), "километров": ("len", 1000.0),
    "дюйм": ("len", 0.0254), "дюймов": ("len", 0.0254), "in": ("len", 0.0254), "inch": ("len", 0.0254),
    "фут": ("len", 0.3048), "футов": ("len", 0.3048), "ft": ("len", 0.3048),
    "миля": ("len", 1609.344), "миль": ("len", 1609.344), "мили": ("len", 1609.344), "mi": ("len", 1609.344),
    # масса → грамм
    "г": ("mass", 1.0), "грамм": ("mass", 1.0), "граммов": ("mass", 1.0),
    "кг": ("mass", 1000.0), "килограмм": ("mass", 1000.0), "килограммов": ("mass", 1000.0),
    "т": ("mass", 1000000.0), "тонна": ("mass", 1000000.0),
    "фунт": ("mass", 453.59237), "фунтов": ("mass", 453.59237), "lb": ("mass", 453.59237),
    "унция": ("mass", 28.349523125), "oz": ("mass", 28.349523125),
    # объём → литр
    "мл": ("vol", 0.001), "миллилитр": ("vol", 0.001), "миллилитров": ("vol", 0.001),
    "л": ("vol", 1.0), "литр": ("vol", 1.0), "литров": ("vol", 1.0),
    "галлон": ("vol", 3.785411784), "галлонов": ("vol", 3.785411784),
    # данные → байт
    "б": ("data", 1.0), "байт": ("data", 1.0),
    "кб": ("data", 1024.0), "kb": ("data", 1024.0), "кбайт": ("data", 1024.0),
    "мб": ("data", 1024.0 ** 2), "mb": ("data", 1024.0 ** 2), "мбайт": ("data", 1024.0 ** 2),
    "гб": ("data", 1024.0 ** 3), "gb": ("data", 1024.0 ** 3), "гбайт": ("data", 1024.0 ** 3),
    # температура — особая (нелинейная)
    "c": ("temp", 0.0), "°c": ("temp", 0.0), "ц": ("temp", 0.0), "цельсий": ("temp", 0.0),
    "f": ("temp", 0.0), "°f": ("temp", 0.0), "фаренгейт": ("temp", 0.0),
    "k": ("temp", 0.0), "к": ("temp", 0.0), "кельвин": ("temp", 0.0),
}

CONV_RE = re.compile(r"^\s*(-?\d+(?:[.,]\d+)?)\s*([^\s\d]+)\s+(?:в|in|to)\s+([^\s\d]+)\s*$", re.IGNORECASE)


class TooBig(Exception):
    pass


def _eval_node(node):
    if isinstance(node, ast.Expression):
        return _eval_node(node.body)
    if isinstance(node, ast.Constant):
        if isinstance(node.value, (int, float)):
            return node.value
        raise ValueError("unsupported constant")
    if isinstance(node, ast.BinOp):
        op = BIN.get(type(node.op))
        if op is None:
            raise ValueError("unsupported operator")
        left, right = _eval_node(node.left), _eval_node(node.right)
        if isinstance(node.op, ast.Pow) and abs(right) > 1000:
            raise TooBig()
        val = op(left, right)
        if isinstance(val, complex) or abs(val) > 1e18:
            raise TooBig()
        return val
    if isinstance(node, ast.UnaryOp):
        if isinstance(node.op, ast.USub):
            return -_eval_node(node.operand)
        if isinstance(node.op, ast.UAdd):
            return +_eval_node(node.operand)
        raise ValueError("unsupported unary")
    if isinstance(node, ast.Call):
        if not isinstance(node.func, ast.Name) or node.func.id not in FUNCS:
            raise ValueError("unsupported func")
        args = [_eval_node(a) for a in node.args]
        return FUNCS[node.func.id](*args)
    if isinstance(node, ast.Name):
        if node.id.lower() in CONSTS:
            return CONSTS[node.id.lower()]
        raise ValueError("unknown name")
    raise ValueError("unsupported node")


def safe_eval(expr: str):
    tree = ast.parse(expr, mode="eval")
    return _eval_node(tree)


def _num(v: float) -> str:
    if abs(v - round(v)) < 1e-9:
        return "%d" % round(v)
    s = ("%.6f" % v).rstrip("0").rstrip(".")
    return s


def convert(num: float, src: str, dst: str):
    a = UNITS.get(src.lower())
    b = UNITS.get(dst.lower())
    if not a or not b or a[0] != b[0]:
        return None
    if a[0] == "temp":
        s, d = src.lower(), dst.lower()
        # к цельсию
        if s in ("f", "°f", "фаренгейт"):
            c = (num - 32) * 5.0 / 9.0
        elif s in ("k", "к", "кельвин"):
            c = num - 273.15
        else:
            c = num
        if d in ("f", "°f", "фаренгейт"):
            return c * 9.0 / 5.0 + 32
        if d in ("k", "к", "кельвин"):
            return c + 273.15
        return c
    return num * a[1] / b[1]


def handle(text: str, ctx):
    cmd, arg = common.split_command(text)
    expr = arg if cmd else (text or "").strip()
    if not expr:
        return [{"text": "Пример: /calc 2+2 или «100 км в мили»"}]
    m = CONV_RE.match(expr)
    if m:
        num = float(m.group(1).replace(",", "."))
        res = convert(num, m.group(2), m.group(3))
        if res is None:
            return [{"text": "Не знаю таких единиц или они разного рода. /help — список."}]
        return [{"text": "%s %s = %s %s" % (_num(num), m.group(2), _num(res), m.group(3))}]
    cleaned = expr.replace(",", ".").replace("^", "**").replace("×", "*").replace("÷", "/").replace("−", "-")
    try:
        val = safe_eval(cleaned)
    except TooBig:
        return [{"text": "Слишком большое число — так не посчитаю."}]
    except Exception:
        return [{"text": "Не понял выражение. Пример: /calc (1250*0.13+50)/2"}]
    if isinstance(val, float) and (math.isnan(val) or math.isinf(val)):
        return [{"text": "Результат не число."}]
    return [{"text": "%s = %s" % (expr, _num(float(val)))}]
