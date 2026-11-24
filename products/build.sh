#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/products/out"
ACTION="${1:-help}"

mkdir -p "$OUT"

case "$ACTION" in
  core)
    cd "$ROOT/core/softsim"
    cargo build --release --target aarch64-linux-android
    ;;

  core-test)
    cd "$ROOT/core/softsim"
    cargo test --workspace
    ;;

  control)
    cd "$ROOT/core/softsim"
    cargo build --release --target aarch64-linux-android -p softsim-control
    ;;

  esim)
    cd "$ROOT/core/softsim"
    cargo build --release -p softsim-esim --bin esim-cli --features cli
    echo "esim-cli built at core/softsim/target/release/esim-cli"
    ;;

  esim-test)
    cd "$ROOT/core/softsim"
    cargo test -p softsim-esim
    ;;

  bridge-server)
    "$ROOT/hosts/module/server/build.sh" "$ROOT/products/out/bridge-server"
    echo "On-device C++ server built at products/out/bridge-server/qmi-card-server (arm64 static)"
    ;;

  bridge-server-rs)
    "$ROOT/hosts/module/server-rs/build.sh" "$ROOT/products/out/bridge-server-rs"
    echo "On-device Rust server built at products/out/bridge-server-rs/qmi-card-server (arm64)"
    ;;

  bridge-client-aidl)
    NDK="${ANDROID_NDK_HOME:-/opt/android-ndk}"
    cmake -S "$ROOT/backends/bridge/client" -B "$OUT/bridge-client-aidl" \
      -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" \
      -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-35 \
      -DCMAKE_BUILD_TYPE=Release
    cmake --build "$OUT/bridge-client-aidl" -j"$(nproc)"
    ;;

  bridge-client-hidl)
    "$ROOT/backends/bridge/client/build-bridge.sh"
    ;;

  probe)
    NDK="${ANDROID_NDK_HOME:-/opt/android-ndk}"
    cmake -S "$ROOT/tools/probe" -B "$OUT/probe" \
      -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" \
      -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-35 \
      -DCMAKE_BUILD_TYPE=Release
    cmake --build "$OUT/probe" -j"$(nproc)"
    ;;

  zygisk)
    "$ROOT/hosts/zygisk/build.sh"
    ;;

  module)
    "$ROOT/hosts/module/build.sh"
    ;;

  webui)
    echo "KernelSU/APatch module WebUI lives in hosts/module/webroot/."
    echo "Legacy standalone UI (already superseded): $ROOT/ui/web/index.html"
    ;;

  all)
    "$0" core
    "$0" control
    "$0" esim
    "$0" bridge-client-aidl
    "$0" zygisk
    "$0" module
    ;;

  help|*)
    sed -n '2,80p' "$0"
    ;;
esac
