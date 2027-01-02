set -u; export VB_TRIAL_STEPS=$PWD/steps.txt
for skip in 0 1; do export VB_TRIAL_SKIP=$skip; scripts/trial-last-resort.sh rv32im rules/rv32im/stage4-rv32im.opus-2 old new 2>&1 | grep "^|\|does not" ; done
python3 -I - steps.txt <<'P'
import sys,collections
t=collections.defaultdict(lambda:[0]*7)
for l in open(sys.argv[1]):
    k,*n=l.split(); n=list(map(int,n)); x=t[k]; x[0]+=1
    for i,v in enumerate(n): x[i+1]=max(x[i+1],v) if i==2 else x[i+1]+v
for k,v in sorted(t.items()): print('STEPS',k,'compiles %d searches %d steps %d longest %d from-1000 %d from-100000 %d at-limit %d'%tuple(v))
P
