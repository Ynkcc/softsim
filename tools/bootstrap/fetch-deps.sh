#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DEST="$ROOT/third_party"

# Pinned upstream revisions recorded when the original nested repos were removed.
QMI_URL="https://gitlab.freedesktop.org/mobile-broadband/libqmi.git"
QMI_REV="1cad48593c8335b9b18992f97bf5320b110a112a"
QRTR_URL="https://gitlab.freedesktop.org/mobile-broadband/libqrtr-glib.git"
QRTR_REV="d5620618a8d928139e8fdeae8acdb29111c25129"
SIMRS_REV="f7277be3ebde78272c05eb32a99df260940a9e8d"

fetch() {
  local name="$1" url="$2" rev="$3"
  if [ -d "$DEST/$name" ]; then
    echo "$name already present at $DEST/$name"
    return
  fi
  echo "fetching $name @ $rev"
  git clone --no-checkout "$url" "$DEST/$name"
  git -C "$DEST/$name" checkout "$rev"
}

# simrs is vendored in-repo (small, carries local patches); only record its rev.
if [ ! -d "$DEST/simrs/crates" ]; then
  echo "ERROR: third_party/simrs is missing (expected vendored source at $SIMRS_REV)" >&2
  exit 1
fi

fetch libqmi "$QMI_URL" "$QMI_REV"
fetch libqrtr-glib "$QRTR_URL" "$QRTR_REV"
