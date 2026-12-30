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
mkdir -p "$logs"
# What this run says. The logs also keep all earlier runs: if an answer contradicts a
# stored one, the example of a wrong rule is only in the log of the run that found it.
now=$(mktemp -d "$logs/now.XXXXXX")
trap 'rm -rf "$now"' EXIT
shopt -s nullglob
files=(tests/hand-written-rules/*.rules tests/unproved-rules/*.rules)

prove() {
    local isa
    isa=$(basename "$1" .rules)
    # It also fails for a rule that nobody can prove yet. The tests below know which.
    # `vb prove` prints the summary only after it has stored everything. Without it, the old
    # file is still there, and could pass the tests although nothing was repeated.
    "$vb" prove "$isa" "$@" >"$now/$isa.log" 2>&1 ||
        grep -qE "$summary" "$now/$isa.log" || touch "$now/$isa.stopped"
    {
        echo "== $(date '+%F %T')"
        cat "$now/$isa.log"
    } >>"$logs/$isa.log"
    echo "$isa: $(grep -E "$summary" "$now/$isa.log" || tail -n 3 "$now/$isa.log")"
}
export -f prove
summary='(^|: )[0-9]+ proved, [0-9]+ wrong, .* with a limit of '
export vb logs now summary
printf '%s\n' "${files[@]}" | xargs -P 3 -I {} bash -c 'prove "$@"' _ {} --seconds 60 "$@"

failed=0
# The second one is all that there is if the run stopped before its end.
if grep -hE 'two answers contradict each other|this contradicts the stored answer' "$now"/*.log; then
    echo "Both answers are in $logs." >&2
    failed=1
fi
for stopped in "$now"/*.stopped; do
    echo "$(basename "$stopped" .stopped): \`vb prove\` stopped before it had stored all answers." >&2
    failed=1
done
((failed == 0)) || exit 1
cargo test --quiet --package cli --test proofs -- --include-ignored
