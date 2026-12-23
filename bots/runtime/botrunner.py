#!/usr/bin/env python3
"""Хост скриптовых ботов Vault (без LLM и без сервера-посредника).

Бот в Vault — обычный аккаунт: почтовый ящик плюс свой ключ. Сервер не знает,
что это бот, и не даёт ему привилегий. Этот рантайм запускает
`vault --listen` (NDJSON: события в stdout, команды в stdin) и передаёт текст
входящих сообщений в обработчик бота (`handlers/<id>.py`). Ответ уходит тем же
путём, что и у человека: E2E-конверт на адрес собеседника.

Почему без сервера-посредника: у бота нет бэкенда в облаке. Процесс живёт на
машине владельца аккаунта, видит только письма своего ящика и держит состояние
в каталоге бота (`state.json`, права 600).

Запуск:

    python3 botrunner.py --handler weather --email weather@vault-msg.tech \\
        --password-file /home/bots/weather/password.txt \\
        --home /home/bots/weather --vault /home/maksim/vault-bots/vault

Что делает:

  * `/start`, `/help`, `/ping`, `/commands` — служебные ответы (без обработчика);
  * `/start` и `/help` присылают конверт `bot_commands` — меню команд, которое
    приложение показывает при вводе `/`;
  * остальной текст — в обработчик (`handle`);
  * раз в 10 секунд — `poll` обработчика: отложенные сообщения (напоминания);
  * сообщения от ботов (`bot: true`) и от себя игнорируются — два бота не
    зацикливаются;
  * состояние — `state.json` рядом с ключами бота; пишется атомарно.

Правило: если обработчик упал на сообщении, собеседник получает честное «не
получилось, попробуйте позже», а не тишину; причина пишется в лог (stderr).
"""
from __future__ import annotations

import argparse
import importlib
import json
import os
import subprocess
import sys
import threading
import time
import traceback
from datetime import datetime, timedelta, timezone

TICK_SECS = 10
MAX_TEXT_IN = 4096
MAX_REPLY_CHARS = 4096


def now_msk() -> datetime:
    """Текущее время в МСК (UTC+3) — боты показывают время собеседнику."""
    return datetime.now(timezone(timedelta(seconds=3 * 3600)))


class Store:
    """Состояние бота: один JSON-файл, атомарная запись, права 600."""

    def __init__(self, path: str):
        self.path = path
        self._lock = threading.Lock()
        self.data = {}
        try:
            with open(path, "r", encoding="utf-8") as f:
                loaded = json.load(f)
            if isinstance(loaded, dict):
                self.data = loaded
        except FileNotFoundError:
            pass
        except Exception as e:  # битый файл не должен ронять бота
            print("[store] state.json не прочитан: %s" % e, file=sys.stderr)

    def save(self) -> None:
        with self._lock:
            tmp = self.path + ".tmp"
            with open(tmp, "w", encoding="utf-8") as f:
                json.dump(self.data, f, ensure_ascii=False, indent=1)
            os.chmod(tmp, 0o600)
            os.replace(tmp, self.path)


def load_handler(name: str):
    mod = importlib.import_module("handlers.%s" % name)
    return mod


class Runner:
    def __init__(self, args):
        self.args = args
        self.handler = load_handler(args.handler)
        self.handler_id = args.handler
        self.bot_name = getattr(self.handler, "BOT_NAME", args.handler)
        self.store = Store(os.path.join(args.home, "state.json"))
        self._write_lock = threading.Lock()
        self._proc = None
        self._ready = False
        self._stop = threading.Event()
        self._last_reply = {}
        self.command_names = {"/" + str(c.get("cmd")) for c in getattr(self.handler, "COMMANDS", []) if c.get("cmd")}
        self.command_names |= set(getattr(self.handler, "COMMAND_ALIASES", []) or [])

    # ── обмен с `vault --listen` ─────────────────────────────────────────────
    def send(self, to: str, text: str, reply_to: str = "", msg_type: str = "") -> None:
        text = str(text or "")
        if len(text) > MAX_REPLY_CHARS:
            text = text[: MAX_REPLY_CHARS - 16] + "\n…(обрезано)"
        cmd = {
            "action": "send",
            "to": to,
            "text": text,
            "reply_to": reply_to or "",
            "name": self.bot_name,
        }
        if msg_type:
            cmd["type"] = msg_type
        line = json.dumps(cmd, ensure_ascii=False)
        with self._write_lock:
            if self._proc is None or self._proc.stdin is None:
                raise RuntimeError("vault --listen не запущен")
            self._proc.stdin.write(line + "\n")
            self._proc.stdin.flush()

    def send_menu(self, to: str, reply_to: str = "") -> None:
        """/-меню команд (конверт bot_commands) — приложение кэширует его на чат."""
        cmds = [
            {"cmd": "start", "desc": "Начать", "descriptions": {"ru": "Начать", "en": "Start", "zh": "开始"}},
            {"cmd": "help", "desc": "Команды", "descriptions": {"ru": "Список команд", "en": "Commands", "zh": "命令列表"}},
        ] + [c for c in getattr(self.handler, "COMMANDS", []) if isinstance(c, dict) and c.get("cmd")]
        payload = {"commands": cmds}
        if not payload["commands"]:
            return
        try:
            self.send(to, json.dumps(payload, ensure_ascii=False), reply_to, "bot_commands")
        except Exception as e:
            print("[menu] не ушло: %s" % e, file=sys.stderr)

    def spawn(self) -> subprocess.Popen:
        env = dict(os.environ)
        env["HOME"] = self.args.home
        env.setdefault("RUST_LOG", "warn")
        with open(self.args.password_file, "r", encoding="utf-8") as f:
            env["VAULT_PASSWORD"] = f.read().strip()
        cmd = [
            self.args.vault,
            "--listen",
            "-e",
            self.args.email,
            "-s",
            self.args.imap_host,
            "--listen-interval",
            str(self.args.interval),
        ]
        return subprocess.Popen(
            cmd,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=sys.stderr,
            env=env,
            text=True,
            encoding="utf-8",
            bufsize=1,
        )

    # ── служебные команды ────────────────────────────────────────────────────
    def help_text(self) -> str:
        lines = ["%s — команды:" % self.bot_name]
        for c in getattr(self.handler, "COMMANDS", []):
            cmd = c.get("cmd", "")
            desc = (c.get("descriptions") or {}).get("ru") or c.get("desc") or ""
            if cmd:
                lines.append("/%s — %s" % (cmd, desc))
        extra = getattr(self.handler, "HELP_EXTRA", "")
        if extra:
            lines.append(extra)
        return "\n".join(lines)

    def handle_service(self, ev, text: str) -> bool:
        """Служебные команды. Возвращает True, если ответ уже отправлен."""
        cmd = text.strip().split()[0].lower() if text.strip() else ""
        to, rid = ev["from"], ev.get("id", "")
        if cmd == "/start":
            greeting = getattr(self.handler, "START_TEXT", None) or (
                "%s на связи. Напишите /help, чтобы увидеть команды." % self.bot_name
            )
            self.send(to, greeting, rid)
            self.send_menu(to, rid)
            return True
        if cmd == "/help":
            self.send(to, self.help_text(), rid)
            self.send_menu(to, rid)
            return True
        if cmd == "/commands":
            self.send_menu(to, rid)
            return True
        if cmd == "/ping":
            self.send(to, "pong", rid)
            return True
        if cmd.startswith("/") and cmd not in self.command_names:
            # Неизвестная команда: подсказка, а не тишина.
            self.send(to, "Не знаю команды %s.\n\n%s" % (cmd, self.help_text()), rid)
            return True
        return False

    # ── обработка входящего сообщения ────────────────────────────────────────
    def on_event(self, ev) -> None:
        if ev.get("type") == "ready":
            self._ready = True
            print("[%s] ready: %s" % (self.handler_id, ev.get("email", "")), file=sys.stderr)
            return
        if ev.get("type") == "ack":
            if not ev.get("ok"):
                print("[%s] ack err: %s" % (self.handler_id, ev.get("error", "")), file=sys.stderr)
            return
        if ev.get("type") != "msg":
            return
        if ev.get("bot"):
            return  # два бота не переписываются
        text = str(ev.get("text") or "")
        if not text.strip():
            return
        if len(text) > MAX_TEXT_IN:
            text = text[:MAX_TEXT_IN]
        frm = str(ev.get("from") or "")
        if frm.lower() == self.args.email.lower():
            return
        rid = str(ev.get("id") or "")
        if ev.get("msg_type"):
            # bot_callback и прочие служебные конверты: это не текст человеку.
            return
        try:
            if self.handle_service(ev, text):
                return
            ctx = {
                "from": frm,
                "now": now_msk(),
                "store": self.store,
                "bot_id": self.handler_id,
                "name": self.bot_name,
            }
            out = self.handler.handle(text, ctx) or []
            if isinstance(out, str):
                out = [{"text": out}]
            for item in out:
                if isinstance(item, str):
                    item = {"text": item}
                if not item.get("text"):
                    continue
                self.send(frm, item["text"], rid, item.get("type", ""))
        except Exception as e:
            print("[%s] handler error: %s" % (self.handler_id, e), file=sys.stderr)
            traceback.print_exc(file=sys.stderr)
            try:
                self.send(frm, "Не получилось обработать сообщение — попробуйте ещё раз позже.", rid)
            except Exception:
                pass

    # ── отложенные сообщения (напоминания) ───────────────────────────────────
    def timer_loop(self) -> None:
        while not self._stop.wait(TICK_SECS):
            poll = getattr(self.handler, "poll", None)
            if not callable(poll):
                continue
            try:
                items = poll(
                    {
                        "now": now_msk(),
                        "store": self.store,
                        "bot_id": self.handler_id,
                    }
                ) or []
                for it in items:
                    if it.get("to") and it.get("text"):
                        self.send(it["to"], it["text"])
            except Exception as e:
                print("[%s] poll error: %s" % (self.handler_id, e), file=sys.stderr)

    # ── главный цикл с перезапуском слушателя ────────────────────────────────
    def run(self) -> int:
        t = threading.Thread(target=self.timer_loop, name="timer", daemon=True)
        t.start()
        backoff = 5
        while not self._stop.is_set():
            proc = self.spawn()
            self._proc = proc
            self._ready = False
            print("[%s] vault --listen запущен (pid %d)" % (self.handler_id, proc.pid), file=sys.stderr)
            try:
                for raw in proc.stdout:
                    line = raw.strip()
                    if not line:
                        continue
                    try:
                        ev = json.loads(line)
                    except Exception:
                        print("[%s] не JSON от слушателя: %s" % (self.handler_id, line[:120]), file=sys.stderr)
                        continue
                    self.on_event(ev)
            except Exception as e:
                print("[%s] чтение событий упало: %s" % (self.handler_id, e), file=sys.stderr)
            rc = proc.poll()
            if rc is None:
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except Exception:
                    proc.kill()
            print("[%s] слушатель завершился (rc=%s), перезапуск через %d с" % (self.handler_id, rc, backoff), file=sys.stderr)
            time.sleep(backoff)
            backoff = min(backoff * 2, 60)
            if self._ready:
                backoff = 5


def main() -> int:
    ap = argparse.ArgumentParser(description="Хост скриптового бота Vault")
    ap.add_argument("--handler", required=True, help="имя обработчика в handlers/<id>.py")
    ap.add_argument("--email", required=True)
    ap.add_argument("--password-file", required=True)
    ap.add_argument("--home", required=True, help="HOME бота: .vault/keys, state.json")
    ap.add_argument("--vault", required=True, help="путь к бинарнику vault")
    ap.add_argument("--imap-host", default="mail.vault-msg.tech")
    ap.add_argument("--interval", type=int, default=15)
    args = ap.parse_args()
    runner = Runner(args)
    try:
        return runner.run()
    except KeyboardInterrupt:
        return 0


if __name__ == "__main__":
    sys.exit(main())
