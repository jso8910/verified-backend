#!/usr/bin/env bash
# Runs one end-to-end stage for an ISA.
#
#   scripts/e2e.sh ISA model            compare the printed model with the expected one
#   scripts/e2e.sh ISA model --update   replace the expected model, after reading the diff
set -euo pipefail
cd "$(dirname "$0")/.."

usage() {
    sed -n '4,5s/^# *//p' "$0" >&2
    exit 2
}

[[ $# -eq 2 || ($# -eq 3 && $3 == --update) ]] || usage
isa=$1 stage=$2 update=${3-}

case $stage in
model)
    expected=crates/cli/expected/$isa.model
    actual=$(mktemp)
    trap 'rm -f "$actual"' EXIT
    # Also rejects an unknown ISA.
    cargo run --quiet --package cli -- model "$isa" >"$actual"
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
*)
    echo "unknown stage $stage, expected: model" >&2
    exit 2
    ;;
esac
