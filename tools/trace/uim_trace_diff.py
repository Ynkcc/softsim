#!/usr/bin/env python3
"""对比 softsim probe 与物理卡桥接的 UIM Remote APDU trace。

用法：
  python3 uim_trace_diff.py <softsim.log> <golden.log> [--adb]
  python3 uim_trace_diff.py <softsim.log> <golden.log> --full

默认只输出首个分歧点及其上下文（原 CLI 行为不变）；--full 输出所有分歧点，
两种模式都附带 APDU 序列对齐摘要。日志解析保持兼容原格式：
  [ind] apdu N bytes: HEX
  [ind] apdu response: HEX
退出码：0 无分歧，1 存在分歧。
"""
import argparse
from collections import Counter
from difflib import SequenceMatcher
import re
import subprocess
import sys

PAIR_RE = re.compile(r'\[ind\] apdu (\d+) bytes: ([0-9A-F]+)')
RSP_RE = re.compile(r'\[ind\] apdu response: ([0-9A-F]+)')

INS_NAMES = {
    0xA4: 'SELECT',
    0xB0: 'READ BINARY',
    0xB2: 'READ RECORD',
    0xC0: 'GET RESPONSE',
    0x70: 'MANAGE CHANNEL',
    0xF2: 'STATUS',
    0x88: 'AUTHENTICATE',
    0x20: 'VERIFY',
    0x2C: 'RETRY CHV',
    0x84: 'GET CHALLENGE',
    0xD6: 'UPDATE BINARY',
    0xDC: 'UPDATE RECORD',
    0x2A: 'INCREASE',
}


def read_log(path, adb=False, device=None):
    if adb:
        out = subprocess.run(['adb', '-s', device, 'shell', f'cat {path}'],
                             text=True, capture_output=True).stdout
    else:
        out = open(path, errors='ignore').read()
    pairs, cur = [], None
    for line in out.splitlines():
        m = PAIR_RE.search(line)
        if m:
            cur = m.group(2)
            continue
        m = RSP_RE.search(line)
        if m and cur:
            pairs.append((cur, m.group(1)))
            cur = None
    return pairs


def fid_of(cmd_hex):
    b = bytes.fromhex(cmd_hex)
    if len(b) < 5 or b[1] != 0xA4:
        return None
    lc = b[4]
    if lc < 2 or len(b) < 5 + lc:
        return None
    return f'{b[3+lc]:02X}{b[4+lc]:02X}'


def rust_array(h):
    b = bytes.fromhex(h)
    if b.endswith(b'\x90\x00'):
        b = b[:-2]
    return ', '.join(f'0x{x:02X}' for x in b)


def _raw(h):
    try:
        return bytes.fromhex(h)
    except ValueError:
        return b''


def apdu_name(cmd_hex):
    b = _raw(cmd_hex)
    return INS_NAMES.get(b[1], f'INS {b[1]:02X}') if len(b) >= 2 else 'APDU'


def is_status(cmd_hex):
    b = _raw(cmd_hex)
    return len(b) >= 2 and b[1] == 0xF2


def is_close_channel(cmd_hex):
    b = _raw(cmd_hex)
    return (len(b) >= 5 and b[0] in (0x00, 0x80)
            and b[1] == 0x70 and b[2] == 0x80)


def is_open_channel(cmd_hex):
    b = _raw(cmd_hex)
    return (len(b) >= 5 and b[0] in (0x00, 0x80) and b[1] == 0x70
            and b[2] in (0x00, 0x01) and b[3] == 0x00 and b[4] == 0x00)


def channel_view(seq):
    """返回 (出现过的通道号, OPEN 应答通道号, CLOSE 事件列表)。"""
    used, opened, closes = set(), set(), []
    for idx, (cmd, rsp) in enumerate(seq):
        b, r = _raw(cmd), _raw(rsp)
        if b and (b[0] & 0xFC) in (0x00, 0x80) and (b[0] & 0x03):
            used.add(b[0] & 0x03)
        if (is_open_channel(cmd) and len(r) >= 3
                and r[-2:] == b'\x90\x00' and 1 <= r[0] <= 0x1F):
            opened.add(r[0])
            used.add(r[0])
        if is_close_channel(cmd):
            ch = b[3]
            used.add(ch)
            closes.append((idx, cmd, ch, seq[idx - 1][0] if idx else '(none)'))
    return used, opened, closes


def first_index_divergence(soft, gold):
    for i in range(min(len(soft), len(gold))):
        if soft[i] != gold[i]:
            return i
    return None


def divergence_blocks(soft, gold):
    sm = SequenceMatcher(None, soft, gold, autojunk=False)
    return [(tag, i1, i2, j1, j2)
            for tag, i1, i2, j1, j2 in sm.get_opcodes()
            if tag != 'equal']


def print_context(tag, seq, center):
    for j in range(max(0, center - 3), min(len(seq), center + 8)):
        cmd, rsp = seq[j]
        print(f'  {tag}[{j}] {cmd[:72]} -> {rsp[:96]}')
    print()


def print_fci_suggestion(gold, i):
    if i >= len(gold):
        return
    gc, gr = gold[i]
    fid = fid_of(gc)
    if fid and gr.startswith('62'):
        print(f'suggested fci for {fid}:')
        print(f'  [{fid[0:2]}, {fid[2:4]}] => Some(&[{rust_array(gr)}]),')
    elif i + 1 < len(gold) and gold[i + 1][0][2:4] == 'C0':
        fid = fid_of(gc)
        if fid:
            print(f'suggested fci (via GET RESPONSE) for {fid}:')
            print(f'  [{fid[0:2]}, {fid[2:4]}] => Some(&[{rust_array(gold[i + 1][1])}]),')


def status_issues(soft, gold):
    issues, seen = [], set()

    def add(idx, scmd, sresp, gcmd, gresp):
        key = (scmd, sresp, gcmd, gresp)
        if key not in seen:
            seen.add(key)
            issues.append((idx, scmd, sresp, gcmd, gresp))

    for i in range(min(len(soft), len(gold))):
        scmd, sresp = soft[i]
        gcmd, gresp = gold[i]
        if (is_status(scmd) or is_status(gcmd)) and (scmd, sresp) != (gcmd, gresp):
            add(i, scmd, sresp, gcmd, gresp)
    for i in range(min(len(soft), len(gold)), len(soft)):
        cmd, rsp = soft[i]
        if is_status(cmd):
            add(i, cmd, rsp, '(none)', '(none)')
    for i in range(min(len(soft), len(gold)), len(gold)):
        cmd, rsp = gold[i]
        if is_status(cmd):
            add(i, '(none)', '(none)', cmd, rsp)

    soft_cnt = Counter(c for c, _ in soft if is_status(c))
    gold_cnt = Counter(c for c, _ in gold if is_status(c))
    for cmd in sorted((soft_cnt - gold_cnt) | (gold_cnt - soft_cnt)):
        sresp = next((r for c, r in soft if c == cmd), '(none)')
        gresp = next((r for c, r in gold if c == cmd), '(none)')
        add(None, cmd, sresp, cmd, gresp)
    return issues


def print_status_hints(soft, gold):
    issues = status_issues(soft, gold)
    if not issues:
        return
    print('\n--- STATUS (INS F2) 分歧提示 ---')
    for idx, scmd, sresp, gcmd, gresp in issues:
        prefix = f'#{idx} ' if idx is not None else ''
        print(f'{prefix}soft `{scmd} -> {sresp}` / golden `{gcmd} -> {gresp}`')
        if sresp.upper().endswith('6F00') and not gresp.upper().endswith('6F00'):
            print('  [明确提示] softsim 的 STATUS(INS F2) 回 6F00（technical problem），会把 modem 带入异常分支；')
            print('             06 文档 6.9.2 中 softsim 正卡在 `80F2000C00 -> 6F00`，无法触发 appState=4/AUTHENTICATE。')
        elif sresp.upper().endswith('6F00'):
            print('  [提示] softsim STATUS 回 6F00；两侧一致时也需确认是否为期望行为。')
        elif is_status(gcmd) and not is_status(scmd):
            print('  [提示] golden 侧有 STATUS 而 softsim 缺失；检查逻辑通道与 appState 时序。')


def _fmt_chans(chans):
    return ','.join(str(c) for c in sorted(chans)) if chans else '(无)'


def print_alignment_summary(soft, gold):
    print('\n=== APDU 序列对齐摘要 ===')
    print(f'APDU 条数: softsim={len(soft)} golden={len(gold)}')
    blocks = divergence_blocks(soft, gold)
    print(f'序列对齐分歧块: {len(blocks)}' + ('' if blocks else '（prefix identical）'))

    soft_cnt = Counter(c for c, _ in soft)
    gold_cnt = Counter(c for c, _ in gold)
    soft_only = sorted(soft_cnt - gold_cnt)
    gold_only = sorted(gold_cnt - soft_cnt)
    print(f'softsim 独有 APDU（{len(soft_only)} 种）:')
    for cmd in soft_only:
        print(f'  {cmd} [{apdu_name(cmd)}] x{soft_cnt[cmd] - gold_cnt.get(cmd, 0)}')
    if not soft_only:
        print('  (无)')
    print(f'golden 独有 APDU（{len(gold_only)} 种）:')
    for cmd in gold_only:
        print(f'  {cmd} [{apdu_name(cmd)}] x{gold_cnt[cmd] - soft_cnt.get(cmd, 0)}')
    if not gold_only:
        print('  (无)')

    s_used, s_open, s_close = channel_view(soft)
    g_used, g_open, g_close = channel_view(gold)
    s_by, g_by = {}, {}
    for idx, cmd, ch, prev in s_close:
        s_by.setdefault(ch, []).append((idx, cmd, prev))
    for idx, cmd, ch, prev in g_close:
        g_by.setdefault(ch, []).append((idx, cmd, prev))
    print('CLOSE CHANNEL (007080...) 顺序位置:')
    if not s_by and not g_by:
        print('  两侧均无 CLOSE CHANNEL')
    else:
        for ch in sorted(set(s_by) | set(g_by)):
            s_list = s_by.get(ch, [])
            g_list = g_by.get(ch, [])
            s_desc = ', '.join(f'#{i}(prev={prev})' for i, _, prev in s_list) or '(无)'
            g_desc = ', '.join(f'#{i}(prev={prev})' for i, _, prev in g_list) or '(无)'
            mark = ''
            if not s_list or not g_list:
                mark = '  <<< 仅一侧出现'
            elif [p for _, _, p in s_list] != [p for _, _, p in g_list]:
                mark = '  <<< 顺序/上下文差异：关闭前 APDU 不一致'
            elif [i for i, _, _ in s_list] != [i for i, _, _ in g_list]:
                mark = '  <<< 位置差异'
            print(f'  channel {ch}: softsim {s_desc}')
            print(f'                golden  {g_desc}{mark}')
        s_order = [f'#{i}/ch{ch}' for i, _, ch, _ in s_close]
        g_order = [f'#{i}/ch{ch}' for i, _, ch, _ in g_close]
        print(f'  整体顺序: softsim {" ".join(s_order) or "(无)"}')
        print(f'             golden  {" ".join(g_order) or "(无)"}')

    print('MANAGE CHANNEL 通道号范围:')
    print(f'  OPEN 应答通道号: softsim={_fmt_chans(s_open)} golden={_fmt_chans(g_open)}')
    print(f'  出现过的通道号: softsim={_fmt_chans(s_used)} golden={_fmt_chans(g_used)}')
    s_hi = sorted(c for c in s_used if c > 3)
    g_hi = sorted(c for c in g_used if c > 3)
    if s_hi:
        ch_text = '/'.join(str(c) for c in s_hi)
        extra = '，物理卡只到 3' if not g_hi else f'，golden 也出现 {_fmt_chans(g_hi)}'
        print(f'  [标注] softsim 开到通道 {ch_text}{extra}')
        if not g_hi:
            print('         需把 MANAGE CHANNEL 上限设为 3（再开回 6A82），与 06 文档 6.9.2 一致。')
    else:
        print('  [标注] softsim 未超过通道 3')

    print_status_hints(soft, gold)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('soft')
    ap.add_argument('golden')
    ap.add_argument('--adb', action='store_true')
    ap.add_argument('--device', default='192.168.0.100:5555')
    ap.add_argument('--full', action='store_true', help='输出所有分歧点（默认只输出第一个）')
    args = ap.parse_args()

    soft = read_log(args.soft, args.adb, args.device)
    gold = read_log(args.golden, args.adb, args.device)
    print(f'soft={len(soft)} golden={len(gold)}')

    if args.full:
        blocks = divergence_blocks(soft, gold)
        if not blocks:
            print('prefix identical')
        else:
            print(f'divergences: {len(blocks)}')
            for n, (tag, i1, i2, j1, j2) in enumerate(blocks, 1):
                print(f'\ndivergence {n}/{len(blocks)}: {tag} '
                      f'soft[#{i1}..#{i2}) golden[#{j1}..#{j2})')
                for label, seq, center in (('soft', soft, i1), ('gold', gold, j1)):
                    if center < len(seq):
                        print_context(label, seq, center)
                    else:
                        print(f'  {label}: (无对应位置，共 {len(seq)} 条)')
                print_fci_suggestion(gold, j1)
        print_alignment_summary(soft, gold)
        return 1 if blocks else 0

    idx = first_index_divergence(soft, gold)
    if idx is None:
        print('prefix identical')
    else:
        print(f'first divergence: #{idx}')
        for label, seq in (('soft', soft), ('gold', gold)):
            print_context(label, seq, idx)
        print_fci_suggestion(gold, idx)
    print_alignment_summary(soft, gold)
    return 1 if idx is not None else 0


if __name__ == '__main__':
    sys.exit(main())
