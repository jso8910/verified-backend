#!/usr/bin/env bash
# Checks that a compiler for trials gives byte for byte the same assembly as the final
# compiler with the same rules: for Embench and tests/c, and for sets of rules that
# differ from the hand-written ones. crates/cli/examples/trial-variants.rs explains them.
#
#   scripts/compare-trial.sh OUT [ISA...]      by default all public ISAs
#
# One LLVM build is for trials, and one gets each set of rules in turn, so this takes
# about an hour. Afterwards, OUT/result has a line for each comparison.
#
# VB_BUILD  the beginning of the names of both builds, by default that of this directory
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $# -gt 0 && $1 != -* ]] || { sed -n '6p' "$0" >&2; exit 2; }
[[ ${VB_HEAVY-} ]] || exec scripts/heavy.sh scripts/compare-trial.sh "$@"
ulimit -c 0
mkdir -p "$1"
out=$(realpath "$1")
shift
cargo build --quiet --package cli --bin vb --example trial-variants
target=${CARGO_TARGET_DIR:-target}/debug
[[ $# -gt 0 ]] || read -ra known < <("$target/vb" list | tr '\n' ' ')
isas=("$@" "${known[@]}")
name=${VB_BUILD:-$(basename "$PWD")}
root=${VB_ROOT:-$HOME/Research/compiler/llvm-verified-backend}
embench=${VB_EMBENCH:-$HOME/Research/compiler/embench/embench-iot}
export embench out
rm -rf "$out"/{asm,libraries,final,trial,result}
mapfile -t files < <(find "$embench/src" "$embench/support" tests/c tests/embench -name '*.c' | sort)
[[ ${#files[@]} -gt 50 ]] || { echo "Embench is missing: $embench" >&2; exit 1; }

# TOOL TO FILE OPTION...: the assembly, or what is wrong with the program, in TO.
compile() {
    local tool=$1 to=$2 file=$3 code=0
    shift 3
    local input=(-std=gnu17 -ffreestanding -fno-crash-diagnostics -w -Itests/libc/include
        "-I$embench/support" -DWARMUP_HEAT=1 -DGLOBAL_SCALE_FACTOR=1 -S)
    [[ $tool == */clang ]] || input=()
    timeout 120 prlimit --core=0 --data=4294967296 "$tool" "${input[@]}" "$@" \
        -o "$to" "$file" 2>"$to.err" || code=$?
    # A time limit says nothing about the code.
    if [[ $code == 124 ]]; then
        echo "$to" >>"$out/timeouts"
    fi
    if [[ $code != 0 ]]; then
        { echo "exit code $code" && grep -o 'error: .*' "$to.err" | grep -v 'command failed'; } >"$to" || true
    fi
    rm "$to.err"
}
export -f compile

# BUILD SET SIDE [LIBRARIES]: compiles all programs for all ISAs.
assembly() {
    local bin=$root/build/$1/bin set=$2 side=$3 directory id triple to level levels rules
    for directory in "$out/${1#"$name-"}"/*/; do
        id=$(basename "$directory")
        triple=$(sed -n 's/^.*TestFile("\(.*\)-test-rules".*/\1/p' "$directory/Rules.cpp")
        rules=()
        [[ $# -lt 4 ]] || rules=("-$triple-rules=$4/$id.so")
        levels=("-O0" "-O2" "-Os" "-O2 -mllvm -$triple-test-reach=256" "-O2 -mllvm -$triple-test-seed=1")
        for level in "${!levels[@]}"; do
            to=$out/asm/$set/$side/$id/$level
            mkdir -p "$to"
            # shellcheck disable=SC2086 # several options
            printf '%s\0' "${files[@]}" | xargs -0 -P6 -I{} bash -c \
                'file=$1 to=$2 tool=$3; shift 3; compile "$tool" "$to/$(tr / _ <<<"$file").s" "$file" "$@"' \
                _ {} "$to" "$bin/clang" "--target=$triple" ${levels[level]} ${rules[@]+-mllvm "${rules[@]}"}
        done
        # As in a trial: saved bitcode, which one compiler wrote for all.
        to=$out/asm/$set/$side/$id/llc
        mkdir -p "$to" "$out/bitcode/$id"
        if [[ $set/$side == few/final ]]; then
            printf '%s\0' "${files[@]}" | xargs -0 -P6 -I{} bash -c \
                'compile "$2" "$1/$(tr / _ <<<"$3").bc" "$3" "${@:4}"' \
                _ "$out/bitcode/$id" "$bin/clang" {} "--target=$triple" -O2 -emit-llvm
        fi
        find "$out/bitcode/$id" -name '*.bc' -print0 | xargs -0 -P6 -I{} bash -c \
            'compile "$2" "$1/$(basename "$3").s" "$3" "${@:4}"' \
            _ "$to" "$bin/llc" {} -O2 "${rules[@]}"
    done
}

# SET SIDE SIDE
compare() {
    local id total different
    for directory in "$out/asm/$1/$2"/*/; do
        id=$(basename "$directory")
        total=$(find "$directory" -type f | wc -l)
        different=$( (diff -rq "$directory" "$out/asm/$1/$3/$id" || true) | wc -l)
        echo "$1 $id, $2 and $3: $different of $total different," \
            "$(grep -rlx 'exit code [0-9]*' "$directory" | wc -l) do not compile" >>"$out/result"
    done
}

# ID: the triple of a target for trials.
triple_of() { sed -n 's/^.*TestFile("\(.*\)-test-rules".*/\1/p' "$out/trial/$1/Rules.cpp"; }

# ID [LIBRARY]: compiles a small program with Clang for trials.
small() {
    local triple bin=$root/build/$name-trial/bin
    triple=$(triple_of "$1")
    echo 'int f(int a, int b) { return a < b ? a + 1 : b; }' >"$out/small.c"
    "$bin/clang" "--target=$triple" -O2 -S -o /dev/null "$out/small.c" \
        ${2+-mllvm "-$triple-rules=$2"} 2>&1
}

# ID LIBRARY: Clang must load it by its whole path, and by its name alone. A target
# that uses files in a way that Clang forbids would stop here.
loaded() {
    small "$1" "$2"
    (cd "$(dirname "$2")" && small "$1" "$(basename "$2")")
}

# TEXT ISA [LIBRARY]: the compiler for trials must stop with this text.
refused() {
    local text id=$2
    if text=$(small "${@:2}"); then
        echo "$id: compiles with ${3-no library}" >&2
        exit 1
    fi
    grep -qF -e "$1" <<<"$text" || { printf '%s: expected "%s", got: %s\n' "$id" "$1" "$text" >&2; exit 1; }
}

variants() { "$target/examples/trial-variants" "$@" "${isas[@]}"; }
build() { scripts/build-llvm.sh --targets "$out/$1" "$name-$1" clang llc; }

variants trial few "$out/trial"
build trial
mapfile -t ids < <(cd "$out/trial" && printf '%s\n' *)
for set in few turned required known; do
    variants library "$set" "$out/trial" "$root/build/$name-trial" "$out/libraries/$set"
    for id in "${ids[@]}"; do loaded "$id" "$out/libraries/$set/$id.so"; done
    assembly "$name-trial" "$set" trial "$out/libraries/$set"
done
for index in "${!ids[@]}"; do
    id=${ids[index]}
    refused "has no rules of its own" "$id"
    refused "cannot load the rules" "$id" "$out/none.so"
    refused "cannot load the rules" "$id" "$out/small.c"
    refused "is no library from" "$id" "$(find "$root/build/$name-trial/lib/" -name 'libLLVMSupport.so.*' | head -1)"
    # Only with one ISA, there is no other.
    other=${ids[(index + 1) % ${#ids[@]}]}
    [[ $other == "$id" ]] || refused "is for another ISA, version or build" "$id" "$out/libraries/few/$other.so"
done
# A set with a new pseudo-instruction, before and after LLVM is built again.
variants again all "$out/trial" "$root/build/$name-trial" "$out/libraries/none" | tee "$out/again"
[[ -s $out/again ]]
variants trial all "$out/trial"
build trial
# Only the targets with a new pseudo-instruction have changed.
while IFS=: read -r isa _; do
    for id in "${ids[@]}"; do
        [[ ${id,,} != "vb$isa" ]] || refused "is for another ISA, version or build" "$id" "$out/libraries/few/$id.so"
    done
done <"$out/again"
for set in all few; do
    variants library "$set" "$out/trial" "$root/build/$name-trial" "$out/libraries/later-$set"
    assembly "$name-trial" "$set" later "$out/libraries/later-$set"
done
for set in few turned required known all; do
    variants final "$set" "$out/final"
    build final
    assembly "$name-final" "$set" final
done
for set in few turned required known; do compare "$set" final trial; done
for set in all few; do compare "$set" final later; done
# Without a difference between the sets, the comparison would show nothing.
for set in turned required known all; do
    count=$( (diff -rq "$out/asm/few/final" "$out/asm/$set/final" || true) | wc -l)
    echo "few and $set, both final: $count files differ" >>"$out/result"
done
cat "$out/result"
if [[ -e $out/timeouts ]]; then
    echo "$(wc -l <"$out/timeouts") files took too long, see $out/timeouts" >&2
    exit 1
fi
if grep -E '(trial|later): [1-9][0-9]* of' "$out/result"; then
    exit 1
fi
if grep -E '(trial|later): 0 of 0 ' "$out/result"; then
    exit 1
fi
echo "trial and final compilers give the same assembly"
