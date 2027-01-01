#!/usr/bin/env bash
# For the trial of making constants again. Nothing of it is merged.
#   trial-again.sh ISA RULES VERSION...    such as: rv32im rules/rv32im/stage4-rv32im base A+r
# Compares the versions with the mature compiler, then counts saves, spills and reloads in tests/c.
set -uo pipefail
cd "$(dirname "$0")/.."
isa=$1 rules=$2; shift 2
versions=("${@/%/=$rules}") names=("$@")
VB_MATURE_BIN=$(dirname "$(command -v clang)")
export VB_MATURE_BIN
ls "$VB_MATURE_BIN"/{clang,ld.lld} || exit 1
cargo build -q -p cli --bin vb || exit 1
scripts/heavy.sh target/debug/vb compare-compilers "$isa" "${versions[@]}" 2>again.err | grep -v UNPROVED | cut -c1-300
code=${PIPESTATUS[0]}
grep -v '^|\|never used\|^flock' again.err | cut -c1-600 | tail -60
build=${VB_ROOT:?}/build/run-$isa.compare-$(basename "$PWD")
library=$(ls -t "$PWD/target/compare-compilers/$isa/compiler/rules/"*/rules.so | head -1)
# COUNT has the versions to count, if they are not those to compare.
[[ -z ${COUNT-} ]] || read -ra names <<<"$COUNT"
python3 scripts/trial-again-count.py "$isa" "$build/bin/clang" "$library" "${names[@]}"
# For reading the code of tests/c on another computer.
[[ -z ${VB_SHOW-} ]] || { echo "code:"; tar cJ again-code | base64; }
exit "$code"
