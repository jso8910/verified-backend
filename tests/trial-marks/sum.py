import sys,collections,glob,re
isa,g=sys.argv[1],(sys.argv[2] if len(sys.argv)>2 else '')
T=collections.defaultdict(collections.Counter); D=collections.Counter()
for f in glob.glob(f'target/marks/out/{isa}/*.rep'):
    m=re.search(r'-(O[0-3s])('+re.escape(g)+r')\.ll\.(.*)\.rep$',f)
    if not m: continue
    for l in open(f):
        if not l.startswith('trial '): continue
        c=T[(m[3],m[1])]; c['functions']+=1
        for x in l.split()[2:]:
            k,v=x.split('=',1); c[k]+=int(v)
for l in open(f'target/marks/out/{isa}/result{g}.txt'):
    w=l.split()
    if w and w[0] in('DIFF','LLCFAIL','CLANGFAIL'): D[(w[0],w[-1],w[2])]+=1
cols='functions instructions expected marked lost extra unknown wrong uses pseudo-uses complete gone gone-pseudo incomplete incomplete-pseudo repeated follows merged-same-rule merged-other-rule broken'.split()
print('| '+' | '.join(['kind','level']+cols))
for (k,l),c in sorted(T.items()): print('|',k,l,*(c[a] for a in cols),sep=' | ')
print('problems',dict(D))
