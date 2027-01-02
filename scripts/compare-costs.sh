#!/usr/bin/env bash
# Asks a generated compiler all questions of `cargo test -p rules --test cheapest` about the
# cheapest way, and compares its answers with those of the work list. The rules there are
# mostly wrong, and each set has other costs, so this compares only the two searches.
# Also compiles four expressions that reach a limit of the search, and one that writes the stack
# pointer.
#
#   scripts/compare-costs.sh OUT      needs one LLVM build, for toymin and Lanai
#
# VB_BUILD  the beginning of the build's name, by default that of this directory
# VB_ASKED  a file with other questions, which `write_question` of these tests has written
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $# == 1 && $1 != -* ]] || { sed -n '8p' "$0" >&2; exit 2; }
[[ ${VB_HEAVY-} ]] || exec scripts/heavy.sh scripts/compare-costs.sh "$@"
ulimit -c 0
mkdir -p "$1"
out=$(realpath "$1")
build=${VB_BUILD:-$(basename "$PWD")}-costs
asked=${VB_ASKED:-$out/asked}
enough=()
if [[ ! ${VB_ASKED-} ]]; then
    # If the search did not remember answers inside circles, those of `circles.rs` would need more.
    enough=(20000)
    : >"$asked"
    VB_ASKED=$asked cargo test --quiet --package rules --test cheapest
fi
compare() { cargo run --quiet --package cli --example compare-costs "$@"; }
compare target "$asked" "$out/targets"
scripts/build-llvm.sh --targets "$out/targets" "$build" llc
compare run "$asked" "$out/targets" \
    "${VB_ROOT:-$HOME/Research/compiler/llvm-verified-backend}/build/$build" "$out/libraries" "${enough[@]}"
