#!/usr/bin/env python3
"""把一加 PLQ110 上的物理 SIM（slot 2）暴露给局域网客户端。

与 lmi_qmi_card_server.py 相同协议（APDU <hex> -> RSP/ERR），但 ADB 目标 /
qrtr 节点改为一加。供 lmi 的 HIDL UIM Remote 前端反向桥接使用。
"""
import os
import re
import socket
import subprocess
import threading

ADB = ['adb', '-s', os.environ.get('ONEPLUS_ADB', '192.168.0.100:5555')]
QMICLI = '/data/local/tmp/libqmi-android/bin/qmicli'
ENV = 'LD_LIBRARY_PATH=/data/local/tmp/libqmi-android/lib'
URI = os.environ.get('ONEPLUS_QMI_URI', 'qrtr://0')
SLOT = int(os.environ.get('ONEPLUS_CARD_SLOT', '2'))
AID = 'A0000000871002FF86FFFF89FFFFFFFF'
PORT = int(os.environ.get('ONEPLUS_SERVER_PORT', '9998'))


def adb_shell(cmd, timeout=12):
    return subprocess.run(ADB + ['shell', f"su -c '{cmd}'"], text=True,
                          capture_output=True, timeout=timeout).stdout


def open_channel():
    out = adb_shell(f'{ENV} {QMICLI} -d {URI} --uim-open-logical-channel={SLOT},{AID}')
    m = re.search(r'completed:\s*(\d+)', out)
    return int(m.group(1)) if m else 2


def send_apdu(channel, apdu_hex):
    out = adb_shell(f'{ENV} {QMICLI} -d {URI} --uim-send-apdu={SLOT},{channel},{apdu_hex} 2>/dev/null')
    pos = out.find('completed:')
    if pos < 0:
        return None, out.strip().replace('\n', ' ')[:160]
    data = re.findall(r'[0-9A-Fa-f]{2}', out[pos + 10:])
    return ''.join(data), None


def handle(conn, addr, channel):
    print(f'[+] client {addr}', flush=True)
    conn.sendall(f'OK {channel}\n'.encode())
    f = conn.makefile('rwb', buffering=0)
    for line in f:
        line = line.decode(errors='replace').strip()
        if line.startswith('APDU '):
            apdu = line.split(None, 1)[1].strip()
            try:
                rsp, err = send_apdu(channel, apdu)
            except Exception as exc:
                rsp, err = None, str(exc)
            f.write((f'ERR {err}\n' if err else f'RSP {rsp}\n').encode())
        elif line == 'PING':
            f.write(b'PONG\n')
        elif line == 'BYE':
            break
    conn.close()


def main():
    channel = open_channel()
    print(f'[*] oneplus slot={SLOT} uri={URI} channel={channel}', flush=True)
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(('0.0.0.0', PORT))
    s.listen(4)
    print(f'[*] listening on 0.0.0.0:{PORT}', flush=True)
    while True:
        conn, addr = s.accept()
        threading.Thread(target=handle, args=(conn, addr, channel), daemon=True).start()


if __name__ == '__main__':
    main()
