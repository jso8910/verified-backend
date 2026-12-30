#!/usr/bin/env bash
# Runs a command, and prints one line if all is well: scripts/quiet.sh LOG COMMAND...
# All output goes to the file LOG. If the command fails, its errors are printed too.
# With scripts/heavy.sh, this script goes first, so that its messages are in LOG.
set -uo pipefail

log=${1:?usage: scripts/quiet.sh LOG COMMAND...}
shift
mkdir -p "$(dirname "$log")"
start=$SECONDS # includes the time in the queue
"$@" >"$log" 2>&1
code=$?

# The counts show if a filter left out all tests.
counts=$(awk '/^test result:/ { passed += $4; failed += $6; ignored += $8; found = 1 }
    END { if (found) printf ", %d passed, %d failed, %d ignored", passed, failed, ignored }' "$log")
state=ok
((code == 0)) || state="FAILED with exit code $code"
echo "$state$counts, $((SECONDS - start)) s: $* (output in $log)"
if ((code != 0)); then
    # Failures of tests, of compilers and of scripts, or else the last lines.
    errors=$(grep -nE -A8 'panicked at|^error|\.\.\. FAILED|MISSED|SURVIVED|LLVM ERROR' "$log")
    head -n 80 <<<"${errors:-$(tail -n 20 "$log")}"
fi
exit "$code"
