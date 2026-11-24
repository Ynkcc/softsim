#!/usr/bin/env bash
# Build the ZygiskNext module (scope: qcrilNrd).
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
NDK="${ANDROID_NDK_HOME:-/opt/android-ndk}"
CXX="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android35-clang++"
STRIP="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-strip"
OUT="$HERE/out"
STAGE="$OUT/zn_vsim_hook"

rm -rf "$OUT"
mkdir -p "$STAGE/lib"

# Match ZN sample: no exceptions/rtti, hidden visibility. Ship libc++_shared
# in the module lib/ dir so the dependency is resolvable in the target process.
"$CXX" -std=c++17 -O2 -shared -fPIC \
  -fno-exceptions -fno-rtti -fvisibility=hidden -fvisibility-inlines-hidden \
  -o "$STAGE/lib/zn_vsim_hook.so" "$HERE/native/vsim_hook.cpp" -llog
cp -f "$NDK/toolchains/llvm/prebuilt/linux-x86_64/sysroot/usr/lib/aarch64-linux-android/libc++_shared.so" \
  "$STAGE/lib/" 2>/dev/null || true
"$STRIP" --strip-all "$STAGE/lib/zn_vsim_hook.so"

cp -f "$HERE/template/"* "$STAGE/"
chmod 0755 "$STAGE/lib/zn_vsim_hook.so"
(cd "$STAGE" && zip -qry "$OUT/zn_vsim_hook.zip" .)
echo "$OUT/zn_vsim_hook.zip"
