#!/bin/sh
# Pretends to be Claude Code. What it does is in a file that a test wrote: AGENT.N.sh for
# the process with the number N of this agent, or else default.sh.
if [ "$1" = --version ]; then
    echo "1.2.3 (Claude Code)"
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

# Waits without an end, and prints this when it is interrupted.
hang() {
    last=$1
    trap 'echo "$last"; exit 130' INT
    while :; do sleep 0.1; done
}

# Calls a tool of the server: its name and its arguments as JSON.
call() {
    VB_TEST_CONFIGURATION=$configuration VB_TEST_TOOL=$1 VB_TEST_ARGUMENTS=$2 \
        "$(cat "$steps/tests")" --exact agent_that_calls_a_tool --ignored >"$seen/$1" 2>&1 ||
        exit 98
}

if [ -e "$seen.sh" ]; then
    . "$seen.sh"
else
    . "$steps/default.sh"
fi
