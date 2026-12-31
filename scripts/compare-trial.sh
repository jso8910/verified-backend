#!/usr/bin/env bash
# Checks that a compiler for trials gives byte for byte the same assembly as the final
# compiler with the same rules: for Embench and tests/c, and for sets of rules that
# differ from the hand-written ones. crates/cli/examples/trial-variants.rs explains them.
#
#   scripts/compare-trial.sh OUT [ISA...]      by default all public ISAs
#
# One LLVM build is for trials, and one gets each set of rules in turn, so this takes
# about an hour. It ends with an error as soon as a program does not compile, with either
# compiler, so two that fail in the same way never count as equal. OUT/result has a line
# for each set and ISA, and the last one is the sum.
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
# The search for the sets is slow without optimization.
cargo build --quiet --release --package cli --bin vb --example trial-variants
target=${CARGO_TARGET_DIR:-target}/release
[[ $# -gt 0 ]] || read -ra known < <("$target/vb" list | tr '\n' ' ')
isas=("$@" "${known[@]}")
name=${VB_BUILD:-$(basename "$PWD")}
root=${VB_ROOT:-$HOME/Research/compiler/llvm-verified-backend}
embench=${VB_EMBENCH:-$HOME/Research/compiler/embench/embench-iot}
export embench out
rm -rf "$out"/{asm,bitcode,names,libraries,final,trial,result,again}
# Embench's board.c and chip.c are no programs: they need a config.h that nobody has here.
mapfile -t files < <(find "$embench/src" "$embench/support" tests/c tests/embench -name '*.c' \
    ! -path "$embench/support/board.c" ! -path "$embench/support/chip.c" | sort)
[[ ${#files[@]} -gt 50 ]] || { echo "Embench is missing: $embench" >&2; exit 1; }

# TOOL TO FILE OPTION...: the assembly or bitcode in TO. The code 255 stops xargs, and so
# this script.
compile() {
    local tool=$1 to=$2 file=$3 code=0
    shift 3
    local input=(-std=gnu17 -ffreestanding -fno-crash-diagnostics -w -Itests/libc/include
        "-I$embench/support" -DWARMUP_HEAT=1 -DGLOBAL_SCALE_FACTOR=1)
    [[ $tool == */clang ]] || input=()
    timeout 120 prlimit --core=0 --data=4294967296 "$tool" "${input[@]}" "$@" \
        -o "$to" "$file" 2>"$to.err" || code=$?
    if [[ $code != 0 || ! -s $to ]]; then
        echo "$tool $* $file: exit code $code" >&2
        head -5 "$to.err" >&2
        return 255
    fi
    rm "$to.err"
}
export -f compile

# BUILD SET SIDE [LIBRARIES]: compiles all programs for all ISAs.
assembly() {
    local bin=$root/build/$1/bin set=$2 side=$3 directory id triple to level levels rules
    # With only the required rules, LLVM stops at an assertion about distances if branches
    # reach 512 bytes or less, on ARM with statemate and picojpeg, with both compilers.
    local reach=256
    [[ $set != required ]] || reach=1024
    for directory in "$out/${1#"$name-"}"/*/; do
        id=$(basename "$directory")
        triple=$(triple_of "${directory#"$out/"}")
        rules=()
        [[ $# -lt 4 ]] || rules=("-$triple-rules=$4/$id.so")
        levels=("-O0" "-O2" "-Os" "-O2 -mllvm -$triple-test-reach=$reach" "-O2 -mllvm -$triple-test-seed=1")
        for level in "${!levels[@]}"; do
            to=$out/asm/$set/$side/$id/$level
            mkdir -p "$to"
            # shellcheck disable=SC2086 # several options
            printf '%s\0' "${files[@]}" | xargs -0 -P6 -I{} bash -c \
                'file=$1 to=$2 tool=$3; shift 3; compile "$tool" "$to/$(tr / _ <<<"$file").s" "$file" "$@"' \
                _ {} "$to" "$bin/clang" -S "--target=$triple" ${levels[level]} ${rules[@]+-mllvm "${rules[@]}"}
            has_all "$to"
        done
        # As in a trial, from saved bitcode.
        to=$out/asm/$set/$side/$id/llc
        mkdir -p "$to"
        has_all "$out/bitcode/$id"
        find "$out/bitcode/$id" -name '*.bc' -print0 | xargs -0 -P6 -I{} bash -c \
            'compile "$2" "$1/$(basename "$3").s" "$3" "${@:4}"' \
            _ "$to" "$bin/llc" {} -O2 "${rules[@]}"
        has_all "$to"
    done
}

# FOLDER: must have one output for each program.
has_all() {
    local count
    count=$(find "$1" -type f -size +0 | wc -l)
    [[ $count == "${#files[@]}" ]] || { echo "$1: $count of ${#files[@]} files" >&2; exit 1; }
}

# The bitcode of all programs, which is the same for all compilers with these targets.
# The final compiler writes it, because it needs no library.
bitcode() {
    local directory id triple
    for directory in "$out"/final/*/; do
        id=$(basename "$directory")
        triple=$(triple_of "final/$id")
        mkdir -p "$out/bitcode/$id"
        printf '%s\0' "${files[@]}" | xargs -0 -P6 -I{} bash -c \
            'compile "$2" "$1/$(tr / _ <<<"$3").bc" "$3" "${@:4}"' \
            _ "$out/bitcode/$id" "$root/build/$name-final/bin/clang" {} "--target=$triple" \
            -O2 -c -emit-llvm
        has_all "$out/bitcode/$id"
    done
}

# The names of the assembly of all programs for an ISA.
outputs() {
    local file name level
    for file in "${files[@]}"; do
        name=$(tr / _ <<<"$file")
        for level in 0 1 2 3 4; do echo "$level/$name.s"; done
        echo "llc/$name.bc.s"
    done
}

all_expected=0 all_compared=0 all_different=0
# SET SIDE: against the final compiler with the same rules.
compare() {
    local id output expected compared different old new
    for id in "${ids[@]}"; do
        expected=0 compared=0 different=0
        while read -r output; do
            expected=$((expected + 1))
            old=$out/asm/$1/final/$id/$output new=$out/asm/$1/$2/$id/$output
            [[ -s $old && -s $new ]] || { echo "missing: $old or $new" >&2; continue; }
            compared=$((compared + 1))
            cmp -s "$old" "$new" || { different=$((different + 1)) && echo "different: $old $new" >&2; }
        done < <(outputs)
        echo "$1 $id, final and $2: $compared of $expected compared, $different different" >>"$out/result"
        all_expected=$((all_expected + expected)) all_compared=$((all_compared + compared))
        all_different=$((all_different + different))
    done
}

# FOLDER: the triple of a target, by its folder in OUT.
triple_of() { sed -n 's/^.*TestFile("\(.*\)-test-rules".*/\1/p' "$out/$1/Rules.cpp"; }

# ID [LIBRARY]: compiles a small program with Clang for trials.
small() {
    local triple bin=$root/build/$name-trial/bin
    triple=$(triple_of "trial/$1")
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

# COMMAND ARGUMENT...
variants() { "$target/examples/trial-variants" "$1" "$out/names" "${@:2}" "${isas[@]}"; }
final() {
    variants final "$1" "$out/final"
    build final
    [[ $1 != few ]] || bitcode
    assembly "$name-final" "$1" final
}
build() { scripts/build-llvm.sh --targets "$out/$1" "$name-$1" clang llc; }

variants choose
final few
variants trial few "$out/trial"
build trial
mapfile -t ids < <(cd "$out/trial" && printf '%s\n' *)
for set in few turned required known; do
    variants library "$set" "$out/trial" "$root/build/$name-trial" "$out/libraries/$set"
    for id in "${ids[@]}"; do
        library=$out/libraries/$set/$id.so
        loaded "$id" "$library"
        grep -qaF "UNPROVED: nothing has proved these rules" "$library" ||
            { echo "$library does not say that its rules are unproved" >&2; exit 1; }
    done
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
[[ -s $out/again ]] || {
    echo "no rule of ${isas[*]} needs a new pseudo-instruction, so this run cannot test" \
        "that LLVM is built again: add another ISA" >&2
    exit 1
}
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
for set in turned required known all; do final "$set"; done
for set in few turned required known; do compare "$set" trial; done
for set in all few; do compare "$set" later; done
# Without a difference between the sets, the comparison would show nothing.
for set in turned required known all; do
    count=$( (diff -rq "$out/asm/few/final" "$out/asm/$set/final" || true) | wc -l)
    echo "few and $set, both final: $count files differ" >>"$out/result"
    [[ $count -gt 0 ]] || {
        echo "few and $set give the same assembly, so the comparison shows nothing about $set" >&2
        exit 1
    }
done
echo "$all_compared of $all_expected compared, $all_different different" >>"$out/result"
cat "$out/result"
[[ $all_expected -gt 0 && $all_compared == "$all_expected" && $all_different == 0 ]]
