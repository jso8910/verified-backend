#!/bin/sh
# In place of Clang and the linker, for the tests of measurements.
# As Clang, it copies the file that the folder in `-rules=` has for this level and C file,
# whose path is relative.
# As the linker, it copies the program's object file. With `--from-library`, it copies the
# first one of the library instead, as if the program were a single call to that function.
# The same object file twice is an error.
set -eu
to= rules= level= library= last= omits=
while [ $# -gt 0 ]; do
    case $1 in
    -o) to=$2; shift ;;
    -T | -z) shift ;;
    -rules=*) rules=${1#*=} ;;
    -O*) level=$1 ;;
    -fomit-frame-pointer) omits=yes ;;
    -fail) echo "error: as wanted" >&2; exit 1 ;;
    -killed) kill -KILL $$ ;;
    --from-library) library=yes ;;
    --start-lib)
        if [ "$library" ]; then last=$2; fi
        break
        ;;
    "$last") echo "error: $1 is there twice" >&2; exit 1 ;;
    *) last=$1 ;;
    esac
    shift
done
case $(basename "$0") in
clang)
    if [ -z "$omits" ]; then echo "error: -fomit-frame-pointer is missing" >&2; exit 1; fi
    cp "$rules/$level/${last%.c}" "$to"
    ;;
ld.lld) cp "$last" "$to" ;;
esac
