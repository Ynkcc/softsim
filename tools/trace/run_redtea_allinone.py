#!/usr/bin/env python3
"""All-in-one: attach the target RedTea process, load both hook scripts plus
the enableCard trigger, and log the plaintext key capture."""
import subprocess
import sys
import time

import frida

from frida_agent import build_source

HOOKS = [
    "/home/ynk/Projects/cloud_sim/softsim/tools/trace/redtea_profile_hook.js",
    "/home/ynk/Projects/cloud_sim/softsim/tools/trace/redtea_key_hook.js",
]

TRIGGER = r"""
rpc.exports.trigger = function () {
  return new Promise(function (resolve) {
    Java.perform(function () {
      var found = null;
      ['com.redteamobile.masterbase.sim.SoftSimConsole'].forEach(function (name) {
        if (found) return;
        try {
          Java.choose(name, {
            onMatch: function (i) { if (!found) found = i; },
            onComplete: function () {},
          });
        } catch (e) { send('choose ' + name + ': ' + e.message); }
      });
      if (!found) { resolve('no-instance'); return; }
      send('instance @' + found.hashCode());
      try {
        var ret = found.enableCard(0, '8965012602090074001');
        send('enableCard(0) = ' + ret);
        resolve('ok ' + ret);
      } catch (e) {
        send('enableCard error: ' + e.message);
        resolve('error ' + e.message);
      }
    });
  });
};
"""


def main():
    device = frida.get_usb_device(timeout=10)
    target = sys.argv[1]
    if target.isdigit():
        pid = int(target)
    else:
        pid = int(subprocess.check_output(
            ["adb", "-s", "3B15AS0001N00000", "shell", "pidof", target]
        ).split()[0])
    print("attach", pid)
    session = device.attach(pid)
    source = build_source(*HOOKS, inline=(TRIGGER,))
    script = session.create_script(source)
    script.on("message", lambda m, d: print("[agent]", m.get("payload") or m.get("description")))
    script.load()
    print("loaded hooks:", ", ".join(path.split("/")[-1] for path in HOOKS))
    time.sleep(2)
    try:
        print("trigger result:", script.exports_sync.trigger())
    except Exception as error:
        print("trigger failed:", error)
    deadline = time.time() + 120
    try:
        while time.time() < deadline:
            time.sleep(1)
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
