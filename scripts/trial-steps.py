import sys,collections
t=collections.defaultdict(list)
for l in open(sys.argv[1]):
    k,*n=l.split(); t[k].append(list(map(int,n)))
for k,v in sorted(t.items()):
    c=list(zip(*v))
    if k=='same': print('SAME compiles %d searches %d limited-before %d limited-now %d other-answers %d other-without-limit-before %d'%((len(v),)+tuple(map(sum,c[:5]))))
    else: print('STEPS',k,'compiles %d searches %d steps %d longest %d from-1000 %d from-100000 %d at-limit %d bytes-of-largest %d cpu-seconds %.1f'%(len(v),sum(c[0]),sum(c[1]),max(c[2]),sum(c[3]),sum(c[4]),sum(c[5]),max(c[6]),sum(c[7])/1000))
