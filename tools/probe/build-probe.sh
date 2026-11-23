#!/usr/bin/env bash
set -euo pipefail
W="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$W/../.." && pwd)"
AOSP="${AOSP_ROOT:-$HOME/Projects/aosp}"
NDK="${ANDROID_NDK_HOME:-/opt/android-ndk}"
NDK_BIN="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"
CXX="$NDK_BIN/aarch64-linux-android35-clang++"

TH="$REPO_ROOT/third_party/hidl"
V="$TH/prebuilts/vndk31/include"
G="$TH/hidl-gen-out/vendor/qti/hardware/radio/uim_remote_client/1.0"
BASE_SRCS=$(find "$TH/hidl-base-gen" -name '*.cpp')

HIDL_GEN="$TH/hidlgen-build/build/hidl-gen"
HAL_ROOT="$REPO_ROOT/frontends/qti/hidl/vendor/qti/hardware/radio"
PKG=vendor.qti.hardware.radio.uim_remote_client@1.0
for L in c++-headers c++-sources; do
  "$HIDL_GEN" -o "$TH/hidl-gen-out" -L$L \
    -r vendor.qti.hardware.radio:"$HAL_ROOT" \
    -r android.hidl:"$AOSP/system/libhidl/transport" "$PKG"
done

INCLUDES=(
  -I"$TH/hidl-gen-out"
  -I"$G"
  -I"$TH/hidl-base-gen"
  -I"$W"
  -I"$REPO_ROOT/interfaces"
  -I"$AOSP/system/libhidl/base/include"
  -I"$AOSP/system/libhidl/transport/include"
  -I"$AOSP/system/libfmq/base"
  -I"$AOSP/system/libhwbinder/include"
  -I"$AOSP/frameworks/native/libs/binder/include"
  -I"$AOSP/system/libbase/include"
  -I"$AOSP/system/logging/liblog/include"
  -I"$AOSP/system/core/libutils/include"
  -I"$AOSP/system/core/libcutils/include"
  -I"$AOSP/system/core/include"
)

"$CXX" -std=c++17 -O0 -g -fno-rtti -fno-exceptions \
  -Wno-deprecated-declarations -Wno-inconsistent-missing-override \
  -nostdinc++ \
  -isystem "$V/external/libcxx/include" \
  -isystem "$V/external/libcxxabi/include" \
  -isystem "$V/bionic/libc" \
  "${INCLUDES[@]}" \
  "$W/hidl_probe.cpp" "$G"/*.cpp $BASE_SRCS \
  -L"$TH/prebuilts/vndk31" -l:device-libc++.so \
  -L"$TH/hidl-probe-libs" \
  -lhidlbase -lhidltransport -lhwbinder -lbinder -lutils -lcutils -lbase -llog \
  -Wl,--allow-shlib-undefined \
  "$REPO_ROOT/core/softsim/target/aarch64-linux-android/release/libsoftsim_core.a" \
  -o "$W/uimremote_probe_hidl"
echo "$W/uimremote_probe_hidl"
