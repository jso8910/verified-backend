"""callers.py DIR INDEX FUNCTION: who calls it how often in both versions, with the last constants before the call."""
import sys, os, re, collections, bisect, importlib.util
spec = importlib.util.spec_from_file_location('spots', os.path.join(os.path.dirname(os.path.abspath(__file__)), 'spots.py')); S = importlib.util.module_from_spec(spec); spec.loader.exec_module(S)
F = S.files(); s = F[next(k for k in F if k.startswith(sys.argv[2] + '-'))]
for k in ('ours', 'clang'):
    f, _ = S.symbols(s[k]); c = S.counts(s[k]); d = S.disassembly(s[k]); st = sorted(f); r = []
    for a, t in d.items():
        m = re.match(r'(jal|j) ([0-9a-f]+) <', t)
        if m and a in c and f.get(int(m[2], 16), ('',))[0] == sys.argv[3]:
            who = f[st[bisect.bisect_right(st, a) - 1]][0]
            consts = [d[x] for x in range(a - 32, a, 4) if x in d and re.match(r'(li|lui|addi) a[0-3]', d[x])]
            if who != sys.argv[3]: r.append((c[a] // 2, who, m[1], f'{a:x}', '; '.join(consts)))
    print(k, sum(x[0] for x in r)); [print('   ', *x) for x in sorted(r, reverse=True)[:12]]
