E="$(ls tests/c/*.c $HOME/Research/compiler/embench/embench-iot/src/*/*.c | grep -v "runtime.c\|big_frames\|long_branch")"
export EXTRA="-tail-dup-placement-threshold=0 -verify-machineinstrs" TAG=-merge
for i in or1k arm7tdmi toyshort; do echo "== $i merge"; bash target/marks/run.sh $i cfi "O1 O2 Os" "" $E; done
export EXTRA="-post-RA-scheduler -verify-machineinstrs" TAG=-sched
for i in or1k arm7tdmi; do echo "== $i sched"; bash target/marks/run.sh $i cfi "O2" "" $E; done
B=$HOME/Research/compiler/llvm-verified-backend/build/agent-aa138a7318c4d1500/bin
for i in or1k arm7tdmi; do for l in O0 O2; do for k in none cfi mmra table; do
  python3 - $B/llc $i $l $k <<'PY'
import sys,glob,os,subprocess,resource,re
llc,i,l,k=sys.argv[1:]
fs=sorted(f for f in glob.glob(f'target/marks/out/{i}/*-{l}.ll') if 'long_branch' not in f)
best=[];rss=0;instr=0
import statistics
runs=[]
for r in range(5):
    t0=resource.getrusage(resource.RUSAGE_CHILDREN)
    for f in fs: subprocess.run([llc,f'-mtriple=vb{i}','-'+l,'-function-sections','-filetype=obj',f'-vb{i}-trial-marks={k}','-o','/dev/null',f],check=True,stderr=subprocess.DEVNULL)
    t1=resource.getrusage(resource.RUSAGE_CHILDREN); runs.append(t1.ru_utime-t0.ru_utime)
def one(f):
    o=subprocess.run(['perf','stat','-x,','-e','instructions:u',llc,f'-mtriple=vb{i}','-'+l,'-function-sections','-filetype=obj',f'-vb{i}-trial-marks={k}','-o','/dev/null',f],capture_output=True,text=True).stderr
    m=re.search(r'^(\d+),[^\n]*instructions',o,re.M); return int(m[1]) if m else 0
big=f'target/marks/out/{i}/c-long_branch-{l}.ll'
pid=os.fork()
if pid==0:
    os.dup2(os.open('/dev/null',os.O_WRONLY),2)
    os.execv(llc,[llc,f'-mtriple=vb{i}','-'+l,'-code-model=large','-filetype=obj',f'-vb{i}-trial-marks={k}','-o','/dev/null',big])
_,_,ru=os.wait4(pid,0)
print('COST',i,l,k,'files',len(fs),'user s min/median %.2f %.2f'%(min(runs),statistics.median(runs)),'Minstr',instr//10**6,'| long_branch rss KiB',ru.ru_maxrss,'user %.2f'%ru.ru_utime,flush=True)
PY
done; done; done
