#!/bin/bash
# Downloads the revision of Embench that the tests use, if it is not there.
#
# VB_EMBENCH  where it goes
set -euo pipefail
: "${VB_EMBENCH:=$HOME/Research/compiler/embench/embench-iot}"
revision=09c2ed8c3b7008c95d08b038de4a3f6dc103ed70
if [ "$(git -C "$VB_EMBENCH" rev-parse HEAD 2>/dev/null)" = "$revision" ]; then
    exit
fi
if [ ! -e "$VB_EMBENCH" ]; then
    git init -q "$VB_EMBENCH"
    git -C "$VB_EMBENCH" remote add origin https://github.com/embench/embench-iot.git
fi
git -C "$VB_EMBENCH" fetch -q --depth 1 origin "$revision"
git -C "$VB_EMBENCH" checkout -q "$revision"
