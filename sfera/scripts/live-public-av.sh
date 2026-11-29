#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SCRATCH="$(mktemp -d "${TMPDIR:-/home/maksim/.hermes/cache/scratch}/sfera-public-av-accept.XXXXXX")"
CLIENT="$SCRATCH/client"
SERVER="$SCRATCH/server"
mkdir -p "$CLIENT" "$SERVER"
export SFERA_PUBLIC_ROOT="$CLIENT/public/channels"
export SFERA_SYNC_ROOT="$CLIENT"
export SFERA_SYNC_CHANNEL=accept-public
export SFERA_SYNC_URL=http://127.0.0.1:8095
export SFERA_SYNC_TOKEN=isolated-test-token
SFERA_PUBLIC_ROOT="$SERVER" SFERA_PUBLIC_BIND=127.0.0.1:8095 \
  SFERA_PUBLIC_UPLOAD_TOKEN="$SFERA_SYNC_TOKEN" \
  "$ROOT/target/debug/social-public-serve" >"$SCRATCH/server.log" 2>&1 &
SERVER_PID=$!
cleanup() {
  kill "$SERVER_PID" 2>/dev/null || true
  wait "$SERVER_PID" 2>/dev/null || true
  echo "TEST_SERVER_STOPPED pid=$SERVER_PID"
}
trap cleanup EXIT
for _ in $(seq 1 30); do
  if curl -fsS "$SFERA_SYNC_URL/health" >/dev/null; then break; fi
  sleep 0.2
done
curl -fsS "$SFERA_SYNC_URL/health" >/dev/null
restart_server() {
  kill "$SERVER_PID" 2>/dev/null || true
  wait "$SERVER_PID" 2>/dev/null || true
  SFERA_PUBLIC_ROOT="$SERVER" SFERA_PUBLIC_BIND=127.0.0.1:8095 \
    SFERA_PUBLIC_UPLOAD_TOKEN="$SFERA_SYNC_TOKEN" \
    "$ROOT/target/debug/social-public-serve" >>"$SCRATCH/server.log" 2>&1 &
  SERVER_PID=$!
  for _ in $(seq 1 30); do
    if curl -fsS "$SFERA_SYNC_URL/health" >/dev/null; then return; fi
    sleep 0.2
  done
  return 1
}
SFERA_MEDIA_FILE="${TMPDIR:-/home/maksim/.hermes/cache/scratch}/sfera-test-video.mp4" \
  SFERA_MEDIA_MIME=video/mp4 "$ROOT/target/debug/public-media" | tee "$SCRATCH/video.log"
SFERA_MEDIA_FILE="${TMPDIR:-/home/maksim/.hermes/cache/scratch}/sfera-test-audio.ogg" \
  SFERA_MEDIA_MIME=audio/ogg "$ROOT/target/debug/public-media" | tee "$SCRATCH/audio.log"
python3 - "$SCRATCH" <<'PY'
import hashlib, json, pathlib, re, sys, urllib.request
root = pathlib.Path(sys.argv[1])
for kind in ("video", "audio"):
    log = (root / f"{kind}.log").read_text()
    blob = re.search(r"MEDIA_UPLOADED id=([a-f0-9]{64})", log).group(1)
    with urllib.request.urlopen(f"http://127.0.0.1:8095/sfera/public/media/{blob}") as r:
        assert r.status == 200 and r.headers["Accept-Ranges"] == "bytes"
        full = r.read()
    req = urllib.request.Request(f"http://127.0.0.1:8095/sfera/public/media/{blob}", headers={"Range": "bytes=2-9"})
    with urllib.request.urlopen(req) as r:
        assert r.status == 206 and r.headers["Content-Range"] == f"bytes 2-9/{len(full)}"
        assert r.read() == full[2:10]
    assert hashlib.sha256(full).hexdigest() == blob
    print(f"{kind.upper()}_RANGE_OK bytes={len(full)}")
feed = json.load(urllib.request.urlopen("http://127.0.0.1:8095/sfera/public/channels/accept-public"))
media = [m for p in feed["posts"] for m in p["post"]["media"]]
assert {m["mime"] for m in media} == {"video/mp4", "audio/ogg"}
print("AV_POSTS_VERIFIED posts=", len(feed["posts"]))
comments = {}
for post in feed["posts"]:
    target = hashlib.sha256(json.dumps(post["post"], sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()).hexdigest()
    with urllib.request.urlopen(f"http://127.0.0.1:8095/sfera/public/comments/accept-public/{target}") as r:
        items = json.load(r)["comments"]
        assert len(items) == 1 and items[0]["comment"]["target"]["post_id"] == target
        comments[target] = len(items)
print("COMMENTS_BEFORE_RESTART", comments)
PY
restart_server
python3 - <<'PY'
import hashlib, json, urllib.request
feed = json.load(urllib.request.urlopen("http://127.0.0.1:8095/sfera/public/channels/accept-public"))
count = 0
for post in feed["posts"]:
    target = hashlib.sha256(json.dumps(post["post"], sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()).hexdigest()
    with urllib.request.urlopen(f"http://127.0.0.1:8095/sfera/public/comments/accept-public/{target}") as r:
        assert len(json.load(r)["comments"]) == 1
        count += 1
print(f"COMMENTS_AFTER_RESTART_OK posts={count}")
PY
