#!/usr/bin/env bash
# The long series of the trial. Lines that begin with RESULT have an ISA and one result.
#
#   series.sh PART...    each is cheaper, or an ISA, or an ISA with -multiply
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build --release -p stoke-trial
trial=target/release/stoke-trial
mkdir -p target/stoke
for part in "$@"; do
    echo "part $part begins at $(date +%T)"
    if [[ $part == cheaper ]]; then
        for isa in toymin lanai rv32im or1k toymixed; do
            python3 crates/stoke-trial/cheaper.py "$isa" >"target/stoke/$isa.rules"
            "$trial" "$isa" --cheaper "target/stoke/$isa.rules" --seconds 120 --slots 3,4,5,6,8 |
                sed "s/^/RESULT cheaper-$isa /"
        done
        continue
    fi
    entries=()
    while read -r entry; do
        entries+=(--entry "$entry")
    done <"crates/stoke-trial/entries/$part.txt"
    "$trial" "${part%-multiply}" "${entries[@]}" --seconds 300 --after 60 --slots 2,3,4,5,6,8,10 |
        sed "s/^/RESULT $part /"
done
