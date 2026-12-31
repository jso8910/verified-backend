#!/bin/sh
# In place of Clang and the linker, for the tests of measurements.
# As Clang, it copies the file that the folder in `-rules=` has for this level and C file.
# As the linker, it copies the program's object file. With `--from-library`, it copies the
# first one of the library instead, as if the program were a single call to that function.
set -eu
to= rules= level= library= last=
while [ $# -gt 0 ]; do
    case $1 in
    -o) to=$2; shift ;;
    -T | -z) shift ;;
    -rules=*) rules=${1#*=} ;;
    -O*) level=$1 ;;
    -fail) echo "error: as wanted" >&2; exit 1 ;;
    --from-library) library=yes ;;
    --start-lib)
        if [ "$library" ]; then last=$2; fi
        break
        ;;
    *) last=$1 ;;
    esac
    shift
done
case $(basename "$0") in
clang) cp "$rules/$level/$(basename "$last" .c)" "$to" ;;
ld.lld) cp "$last" "$to" ;;
esac
