#!/usr/bin/env bash
# Build qmi-card-server for host (x86_64) and, if NDK available, Android arm64.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT="${1:-$HERE/out}"
mkdir -p "$OUT/host" "$OUT/android"

echo "building host x86_64..."
g++ -std=c++17 -O2 -Wall -Wextra -pthread \
  -o "$OUT/host/qmi-card-server" "$HERE/qmi_card_server.cpp"

if [ -n "${ANDROID_NDK_HOME:-}" ] || [ -d /opt/android-ndk ]; then
  NDK="${ANDROID_NDK_HOME:-/opt/android-ndk}"
  CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android35-clang++"
  if [ -x "$CXX" ]; then
    echo "building android arm64..."
    "$CXX" -std=c++17 -O2 -Wall -Wextra -pthread \
      -o "$OUT/android/qmi-card-server" "$HERE/qmi_card_server.cpp"
  fi
fi

echo "$OUT"
