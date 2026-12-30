#!/usr/bin/env bash
# Trial only. Compares both versions after every instruction, for the first STEPS of
# many programs.   compare.sh BINARY ISA VARIANT STEPS FILE...
b=$1 isa=$2 v=$3 steps=$4; shift 4
printf '%s\n' "$@" | xargs -P 3 -I{} sh -c "echo \"\$($b $isa {} compare-$v $steps 2>&1 | grep -v '^note: run' | tr '\n' ' ') {}\"" | awk -v isa="$isa" '
/^same/{n++; steps+=$2; for(i=1;i<=NF;i++){if($i=="translated:")t+=$(i+1); if($i=="slow:")s+=$(i+1)}; next} {bad++; if(bad<4)print substr($0,1,300)}
END{printf "%s: %d programs the same, %d not, %.1f M instructions, %d translated, %.4f%% with the slow version\n",isa,n,bad,steps/1e6,t,100*s/steps}'
