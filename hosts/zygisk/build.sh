#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
NDK="${ANDROID_NDK_HOME:-/opt/android-ndk}"
TOOLCHAIN="$NDK/build/cmake/android.toolchain.cmake"
OUT="$ROOT/out"
STAGE="$OUT/zygisk_softsim"

cmake -S "$ROOT/jni" -B "$ROOT/build" \
  -DCMAKE_TOOLCHAIN_FILE="$TOOLCHAIN" \
  -DANDROID_ABI=arm64-v8a \
  -DANDROID_PLATFORM=android-35 \
  -DCMAKE_BUILD_TYPE=Release
cmake --build "$ROOT/build" -j"$(nproc)"

rm -rf "$OUT" && mkdir -p "$STAGE/zygisk"
cp -rf "$ROOT"/module/* "$STAGE/"
cp -f "$ROOT/build/libzygisk_softsim.so" "$STAGE/zygisk/arm64-v8a.so"
chmod 0644 "$STAGE/zygisk/arm64-v8a.so"
(cd "$STAGE" && zip -qry ../zygisk_softsim.zip .)
echo "$OUT/zygisk_softsim.zip"
