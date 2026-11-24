#!/usr/bin/env python3
"""Spawn com.redteamobile.roaming under Frida with generous timeout and both
hook scripts loaded, so the startup auto-insert-card path is fully captured."""
import sys
import time

import frida

from frida_agent import build_source

PACKAGE = "com.redteamobile.roaming"
SCRIPTS = [
    "/home/ynk/Projects/cloud_sim/softsim/tools/trace/redtea_profile_hook.js",
    "/home/ynk/Projects/cloud_sim/softsim/tools/trace/redtea_key_hook.js",
]


def on_message(message, data):
    if message.get("type") == "send":
        print("[send]", message.get("payload"))
    elif message.get("type") == "error":
        print("[error]", message.get("description"))
    else:
        print("[msg]", message)


def main():
    device = frida.get_usb_device(timeout=10)
    print("spawning", PACKAGE)
    pid = device.spawn([PACKAGE])
    print("spawned pid", pid)
    session = device.attach(pid)
    script = session.create_script(build_source(*SCRIPTS))
    script.on("message", on_message)
    script.load()
    print("loaded hooks:", ", ".join(path.split("/")[-1] for path in SCRIPTS))
    device.resume(pid)
    print("resumed; logging for", int(sys.argv[1]) if len(sys.argv) > 1 else 600, "s")
    deadline = time.time() + (int(sys.argv[1]) if len(sys.argv) > 1 else 600)
    try:
        while time.time() < deadline:
            time.sleep(1)
    except KeyboardInterrupt:
        pass
    print("done")


if __name__ == "__main__":
    main()
