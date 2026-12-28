#!/bin/sh
# Builds LLVM, Clang and LLD.
#
# Usage: scripts/build-llvm.sh NAME [NINJA TARGET...]
#
# Output goes to $VB_ROOT/build/NAME. Use one name per git worktree, so that
# concurrent work never shares a build. All builds share one LLVM source and
# the compiler cache, and a lock lets only one of them run at a time.
#
# VB_ROOT  where LLVM and its builds live
# VB_JOBS  parallel compile jobs
set -eu
: "${VB_ROOT:=$HOME/Research/compiler/llvm-verified-backend}"
: "${VB_JOBS:=6}"
name=${1:?usage: build-llvm.sh NAME [TARGET...]}
shift
revision=6532c21545b74e8dbc62183785d397da73e2442e
build=$VB_ROOT/build/$name

if [ "$(git -C "$VB_ROOT" rev-parse HEAD)" != "$revision" ]; then
    echo "$VB_ROOT is not at LLVM revision $revision" >&2
    exit 1
fi

# Equal relative paths let every build directory share cached objects. The
# cache is separate so that it cannot evict the user's own.
export CCACHE_DIR="$VB_ROOT/build/ccache" CCACHE_MAXSIZE=15G
export CCACHE_BASEDIR="$VB_ROOT" CCACHE_NOHASHDIR=1

mkdir -p "$build"
exec 9>"$VB_ROOT/build/lock"
flock 9
if [ ! -f "$build/build.ninja" ]; then
    # Shared libraries keep links small enough for a machine in use.
    nice -n 19 cmake -G Ninja -S "$VB_ROOT/llvm" -B "$build" \
        -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_C_COMPILER=clang -DCMAKE_CXX_COMPILER=clang++ \
        -DLLVM_ENABLE_ASSERTIONS=ON -DLLVM_ENABLE_PROJECTS="clang;lld" \
        -DLLVM_TARGETS_TO_BUILD="" \
        -DCMAKE_C_COMPILER_LAUNCHER=ccache -DCMAKE_CXX_COMPILER_LAUNCHER=ccache \
        -DBUILD_SHARED_LIBS=ON -DLLVM_USE_LINKER=lld \
        -DLLVM_PARALLEL_LINK_JOBS=1 \
        -DLLVM_INCLUDE_TESTS=OFF -DLLVM_INCLUDE_EXAMPLES=OFF \
        -DLLVM_INCLUDE_BENCHMARKS=OFF -DCLANG_ENABLE_STATIC_ANALYZER=OFF \
        -DLLVM_ENABLE_ZSTD=OFF -DLLVM_ENABLE_LIBXML2=OFF
fi
nice -n 19 ninja -C "$build" -j "$VB_JOBS" "$@"
