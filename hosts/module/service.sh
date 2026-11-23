#!/system/bin/sh
# Boot-time init. Bridge is NOT started automatically by default because it
# depends on a PC-side physical-card server; start it from WebUI or:
#   /data/adb/modules/softsim/bin/softsim-cli bridge start
MODDIR=${0%/*}

until [ "$(getprop sys.boot_completed)" = "1" ]; do sleep 3; done

mkdir -p "$MODDIR/run"
: > "$MODDIR/run/bridge.log"

AUTOSTART=$("$MODDIR/bin/softsim-cli" config get AUTOSTART 2>/dev/null)
if [ "$AUTOSTART" = "1" ]; then
  "$MODDIR/bin/softsim-cli" bridge start
fi
