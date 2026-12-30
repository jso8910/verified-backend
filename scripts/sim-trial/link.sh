#!/usr/bin/env bash
# Trial only. Links programs again for the simulator, from the object files that the
# tests of `more-programs` left. (On three ISAs their own .elf files are for QEMU.)
#   link.sh OUT ISA(Rv32im...) KIND NAME-LEVEL...
set -euo pipefail
out=$1 isa=$2 kind=$3; shift 3
R=/home/jason/Research/verified-backend
from=$R/.claude/worktrees/agent-a1c7e2f98ada7f463/target/tmp/VB$isa
ld=$HOME/Research/compiler/llvm-verified-backend/build/agent-a1c7e2f98ada7f463/bin/ld.lld
script=$(dirname "$0")/../../tests/c/link.ld
mkdir -p "$out/$isa"
common=()
if [[ $kind == Embench ]]; then lib=Embench; else lib=$kind; fi
library=()
while read -r f; do library+=("$f"); done < <(
  for n in $(sed 's/\.[cS]$//; s/.*\///' "$(dirname "$0")/../../tests/c/builtins.txt") runtime; do echo "$from/$lib-$n.o"; done
  for n in $(ls "$from" | sed -n "s/^$lib-qemu-\(.*\)\.o$/\1/p"); do echo "$from/$lib-$n.o"; done)
readarray -t library < <(printf '%s\n' "${library[@]}" | sort -u | while read -r f; do [[ -e $f ]] && echo "$f"; done)
for p in "$@"; do
  level=-${p##*-} base=${p%-*}
  if [[ $kind == Embench ]]; then
    objects=("$from"/embench"$level"-"$base"-*.o "$from"/embench"$level"-{main,beebsc}.o)
  else objects=("$from/$kind-$p"-*.o); fi
  "$ld" -T "$script" -o "$out/$isa/$p.elf" -z max-page-size=0x2000 "${objects[@]}" --start-lib "${library[@]}" --end-lib && echo "$out/$isa/$p.elf"
done
