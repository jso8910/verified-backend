#!/usr/bin/env bash
# Runs one end-to-end stage for an ISA.
#
#   scripts/e2e.sh ISA model            compare the printed model with the expected one
#   scripts/e2e.sh ISA model --update   replace the expected model, after reading the diff
#   scripts/e2e.sh ISA mc               generate LLVM targets, build them and test their machine code
#   scripts/e2e.sh ISA mc-all           the same, with all of GCC's tests and TACLeBench, in the background
#   scripts/e2e.sh ISA required         the same with only the rules that the work list requires
#
# mc and required build the targets of all public ISAs at once, so testing the next
# ISA builds nothing. Each stage has an LLVM build of its own. llvm/README.md and
# build-llvm.sh explain the build. They wait for their turn, and have a memory
# limit: see heavy.sh.
#
# For an unseen ISA, the terminal shows only "passed" or "not passed". Only the stages that
# build LLVM work, and all of their files go into folders with the name unseen-isa:
# generated targets, logs and tests into target/unseen-isa, LLVM into build/unseen-isa of
# VB_ROOT. With --show-unseen-details at the end, the output goes to the terminal, after
# the warning.
#
# VB_BUILD     the name of the LLVM build, by default that of this directory
# VB_FEATURES  features of the crate cli, for tests/unseen_toy.rs
set -euo pipefail
cd "$(dirname "$0")/.."

usage() {
    sed -n '4,8s/^# *//p' "$0" >&2
    exit 2
}

# Gate every stage before creating paths, logs or starting the heavy build.
[[ $# -gt 0 && $1 != -* ]] || usage

# The folder for the files, if the ISA is unseen. Then all output is in a log there, or comes
# after the warning.
unseen=
# Every call of Cargo in this script is a call of this function. Each one can repeat the
# warnings of all crates, and the compiler quotes the code that it complains about. If that
# is from a folder for an unseen ISA, this leaves out all that Cargo says, and prints only
# "not passed" if Cargo failed. The runner gives the program that Cargo starts the usual
# stream for errors, so what the program says always stays visible.
cargo() {
    local errors code=0
    local runner="target.'cfg(all())'.runner = ['sh', '-c', 'exec \"\$@\" 2>&4 4>&-', 'sh']"
    {
        errors=$(command cargo "$1" --config "$runner" \
            ${VB_FEATURES:+--features "$VB_FEATURES"} "${@:2}" 2>&1 >&3 3>&-) || code=$?
    } 3>&1 4>&2
    if [[ ! $unseen && $errors == *unseen-isa* ]]; then
        ((code == 0)) || {
            echo "not passed"
            return 1
        }
    elif [[ $errors ]]; then
        printf '%s\n' "$errors" >&2
    fi
    return "$code"
}

# This build does not wait for a turn, but each of its processes has the same
# memory limit as in heavy.sh.
(ulimit -S -d $((4 * 1024 * 1024)) && cargo build --quiet --package cli)
vb=${CARGO_TARGET_DIR:-target}/debug/vb
# `vb` accepts this only for an unseen ISA, and makes the folder. It shows nothing.
if [[ ($# -eq 2 || ($# -eq 3 && $3 == --show-unseen-details)) && $2 =~ ^(mc|mc-all|required)$ ]] &&
    "$vb" unseen-folder target/unseen-isa/logs "$1" >/dev/null 2>&1; then
    unseen=target/unseen-isa
    # The same as in heavy.sh, which starts later.
    prlimit --pid "$$" --core=1 2>/dev/null || ulimit -c 0
    log=$unseen/logs/$2.log
    if [[ ${3-} ]]; then
        "$vb" --show-unseen-details unseen-folder "$unseen/logs" "$1"
        set -- "$1" "$2"
        show=--show-unseen-details
    elif [[ ! (/dev/stdout -ef $log && /dev/stderr -ef $log) ]]; then
        # Errors of this script and of Bash itself would say more than the status, such as
        # that the disk is full or that a program was killed.
        exec 2>/dev/null
        # It comes here again, and then its output is the log.
        if mkdir -p "$unseen/logs" && head -n 1 "$unseen/README.md" >"$log" &&
            scripts/e2e.sh "$@" >>"$log" 2>&1; then
            echo "passed"
            exit
        fi
        echo "not passed"
        exit 1
    fi
    mkdir -p "$unseen"/{tests,tmp}
    # Programs put files of their own there. ccache does not use TMPDIR for the preprocessed
    # code. The cache is outside of the folder, so nothing about this ISA may be stored in it.
    TMPDIR=$PWD/$unseen/tmp
    export TMPDIR CCACHE_TEMPDIR=$TMPDIR CCACHE_READONLY=1
    # The tests of the compiler refuse an unseen ISA without this.
    export VB_UNSEEN_OUTPUT=protected
else
    # For an unseen ISA, vb prints only "not passed".
    "$vb" public-target "$@"
fi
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
    [[ ${VB_HEAVY-} ]] || exec scripts/heavy.sh scripts/e2e.sh "$@" ${show-}
    known=$("$vb" list)
    targets=target/llvm-targets
    build=${VB_BUILD:-$(basename "$PWD")}
    root=${VB_ROOT:-$HOME/Research/compiler/llvm-verified-backend}
    if [[ $unseen ]]; then
        known=$isa targets=$unseen/llvm-targets build=unseen-isa/$build
        mkdir -p "$root/build/unseen-isa"
        cp "$unseen/README.md" "$root/build/unseen-isa/"
        # So that rg leaves out everything there, as .ignore of this repository does here.
        { sed 's/^>/#/' "$unseen/README.md" && echo '*'; } >"$root/build/unseen-isa/.ignore"
    fi
    only=()
    if [[ $stage == required ]]; then
        targets+=-required
        build+=-required
        only=(--only-required)
        # The tests read the rules too.
        export VB_ONLY_REQUIRED=1
    fi
    # shellcheck disable=SC2086 # one argument for each ISA
    cargo run --quiet --package cli --example test-targets "$targets" "${only[@]}" $known \
        ${unseen:+--show-unseen-details}
    scripts/build-llvm.sh --targets "$targets" "$build" \
        llvm-mc lld yaml2obj llvm-objdump clang llc
    scripts/fetch-programs.sh
    # LLVM's verifier reports errors by aborting, which some tests expect.
    prlimit --pid "$$" --core=1 2>/dev/null || ulimit -c 0
    VB_ISA=$isa \
        VB_BIN=$root/build/$build/bin \
        cargo test --quiet --package cli --test mc -- --ignored --nocapture
    echo "$isa $stage: ok"
    ;;
*)
    echo "unknown stage $stage, expected: model, mc, mc-all or required" >&2
    exit 2
    ;;
esac
