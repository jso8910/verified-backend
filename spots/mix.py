"""mix.py DIR INDEX FUNCTION...: cycles by kind of instruction, ours minus Clang's, for functions of one program."""
import sys, os, re, collections, importlib.util
spec = importlib.util.spec_from_file_location('spots', os.path.join(os.path.dirname(os.path.abspath(__file__)), 'spots.py')); S = importlib.util.module_from_spec(spec); spec.loader.exec_module(S)
def kind(t, m):
    o = t.split()[0]; p = ('saved ' if 'saved_register' in m else 'spill ' if ':spill' in m else '')
    if '(sp)' in t: return 'stack ' + ('load' if o[0] == 'l' else 'store')
    if re.search(r'\bsp, sp,', t): return 'sp'
    if t.startswith('mv ') or re.match(r'add \w+, \w+, zero', t): return 'copy'
    if o in ('li', 'lui', 'auipc'): return 'constant'
    return {'zext.b': 'andi'}.get(o, 'branch' if o[0] == 'b' else o)
F = S.files(); s = F[next(k for k in F if k.startswith(sys.argv[2] + '-'))]
for name in sys.argv[3:]:
    R = {}
    for k in ('ours', 'clang'):
        f, marks = S.symbols(s[k]); c = S.counts(s[k]); d = S.disassembly(s[k]); r = collections.Counter()
        for a, (n, z) in f.items():
            if n == name:
                for x in range(a, a + z, 4):
                    if x in c: r[kind(d[x], marks.get(x, ''))] += c[x]
        R[k] = r
    a, b = R['ours'], R['clang']
    print(name, sum(a.values()) - sum(b.values()), ', '.join(f'{k} {a[k]-b[k]:+d}' for k in sorted(a | b, key=lambda k: -abs(a[k] - b[k]))[:16] if a[k] != b[k]))
