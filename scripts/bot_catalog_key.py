#!/usr/bin/env python3
"""Подпись каталога ботов (B5).

Каталог ботов — статический подписанный JSON, как каталог апплетов, но со своим
доменом подписи: подпись одного файла нельзя предъявить как подпись другого.

    # 1) подписать entries.json (список записей) → index.json
    python3 scripts/bot_catalog_key.py sign bots/catalog/entries.json bots/catalog/index.json

    # платное размещение (ADR-012): выставить ранг, затем пересобрать подпись
    # меньше ранг — выше запись; clear — снять надбавку
    python3 scripts/bot_catalog_key.py feature bots/catalog/entries.json vault.hermes -10
    python3 scripts/bot_catalog_key.py sign bots/catalog/entries.json bots/catalog/index.json

    # 2) проверить готовый файл
    python3 scripts/bot_catalog_key.py verify bots/catalog/index.json

Ключ издателя берётся из того же файла, что у каталога апплетов
(~/.secrets/vault-catalog-signing.json, права 600): издатель один, приватный
ключ в репозиторий не попадает.
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

DOMAIN = "vault-bot-catalog-v1"
KEY_PATH = Path.home() / ".secrets" / "vault-catalog-signing.json"

# Порядок полей обязан совпадать с serde-порядком структуры в Rust
# (vault-client/src/vault/bot_catalog.rs), иначе байты разойдутся и подпись
# не сойдётся на устройстве. Проверено на каталоге апплетов: рассинхрон
# порядка — самая частая причина «подпись не совпадает».
# Порядок ПОЛЕЙ = порядок сериализации в Rust (bot_catalog.rs). Добавлять новые
# поля только В КОНЕЦ: иначе canonical-форма разойдётся и подпись «сломается».
ENTRY_FIELDS = ("id", "address", "key", "names", "descriptions", "docs", "api", "featured")
MAP_FIELDS = ("names", "descriptions")


def _normalize_entry(e: dict) -> dict:
    out: dict = {}
    for field in ENTRY_FIELDS:
        value = e.get(field)
        if value is None:
            continue
        if field in MAP_FIELDS:
            if not value:
                continue
            out[field] = {k: value[k] for k in sorted(value)}  # BTreeMap → по алфавиту
            continue
        out[field] = value
    return out


def canonical_entries(entries: list[dict]) -> str:
    ordered = sorted((_normalize_entry(e) for e in entries), key=lambda e: e["id"])
    return json.dumps(ordered, ensure_ascii=False, separators=(",", ":"))


def signing_input(entries: list[dict]) -> bytes:
    return f"{DOMAIN}\n{canonical_entries(entries)}".encode("utf-8")


def load_private() -> Ed25519PrivateKey:
    if not KEY_PATH.exists():
        raise SystemExit(f"нет ключа издателя: {KEY_PATH}")
    raw = json.loads(KEY_PATH.read_text(encoding="utf-8"))
    return Ed25519PrivateKey.from_private_bytes(bytes.fromhex(raw["private_hex"]))


def public_hex() -> str:
    raw = json.loads(KEY_PATH.read_text(encoding="utf-8"))
    priv = Ed25519PrivateKey.from_private_bytes(bytes.fromhex(raw["private_hex"]))
    from cryptography.hazmat.primitives import serialization

    return priv.public_key().public_bytes(
        encoding=serialization.Encoding.Raw, format=serialization.PublicFormat.Raw
    ).hex()


def cmd_sign(entries_path: str, out_path: str) -> int:
    entries = json.loads(Path(entries_path).read_text(encoding="utf-8"))
    if isinstance(entries, dict):
        entries = entries.get("entries", [])
    key = load_private()
    sig = key.sign(signing_input(entries))
    import base64

    catalog = {
        "version": 1,
        "updated_ms": int(__import__("time").time() * 1000),
        "entries": sorted((_normalize_entry(e) for e in entries), key=lambda e: e["id"]),
        "sig": base64.b64encode(sig).decode(),
        "pub": public_hex(),
    }
    Path(out_path).write_text(json.dumps(catalog, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"подписано: {out_path} ({len(entries)} записей)")
    return 0


def cmd_verify(path: str) -> int:
    from cryptography.exceptions import InvalidSignature
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

    catalog = json.loads(Path(path).read_text(encoding="utf-8"))
    key = Ed25519PublicKey.from_public_bytes(bytes.fromhex(catalog["pub"]))
    import base64

    try:
        key.verify(base64.b64decode(catalog["sig"]), signing_input(catalog["entries"]))
    except InvalidSignature:
        print("подпись НЕ сходится")
        return 1
    print(f"подпись верна: {path} ({len(catalog['entries'])} записей)")
    return 0


def cmd_feature(entries_path: str, bot_id: str, rank: str) -> int:
    """Выставить/снять платное размещение (ADR-012).

    Правит только `entries.json`; подпись делается отдельным шагом `sign` —
    чтобы нельзя было случайно опубликовать неподписанный каталог.
    """
    path = Path(entries_path)
    data = json.loads(path.read_text(encoding="utf-8"))
    entries = data.get("entries") if isinstance(data, dict) else data
    if not isinstance(entries, list):
        raise SystemExit("ожидали список записей или {\"entries\": [...]}")
    touched = None
    for e in entries:
        if e.get("id") == bot_id:
            if rank.strip().lower() in ("clear", "none", "снять"):
                e.pop("featured", None)
                touched = "снято"
            else:
                try:
                    e["featured"] = int(rank)
                except ValueError:
                    raise SystemExit("ранг должен быть целым числом или clear")
                touched = f"featured={e['featured']}"
            break
    if touched is None:
        print(f"нет записи с id {bot_id}")
        return 1
    if isinstance(data, dict):
        data["entries"] = entries
        path.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    else:
        path.write_text(json.dumps(entries, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"{bot_id}: {touched} (не забудьте пересобрать подпись: sign)")
    return 0


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print(__doc__)
        return 2
    cmd = argv[1]
    if cmd == "sign" and len(argv) == 4:
        return cmd_sign(argv[2], argv[3])
    if cmd == "feature" and len(argv) == 5:
        return cmd_feature(argv[2], argv[3], argv[4])
    if cmd == "verify" and len(argv) == 3:
        return cmd_verify(argv[2])
    if cmd == "pub":
        print(public_hex())
        return 0
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
