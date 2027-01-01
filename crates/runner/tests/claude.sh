#!/bin/sh
# Pretends to be Claude Code. What it does is in a file that a test wrote: AGENT.N.sh for
# the process with the number N of this agent, or else default.sh.
if [ "$1" = --version ]; then
    echo "1.2.3 (Claude Code)"
    exit
fi
if [ "$1" = -p ] && [ "$2" = /usage ]; then
    [ "$#" -eq 2 ] || exit 99
    usage=$(dirname "$0")/usage.sh
    if [ -e "$usage" ]; then
        . "$usage"
    else
        echo 'You are currently using your subscription to power your Claude Code usage'
        echo
        echo 'Current session: 3% used · 23m of 5h · resets Dec 30, 2pm (America/Chicago)'
        echo 'Current week (all models): 56% used · day 7 of 7 · resets Dec 31, 9am (America/Chicago)'
        echo 'Current week (Fable): 0% used · resets Dec 31, 9am (America/Chicago)'
        echo
        echo "What's contributing to your usage?"
        echo 'Approximate · sessions on this machine only · shares overlap'
        echo
        echo 'Last 24h · 1200 requests · 12 sessions'
        echo '  80%  Start fresh when you switch tasks · run /clear'
        echo '  Top subagents: general-purpose 70%'
    fi
    exit
fi
for argument; do
    case $previous in
    --mcp-config) configuration=$argument ;;
    esac
    previous=$argument
done
agent=$(basename "$configuration" .json)
steps=$(dirname "$configuration")/../../steps
number=0
while [ -e "$steps/$agent.$number" ]; do
    number=$((number + 1))
done
seen=$steps/$agent.$number
mkdir "$seen" || exit 99
printf '%s\n' "$@" >"$seen/arguments"
stat -c %a "$configuration" >"$seen/mode"
ls -A >"$seen/files"
echo $$ >"$seen/id"

# What it prints when it is interrupted. The trap is here because a shell without one can
# miss a signal that comes while it waits for another program.
last=
# A shell writes each line on its own, and the runner could kill it in between. `cat` writes what
# it reads at once, and a here-document gives it all lines together. A pipe would not.
say_last() {
    cat <<END
$last
END
}
trap '[ -z "$last" ] || say_last; exit 130' INT

# Waits without an end.
hang() {
    while :; do sleep 0.1; done
}

# Waits until all of these files or folders in $steps exist.
wait_for() {
    for file; do
        while [ ! -e "$steps/$file" ]; do sleep 0.05; done
    done
}

# Calls a tool of the server: its name and its arguments as JSON.
call() {
    LD_LIBRARY_PATH=$(cat "$steps/libraries") \
        VB_TEST_CONFIGURATION=$configuration VB_TEST_TOOL=$1 VB_TEST_ARGUMENTS=$2 \
        "$(cat "$steps/tests")" --exact "$(cat "$steps/tool")" --ignored --nocapture \
        >"$seen/$1" 2>&1 || {
        cat "$seen/$1" >&2
        exit 98
    }
}

if [ -e "$seen.sh" ]; then
    . "$seen.sh"
else
    . "$steps/default.sh"
fi
