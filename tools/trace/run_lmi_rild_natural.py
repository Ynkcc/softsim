#!/usr/bin/env python3
"""重启 lmi 的 slot0 qcrild，观察物理卡自然触发的 UIM Remote 事件。

不启动 probe、不 patch .so；只有 Frida 动态 hook：
  - HAL stub onTransact / _hidl_*
  - UimRemoteClientImpl setCallback/serviceInd/connectInd/sendApduInd ...
  - UimRemoteClientModule request_event / QMI endpoint
用法：python3 run_lmi_rild_natural.py --duration 40
"""
import argparse
import datetime as dt
import os
import re
import subprocess
import sys
import threading
import time

import frida

from frida_agent import build_source

ADB = ['adb', '-s', '192.168.0.103:5555']
HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, 'hook_lmi_uimremote.js')
LOGCAT_RE = re.compile(r'uim|remote|qcril|UimRemote|UIM', re.I)
LOCK = threading.Lock()


def adb(*args):
    return subprocess.run(ADB + list(args), text=True, capture_output=True)


def qcrild_pids():
    out = adb('shell', "su -c 'pidof qcrild'").stdout.split()
    return [int(x) for x in out]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--duration', type=int, default=40)
    ap.add_argument('--slot0-pid', type=int, default=0, help='指定要杀的 slot0 pid；0=自动')
    args = ap.parse_args()

    stamp = dt.datetime.now().strftime('%Y%m%d-%H%M%S')
    frida_log = os.path.join(HERE, f'lmi-rild-natural-{stamp}.log')
    cat_log = os.path.join(HERE, f'lmi-rild-natural-{stamp}.logcat.log')

    adb('forward', 'tcp:27042', 'tcp:27042')
    adb('shell', "su -c 'kill -9 $(pidof uimremote_probe_hidl) 2>/dev/null'")
    old = qcrild_pids()
    if not old:
        print('[!] qcrild not found', file=sys.stderr)
        return 1
    target = args.slot0_pid or old[0]
    print(f'[*] old qcrild pids={old}, killing slot0 pid={target}')
    adb('shell', f"su -c 'kill -9 {target}'")

    new = []
    deadline = time.time() + 15
    while time.time() < deadline:
        cur = qcrild_pids()
        new = [p for p in cur if p != target]
        if new:
            break
        time.sleep(0.05)
    if not new:
        print('[!] qcrild did not restart', file=sys.stderr)
        return 1
    print(f'[*] new qcrild pids={new}; wait 1s for HAL registration')
    time.sleep(1.0)

    counts = {}

    def on_message(message, data):
        if message.get('type') != 'send':
            with open(frida_log, 'a', encoding='utf-8') as f:
                f.write(f'[{dt.datetime.now():%H:%M:%S}] FRIDA-EVENT {message}\n')
            return
        payload = message.get('payload', {})
        tag, text = payload.get('tag', '?'), payload.get('msg', '')
        key = (tag, text.split(']')[0].strip('[]') if ']' in text else 'meta')
        with LOCK:
            counts[key] = counts.get(key, 0) + 1
            with open(frida_log, 'a', encoding='utf-8') as f:
                f.write(f'[{dt.datetime.now():%H:%M:%S}][{tag}] {text}\n')

    dev = frida.get_device_manager().add_remote_device('127.0.0.1:27042')
    sessions = []
    for pid in new:
        try:
            session = dev.attach(pid)
            script = session.create_script(
                build_source(SCRIPT, prefix=f"var DRIVER_TAG = 'qcrild-{pid}';"))
            script.on('message', on_message)
            script.load()
            sessions.append(session)
            print(f'[+] hooked restarted qcrild-{pid}')
        except Exception as exc:
            print(f'[!] attach qcrild-{pid} failed: {exc}', file=sys.stderr)

    cat = subprocess.Popen(ADB + ['logcat', '-b', 'radio,system', '-v', 'threadtime'],
                           stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                           text=True, bufsize=1)

    def cat_worker():
        with open(cat_log, 'w', encoding='utf-8') as f:
            for line in cat.stdout:
                if LOGCAT_RE.search(line):
                    f.write(line)
                    f.flush()

    threading.Thread(target=cat_worker, daemon=True).start()

    end = time.time() + args.duration
    try:
        while time.time() < end:
            time.sleep(0.5)
    except KeyboardInterrupt:
        pass

    for s in sessions:
        try:
            s.detach()
        except Exception:
            pass
    cat.terminate()
    try:
        cat.wait(timeout=3)
    except subprocess.TimeoutExpired:
        cat.kill()

    print('\n[*] hook counts:')
    for (tag, kind), n in sorted(counts.items()):
        print(f'  {tag:>16} {kind:<32} {n}')
    print(f'[*] logs: {frida_log}\n        {cat_log}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
