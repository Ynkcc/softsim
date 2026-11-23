#!/system/bin/sh
# Boot-time init. Runs as root on every boot / soft-reboot.
MODDIR=${0%/*}

# APatch/Magisk may not preserve ZIP Unix permissions on extract; enforce them
# here so the CLI and helpers are always executable (WebUI calls them).
chmod 0755 "$MODDIR/bin/softsim-cli" \
           "$MODDIR/bin/uimremote_bridge" \
           "$MODDIR/bin/uimremote_bridge_net" \
           "$MODDIR/bin/qmi-card-server" \
           "$MODDIR/bin/qmicli" 2>/dev/null
chmod 0644 "$MODDIR/zygisk/arm64-v8a.so" 2>/dev/null
mkdir -p "$MODDIR/run"

until [ "$(getprop sys.boot_completed)" = "1" ]; do sleep 3; done

: > "$MODDIR/run/bridge.log"

AUTOSTART=$("$MODDIR/bin/softsim-cli" config get AUTOSTART 2>/dev/null)
if [ "$AUTOSTART" = "1" ]; then
  "$MODDIR/bin/softsim-cli" server start
  "$MODDIR/bin/softsim-cli" bridge start
  "$MODDIR/bin/softsim-cli" policy apply
fi
