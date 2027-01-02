"""variants.py DIR [INDEX FUNCTION...]: cycles of every variant, for all programs together or for single functions."""
import sys, os, importlib.util
spec = importlib.util.spec_from_file_location('spots', os.path.join(os.path.dirname(os.path.abspath(__file__)), 'spots.py')); S = importlib.util.module_from_spec(spec); spec.loader.exec_module(S)
F = S.files(); V = ['ours', 'ours-sched', 'clang', 'clang-gisel', 'clang-gisel-nosched', 'clang-nosched', 'clang-notail', 'clang-noshrink']
if len(sys.argv) == 2:
    for v in V: print(f'{v:<22}', sum(sum(S.counts(s[v]).values()) for s in F.values() if len(s) == len(V)))
    print(sum(len(s) == len(V) for s in F.values()), 'programs')
else:
    a = sys.argv[2:]
    print(f'{"":<44}', *(f'{v[-9:]:>10}' for v in V))
    for i, f in zip(a[::2], a[1::2]):
        s = F[next(k for k in F if k.startswith(i + '-'))]
        print(f'{i:>3} {f:<40}', *(f'{S.by_function(s[v])[f] if v in s else -1:>10}' for v in V))
