#!/system/bin/sh
# SoftSIM module installer checks. Runs with root in the module context.
MODDIR=${0%/*}

if [ "$ARCH" != "arm64" ] && [ "$(getprop ro.product.cpu.abi)" != "arm64-v8a" ]; then
  ui_print "! SoftSIM requires arm64-v8a"
  abort "Unsupported architecture"
fi

set_perm_recursive "$MODDIR" 0 0 0755 0644
set_perm "$MODDIR/bin/softsim-cli" 0 0 0755
set_perm "$MODDIR/bin/uimremote_bridge_net" 0 0 0755
set_perm "$MODDIR/bin/uimremote_bridge" 0 0 0755
set_perm "$MODDIR/bin/qmicli" 0 0 0755
set_perm "$MODDIR/zygisk/arm64-v8a.so" 0 0 0644

ui_print "- SoftSIM: arm64 module with WebUI installed"
