#!/usr/bin/env bash
# Runs a command that needs much memory or time, and protects the computer.
#
#   scripts/heavy.sh COMMAND [ARGUMENT...]
#
# - Only VB_SLOTS such commands run at once, for all worktrees together. The
#   others wait, and get their turn in the order in which they came.
# - The command and everything that it starts get VB_MEMORY together. If they
#   need more, Linux ends one of them, and nothing outside.
# - Each process alone gets at most 4 GB of data.
#
# With VB_FIRST=1, for a command that a merge waits for: it goes before all others
# that wait for a normal place. It does not stop one that already runs. It takes a
# normal place also with VB_SMALL=1, which has no effect then.
#
# With VB_BACKGROUND=1, for a run of many hours: it does not wait for the others
# and takes none of their places. It gets at most 4 processors, only what others
# leave of them, and less memory. Only one such command runs at once.
#
# With VB_SMALL=1, for a command that builds no part of LLVM and needs little
# memory, such as `cargo test`: it has a place of its own beside the others, and
# also takes one of theirs if nobody waits for it. It starts only if VB_FREE stays
# available even when it uses all of its memory. If it needs more, it fails and
# says so. Then run it again without VB_SMALL.
#
# Prints the time when it begins to wait and when the command starts.
#
# A command that is already inside such a command starts at once. The long
# stages of e2e.sh and build-llvm.sh use this script themselves.
#
# VB_SLOTS   how many run at once. It must be the same everywhere. Default: 2
# VB_MEMORY  the memory for one of them. Default: 8G, in the background 6G,
#            with VB_SMALL 4G
# VB_FREE    the memory in MiB that a command with VB_SMALL leaves. Default: 4096
# VB_ROOT    where the files are that count them, as in build-llvm.sh
set -euo pipefail
if [[ -n ${VB_BACKGROUND-} ]]; then
    VB_SLOTS=1 queue=background-queue place=background priority=19
    share=(-p CPUQuota=400% -p CPUWeight=idle)
    : "${VB_MEMORY:=6G}"
elif [[ -n ${VB_SMALL-} && -z ${VB_FIRST-} ]]; then
    VB_SLOTS=1 queue=small-queue place=small priority=10 share=()
    : "${VB_MEMORY:=4G}" "${VB_FREE:=4096}"
    export VB_SMALL
else
    unset VB_SMALL
    # Four times as much of the processors as everything that runs beside it.
    queue=queue place=slot priority=10 share=(-p CPUWeight=400)
    [[ -z ${VB_FIRST-} ]] || queue=first-queue
    : "${VB_SLOTS:=2}" "${VB_MEMORY:=8G}"
fi
: "${VB_ROOT:=$HOME/Research/compiler/llvm-verified-backend}"

case ${1-} in
-h | --help)
    # The comment at the top.
    sed -n '2,/^[^#]/s/^# \{0,1\}//p' "$0"
    exit
    ;;
'' | -*)
    sed -n '4s/^# *//p' "$0" >&2
    exit 2
    ;;
esac
[[ -z ${VB_HEAVY-} ]] || exec "$@"
export VB_HEAVY=1
SECONDS=0
echo "heavy.sh: $(date '+%F %T') waits for a place" >&2

# A lock ends with the last process that has the file open, also if it is killed.
# So nothing has to be cleaned up. Only the first in the queue looks for a free
# slot, and Linux gives the queue to those who wait for it in their order.
mkdir -p "$VB_ROOT/build"
exec 7>"$VB_ROOT/build/$queue"
flock 7
while true; do
    # Whoever goes first keeps this lock while waiting, so the others take no slot.
    if [[ $queue == queue ]]; then
        exec 9>"$VB_ROOT/build/first-queue"
        flock --nonblock 9 || {
            sleep 0.5
            continue
        }
    fi
    for ((slot = 1; slot <= VB_SLOTS; slot++)); do
        exec 8>"$VB_ROOT/build/$place-$slot"
        if flock --nonblock 8; then
            break 2
        fi
    done
    if [[ $place == small ]]; then
        # Nobody waits for a normal place if both of these are free.
        exec 6>"$VB_ROOT/build/queue" 9>"$VB_ROOT/build/first-queue"
        if flock --nonblock 6 && flock --nonblock 9; then
            for slot in 1 2; do
                exec 8>"$VB_ROOT/build/slot-$slot"
                if flock --nonblock 8; then
                    break 2
                fi
            done
        fi
        exec 6>&-
    fi
    exec 9>&-
    sleep 0.5
done
if [[ $place == small ]]; then
    available() { awk '/^MemAvailable/ {print int($2 / 1024)}' /proc/meminfo; }
    limit=$(($(numfmt --from=iec "$VB_MEMORY") / 1024 / 1024))
    (($(available) >= limit + VB_FREE)) || echo "waiting for free memory" >&2
    until (($(available) >= limit + VB_FREE)); do sleep 5; done
fi
exec 6>&- 7>&- 9>&-
echo "heavy.sh: $(date '+%F %T') starts after $SECONDS s" >&2

# With 1 byte, Linux does not even start a program that collects core dumps. With 0 it does,
# and that program logs the command line. If the limit is 0 already, it cannot become 1.
prlimit --pid "$$" --core=1 2>/dev/null || ulimit -c 0
# Only the soft limit, so that a script can lift it where that makes no sense.
ulimit -S -d $((4 * 1024 * 1024))
group=(systemd-run --user --scope --quiet --expand-environment=no
    -p "MemoryMax=$VB_MEMORY" -p MemorySwapMax=1G -p OOMPolicy=continue "${share[@]}")
if ! "${group[@]}" true 2>/dev/null; then
    echo "no systemd: only each process has a memory limit, not all together" >&2
    group=()
fi
if [[ $place == small && ${#group[@]} -gt 0 ]]; then
    # Linux may end only one process, and the command could go on without it.
    # shellcheck disable=SC2016 # the inner shell expands this
    group+=(bash -c '
        "$@" && code=0 || code=$?
        events=/sys/fs/cgroup$(sed -n "s/^0:://p" /proc/self/cgroup)/memory.events
        if ! grep -qx "oom_kill 0" "$events"; then
            echo "heavy.sh: this needs more than $VB_MEMORY. Run it without VB_SMALL." >&2
            code=137
        fi
        exit "$code"' heavy.sh)
    export VB_MEMORY
fi
exec nice -n "$priority" "${group[@]}" "$@"
