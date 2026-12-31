#!/bin/sh
# Builds LLVM, Clang and LLD, with llvm/fixed.patch applied.
#
# Usage: scripts/build-llvm.sh [--targets DIR] NAME [NINJA TARGET...]
#
# DIR holds the generated targets that llvm/README.md describes. Without it, the
# build has none.
#
# Output goes to $VB_ROOT/build/NAME. Use one name per git worktree, so that
# concurrent work never shares a build. All builds share one LLVM source and
# the compiler cache, and a lock lets only one of them run at a time. heavy.sh
# limits its memory.
#
# VB_ROOT  where LLVM and its builds live
# VB_JOBS  parallel compile jobs
# VB_BUILD_LIMIT  stops the build after this time, such as 2h. Waiting for a place or for
#                 the lock does not count.
set -eu
: "${VB_ROOT:=$HOME/Research/compiler/llvm-verified-backend}"
: "${VB_JOBS:=6}"
export VB_ROOT
[ "${VB_HEAVY-}" ] || exec "$(dirname "$0")/heavy.sh" "$0" "$@"
usage="usage: build-llvm.sh [--targets DIR] NAME [NINJA TARGET...]"
targets=
if [ "${1-}" = --targets ]; then
    targets=$(realpath "${2:?$usage}")
    shift 2
fi
name=${1:?$usage}
shift
build=$VB_ROOT/build/$name

# Equal relative paths let every build directory share cached objects. The
# cache is separate so that it cannot evict the user's own.
export CCACHE_DIR="$VB_ROOT/build/ccache" CCACHE_MAXSIZE=15G
export CCACHE_BASEDIR="$VB_ROOT" CCACHE_NOHASHDIR=1

# Runs CMake, unless the last run had the same arguments.
configure() {
    if [ -f "$build/build.ninja" ] &&
        [ "$(cat "$build/vb-arguments" 2>/dev/null)" = "$*" ]; then
        return
    fi
    rm -f "$build/vb-arguments"
    nice -n 19 cmake "$@"
    echo "$*" >"$build/vb-arguments"
}

mkdir -p "$build"
if [ -z "${VB_BUILD_LOCKED-}" ]; then
    exec 9>"$VB_ROOT/build/lock"
    flock 9
    if [ "${VB_BUILD_LIMIT-}" ]; then
        # The same process again, now with a limit. It keeps the lock.
        export VB_BUILD_LOCKED=1
        exec timeout --kill-after=30 "$VB_BUILD_LIMIT" \
            "$0" ${targets:+--targets "$targets"} "$name" "$@"
    fi
fi
"$(dirname "$0")/patch-llvm.sh"
# Shared libraries keep links small enough for a machine in use, and a changed
# library does not relink its users. Precompiled headers differ between build
# directories, so the compiler cache could not share the objects that use them.
configure -G Ninja -S "$VB_ROOT/llvm" -B "$build" \
    -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_C_COMPILER=clang -DCMAKE_CXX_COMPILER=clang++ \
    -DLLVM_ENABLE_ASSERTIONS=ON "-DLLVM_ENABLE_PROJECTS=clang;lld" \
    -DLLVM_TARGETS_TO_BUILD= "-DLLVM_VB_TARGETS_DIR=$targets" \
    -DCMAKE_C_COMPILER_LAUNCHER=ccache -DCMAKE_CXX_COMPILER_LAUNCHER=ccache \
    -DCMAKE_DISABLE_PRECOMPILE_HEADERS=ON \
    -DBUILD_SHARED_LIBS=ON -DCMAKE_LINK_DEPENDS_NO_SHARED=ON \
    -DLLVM_USE_LINKER=lld -DLLVM_PARALLEL_LINK_JOBS=1 \
    -DLLVM_INCLUDE_TESTS=OFF -DLLVM_INCLUDE_EXAMPLES=OFF \
    -DLLVM_INCLUDE_BENCHMARKS=OFF -DCLANG_ENABLE_STATIC_ANALYZER=OFF \
    "-DBUG_REPORT_URL=$(cat "$(dirname "$0")/../crates/emit/bug-report-url.txt")" \
    -DLLVM_ENABLE_ZSTD=OFF -DLLVM_ENABLE_LIBXML2=OFF
if [ "${VB_SMALL-}" ] && ! ninja -C "$build" -n "$@" | grep -q 'no work to do'; then
    echo "building LLVM needs more memory than VB_SMALL allows: run this without it" >&2
    exit 1
fi
nice -n 19 ninja -C "$build" -j "$VB_JOBS" "$@"
