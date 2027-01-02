#!/usr/bin/env bash
# The trial of LLVM's scheduler, not for main: trial/run.sh ISA NAME=RULES...
set -uo pipefail
cd "$(dirname "$0")/.."
isa=$1
cargo run -q -p cli --bin vb -- compare-compilers "$@" 2>&1 | grep -v "UNPROVED\|^warning\|never used"
code=${PIPESTATUS[0]}
folder=target/compare-compilers/$isa
{ read -r bin; read -r triple; } <"$folder/clang.txt"
mapfile -t options <"$folder/options.txt"
on=(-mllvm -enable-misched=true -mllvm -join-globalcopies=true)
one() { # OUT OPTION...
    local out=$1; shift
    timeout 120 "$bin/clang" --target="$triple" "${options[@]}" -O2 -fomit-frame-pointer -S trial/swap.c -o "target/$out.s" "$@" 2>"target/$out.txt" || tail -5 "target/$out.txt"
}
one off; one on "${on[@]}" -mllvm -debug-only=machine-scheduler
one unit "${on[@]}" -mllvm "-$triple-trial-unit-latency" -mllvm -debug-only=machine-scheduler
for v in off on unit; do
    echo "EXAMPLE $isa $v: $(grep -c "MI Scheduling" target/$v.txt) regions scheduled, latencies: $(grep -o "Data Latency=[0-9]*" target/$v.txt | sort | uniq -c | tr -s ' \n' ' ')"
    sed -n '/^swap_bytes:/,/End function/p' "target/$v.s" | grep -v '^\s*[#.]'
done
echo "TRIAL $isa exit $code"
exit "$code"
