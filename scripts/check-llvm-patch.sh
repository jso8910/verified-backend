#!/bin/sh
# Tests llvm/fixed.patch with copies of the target in llvm/test/dummy.
#
# Usage: scripts/check-llvm-patch.sh NAME
#
# Builds in $VB_ROOT/build/NAME, first without and then with generated targets.
# Stops at the first failure.
set -eu
: "${VB_ROOT:=$HOME/Research/compiler/llvm-verified-backend}"
export VB_ROOT
name=${1:?usage: check-llvm-patch.sh NAME}
here=$(dirname "$(realpath "$0")")
tests=$here/../llvm/test
build=$VB_ROOT/build/$name
bin=$build/bin
targets=$build/dummy-targets
tools="llc llvm-mc llvm-objdump llvm-readelf clang lld yaml2obj"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

fail() {
    echo "FAIL: $*" >&2
    sed 's/^/  | /; 40q' "$scratch/output" >&2
    exit 1
}
succeeds() {
    "$@" >"$scratch/output" 2>&1 || fail "exit status $?: $*"
}
# expect TEXT COMMAND...: the command succeeds and prints TEXT.
expect() {
    text=$1
    shift
    succeeds "$@"
    contains "$text"
}
# expect_error TEXT COMMAND...: the command fails and prints TEXT.
expect_error() {
    text=$1
    shift
    if "$@" >"$scratch/output" 2>&1; then fail "succeeded: $*"; fi
    contains "$text"
}
# contains TEXT: the last command also printed TEXT.
contains() {
    tr '\n\t' '  ' <"$scratch/output" | tr -s ' ' | grep -qF -e "$1" ||
        fail "no \"$1\" in the output"
    echo "ok: $1"
}

# dummy DIR ID NAME EMACHINE ENDIAN [CHARSIGNED]: adds a target to DIR.
dummy() {
    charsigned=${6-true}
    # Remove what an earlier version of the template left behind.
    mkdir -p "$1/$2"
    (cd "$1/$2" && find . -type f) | while read -r file; do
        [ -f "$tests/dummy/$file" ] || rm "$1/$2/$file"
    done
    (cd "$tests/dummy" && find . -type f) | while read -r file; do
        mkdir -p "$(dirname "$1/$2/$file")"
        sed "s/@ID@/$2/g; s/@NAME@/$3/g; s/@EMACHINE@/$4/g; s/@ENDIAN@/$5/g
            s/@CHARSIGNED@/$charsigned/g" "$tests/dummy/$file" >"$scratch/file"
        # An unchanged file keeps its time, so nothing that uses it is rebuilt.
        cmp -s "$scratch/file" "$1/$2/$file" ||
            cp "$scratch/file" "$1/$2/$file"
    done
}
# object DATA EMACHINE RELOC [YAML2OBJ OPTION...]: writes an object file.
object() {
    data=$1 emachine=$2 reloc=$3
    shift 3
    "$bin/yaml2obj" "-DDATA=$data" "-DEMACHINE=$emachine" "-DRELOC=$reloc" \
        "$@" "$tests/object.yaml" -o "$scratch/$emachine.o"
}
link() { "$bin/ld.lld" -Ttext=0x12345678 "$scratch/$1.o" -o "$scratch/$1"; }

echo "== patch-llvm.sh refuses a source it does not recognize"
# A repository that borrows LLVM's objects and has only the patched files and cmake.
source=$scratch/source
git init -q "$source"
git -C "$VB_ROOT" rev-parse --path-format=absolute --git-path objects \
    >"$source/.git/objects/info/alternates"
(
    export VB_ROOT="$source"
    git -C "$source" sparse-checkout set --no-cone /cmake/ \
        $(sed -n 's|^diff --git a/.* b/|/|p' "$here/../llvm/fixed.patch")
)
expect_error "is not at LLVM revision" env VB_ROOT="$source" \
    "$here/patch-llvm.sh"
git -C "$source" checkout -q "$(git -C "$VB_ROOT" rev-parse HEAD)" 2>/dev/null
patch_source() { VB_ROOT=$source "$here/patch-llvm.sh"; }
succeeds patch_source
succeeds patch_source
grep -q isVB "$source/llvm/include/llvm/TargetParser/Triple.h" ||
    fail "the patch was not applied"
echo "// change" >>"$source/lld/ELF/Target.cpp"
expect_error "These files differ from the patched source: lld/ELF/Target.cpp" \
    patch_source
git -C "$source" checkout -q -- lld
touch "$source/llvm/extra.cpp"
expect_error "llvm/extra.cpp" patch_source
# Staged files, as "git apply --3way" leaves them, and the advice that the error
# gives for discarding changes.
git -C "$source" add --sparse lld llvm
echo "// change" >>"$source/lld/ELF/Arch/VB.cpp"
expect_error "lld/ELF/Arch/VB.cpp" patch_source
sed -n 's/^  git /git /p' "$scratch/output" >"$scratch/discard"
succeeds sh -e "$scratch/discard"
succeeds patch_source

echo "== a build without generated targets"
# shellcheck disable=SC2086 # one argument for each tool
"$here/build-llvm.sh" "$name" $tools
expect "LLVM version 23.1.7" "$bin/llvm-mc" --version
contains "Registered Targets: (none)"
echo 'int f(int a) { return a; }' >"$scratch/f.c"
expect_error "unknown target triple 'vbdummy-unknown-unknown-elf'" \
    "$bin/clang" --target=vbdummy-unknown-elf -c "$scratch/f.c" -o "$scratch/f.o"
object ELFDATA2LSB 0x7660 1
expect_error "unsupported e_machine value: 30304" link 0x7660

echo "== invalid generated targets"
find_targets() {
    rm -rf "$scratch/found"
    cmake -S "$tests" -B "$scratch/found" "-DVB_ROOT=$VB_ROOT" \
        "-DLLVM_VB_TARGETS_DIR=$scratch/bad" &&
        clang++ -std=c++17 -fsyntax-only -I "$scratch/found/include" \
            -I "$VB_ROOT/llvm/include" -I "$build/include" \
            "$VB_ROOT/llvm/lib/TargetParser/VBTargets.cpp"
}
# bad_target TEXT ID NAME EMACHINE ENDIAN: an error that contains TEXT.
bad_target() {
    text=$1
    shift
    dummy "$scratch/bad" "$@"
    expect_error "$text" find_targets
    rm -r "$scratch/bad/$1"
}
mkdir "$scratch/bad"
expect_error "has no generated targets" find_targets
dummy "$scratch/bad" VBGood vbgood 1 e
succeeds find_targets
bad_target 'must be named "VB", then letters and digits' Lanai vblanai 2 e
bad_target "VBA: the name must be" VBA arm 2 e
bad_target "VBA: the name must be" VBA vb1 2 e
bad_target "VBA: the name must be" VBA vbArm 2 e
bad_target "VBA: the ELF machine number" VBA vba 0x10000 e
bad_target "VBA: the data layout" VBA vba 2 x
bad_target "share a name or an ELF machine number" VBA vba 1 E
bad_target "share a name or an ELF machine number" VBA vbgood 2 e
dummy "$scratch/bad" VBA vba 2 e
sed -i 's/VB_TARGET(VBA/VB_TARGET(VBB/' "$scratch/bad/VBA/Target.inc"
expect_error "exactly one line that starts with VB_TARGET(VBA," find_targets
for file in LLD/Target.cpp Target.inc; do
    rm "$scratch/bad/VBA/$file"
    expect_error "VBA has no $file" find_targets
done
rm -r "$scratch/bad/VBA"
for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
    dummy "$scratch/bad" "VBN$i" "vbn$i" "$((i + 1))" e
done
succeeds find_targets
bad_target "too many generated targets" VBA vba 100 e

echo "== a build with generated targets"
# A private machine number, one that LLVM only names (EM_OPENRISC) and one that
# LLVM and LLD support themselves (EM_ARM).
dummy "$targets" VBDummy vbdummy 0x7660 e
dummy "$targets" VBDummyBE vbdummybe 92 E
dummy "$targets" VBDummyArm vbdummyarm 40 e false
build_targets() {
    # shellcheck disable=SC2086
    "$here/build-llvm.sh" --targets "$targets" "$name" $tools
}
build_targets

# Compiles only with the target's own macro and types.
cat >"$scratch/program.c" <<'END'
_Static_assert(TARGET_MACRO && sizeof(void *) == 4, "");
_Static_assert(((char)-1 < 0) == CHAR_SIGNED, "");
int f(int a) { return a; }
END
compile() {
    arch=$1
    shift
    "$bin/clang" "--target=$arch-unknown-elf" "-DTARGET_MACRO=__${arch}__" \
        "-DCHAR_SIGNED=$char_signed" "$@" "$scratch/program.c" -o -
}
# check_target ID NAME BYTE-ORDER CHAR-SIGNED: LLVM and Clang use the
# generated code.
check_target() {
    char_signed=$4
    expect "$2 - Generated target" "$bin/llvm-mc" --version
    expect "$2 - Generated target" "$bin/llc" --version
    expect "target datalayout = \"$3-m:e-p:32:32-i64:64-n32-S64\"" \
        compile "$2" -S -emit-llvm
    contains "define dso_local i32 @f(i32 inreg"
    # The host's triple must not remain when only the architecture is given.
    expect "word $2 " "$bin/llvm-mc" "-arch=$2" --disassemble "$scratch/word"
    for output in -S -c; do
        expect "target $1 registers 1" compile "$2" "$output"
    done
    for call in __divsi3 __muldi3 __adddf3 __fixsfsi memcpy memmove memset; do
        contains "libcall $call "
    done
    # LLVM lists this one only for 64-bit CPUs.
    if grep -q __multi3 "$scratch/output"; then fail "64-bit library call"; fi
}
echo "0 0 0 0" >"$scratch/word"
check_target VBDummy vbdummy e 1
check_target VBDummyBE vbdummybe E 1
check_target VBDummyArm vbdummyarm e 0
# disassemble EMACHINE NAME
disassemble() {
    expect "architecture: $2 " "$bin/llvm-objdump" -f -d "$scratch/$1.o"
    contains "0: 00 00 00 00 word $2 "
}
# check_link DATA EMACHINE NAME RELOC RELOC-NAME E_FLAGS WORD
check_link() {
    object "$1" "$2" "$4"
    disassemble "$2" "$3"
    expect " $5 " "$bin/llvm-readelf" -r "$scratch/$2.o"
    succeeds link "$2"
    expect "Flags: $6" "$bin/llvm-readelf" -h "$scratch/$2"
    expect " $7 " "$bin/llvm-readelf" -x .text "$scratch/$2"
}
check_link ELFDATA2LSB 0x7660 vbdummy 1 R_VBDummy_32 0x5a 78563412
check_link ELFDATA2MSB 92 vbdummybe 1 R_VBDummyBE_32 0x5a 12345678
# LLD links this one itself: 2 is R_ARM_ABS32, and the dummy would reject it.
# LLD's ARM code reads addends from the section, so use SHT_REL.
object ELFDATA2LSB 40 2 -DSHTYPE=SHT_REL -DRELTYPE=.rel.text
disassemble 40 vbdummyarm
succeeds link 40
expect " 78563412 " "$bin/llvm-readelf" -x .text "$scratch/40"

# Clang's driver runs ld.lld.
object ELFDATA2LSB 0x7660 1
succeeds "$bin/clang" --target=vbdummy-unknown-elf -nostdlib \
    "$scratch/0x7660.o" -o "$scratch/driver"
expect "Flags: 0x5a" "$bin/llvm-readelf" -h "$scratch/driver"

object ELFDATA2LSB 0x7660 2
expect_error "unknown relocation (2) against symbol _start" link 0x7660
object ELFDATA2MSB 0x7660 1
expect_error "unsupported e_machine value: 30304" link 0x7660
object ELFDATA2LSB 0x7661 1
expect_error "unsupported e_machine value: 30305" link 0x7661
object ELFDATA2LSB EM_386 1
succeeds link EM_386
expect_error "unknown target triple" "$bin/clang" --target=vbother-unknown-elf \
    -c "$scratch/f.c" -o "$scratch/f.o"

echo "== changed generated files rebuild little"
expect "no work to do" build_targets
# The table, the three dispatchers and the targets' own files.
sed "s/_32, 1/_32, 3/" "$targets/VBDummy/Target.inc" >"$scratch/file"
cp "$scratch/file" "$targets/VBDummy/Target.inc"
start=$(date +%s)
expect "VBTargets.cpp.o" build_targets
compiled=$(grep -c "Building CXX" "$scratch/output")
echo "$compiled files compiled in $(($(date +%s) - start)) s"
[ "$compiled" -le 16 ] || fail "$compiled files compiled"
object ELFDATA2LSB 0x7660 3
succeeds link 0x7660

echo "All checks passed."
