#!/usr/bin/env python3
"""在 lmi 上用 Frida 抓物理卡 QCI/承载信息，结束后恢复移动数据开关。

输出 tools/frida/lmi-physical-qci-<时间戳>.log。
"""
import argparse
import datetime as dt
import os
import subprocess
import sys
import time

import frida

from frida_agent import build_source

ADB = ['adb', '-s', '192.168.0.103:5555']
HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, 'hook_lmi_physical_qci.js')


def adb(*args, capture=True):
    return subprocess.run(ADB + list(args), text=True, capture_output=capture)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--duration', type=int, default=25, help='抓包秒数')
    args = ap.parse_args()

    stamp = dt.datetime.now().strftime('%Y%m%d-%H%M%S')
    out = os.path.join(HERE, f'lmi-physical-qci-{stamp}.log')

    adb('forward', 'tcp:27042', 'tcp:27042')

    proc = adb('shell', "su -c 'pidof qcrild'")
    pids = [int(p) for p in proc.stdout.split() if p.isdigit()]
    if not pids:
        print('[!] qcrild not found', file=sys.stderr)
        return 1

    counts = {}

    def on_message(message, data):
        if message.get('type') != 'send':
            line = f'[{dt.datetime.now():%H:%M:%S}] FRIDA-EVENT {message}\n'
        else:
            payload = message.get('payload', {})
            tag, text = payload.get('tag', '?'), payload.get('msg', '')
            key = (tag, text.split(']')[0].strip('[]') if ']' in text else 'meta')
            counts[key] = counts.get(key, 0) + 1
            line = f'[{dt.datetime.now():%H:%M:%S}][{tag}] {text}\n'
        with open(out, 'a', encoding='utf-8') as f:
            f.write(line)
            f.flush()

    original = adb('shell', 'settings get global mobile_data').stdout.strip()
    dev = frida.get_device_manager().add_remote_device('127.0.0.1:27042')
    sessions = []
    try:
        for pid in pids:
            s = dev.attach(pid)
            script = s.create_script(
                build_source(SCRIPT, prefix=f"var DRIVER_TAG = 'qcrild-{pid}';"))
            script.on('message', on_message)
            script.load()
            sessions.append((s, script))
            print(f'[+] hooked qcrild-{pid}')

        print(f'[*] original mobile_data={original}, enabling for {args.duration}s')
        adb('shell', 'settings put global mobile_data 1')
        adb('shell', 'svc data disable')
        time.sleep(1)
        adb('shell', 'svc data enable')
        adb('shell', 'am start -a android.intent.action.VIEW -d https://www.baidu.com >/dev/null 2>&1')
        time.sleep(args.duration)
    finally:
        adb('shell', f'settings put global mobile_data {original or "0"}')
        for s, script in sessions:
            try:
                script.unload()
            except Exception:
                pass
            try:
                s.detach()
            except Exception:
                pass
        print(f'[*] restored mobile_data={original or "0"}')

    print('\n[*] counts:')
    for (tag, kind), n in sorted(counts.items()):
        print(f'  {tag:>14} {kind:<40} {n}')
    print(f'[*] log: {out}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
