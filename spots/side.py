"""side.py DIR FUNCTION...: our own examples, both compilers side by side."""
import re, sys
def funcs(p):
    d, cur = {}, None
    for l in open(p):
        m = re.match(r'^(\w+):', l)
        if m: cur = m[1]; d[cur] = []; continue
        if l.startswith('.Lfunc_end'): cur = None
        l = re.split(r'\s#', l)[0].strip()
        if cur and l and not re.match(r'\.(?!L)|"?\$rule|# %', l): d[cur].append(re.sub(r'\s+', ' ', l))
    return d
F = [funcs(f'{sys.argv[1]}/all.{k}.s') for k in ('ours', 'clang', 'gisel')]
for f in sys.argv[2:] or F[1]:
    c = [x.get(f, []) for x in F]; n = [sum(not l.endswith(':') for l in x) for x in c]
    print(f'== {f}: ours {n[0]}, clang {n[1]}, clang -fglobal-isel {n[2]}')
    for i in range(max(map(len, c[:2]))): print('  ' + '| '.join(f'{(x[i] if i < len(x) else ""):<26}' for x in c[:3]))
