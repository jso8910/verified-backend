#!/usr/bin/env bash
# For the trial of last resorts that compete by their cost. Nothing of it is merged.
#   trial-last-resort.sh ISA RULES VERSION...    such as: rv32im rules/rv32im/stage4-rv32im old new
# The versions are `old`, `new` and `mean`, all with the same rules. The first one is the divisor.
set -uo pipefail
cd "$(dirname "$0")/.."
isa=$1 rules=$2; shift 2
versions=("${@/%/=$rules}")
export VB_NO_MATURE=1 VB_LESS=1
case $isa in rv32im | arm7tdmi) VB_LESS=3 ;; esac
cargo build -q -p cli --bin vb || exit 1
scripts/heavy.sh target/debug/vb compare-compilers "$isa" "${versions[@]}" 2> >(tee again.err | grep --line-buffered 'builds the compiler' >&2) | grep -v UNPROVED | cut -c1-300
code=${PIPESTATUS[0]}
sleep 2
grep -v '^|\|never used\|^flock' again.err | cut -c1-600 | tail -60
if ((code)); then
    grep -hE -A6 "error:|undefined" "target/compare-compilers/$isa/compiler/build.log" | head -80
    exit "$code"
fi
build=${VB_ROOT:?}/build/run-$isa.compare-$(basename "$PWD")
[[ -e $build ]] || build=$(ls -dt "$VB_ROOT"/build/*"$isa.compare"* | head -1)
library=$(ls -t "$PWD/target/compare-compilers/$isa/compiler/rules/"*/rules.so | head -1)
python3 scripts/trial-last-resort-count.py "$isa" "$build/bin/clang" "$library" "$VB_LESS" "$@"
exit "$code"
