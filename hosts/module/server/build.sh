#!/usr/bin/env bash
# Build the on-device qmi-card-server (arm64, static, stripped).
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT="${1:-$HERE/out}"
mkdir -p "$OUT"

NDK="${ANDROID_NDK_HOME:-/opt/android-ndk}"
CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android35-clang++"
STRIP="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-strip"

# Static: no libc++_shared.so dependency; strip at link time: 14 MB -> ~1.5 MB.
INC="$HERE/../../../interfaces"
"$CXX" -std=c++17 -O2 -Wall -Wextra -static -I"$INC" \
  -o "$OUT/qmi-card-server" "$HERE/qmi_card_server.cpp"
"$STRIP" --strip-all "$OUT/qmi-card-server"

echo "$OUT/qmi-card-server"
