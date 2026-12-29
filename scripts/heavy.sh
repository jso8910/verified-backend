#!/usr/bin/env bash
# Runs a command that needs much memory or time, and protects the computer.
#
#   scripts/heavy.sh COMMAND [ARGUMENT...]
#
# - Only VB_SLOTS such commands run at once, for all worktrees together. The
#   others wait.
# - The command and everything that it starts get VB_MEMORY together. If they
#   need more, Linux ends one of them, and nothing outside.
# - Each process alone gets at most 4 GB of data.
#
# A command that is already inside such a command starts at once. The long
# stages of e2e.sh and build-llvm.sh use this script themselves.
#
# VB_SLOTS   how many run at once. It must be the same everywhere. Default: 2
# VB_MEMORY  the memory for one of them. Default: 8G
# VB_ROOT    where the files are that count them, as in build-llvm.sh
set -euo pipefail
: "${VB_SLOTS:=2}" "${VB_MEMORY:=8G}"
: "${VB_ROOT:=$HOME/Research/compiler/llvm-verified-backend}"

[[ $# -gt 0 ]] || {
    sed -n '4s/^# *//p' "$0" >&2
    exit 2
}
[[ -z ${VB_HEAVY-} ]] || exec "$@"
export VB_HEAVY=1

# The lock ends with the last process that has the file open, also if it is
# killed. So nothing has to be cleaned up.
mkdir -p "$VB_ROOT/build"
waited=
while true; do
    for ((slot = 1; slot <= VB_SLOTS; slot++)); do
        exec 8>"$VB_ROOT/build/slot-$slot"
        if flock --nonblock 8; then
            break 2
        fi
    done
    [[ $waited ]] || echo "waiting, because $VB_SLOTS heavy commands are running" >&2
    waited=1
    sleep 1
done

ulimit -c 0
# Only the soft limit, so that a script can lift it where that makes no sense.
ulimit -S -d $((4 * 1024 * 1024))
group=(systemd-run --user --scope --quiet --expand-environment=no
    -p "MemoryMax=$VB_MEMORY" -p MemorySwapMax=1G -p OOMPolicy=continue)
if ! "${group[@]}" true 2>/dev/null; then
    echo "no systemd: only each process has a memory limit, not all together" >&2
    group=()
fi
exec nice -n 10 "${group[@]}" "$@"
