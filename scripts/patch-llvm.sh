#!/bin/sh
# Applies llvm/fixed.patch to the shared LLVM source, unless it is applied.
#
# Usage: scripts/patch-llvm.sh          apply
#        scripts/patch-llvm.sh --save   write the source's changes to the patch
#
# Fails if the source has other changes, such as an older version of the patch.
# scripts/build-llvm.sh runs this while it holds the build lock.
#
# VB_ROOT  where LLVM lives
set -eu
: "${VB_ROOT:=$HOME/Research/compiler/llvm-verified-backend}"
revision=6532c21545b74e8dbc62183785d397da73e2442e
patch=$(dirname "$(realpath "$0")")/../llvm/fixed.patch
# The only directories that the build uses and the patch may change.
parts="llvm clang lld cmake"

if [ "$(git -C "$VB_ROOT" rev-parse HEAD)" != "$revision" ]; then
    echo "$VB_ROOT is not at LLVM revision $revision" >&2
    exit 1
fi

# Work on a copy of the index, so the source's own index never changes. The
# copy keeps file times, which saves reading every file again.
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cp "$(git -C "$VB_ROOT" rev-parse --path-format=absolute --git-path index)" \
    "$scratch/index"
scratch_git() { GIT_INDEX_FILE="$scratch/index" git -C "$VB_ROOT" "$@"; }
scratch_git read-tree --reset HEAD

# Lists files that differ from the scratch index.
changes() {
    scratch_git update-index -q --refresh >/dev/null || true
    scratch_git diff-files --name-only
    # shellcheck disable=SC2086 # one argument for each directory
    scratch_git ls-files --others --exclude-standard -- $parts
}

case ${1-} in
--save)
    # shellcheck disable=SC2086
    scratch_git add -- $parts
    scratch_git -c core.abbrev=12 diff-index --cached --patch HEAD \
        >"$scratch/patch"
    mv "$scratch/patch" "$patch"
    exit
    ;;
'') ;;
*)
    echo "unknown option $1" >&2
    exit 1
    ;;
esac

if [ -z "$(changes)" ]; then
    git -C "$VB_ROOT" apply "$(realpath "$patch")"
    exit
fi
scratch_git apply --cached "$(realpath "$patch")"
different=$(changes)
if [ -n "$different" ]; then
    cat >&2 <<END
The LLVM source in $VB_ROOT has changes that are not in llvm/fixed.patch, or an
older version of the patch. These files differ from the patched source:

$different

Either keep the changes with scripts/patch-llvm.sh --save, or discard them:

  git -C $VB_ROOT reset -q
  git -C $VB_ROOT checkout HEAD -- $parts
  git -C $VB_ROOT clean -df -- $parts
END
    exit 1
fi
