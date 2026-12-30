#!/usr/bin/env bash
# Runs one end-to-end stage for an ISA.
#
#   scripts/e2e.sh ISA model            compare the printed model with the expected one
#   scripts/e2e.sh ISA model --update   replace the expected model, after reading the diff
#   scripts/e2e.sh ISA mc               generate LLVM targets, build them and test their machine code
#   scripts/e2e.sh ISA mc-all           the same, with all of GCC's tests and TACLeBench, in the background
#   scripts/e2e.sh ISA required         the same with only the rules that the work list requires
#   scripts/e2e.sh toyshort rules       compare how Rules.cpp and crates/rules treat extra test rules
#
# mc and required build the targets of all public ISAs at once, so testing the next
# ISA builds nothing. Each stage has an LLVM build of its own. llvm/README.md and
# build-llvm.sh explain the build. They wait for their turn, and have a memory
# limit: see heavy.sh.
#
# VB_BUILD  the name of the LLVM build, by default that of this directory
set -euo pipefail
cd "$(dirname "$0")/.."

usage() {
    sed -n '4,8s/^# *//p' "$0" >&2
    exit 2
}

# Gate every stage before creating paths, logs or starting the heavy build.
[[ $# -gt 0 && $1 != -* ]] || usage
# This build does not wait for a turn, but each of its processes has the same
# memory limit as in heavy.sh.
(ulimit -S -d $((4 * 1024 * 1024)) && cargo build --quiet --package cli)
vb=${CARGO_TARGET_DIR:-target}/debug/vb
# For an unseen ISA, vb prints only "not passed".
"$vb" public-target "$@"
[[ $# -eq 2 || ($# -eq 3 && $2 == model && $3 == --update) ]] || usage
isa=$1 stage=$2 update=${3-}

case $stage in
model)
    expected=crates/cli/expected/$isa.model
    actual=$(mktemp)
    trap 'rm -f "$actual"' EXIT
    "$vb" model "$isa" >"$actual"
    if [[ $update ]]; then
        mkdir -p "$(dirname "$expected")"
        cp "$actual" "$expected"
        echo "updated $expected"
    elif [[ ! -f $expected ]]; then
        echo "$expected does not exist. Read the model, then run again with --update." >&2
        exit 1
    elif ! diff -u "$expected" "$actual"; then
        echo "The model of $isa has changed. If that is right, run again with --update." >&2
        exit 1
    else
        echo "$isa model: ok"
    fi
    ;;
mc | mc-all | required)
    if [[ $stage == mc-all ]]; then
        export VB_BACKGROUND=1 VB_COMPLETE=1
    fi
    [[ ${VB_HEAVY-} ]] || exec scripts/heavy.sh scripts/e2e.sh "$@"
    known=$("$vb" list)
    targets=target/llvm-targets
    build=${VB_BUILD:-$(basename "$PWD")}
    only=()
    if [[ $stage == required ]]; then
        targets+=-required
        build+=-required
        only=(--only-required)
        # The tests read the rules too.
        export VB_ONLY_REQUIRED=1
    fi
    # shellcheck disable=SC2086 # one argument for each ISA
    "$vb" generate "$targets" --rules tests/unproved-rules --allow-unproved "${only[@]}" $known
    scripts/build-llvm.sh --targets "$targets" "$build" \
        llvm-mc lld yaml2obj llvm-objdump clang llc
    scripts/fetch-programs.sh
    # LLVM's verifier reports errors by aborting, which some tests expect.
    ulimit -c 0
    VB_ISA=$isa \
        VB_BIN=${VB_ROOT:-$HOME/Research/compiler/llvm-verified-backend}/build/$build/bin \
        cargo test --quiet --package cli --test mc -- --ignored --nocapture
    echo "$isa $stage: ok"
    ;;
rules)
    [[ ${VB_HEAVY-} ]] || exec scripts/heavy.sh scripts/e2e.sh "$@"
    [[ $isa == toyshort ]] || {
        echo "the extra test rules are only for toyshort" >&2
        exit 1
    }
    build=${VB_BUILD:-$(basename "$PWD")}-rules
    run() { cargo test --quiet --package cli --test rule_regressions "$@"; }
    run generate_rule_regression_target -- --ignored --exact
    scripts/build-llvm.sh --targets target/rule-regression-targets "$build" llc
    export VB_BIN=${VB_ROOT:-$HOME/Research/compiler/llvm-verified-backend}/build/$build/bin
    run -- --ignored --nocapture --skip generate_rule_regression_target
    echo "$isa $stage: ok"
    ;;
*)
    echo "unknown stage $stage, expected: model, mc, mc-all, required or rules" >&2
    exit 2
    ;;
esac
