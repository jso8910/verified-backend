#!/usr/bin/env bash
# Makes the files with the proofs of all hand-written rules, and checks them.
#
#   scripts/prove-all.sh             prove only what has no valid proof
#   scripts/prove-all.sh --again     repeat all proofs
#
# Run it on the joined state directly before a merge, on a computer without much other
# work: a proof that runs out of time is stored as `unknown`. Then run it again, and it
# tries only those rules. It waits for its turn, see heavy.sh. With VB_SMALL=1, it takes
# the place for commands that need little memory.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $# -eq 0 || ($# -eq 1 && $1 == --again) ]] || {
    sed -n '4,5s/^# *//p' "$0" >&2
    exit 2
}
[[ ${VB_HEAVY-} ]] || exec scripts/heavy.sh scripts/prove-all.sh "$@"

cargo build --quiet --package cli
vb=$(realpath "${CARGO_TARGET_DIR:-target}/debug/vb")
logs=target/prove
rm -rf "$logs" && mkdir -p "$logs"
shopt -s nullglob
files=(tests/hand-written-rules/*.rules tests/unproved-rules/*.rules)

prove() {
    local isa
    isa=$(basename "$1" .rules)
    # It also fails for a rule that nobody can prove yet. The tests below know which.
    "$vb" prove "$isa" "$@" >"$logs/$isa.log" 2>&1 || true
    echo "$isa: $(grep -E '[0-9]+ proved, ' "$logs/$isa.log" || tail -n 3 "$logs/$isa.log")"
}
export -f prove
export vb logs
printf '%s\n' "${files[@]}" | xargs -P 3 -I {} bash -c 'prove "$@"' _ {} --seconds 60 "$@"

# The files keep only the last answer, so this must not be overlooked (Q214).
if grep -H 'this contradicts the stored answer' "$logs"/*.log; then
    echo "The prover has a mistake, or somebody has changed a file by hand." >&2
    exit 1
fi
cargo test --quiet --package cli --test proofs -- --include-ignored
