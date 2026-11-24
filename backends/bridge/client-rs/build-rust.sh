#!/usr/bin/env bash
set -euo pipefail
W="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if ! command -v cargo-ndk >/dev/null 2>&1; then
  echo "cargo-ndk is required (cargo install cargo-ndk)" >&2
  exit 1
fi

cargo ndk -t aarch64-linux-android --platform 35 \
  build --release --manifest-path "$W/Cargo.toml" --bins

OUT="$W/target/aarch64-linux-android/release"
cp "$OUT/bridge" "$W/../uimremote_bridge_rs"
cp "$OUT/bridge-net" "$W/../uimremote_bridge_net_rs"
echo "$W/../uimremote_bridge_rs"
echo "$W/../uimremote_bridge_net_rs"
