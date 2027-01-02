"""prog.py DIR INDEX [N]: all functions of one program with their calls (runs of the first instruction) in both versions."""
import sys; sys.path.insert(0, sys.path[0]); import importlib.util, os
spec = importlib.util.spec_from_file_location('spots', os.path.join(os.path.dirname(os.path.abspath(__file__)), 'spots.py')); S = importlib.util.module_from_spec(spec); spec.loader.exec_module(S)
F = S.files(); s = F[next(k for k in F if k.startswith(sys.argv[2] + '-'))]; R = {}
for k in ('ours', 'clang'):
    f, _ = S.symbols(s[k]); c = S.counts(s[k]); by = S.by_function(s[k])
    R[k] = {n: (by.get(n, 0), sum(c.get(a, 0) for a, (m, z) in f.items() if m == n)) for n in set(by) | {m for m, _ in f.values()}}
names = set(R['ours']) | set(R['clang'])
get = lambda k, n: R[k].get(n, ('-', 0))
v = lambda x: 0 if x == '-' else x
for n in sorted(names, key=lambda n: -max(v(get('ours', n)[0]), v(get('clang', n)[0])))[:int(sys.argv[3]) if len(sys.argv) > 3 else 14]:
    (a, ca), (b, cb) = get('ours', n), get('clang', n); print(f'{n:<40} ours {a:>9} entry {ca:>7}   clang {b:>9} entry {cb:>7}   {v(a)-v(b):+d}')
