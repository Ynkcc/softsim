#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
NDK="${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-/opt/android-ndk}}"
OUT="$ROOT/out"
STAGE="$OUT/vsim_status"

"$NDK/ndk-build" -C "$ROOT" \
    NDK_PROJECT_PATH="$ROOT" \
    APP_BUILD_SCRIPT="$ROOT/jni/Android.mk" \
    NDK_APPLICATION_MK="$ROOT/jni/Application.mk" \
    -j"$(nproc)"

rm -rf "$OUT" && mkdir -p "$STAGE/zygisk"
cp -rf "$ROOT"/module/* "$STAGE/"
cp -f "$ROOT/libs/arm64-v8a/libvsim_status.so" "$STAGE/zygisk/arm64-v8a.so"
chmod 0755 "$STAGE/zygisk/arm64-v8a.so"
(cd "$STAGE" && zip -qry ../vsim_status.zip .)
echo "$OUT/vsim_status.zip"
