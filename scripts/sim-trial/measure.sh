#!/usr/bin/env bash
# Trial only. Host instructions for each simulated one, without the start.
#   measure.sh TRIAL_BINARY ISA PROGRAM MODE...
b=$1 isa=$2 p=$3; shift 3
dir=$(dirname "$0")/../../target
declare -A folder=([rv32im]=Rv32im [arm7tdmi]=Arm7tdmi [or1k]=Or1k [toyshort]=Toyshort)
elf=$dir/elf/${folder[$isa]}/$p.elf
count() { "$dir/icount" "$b" "$isa" "$elf" "$@" 2>&1 >/tmp/claude-1000/s/272581011771/scratchpad/out.$$ | sed -n 's/icount \([0-9]*\).*/\1/p'; }
for mode in "$@"; do
  case $mode in
    # An error costs much, so its start is not measured directly: the state, and one
    # more check of the machine.
    main*|reference*) start=$(($(count address-isa 1) + $(count load) - $(count nothing))) ;;
    *) start=$(count "$mode" 1) ;;
  esac
  all=$(count "$mode" ${STEPS-}); line=$(cat /tmp/claude-1000/s/272581011771/scratchpad/out.$$)
  steps=$(sed -n 's/.* steps \([0-9]*\) .*/\1/p' <<<"$line"); steps=${steps:-${STEPS-1}}
  awk -v i="$isa" -v p="$p" -v m="$mode" -v s="$start" -v a="$all" -v n="$steps" -v r="$(sed 's/.* in \([0-9.]* s\).*/\1/;s/ *Some.*//' <<<"$line" | head -1 | cut -c1-20)" 'BEGIN{printf "%-9s %-14s %-28s start %6.1f M, %8.1f per step (%.2f M steps, %s)\n", i,p,m,s/1e6,(a-s)/n,n/1e6,r}'
done
