#!/bin/bash
# F-Droid build wrapper for Sfera: Rust toolchain PATH + Android NDK auto-detect.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"
if [ -z "${ANDROID_HOME:-}" ] && [ -d "$HOME/Android/Sdk" ]; then
  export ANDROID_HOME="$HOME/Android/Sdk"
fi
if [ -f "$ROOT/../scripts/android-env.sh" ]; then
  # shellcheck disable=SC1091
  . "$ROOT/../scripts/android-env.sh" >/dev/null || true
fi
if [ -n "${ANDROID_HOME:-}" ] && [ -d "$ANDROID_HOME/ndk" ] && [ -z "${NDK_HOME:-}" ]; then
  NDK_VER="$(ls -1 "$ANDROID_HOME/ndk" 2>/dev/null | sort -V | tail -1)"
  if [ -n "$NDK_VER" ] && [ -d "$ANDROID_HOME/ndk/$NDK_VER" ]; then
    export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/$NDK_VER"
    export NDK_HOME="$ANDROID_NDK_HOME"
  fi
fi
npx tauri android build --apk --target aarch64
