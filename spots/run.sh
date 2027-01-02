#!/usr/bin/env bash
# Measurement: where our code for RV32IM costs more cycles than Clang's. Runs on the server.
set -uo pipefail
cd "$(dirname "$0")/.."
export VB_SPOTS=$PWD/target/spots VB_INSTALLED=$PWD/target/installed
mkdir -p "$VB_SPOTS" "$VB_INSTALLED"
for t in clang ld.lld; do ln -sfn "$(realpath "$(command -v $t)")" "$VB_INSTALLED/$t"; done
# Programs that fail on purpose have no place here; what fails is named in the log.
cargo run -q -p cli --bin vb -- compare-compilers rv32im ours=spots/rules 2>&1 | grep -v "UNPROVED\|never used"
code=${PIPESTATUS[0]}
echo "COMPARE exit $code"
ls "$VB_SPOTS" | wc -l
# Our own small examples with both compilers.
folder=target/compare-compilers/rv32im
bin=$(cat $folder/bin.txt); mapfile -t options <$folder/options.txt
triple=$(ls "$VB_SPOTS" | grep -v '^ours\|^clang\|^riscv32' | head -1); triple=${triple%%@*}
for file in spots/examples/*.c; do
    name=$(basename "$file" .c); always=(-O2 -fomit-frame-pointer -S "$file")
    timeout 120 "$bin/clang" --target="$triple" "${options[@]}" -mllvm "-$triple-test-rule-marks" "${always[@]}" -o "$VB_SPOTS/$name.ours.s"
    timeout 120 "$bin/clang" --target="$triple" "${options[@]}" "${always[@]}" -emit-llvm -o "$VB_SPOTS/$name.ours.ll"
    other=("$VB_INSTALLED/clang" --target=riscv32-unknown-elf -march=rv32im -mabi=ilp32)
    timeout 120 "${other[@]}" "${always[@]}" -o "$VB_SPOTS/$name.clang.s"
    timeout 120 "${other[@]}" "${always[@]}" -fglobal-isel -o "$VB_SPOTS/$name.gisel.s"
done
# How the loop of `set_words` changes in LLVM's steps before the selection of instructions.
steps=(-O2 -fomit-frame-pointer -S -o /dev/null -mllvm -filter-print-funcs=set_words -mllvm -print-before=loop-reduce,codegenprepare -mllvm -print-after=loop-reduce,loop-term-fold,codegenprepare)
timeout 120 "$bin/clang" --target="$triple" "${options[@]}" "${steps[@]}" spots/examples/more.c >"$VB_SPOTS/steps.ours.txt" 2>&1
timeout 120 "${other[@]}" "${steps[@]}" spots/examples/more.c >"$VB_SPOTS/steps.clang.txt" 2>&1
echo "=====BASE64"
(cd "$VB_SPOTS" && tar -cJf - ${SPOTS_ONLY:-.}) | base64 -w 200
echo "=====END"
exit "$code"
