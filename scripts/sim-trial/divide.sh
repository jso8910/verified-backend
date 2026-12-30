#!/usr/bin/env bash
# Trial only. Host instructions of each test of `mc`: all, those of the test process
# itself (almost only the simulator), and those of QEMU. The rest is the compiler and
# the linker.   divide.sh ISA TEST...
here=$(realpath "$(dirname "$0")/../..")/target isa=$1; shift
export VB_ISA=$isa VB_BIN=$HOME/Research/compiler/llvm-verified-backend/build/agent-a1e3536466bcc2965/bin
export PATH=$here/wrap:$PATH ICOUNT_LOG=$here/divide.qemu; ulimit -c 0
cd "$here/mp/crates/cli" || exit 1
mc=$(ls -t "$here"/debug/deps/mc-* | grep -v '\.d$' | head -1)
for test in "$@"; do
  : >"$ICOUNT_LOG"; : >"$here/divide.t"
  "$here/icount" -t "$here/divide.t" "$mc" --ignored --exact "$test" --nocapture >"$here/divide-$isa-$test.log" 2>&1
  code=$?
  qemu=$(awk '{s+=$2}END{printf "%.0f",s}' "$ICOUNT_LOG")
  echo "$isa $test $(tail -1 "$here/divide.t") $qemu $code" >>"$here/divide.txt"
done
