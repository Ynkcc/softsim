#!/usr/bin/env python3
"""Attach to the running RedTea app and invoke SoftSimConsole.enableCard()
so the card-rebuild path (CardFactory -> SecretData decrypt -> Milenage init)
runs through the hooks already loaded in the process."""
import sys
import time

import frida

from frida_agent import build_source

ICCID = "8965012602090074001"

SCRIPT = r"""
Java.perform(function () {
    var candidates = [
        'com.redteamobile.masterbase.sim.SoftSimConsole',
        'com.redteamobile.masterbase.sim.SoftSimConsole$Stub',
    ];
    var found = null;
    candidates.forEach(function (name) {
        if (found) return;
        try {
            var Cls = Java.use(name);
            console.log('[trigger] class ok: ' + name);
            Java.choose(name, {
                onMatch: function (instance) {
                    if (!found) {
                        found = instance;
                        console.log('[trigger] instance found: ' + name + ' @ ' + instance.hashCode());
                    }
                },
                onComplete: function () {},
            });
        } catch (e) {
            console.log('[trigger] ' + name + ': ' + e.message);
        }
    });
    if (!found) {
        console.log('[trigger] NO INSTANCE; listing app singletons');
        try {
            Java.choose('com.redteamobile.virtual.softsim.client.SoftSimServiceStub', {
                onMatch: function (s) {
                    console.log('[trigger] SoftSimServiceStub @ ' + s.hashCode());
                },
                onComplete: function () {},
            });
        } catch (e) { console.log('[trigger] stub: ' + e.message); }
        return;
    }
    try {
        Java.scheduleOnMainThread(function () {
            try {
                var ret = found.enableCard(0, '%s');
                console.log('[trigger] enableCard(0, %s) = ' + ret);
            } catch (e) {
                console.log('[trigger] enableCard error: ' + e.message);
            }
        });
    } catch (e) { console.log('[trigger] schedule error: ' + e.message); }
});
""" % (ICCID, ICCID)


def on_message(message, data):
    if message.get("type") == "send":
        print("[send]", message.get("payload"))
    elif message.get("type") == "error":
        print("[error]", message.get("description"))
    else:
        print("[msg]", message)


def main():
    device = frida.get_usb_device(timeout=10)
    pid = int(sys.argv[1]) if len(sys.argv) > 1 else int(
        __import__("subprocess").check_output(
            ["adb", "-s", "3B15AS0001N00000", "shell", "pidof", "com.redteamobile.roaming"]
        ).split()[0]
    )
    print("attaching", pid)
    session = device.attach(pid)
    script = session.create_script(build_source(inline=(SCRIPT,)))
    script.on("message", on_message)
    script.load()
    time.sleep(8)
    print("done")


if __name__ == "__main__":
    main()
