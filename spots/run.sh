#!/usr/bin/env bash
# Measurement: where our code for RV32IM costs more cycles than Clang's. Runs on the server.
set -uo pipefail
cd "$(dirname "$0")/.."
export VB_SPOTS=$PWD/target/spots VB_INSTALLED=$PWD/target/installed
mkdir -p "$VB_SPOTS" "$VB_INSTALLED"
for t in clang ld.lld; do ln -sfn "$(realpath "$(command -v $t)")" "$VB_INSTALLED/$t"; done
# Programs that fail on purpose have no place here; what fails is named in the log.
cargo run -q -p cli --bin vb -- compare-compilers rv32im ours=spots/rules 2>&1 | grep -v "UNPROVED\|never used"
code=${PIPESTATUS[0]}
echo "COMPARE exit $code"
ls "$VB_SPOTS" | wc -l
echo "=====BASE64"
tar -C "$VB_SPOTS" -cJf - . | base64 -w 200
echo "=====END"
exit "$code"
