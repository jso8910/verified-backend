S=$(ls tests/c/*.c | grep -v runtime.c)
E="$S $(ls $HOME/Research/compiler/embench/embench-iot/src/*/*.c)"
r() { bash target/marks/run.sh "$@"; }
L="O0 O1 O2 O3 Os"
echo "== toyshort"; r toyshort cfi "$L" "" $S
echo "== toyshort -g"; r toyshort cfi "$L" -g $S
echo "== or1k"; r or1k "cfi mmra debug-number table" "$L" "" $E
echo "== or1k -g"; r or1k cfi "$L" -g $S
echo "== arm"; r arm7tdmi cfi "$L" "" $E
export EXTRA="-tail-merge-size=1 -tail-dup-placement-threshold=8 -verify-machineinstrs" TAG=-stress
S=$(echo "$E" | grep -v "big_frames\|long_branch")
for i in or1k arm7tdmi toyshort; do echo "== $i stress"; r $i cfi "O1 O2" "" $S; done
