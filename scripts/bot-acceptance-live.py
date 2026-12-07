#!/usr/bin/env python3
"""Живая приёмка ботов (B1–B6) на реальной почте.

Что проверяется целиком, а не по частям:

  1. `vault --listen` на аккаунте-боте поднимается, принимает письмо от
     человека и печатает событие с `"bot": false`;
  2. бот отвечает так, как это делает настоящий: текстом, списком команд
     (`bot_commands`), сообщением с кнопками (`bot_ui`) и файлом
     (`vault_attachment`);
  3. человек получает все четыре конверта и видит их в том же NDJSON-потоке.

Почему через `--listen` с обеих сторон: REPL требует настоящего терминала
(rustyline спрашивает позицию курсора), а `--listen` — тот же транспорт и та же
криптография без интерактивности. Транспорт настоящий: SMTP/IMAP тестовых
ящиков из scripts/.email_test_env (права 600, в git не попадают).

Запуск:
    python3 scripts/bot-acceptance-live.py            # оба аккаунта, ~2 мин
    python3 scripts/bot-acceptance-live.py --keep     # не удалять временные HOME

Коды выхода: 0 — все проверки прошли; 1 — были провалы (печатаются).
Секреты в вывод не попадают: печатаются только адреса в виде local@*** и коды.
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import signal
import queue
import subprocess
import sys
import threading
import tempfile
import time
from hashlib import sha256
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VAULT = ROOT / "vault-client" / "target" / "release" / "vault"
ENV_FILE = ROOT / "scripts" / ".email_test_env"


def load_env() -> dict[str, str]:
    if not ENV_FILE.exists():
        sys.exit(f"нет файла тестовых кредов: {ENV_FILE}")
    out: dict[str, str] = {}
    for line in ENV_FILE.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        out[k.strip()] = v.strip().strip('"').strip("'")
    return out


def masked(email: str) -> str:
    local = email.split("@")[0]
    return f"{local[:3]}@{'***'}"


def make_home(
    base: Path,
    name: str,
    email: str,
    peer_email: str,
    peer_pub: str,
    own_keys: tuple[str, str] | None = None,
) -> Path:
    """Готовит изолированный HOME: ключи и книга контактов.

    `own_keys=(pub, priv)` — использовать готовую пару. Без этого каждая
    подготовка генерировала НОВУЮ пару, и стенд ломался сам о себя: человек
    шифровал на ключ из «семечка», а бот поднимался с другим приватным ключом,
    и каждое письмо падало на AAD («Not a vault message… or wrong key»).
    """
    home = base / name
    keys = home / ".vault" / "keys"
    keys.mkdir(parents=True, exist_ok=True)

    from cryptography.hazmat.primitives import serialization
    from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey

    if own_keys is not None:
        pub_hex, priv_hex = own_keys
    else:
        priv = X25519PrivateKey.generate()
        pub_hex = priv.public_key().public_bytes(
            encoding=serialization.Encoding.Raw, format=serialization.PublicFormat.Raw
        ).hex()
        priv_hex = priv.private_bytes(
            encoding=serialization.Encoding.Raw,
            format=serialization.PrivateFormat.Raw,
            encryption_algorithm=serialization.NoEncryption(),
        ).hex()
    (keys / "keypair.json").write_text(
        json.dumps(
            {
                "public_key": pub_hex,
                "private_key": priv_hex,
                "created_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            }
        ),
        encoding="utf-8",
    )
    (keys / "keypair.json").chmod(0o600)

    fp = ":".join(f"{b:02x}" for b in sha256(bytes.fromhex(peer_pub)).digest()[:16])
    contacts = {
        "contacts": {
            peer_email: {
                "email": peer_email,
                "name": peer_email.split("@")[0],
                "public_key": peer_pub,
                "fingerprint": fp,
                "added_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
                "last_seen": None,
                "last_verified": None,
                "is_verified": False,
                "notes": "",
                "groups": [],
            }
        }
    }
    (home / ".vault" / "contacts.json").write_text(json.dumps(contacts, ensure_ascii=False), encoding="utf-8")
    return home


def read_keys(home: Path) -> tuple[str, str]:
    kp = json.loads((home / ".vault" / "keys" / "keypair.json").read_text(encoding="utf-8"))
    return kp["public_key"], kp["private_key"]


class Listener:
    """`vault --listen` как процесс с NDJSON в обе стороны."""

    def __init__(self, home: Path, email: str, password: str, server: str = "", interval: int = 5):
        # RUST_LOG=debug по флагу окружения: без логов слушателя причина
        # «письмо пришло, но бот молчит» не видна (декод, ключи, обрыв IMAP).
        log_level = os.environ.get("VAULT_ACCEPT_LOG", "warn")
        env = dict(os.environ, HOME=str(home), VAULT_PASSWORD=password, RUST_LOG=log_level)
        args = [str(VAULT), "--listen", "-e", email, "--listen-interval", str(interval)]
        # Явный IMAP-хост: автоподбор провайдера знает не все домены (Zoho,
        # Mail.ru), и при промахе логин уходит не туда — ошибка выглядит как
        # «неверный пароль», хотя пароль верный.
        if server:
            args += ["-s", server]
        self.proc = subprocess.Popen(
            args,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
            env=env,
        )
        self.events: list[dict] = []
        self.email = email
        # stderr тоже читаем потоком: иначе причина смерти теряется, а логи
        # разбора (декод/ключи/IMAP) негде посмотреть.
        self._err_lines: list[str] = []
        self._err_thread = threading.Thread(target=self._read_err, daemon=True)
        self._err_thread.start()
        # Читатель в отдельном потоке: readline() на тихом процессе блокируется
        # навсегда, и drain() зависал вместо возврата по таймауту (проверено:
        # приёмка «висела» 8 минут при пустом потоке).
        self._queue: "queue.Queue[dict]" = queue.Queue()
        self._reader = threading.Thread(target=self._read_loop, daemon=True)
        self._reader.start()

    def alive(self) -> bool:
        return self.proc.poll() is None

    def _read_err(self) -> None:
        if not self.proc.stderr:
            return
        for line in self.proc.stderr:
            line = line.strip().replace("\x1b", "")
            if line:
                self._err_lines.append(line)

    def log_tail(self, n: int = 8) -> str:
        """Последние строки лога слушателя — только для разбора, без секретов."""
        return " ⏎ ".join(self._err_lines[-n:]) if self._err_lines else "лог пуст"

    def death_reason(self) -> str:
        """Почему слушатель завершился. Секретов в stderr нет — только причина.

        Причина кэшируется: stderr читается один раз, иначе второй вызов видел бы
        пустой поток и печатал «причина не записана» вместо настоящей ошибки.
        """
        if getattr(self, "_reason", None):
            return self._reason
        lines = self._err_lines[-3:]
        self._reason = lines[-1][:200] if lines else "причина не записана"
        return self._reason

    def send(self, **cmd) -> None:
        if not self.alive():
            # Broken pipe без причины — худший вид диагностики: непонятно, упал
            # ли ящик, ключи или сам vault. Причину несём в тексте.
            raise RuntimeError(f"{self.email}: слушатель не работает — {self.death_reason()}")
        assert self.proc.stdin
        self.proc.stdin.write(json.dumps(cmd, ensure_ascii=False) + "\n")
        self.proc.stdin.flush()

    def _read_loop(self) -> None:
        assert self.proc.stdout
        for line in self.proc.stdout:
            line = line.strip()
            if not line.startswith("{"):
                continue
            try:
                self._queue.put(json.loads(line))
            except json.JSONDecodeError:
                continue

    def wait_for(self, predicate, timeout: float, label: str = "") -> bool:
        """Ждёт, пока в событиях появится нужное, но не дольше timeout.

        Фиксированные окна («подожди 45 секунд») не годятся: почта между
        Gmail и Яндексом доезжает за 10–120 секунд, и прогон превращается в
        лотерею. Ждём по признаку и печатаем, сколько ждали.
        """
        started = time.time()
        while time.time() - started < timeout:
            if any(predicate(e) for e in self.events):
                return True
            try:
                self.events.append(self._queue.get(timeout=2.0))
            except queue.Empty:
                continue
        return any(predicate(e) for e in self.events)

    def summary(self) -> str:
        """Короткая сводка событий для лога: без текста переписки.

        Сначала выгребаем очередь: события читаются потоком, и без этого
        summary() показывал «событий нет» при живом потоке.
        """
        while True:
            try:
                self.events.append(self._queue.get_nowait())
            except queue.Empty:
                break
        parts = []
        for e in self.events[-8:]:
            kind = e.get("type", "?")
            if kind == "ack":
                parts.append(f"ack ok={e.get('ok')} err={str(e.get('error') or '')[:40]}")
            elif kind == "msg":
                parts.append(f"msg from={str(e.get('from'))[:12]}*** env_type={e.get('msg_type') or '-'} bot={e.get('bot')}")
            else:
                parts.append(str(kind))
        return " | ".join(parts) or "событий нет"

    def drain(self, seconds: float) -> list[dict]:
        """Собирает события за `seconds` секунд и не блокируется дольше."""
        end = time.time() + seconds
        while True:
            left = end - time.time()
            if left <= 0:
                break
            try:
                self.events.append(self._queue.get(timeout=min(left, 1.0)))
            except queue.Empty:
                continue
        return self.events

    def stop(self) -> None:
        try:
            self.send(action="quit")
        except Exception:
            pass
        time.sleep(1)
        if self.proc.poll() is None:
            self.proc.terminate()
        try:
            self.proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.proc.kill()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--keep", action="store_true", help="оставить временные HOME для разбора")
    args = ap.parse_args()

    if not VAULT.exists():
        sys.exit(f"нет собранного vault: {VAULT} (cargo build --release)")
    env = load_env()
    human_email, human_pass = env["VAULT_TEST_ALICE_EMAIL"], env["VAULT_TEST_ALICE_PASS"]
    bot_email, bot_pass = env["VAULT_TEST_CAROL_EMAIL"], env["VAULT_TEST_CAROL_PASS"]

    base = Path(tempfile.mkdtemp(prefix="vault-bot-accept-"))
    print(f"временный каталог: {base}")
    print(f"человек: {masked(human_email)} · бот: {masked(bot_email)}")

    # Сначала ключи: публичный ключ одной стороны нужен книге контактов другой.
    tmp_h = base / "seed"
    tmp_h.mkdir()
    h_pub, h_priv = read_keys(make_home(tmp_h, "a", human_email, "x@y.z", "00" * 32))
    b_pub, b_priv = read_keys(make_home(tmp_h, "b", bot_email, "x@y.z", "00" * 32))

    human_home = make_home(base, "human", human_email, bot_email, b_pub, own_keys=(h_pub, h_priv))
    bot_home = make_home(base, "bot", bot_email, human_email, h_pub, own_keys=(b_pub, b_priv))
    shutil.rmtree(tmp_h, ignore_errors=True)

    checks: list[tuple[str, bool, str]] = []

    def check(name: str, ok: bool, detail: str = "") -> None:
        checks.append((name, ok, detail))
        print(("  ✓ " if ok else "  ✗ ") + name + (f" — {detail}" if detail and not ok else ""))

    def bring_up(home: Path, email: str, password: str, server: str, attempts: int = 3) -> Listener:
        """Поднимает слушателя, повторяя обрыв TLS.

        Провайдеры (особенно Яндекс) рвут соединение при частых входах:
        `SSL routines::unexpected eof while reading`. Это не пароль — повтор с
        паузой проходит, поэтому отличаем сетевую ошибку от отказа в доступе.
        """
        last = ""
        for i in range(1, attempts + 1):
            lst = Listener(home, email, password, server=server)
            time.sleep(12)
            if lst.alive():
                return lst
            last = lst.death_reason()
            lst.stop()
            transient = any(k in last.lower() for k in ("ssl", "eof", "timeout", "connection reset", "temporarily"))
            if not transient:
                break
            if i < attempts:
                print(f"  … {masked(email)}: обрыв TLS ({last[:50]}), повтор {i + 1}/{attempts}")
                time.sleep(20 * i)
        raise RuntimeError(f"{masked(email)} не поднялся: {last}")

    try:
        human = bring_up(human_home, human_email, human_pass, env.get("VAULT_TEST_ALICE_IMAP", ""))
        bot = bring_up(bot_home, bot_email, bot_pass, env.get("VAULT_TEST_CAROL_IMAP", ""))

        # 1. Человек пишет боту обычный текст.
        human.send(action="send", to=bot_email, text="привет, бот")
        delivered = bot.wait_for(
            lambda e: e.get("type") == "msg" and str(e.get("from", "")).lower() == human_email.lower(),
            timeout=300,
        )
        incoming = [e for e in bot.events if e.get("type") == "msg" and str(e.get("from", "")).lower() == human_email.lower()]
        check("бот получил сообщение человека", delivered, f"события бота: {bot.summary()}")
        # Оба конца стенда — процессы `vault --listen`, то есть боты, и каждый
        # ставит в конверт `bot: 1`. Приложение-человек это поле НЕ ставит
        # (bot=false проверяется юнит-тестами конверта), поэтому здесь верно
        # ожидать именно пометку бота — иначе проверка противоречит протоколу.
        marked = bool(incoming) and incoming[0].get("bot") is True
        check(
            "метка бота в конверте доехала",
            marked,
            "" if marked else (f"событие: {json.dumps({k: incoming[0].get(k) for k in ('from', 'bot', 'msg_type')}, ensure_ascii=False)}" if incoming else "событий нет"),
        )
        if not delivered:
            # Без логов слушателя «бот молчит» неотличимо от «письмо не дошло»
            # и от «не расшифровалось»: печатаем хвост, чтобы разбор был сразу.
            print("  лог бота:     ", bot.log_tail(10))
            print("  лог человека: ", human.log_tail(5))

        # 2. Бот отвечает: текст, команды, кнопки, файл — как настоящий.
        bot.drain(5)

        bot.send(action="send", to=human_email, text="Вот что я умею")
        bot.send(
            action="send",
            to=human_email,
            type="bot_commands",
            text=json.dumps({"commands": [
                {"cmd": "start", "desc": "Начать", "descriptions": {"ru": "Начать", "en": "Start"}},
                {"cmd": "report", "desc": "Отчёт"},
            ]}, ensure_ascii=False),
        )
        # Протокол: bot_commands/bot_ui — это тексты конверта; в --listen тип
        # конверта задаёт ядро, а содержимое мы кладём как обычный текст, чтобы
        # приёмник увидел ровно те же байты, что увидит приложение.
        bot.send(
            action="send",
            to=human_email,
            type="bot_ui",
            text=json.dumps({"text": "Выберите действие", "buttons": [
                {"id": "yes", "label": "Да", "data": "d1"},
                {"id": "no", "label": "Нет", "data": "d2"},
            ]}, ensure_ascii=False),
        )
        sample = base / "report.txt"
        sample.write_text("отчёт бота", encoding="utf-8")
        bot.send(action="send", to=human_email, file=str(sample), mime="text/plain", name="report.txt", sender_name="Бот")

        # Ждём не «60 секунд», а четыре конверта — почта между Gmail и Яндексом
        # идёт от 10 до 120 секунд, фиксированное окно делало прогон лотереей.
        # Бот отправляет четыре конверта подряд, и каждый SMTP-сеанс на этом
        # канале занимает до 90 с: 300 с хватало только на половину.
        human.wait_for(
            lambda e: e.get("type") == "msg" and str(e.get("from", "")).lower() == bot_email.lower(),
            timeout=600,
        )
        human.drain(3)
        texts = [e.get("text", "") for e in human.events if e.get("type") == "msg"]
        print("  события человека:", human.summary())
        # Без ack-ов бота не видно, ушли ли все четыре конверта: при провале
        # доставки важно отличить «не отправил» от «отправил, но не доехало».
        print("  события бота:    ", bot.summary())
        if not bot.alive():
            print("  лог бота:         ", bot.log_tail(6))
        check("человек получил текст", any("Вот что я умею" in t for t in texts))
        check("человек получил список команд", any('"commands"' in t for t in texts))
        check("человек получил кнопки", any('"buttons"' in t for t in texts))
        # Тип конверта — то, по чему приложение отличает кнопки от обычного текста.
        check(
            "тип bot_commands доехал",
            any(e.get("msg_type") == "bot_commands" for e in human.events),
        )
        check(
            "человек получил файл",
            any('"vault_attachment"' in t and '"report.txt"' in t for t in texts),
            f"сообщений: {len(texts)}",
        )
        check("полученные сообщения пришли от бота", all(
            e.get("from", "").lower() == bot_email.lower() for e in human.events if e.get("type") == "msg"
        ))
    finally:
        bot.stop()
        human.stop()

    failed = [c for c in checks if not c[1]]
    print(f"\n=== ИТОГ: {len(checks) - len(failed)} ok, {len(failed)} fail ===")
    if not args.keep:
        shutil.rmtree(base, ignore_errors=True)
    else:
        print(f"каталог сохранён: {base}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
