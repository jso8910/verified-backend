#!/bin/sh
# Downloads the revision of LLVM in llvm/revision, if it is not there.
#
# LLVM is a clone of its own, about 3 GB, and never part of this repository.
# Fails if VB_ROOT has another revision, because that could be somebody's work.
# scripts/patch-llvm.sh runs this.
#
# VB_ROOT  where LLVM goes
set -eu
: "${VB_ROOT:=$HOME/Research/compiler/llvm-verified-backend}"
revision=$(cat "$(dirname "$(realpath "$0")")/../llvm/revision")

# VB_ROOT can exist without a clone, because builds go there too. Git would then
# look for a repository in the directories above.
if [ ! -e "$VB_ROOT/.git" ]; then
    git init -q "$VB_ROOT"
    git -C "$VB_ROOT" remote add origin https://github.com/llvm/llvm-project
fi
# There is no HEAD if an earlier download stopped halfway.
if found=$(git -C "$VB_ROOT" rev-parse -q --verify HEAD); then
    [ "$found" = "$revision" ] && exit
    echo "$VB_ROOT is at $found, not at LLVM revision $revision" >&2
    exit 1
fi
git -C "$VB_ROOT" fetch -q --depth 1 origin "$revision"
git -C "$VB_ROOT" checkout -q "$revision"
