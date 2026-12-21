#!/usr/bin/env python3
"""Check that a Vault APK is the FOSS build: no Firebase/GMS/MLKit."""
import re
import sys
import zipfile

FORBIDDEN_ENTRY = re.compile(r"firebase|play-services|(^|/)gms/|mlkit|barcode-scanner", re.I)
FORBIDDEN_BYTES = [b"com/google/firebase", b"com/google/android/gms", b"com/google/mlkit", b"com/google/android/gms/play-services"]
STUB_MARK = b"FCM disabled in FOSS build"

def main(path: str) -> int:
    errors = []
    found_stub = False
    with zipfile.ZipFile(path) as z:
        for info in z.infolist():
            if FORBIDDEN_ENTRY.search(info.filename):
                errors.append("entry: " + info.filename)
            if info.filename.endswith(".dex"):
                data = z.read(info)
                for marker in FORBIDDEN_BYTES:
                    if marker in data:
                        errors.append("dex: " + marker.decode())
                if STUB_MARK in data:
                    found_stub = True
    if not found_stub:
        errors.append("FOSS stub marker not found in dex")
    if errors:
        print("FOSS APK check FAILED:", path, file=sys.stderr)
        for e in errors[:20]:
            print("  " + e, file=sys.stderr)
        return 1
    print("FOSS APK check ok:", path)
    return 0

if __name__ == "__main__":
    if len(sys.argv) != 2:
        print("usage: check-foss-apk.py <apk>", file=sys.stderr)
        sys.exit(2)
    sys.exit(main(sys.argv[1]))
