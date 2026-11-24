#!/usr/bin/env bash
# Build the single unified SoftSIM module ZIP (KernelSU / APatch / Magisk).
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$HERE/../.." && pwd)"

NDK="${ANDROID_NDK_HOME:-/opt/android-ndk}"
TOOLCHAIN="$NDK/build/cmake/android.toolchain.cmake"
OUT="$HERE/out"
STAGE="$OUT/softsim"

rm -rf "$OUT"
mkdir -p "$STAGE"/{bin,lib,config,run,webroot,zygisk}

# 1) C CLI
"$HERE/cli/build.sh" "$STAGE/bin"

# 2) Bridge front-end binaries (AIDL); built via the repository build entry.
"$REPO_ROOT/products/build.sh" bridge-client-aidl
cp -f "$REPO_ROOT/products/out/bridge-client-aidl/uimremote_bridge" \
      "$REPO_ROOT/products/out/bridge-client-aidl/uimremote_bridge_net" \
      "$STAGE/bin/"

# 3) Zygisk companion .so
"$REPO_ROOT/hosts/zygisk/build.sh" >/dev/null
cp -f "$REPO_ROOT/hosts/zygisk/build/libzygisk_softsim.so" "$STAGE/zygisk/arm64-v8a.so"
chmod 0644 "$STAGE/zygisk/arm64-v8a.so"

# 4) On-device physical-card server (Rust, talks QMI/QRTR directly).
"$HERE/server-rs/build.sh" "$HERE/server-rs/out" >/dev/null
cp -f "$HERE/server-rs/out/qmi-card-server" "$STAGE/bin/"

# Legacy C++ server (qmicli based) stays available via `bridge-server` but is
# no longer packaged; the Rust binary keeps the same CLI and wire protocol.

# 5) WebUI + config + scripts
cp -f "$HERE/webroot/"* "$STAGE/webroot/"
cp -f "$HERE/config/softsim.conf.example" "$STAGE/config/softsim.conf"
cp -f "$HERE/module.prop" "$HERE/customize.sh" "$HERE/service.sh" "$STAGE/"
chmod 0755 "$STAGE/"*.sh "$STAGE/bin/"*

# 6) Package
(cd "$STAGE" && zip -qry "$OUT/softsim.zip" .)
echo "$OUT/softsim.zip"
