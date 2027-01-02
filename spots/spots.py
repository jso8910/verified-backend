#!/usr/bin/env python3
"""Compares the cycles of each function between our compiler and Clang. Reads what spots/run.sh made.
  spots.py DIR programs             cycles of each program
  spots.py DIR functions [N]        the functions with the most additional cycles
  spots.py DIR show INDEX FUNCTION [MIN]   both versions, instructions with cycles (at least MIN % of all)
"""
import bisect, collections, os, re, struct, subprocess, sys
D = sys.argv[1]; OTHER = 'riscv32-unknown-elf'
def files():
    d = collections.defaultdict(dict)
    for f in sorted(os.listdir(D)):
        if f.endswith('.elf'):
            t, n = f[:-4].split('@'); d[n]['clang' if t == OTHER else t if '-' in t and not t.startswith('rv') else 'ours'] = os.path.join(D, f[:-4])
    return {k: d[k] for k in sorted(d, key=lambda k: int(k.split('-')[0]))}
def counts(base): return {int(a, 16): int(c) for a, c in (l.split() for l in open(base + '.counts'))}
def symbols(base):
    b = open(base + '.elf', 'rb').read()
    shoff, = struct.unpack_from('<I', b, 32); size, num = struct.unpack_from('<HH', b, 46)
    S = [struct.unpack_from('<10I', b, shoff + i * size) for i in range(num)]
    funcs, marks = {}, {}
    for s in S:
        if s[1] != 2: continue
        names = S[s[6]][4]
        for o in range(s[4], s[4] + s[5], 16):
            n, v, sz, info, _, sec = struct.unpack_from('<IIIBBH', b, o)
            n = b[names + n:b.index(b'\0', names + n)].decode()
            if n.startswith('$rule:'): marks[v] = n[6:]
            elif info & 15 == 2: funcs[v] = (n, sz)
            elif info & 15 == 0 and n and sec not in (0, 0xfff1) and S[sec][2] & 4 and n[0] not in '$.': funcs.setdefault(v, (n, sz))
    return funcs, marks
def by_function(base):
    f, _ = symbols(base); starts = sorted(f); r = collections.Counter()
    for a, c in counts(base).items():
        i = bisect.bisect_right(starts, a) - 1
        r[f[starts[i]][0] if i >= 0 else '?'] += c
    return r
def disassembly(base):
    new = base + '.d.elf.tmp'; b = bytearray(open(base + '.elf', 'rb').read()); b[18:20] = b'\xf3\0'; open(new, 'wb').write(b)
    t = subprocess.run(['llvm-objdump', '-d', '--mattr=+m', '--no-show-raw-insn', '--no-leading-headers', new], capture_output=True, text=True).stdout
    os.remove(new); r = {}
    for l in t.splitlines():
        m = re.match(r'\s*([0-9a-f]+):\s+(.*)', l)
        if m and not m[2].startswith('<'): r[int(m[1], 16)] = re.sub(r'\s+', ' ', re.sub(r'0x([0-9a-f]+) <([^>]*)>', r'\1 <\2>', m[2]))
    return r
def show(base, name, low):
    f, marks = symbols(base); c = counts(base); d = disassembly(base); total = sum(c.values())
    for a, (n, sz) in sorted(f.items()):
        if n != name: continue
        mine = sum(c.get(x, 0) for x in range(a, a + sz, 4)); print(f'--- {name} at {a:x}, {sz//4} instructions, {mine} cycles of {total}')
        gap = False
        for x in range(a, a + sz, 4):
            if c.get(x, 0) * 100 < low * total: gap = True; continue
            if gap: print('      ...'); gap = False
            m = marks.get(x, ''); print(f'{x:6x} {c.get(x,0):>10}  {d.get(x,"?"):<44} {m}')
if __name__ == '__main__':
    F = files(); what = sys.argv[2]
    if what == 'programs':
        tot = [0, 0]
        for n, s in F.items():
            if len(s) < 2: print(n, 'only', *s); continue
            o, t = (sum(counts(s[k]).values()) for k in ('ours', 'clang')); tot[0] += o; tot[1] += t
            print(f'{n:<40} {o:>11} {t:>11} {o/t:5.2f} {o-t:>+10}')
        print('all', *tot, f'{tot[0]/tot[1]:.3f}', tot[0]-tot[1])
    elif what == 'functions':
        R = []
        for n, s in F.items():
            if len(s) < 2: continue
            o, t = by_function(s['ours']), by_function(s['clang']); T = sum(t.values())
            R += [(o[f] - t[f], n, f, o[f], t[f], T) for f in o.keys() | t.keys()]
        plus = sum(r[0] for r in R if r[0] > 0); print('sum of all additional', plus, 'net', sum(r[0] for r in R))
        N = int(sys.argv[3]) if len(sys.argv) > 3 else 40
        R.sort(key=lambda r: -r[0])
        for d, n, f, o, t, T in R[:N] + R[-15:]: print(f'{d:>+10} {100*d/T:>+6.1f}% {n:<32} {f:<36} {o:>10} {t:>10}')
    elif what == 'show':
        n = next(k for k in F if k.startswith(sys.argv[3] + '-')); low = float(sys.argv[5]) if len(sys.argv) > 5 else 0.3
        for k in ('ours', 'clang'): print('=====', k, n); show(F[n][k], sys.argv[4], low)
