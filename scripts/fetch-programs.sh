#!/bin/bash
# Downloads the test programs by other authors that the tests use, each at one
# revision, if they are not there. Nothing in them is run except their C files,
# which the tests compile.
#
# VB_EMBENCH   where Embench goes
# VB_PROGRAMS  where GCC's torture tests and TACLeBench go, by default
#              target/programs
set -euo pipefail
: "${VB_EMBENCH:=$HOME/Research/compiler/embench/embench-iot}"
: "${VB_PROGRAMS:=$(dirname "$(realpath "$0")")/../target/programs}"

# fetch DIRECTORY REPOSITORY REVISION [PATTERN...], only files that match the patterns
fetch() {
    local directory=$1 repository=$2 revision=$3
    shift 3
    # Without this, Git would use the repository around a folder without a clone.
    if [ ! -e "$directory/.git" ]; then
        git init -q "$directory"
        git -C "$directory" remote add origin "https://github.com/$repository.git"
    fi
    # Setting the patterns locks the clone, also if they stay the same. Several
    # tests may be here at the same time.
    if [ $# -gt 0 ] && [ "$(git -C "$directory" sparse-checkout list 2>/dev/null)" != "$(printf '%s\n' "$@")" ]; then
        git -C "$directory" sparse-checkout set --no-cone "$@"
    fi
    if [ "$(git -C "$directory" rev-parse HEAD 2>/dev/null)" = "$revision" ]; then
        return
    fi
    git -C "$directory" fetch -q --depth 1 --filter=blob:none origin "$revision"
    git -C "$directory" checkout -q "$revision"
}

fetch "$VB_EMBENCH" embench/embench-iot 09c2ed8c3b7008c95d08b038de4a3f6dc103ed70
fetch "$VB_PROGRAMS/llvm-test-suite" llvm/llvm-test-suite \
    3459fcc92182642b087a0c224654e4094fe8cc31 /SingleSource/Regression/C/gcc-c-torture/
# The licenses of susan and epic allow only some uses, such as research.
fetch "$VB_PROGRAMS/tacle-bench" tacle/tacle-bench \
    c6a0d73e47bbd2bc86e34637156fb26dd4d5cf08 \
    '/*' '!/doc/' '!/bench/sequential/susan/' '!/bench/sequential/epic/'
