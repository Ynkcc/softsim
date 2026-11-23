#!/usr/bin/env bash
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
NDK="${ANDROID_NDK_HOME:-/opt/android-ndk}"
CC="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android35-clang"
OUT="${1:-$HERE/out}"
mkdir -p "$OUT"

"$CC" -std=c11 -O2 -Wall -Wextra -Wno-unused-parameter \
  -o "$OUT/softsim-cli" "$HERE/softsim_cli.c"

echo "$OUT/softsim-cli"
