B=$HOME/Research/compiler/llvm-verified-backend/build/agent-aa138a7318c4d1500/bin
for i in or1k arm7tdmi toyshort; do for l in O0 O2; do for k in none cfi mmra table none; do
 s=0; for f in $(ls target/marks/out/$i/*-$l.ll | grep -v "long_branch\|big_frames"); do n=$(taskset -c 0 target/marks/icount $B/llc -mtriple=vb$i -$l -function-sections -filetype=obj -vb$i-trial-marks=$k -o /dev/null $f 2>/dev/null) || echo FAIL $f; s=$((s+n)); done
 echo "$i $l $k $((s/1000000))"; done; done; done
