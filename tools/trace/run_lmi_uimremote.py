#!/usr/bin/env python3
"""在 lmi (192.168.0.103) 上用 Frida 17 抓取 UIM Remote HIDL 全链路日志。

流程：
  1. spawn 并挂起新的 uimremote_probe_hidl（从第一条 setCallback 开始记录）；
  2. attach 两个 qcrild，hook HAL stub + UimRemoteClientImpl/Module + QMI endpoint；
  3. resume probe，同时抓 logcat radio/system 作对照；
  4. 输出 tools/frida/lmi-uimremote-<时间戳>.log 与 .logcat.log。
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
PROBE = '/data/local/tmp/uimremote_probe_hidl'
LOGCAT_RE = re.compile(r'uim|remote|qcril|UimRemote|UIM', re.I)
LOCK = threading.Lock()


def adb(*args, capture=True):
    return subprocess.run(ADB + list(args), text=True, capture_output=capture)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--duration', type=int, default=60, help='抓包秒数')
    ap.add_argument('--slot', type=int, default=0)
    ap.add_argument('--instance', default='uimRemoteClient0')
    ap.add_argument('--atr', default='', help='覆盖 probe ATR（十六进制），例如 3B9F94...')
    ap.add_argument('--extra-script', default='', help='额外注入 qcrild 的 Frida 脚本路径')
    args = ap.parse_args()

    stamp = dt.datetime.now().strftime('%Y%m%d-%H%M%S')
    frida_log = os.path.join(HERE, f'lmi-uimremote-{stamp}.log')
    cat_log = os.path.join(HERE, f'lmi-uimremote-{stamp}.logcat.log')
    extra_scripts = ()
    if args.extra_script:
        extra_scripts = (args.extra_script,)

    adb('forward', 'tcp:27042', 'tcp:27042')
    pids = adb('shell', "su -c 'pidof qcrild'").stdout.split()
    if not pids:
        print('[!] qcrild not found', file=sys.stderr)
        return 1
    adb('shell', "su -c 'kill -9 $(pidof uimremote_probe_hidl) 2>/dev/null' ")
    print(f'[*] qcrild pids={pids}, logs={frida_log}')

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

    # 1) 先 spawn 并挂起 probe（此时还没有 attach qcrild，spawn 最稳）
    probe_pid = None
    probe_session = None
    time.sleep(0.8)
    for attempt in range(4):
        try:
            probe_pid = dev.spawn([PROBE, args.instance, str(args.slot)])
            probe_session = dev.attach(probe_pid)
            script = probe_session.create_script(
                build_source(SCRIPT, prefix=f"var DRIVER_TAG = 'probe-{probe_pid}';"))
            script.on('message', on_message)
            script.load()
            print(f'[+] probe spawned (suspended) pid={probe_pid}')
            break
        except Exception as exc:
            print(f'[!] spawn probe attempt {attempt + 1} failed: {exc}', file=sys.stderr)
            if probe_pid is not None:
                try:
                    dev.kill(probe_pid)
                except Exception:
                    pass
                probe_pid = None
            time.sleep(1.0)

    # 2) attach qcrild
    sessions = []
    for pid in pids:
        try:
            session = dev.attach(int(pid))
            script = session.create_script(
                build_source(SCRIPT, *extra_scripts,
                             prefix=f"var DRIVER_TAG = 'qcrild-{pid}';"))
            script.on('message', on_message)
            script.load()
            sessions.append(session)
            print(f'[+] hooked qcrild-{pid}')
        except Exception as exc:
            print(f'[!] attach qcrild-{pid} failed: {exc}', file=sys.stderr)

    # 3) logcat 对照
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

    # fallback：spawn 失败时用 adb 启动并尽快 attach（启动期事件可能错过）
    if probe_pid is None:
        env_prefix = f'UIM_ATR={args.atr} ' if args.atr else ''
        adb('shell', f"su -c '{env_prefix}nohup {PROBE} {args.instance} {args.slot} >/dev/null 2>&1 &'")
        deadline = time.time() + 5
        while time.time() < deadline:
            out = adb('shell', f'pidof {os.path.basename(PROBE)}').stdout.strip().split()
            if out:
                probe_pid = int(out[0])
                try:
                    probe_session = dev.attach(probe_pid)
                    script = probe_session.create_script(
                        build_source(SCRIPT, prefix=f"var DRIVER_TAG = 'probe-{probe_pid}';"))
                    script.on('message', on_message)
                    script.load()
                    sessions.append(probe_session)
                    print(f'[+] attached running probe pid={probe_pid}')
                except Exception as exc:
                    print(f'[!] attach probe failed: {exc}', file=sys.stderr)
                break
            time.sleep(0.1)
    elif probe_session is not None:
        sessions.append(probe_session)
        try:
            dev.resume(probe_pid)
            print(f'[+] probe resumed pid={probe_pid}')
        except Exception as exc:
            print(f'[!] resume probe failed: {exc}', file=sys.stderr)

    end = time.time() + args.duration
    try:
        while time.time() < end:
            time.sleep(0.5)
    except KeyboardInterrupt:
        pass

    if probe_pid is not None:
        try:
            dev.kill(probe_pid)
        except Exception:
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
