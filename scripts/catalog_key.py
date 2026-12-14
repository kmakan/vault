#!/usr/bin/env python3
"""Ключ издателя каталога апплетов Vault: генерация и подпись каталога.

Почему отдельный скрипт, а не «кнопка в приложении». Приватный ключ издателя —
это корень доверия всего каталога: кто им владеет, тот решает, какие ссылки
увидят пользователи. Поэтому он живёт вне приложения, на машине сборки, и
используется только при публикации.

Хранение:
  приватная часть — ~/.secrets/vault-catalog-signing.json (права 600);
  публичная часть — вшивается в сборку (PINNED_CATALOG_KEYS в applet_trust.rs).

Использование:
  # 1. Создать ключ (один раз). Печатает ТОЛЬКО открытый ключ и отпечаток.
  python3 scripts/catalog_key.py init

  # 2. Подписать каталог (entries.json — массив записей без sig/pub).
  python3 scripts/catalog_key.py sign entries.json index.json

  # 3. Проверить подписанный каталог тем же правилом, что и приложение.
  python3 scripts/catalog_key.py verify index.json

Правила подписи совпадают с ядром (vault-client/src/vault/applet_catalog.rs):
домен vault-applet-catalog-v1, канонический список записей, отсортированный
по (id, version), компактный JSON. Любое расхождение делается намеренно —
и тогда его надо менять в двух местах сразу.

Приватный ключ никогда не печатается и не логируется.
"""
from __future__ import annotations

import base64
import hashlib
import json
import os
import pathlib
import sys

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey

DOMAIN = "vault-applet-catalog-v1"
KEY_PATH = pathlib.Path.home() / ".secrets" / "vault-catalog-signing.json"


# Порядок полей записи = порядок в структуре ядра (CatalogEntry). Менять его
# нельзя: подпись считается по этим байтам, и любое расхождение с Rust даёт
# «подпись каталога не совпадает с содержимым» уже на устройстве.
# Порядок ОБЯЗАН совпадать с объявлением полей в CatalogEntry
# (vault-client/src/vault/applet_catalog.rs): канонический JSON — это serde-
# сериализация в порядке полей структуры. Разойдётся порядок — подпись,
# сделанная этим скриптом, перестанет сходиться в приложении, и каталог
# окажется «недоверенным» при полностью зелёной локальной проверке.
ENTRY_FIELDS = ("id", "name", "version", "url", "sha256", "size", "description",
                "price", "names", "descriptions")


def _normalize_entry(e: dict) -> dict:
    """Приводит запись к виду, который сериализует Rust.

    Что важно: необязательные поля, которых нет, у Rust ОТСУТСТВУЮТ в JSON
    (`skip_serializing_if`), а карта `names` — это BTreeMap, то есть ключи
    языков идут по алфавиту. Если оставить их в порядке файла (ru, en, zh),
    байты разойдутся и подпись перестанет сходиться (проверено на телефоне).
    """
    out = {}
    for field in ENTRY_FIELDS:
        value = e.get(field)
        if value is None:
            continue
        if field in ("names", "descriptions"):
            if not value:
                continue
            out[field] = {k: value[k] for k in sorted(value)}
            continue
        out[field] = value
    return out


def canonical_entries(entries: list[dict]) -> str:
    """Тот же канонический вид, что в ядре: сортировка, компактный JSON."""
    ordered = sorted((_normalize_entry(e) for e in entries), key=lambda e: (e["id"], e["version"]))
    return json.dumps(ordered, ensure_ascii=False, separators=(",", ":"))


def signing_input(entries: list[dict]) -> bytes:
    return f"{DOMAIN}\n{canonical_entries(entries)}".encode("utf-8")


def load_private() -> Ed25519PrivateKey:
    if not KEY_PATH.exists():
        raise SystemExit(f"нет ключа издателя: {KEY_PATH}\nсоздайте: python3 {sys.argv[0]} init")
    raw = json.loads(KEY_PATH.read_text(encoding="utf-8"))
    seed = bytes.fromhex(raw["private_hex"])
    return Ed25519PrivateKey.from_private_bytes(seed)


def public_hex_of(key: Ed25519PrivateKey) -> str:
    return key.public_key().public_bytes(
        encoding=serialization.Encoding.Raw,
        format=serialization.PublicFormat.Raw,
    ).hex()


def cmd_init() -> None:
    if KEY_PATH.exists():
        key = load_private()
        pub = public_hex_of(key)
        print("ключ уже есть (не перезаписываю)")
        print("pub:", pub)
        print("fingerprint:", pub[:8])
        return
    key = Ed25519PrivateKey.generate()
    seed = key.private_bytes(
        encoding=serialization.Encoding.Raw,
        format=serialization.PrivateFormat.Raw,
        encryption_algorithm=serialization.NoEncryption(),
    )
    pub = public_hex_of(key)
    KEY_PATH.parent.mkdir(parents=True, exist_ok=True)
    KEY_PATH.write_text(
        json.dumps(
            {
                "created": "2026-12-05",
                "role": "vault-applet-catalog",
                "domain": DOMAIN,
                "public_hex": pub,
                "private_hex": seed.hex(),
            },
            ensure_ascii=False,
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    os.chmod(KEY_PATH, 0o600)
    print("ключ создан:", KEY_PATH, "(права 600)")
    print("pub:", pub)
    print("fingerprint:", pub[:8])
    print()
    print("Дальше: вписать pub в PINNED_CATALOG_KEYS (src-tauri/src/applet_trust.rs)")
    print("и сделать зашифрованную копию файла ключа вне этой машины.")


def cmd_sign(entries_path: str, out_path: str) -> None:
    entries = json.loads(pathlib.Path(entries_path).read_text(encoding="utf-8"))
    if not isinstance(entries, list):
        raise SystemExit("ожидался JSON-массив записей каталога")
    key = load_private()
    sig = key.sign(signing_input(entries))
    doc = {
        "version": 1,
        "entries": sorted(entries, key=lambda e: (e["id"], e["version"])),
        "sig": base64.b64encode(sig).decode("ascii"),
        "pub": public_hex_of(key),
    }
    pathlib.Path(out_path).write_text(
        json.dumps(doc, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print("подписано:", out_path, f"({len(entries)} записей)")


def cmd_verify(path: str) -> None:
    doc = json.loads(pathlib.Path(path).read_text(encoding="utf-8"))
    pub_hex = doc.get("pub", "")
    sig = base64.b64decode(doc.get("sig", ""))
    entries = doc.get("entries", [])
    key = load_private()
    pub = key.public_key()
    try:
        pub.verify(sig, signing_input(entries))
    except Exception:
        print("ПОДПИСЬ НЕ СХОДИТСЯ")
        raise SystemExit(1)
    pinned = KEY_PATH.exists() and pub_hex.lower() == public_hex_of(key).lower()
    print("подпись верна")
    print("pub:", pub_hex[:16] + "…", "| отпечаток:", pub_hex[:8])
    print("ключ совпадает с локальным издателем:", "да" if pinned else "НЕТ (другой издатель)")
    canon = canonical_entries(entries)
    print("канонический размер:", len(canon), "байт | sha256:", hashlib.sha256(canon.encode()).hexdigest()[:16])


def main() -> None:
    if len(sys.argv) < 2:
        raise SystemExit(__doc__)
    cmd = sys.argv[1]
    if cmd == "init":
        cmd_init()
    elif cmd == "sign" and len(sys.argv) == 4:
        cmd_sign(sys.argv[2], sys.argv[3])
    elif cmd == "verify" and len(sys.argv) == 3:
        cmd_verify(sys.argv[2])
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
