#!/usr/bin/env bash
# The short run: all open entries of RV32IM and OpenRISC with one seed and 30 seconds, and
# the control. Its lines are like those of series.sh.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build --release -p stoke-trial
trial=target/release/stoke-trial
# Two instructions can read only three of the four registers, so nothing can be found.
"$trial" toymin --entry '(select (eq $a $b) $c $d)' --slots 2 --seconds 30 --seeds 1 |
    sed "s/^/RESULT control-toymin /"
for isa in rv32im or1k; do
    entries=()
    while read -r entry; do
        entries+=(--entry "$entry")
    done < <(cat "crates/stoke-trial/entries/$isa.txt" "crates/stoke-trial/entries/$isa-multiply.txt")
    "$trial" "$isa" "${entries[@]}" --seconds 30 --after 15 --seeds 1 --threads 4 --slots 2,3,4,5,6,8,10 |
        sed "s/^/RESULT $isa /"
done
