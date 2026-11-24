#!/usr/bin/env bash
# Build the on-device qmi-card-server in Rust (arm64, stripped).
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
OUT="${1:-$HERE/out}"
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"

NDK="${ANDROID_NDK_HOME:-/opt/android-ndk}"
TOOLCHAIN="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CARGO_TARGET_DIR="$OUT/cargo-target"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$TOOLCHAIN/aarch64-linux-android35-clang"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_AR="$TOOLCHAIN/llvm-ar"

(cd "$HERE" && cargo build --release --target aarch64-linux-android)
cp -f "$OUT/cargo-target/aarch64-linux-android/release/qmi-card-server" "$OUT/qmi-card-server"
"$TOOLCHAIN/llvm-strip" --strip-all "$OUT/qmi-card-server"

echo "$OUT/qmi-card-server"
