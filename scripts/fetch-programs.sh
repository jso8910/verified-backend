#!/bin/bash
# Downloads the test programs by other authors that the tests use, each at one
# revision, if they are not there. Nothing in them is run except their C files,
# which the tests compile.
#
# VB_EMBENCH   where Embench goes
# VB_PROGRAMS  where GCC's torture tests, TACLeBench and the applications go, by
#              default target/programs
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
    if [ $# -gt 0 ]; then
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

# application NAME REPOSITORY REVISION [PATTERN...], for tests/applications
application() {
    local name=$1
    shift
    mkdir -p "$VB_PROGRAMS/applications/$name"
    fetch "$VB_PROGRAMS/applications/$name" "$@"
}

application jsmn zserge/jsmn 25647e692c7906b96ffd2b05ca54c097948e879c /jsmn.h /LICENSE
application littlefs littlefs-project/littlefs 6cb4e86540eca0d9ba62500a298385c9d863c8be \
    '/lfs*' /LICENSE.md
application lwip lwip-tcpip/lwip af676ca4fc19cdd4f2950a0ec3c8c2828ee7ef75 \
    /src/core/ /src/include/ /COPYING
# Version 1.1. The newest revision has inline assembly, which the generated compilers
# refuse, even if it is empty.
application micro-ecc kmackay/micro-ecc 24c60e243580c7868f4334a1ba3123481fe1aa48 \
    '/*.c' '/*.h' '/*.inc' /LICENSE.txt
application monocypher LoupVaillant/Monocypher 00264d3760640524f3a542d5f14d514169ac4471 \
    '/src/monocypher.*' /LICENCE.md
application printf mpaland/printf 2b2507fbfffe16103d5b97182787b037fbb58cc6 \
    /printf.c /printf.h /LICENSE
