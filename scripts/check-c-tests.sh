#!/bin/sh
# Checks the programs in tests/c on this machine: no warnings, no mistakes that
# Clang's sanitizers find, and the same output from every build.
set -eu
[ "${VB_HEAVY-}" ] || exec "$(dirname "$0")/heavy.sh" "$0" "$@"
cd "$(dirname "$0")/../tests/c"
# The sanitizers reserve terabytes of memory that they never use, so a limit for
# each process would refuse them. The one for all of them together still holds.
ulimit -S -d unlimited
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT

check() {
    program=$1
    # build NAME FLAG...
    build() {
        name=$out/$program.$1
        shift
        timeout 120 clang -std=gnu17 -DVB_HOST -Wall -Wextra -Werror "$@" \
            runtime.c "$program.c" -lm -o "$name" && timeout 60 "$name" >"$name.out"
    }
    build plain -O0 && build fast -O2 -funsigned-char &&
        build memory -O1 -fsanitize=memory &&
        build address -O1 -fsanitize=address,undefined \
            -fno-sanitize-recover=all &&
        [ -s "$out/$program.plain.out" ] || return 1
    for other in fast memory address; do
        cmp "$out/$program.plain.out" "$out/$program.$other.out" || return 1
    done
}
if [ $# = 1 ]; then
    check "$1" || { echo "FAIL: $1" >&2; exit 1; }
    exit
fi
ls *.c | sed '/^runtime\.c$/d; s/\.c$//' | xargs -P "$(nproc)" -n 1 "../../scripts/$(basename "$0")"
echo "ok"
