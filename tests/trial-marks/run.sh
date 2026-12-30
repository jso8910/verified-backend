#!/bin/bash
# run.sh ISA KINDS LEVELS G SOURCES... -> compares assembly with and without marks and sums the reports
B=$HOME/Research/compiler/llvm-verified-backend/build/agent-aa138a7318c4d1500/bin
isa=$1 kinds=$2 levels=$3 g=$4; shift 4
O=target/marks/out/$isa$TAG; mkdir -p $O
inc="-Itests/embench/include -I$HOME/Research/compiler/embench/embench-iot/support"
export EXTRA B isa kinds levels g O inc
one() {
  f=$1; n=$(basename $(dirname $f))-$(basename $f .c); cm=; case $n in *long_branch) cm="-code-model=large";; esac
  for l in $levels; do
    ll=$O/$n-$l$g.ll
    $B/clang --target=vb$isa -std=gnu17 -ffreestanding -ffunction-sections -w $inc -DWARMUP_HEAT=1 -DGLOBAL_SCALE_FACTOR=1 -I$(dirname $f) -$l $g -S -emit-llvm $f -o $ll 2>$ll.err || { echo "CLANGFAIL $n $l"; continue; }
    ol=$l; [ $l = Os ] && ol=O2
    base="$B/llc -mtriple=vb$isa -$ol -function-sections $cm $EXTRA $ll"
    $base -o $ll.none.s 2>$ll.none.err || { echo "LLCFAIL $n $l none"; continue; }
    for k in $kinds; do
      $base -vb$isa-trial-marks=$k -vb$isa-trial-report -o $ll.$k.s 2>$ll.$k.rep || echo "LLCFAIL $n $l $k"
      cmp -s $ll.none.s $ll.$k.s || echo "DIFF $n $l $k"
      sed -n "s|^trial |$k $l$g $n:|p" $ll.$k.rep
      if [ $k = cfi ]; then
        $base -filetype=obj -o $ll.none.o 2>/dev/null; $base -filetype=obj -vb$isa-trial-marks=$k -o $ll.$k.o 2>/dev/null
        cmp -s $ll.none.o $ll.$k.o || echo "DIFF $n $l obj-$k"; rm -f $ll.*.o; fi
      rm -f $ll.$k.s
    done
  done
}
export -f one
printf '%s\n' "$@" | xargs -P4 -I{} bash -c 'one {}' > $O/result$g.txt
python3 target/marks/sum.py $isa$TAG "$g"
