#!/usr/bin/env bash
# Compares the code of two versions of the generated targets.
#
#   scripts/compare-quality.sh BEFORE AFTER
#
# Each argument is a copy of target/tmp from a run of the machine-code tests,
# whose *.quality files list programs with their executed instructions, their size
# in bytes and their cycles. Prints geometric means of AFTER / BEFORE for each
# target, and the programs with the best and the worst ratio of cycles.
set -euo pipefail

[[ $# -eq 2 ]] || {
    sed -n '4s/^# *//p' "$0" >&2
    exit 2
}

printf '%-14s %-8s %8s %8s %12s %8s   %s\n' target programs count cycles instructions size 'best and worst'
for before in "$1"/*/*.quality; do
    name=${before#"$1"/}
    [[ -f $2/$name ]] || continue
    kind=${name##*/}
    for file in "$before" "$2/$name"; do
        # Older commits did not write the cycles.
        awk -F '\t' '!($4 > 0) { exit 1 }' "$file" || {
            echo "$file has no cycles in its fourth column. Run the tests of a commit that writes them." >&2
            exit 1
        }
    done
    awk -F '\t' -v target="${name%%/*}" -v kind="${kind%.quality}" '
        NR == FNR { steps[$1] = $2; size[$1] = $3; cycles[$1] = $4; next }
        $1 in steps {
            ratio = $4 / cycles[$1]
            if (!n || ratio < best) { best = ratio; best_name = $1 }
            if (!n || ratio > worst) { worst = ratio; worst_name = $1 }
            time += log(ratio)
            instructions += log($2 / steps[$1])
            bytes += log($3 / size[$1])
            n++
        }
        END {
            if (n)
                printf "%-14s %-8s %8d %8.3f %12.3f %8.3f   %s %.2f, %s %.2f\n", target, kind, n,
                    exp(time / n), exp(instructions / n), exp(bytes / n), best_name, best, worst_name, worst
        }' "$before" "$2/$name"
done
