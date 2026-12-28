#!/bin/sh
# Builds the RISC-V program that tests crates/sim, with Clang and LLD 23.1.7.
#
# The program is also built for this computer, to print the expected output.
set -eu
cd "$(dirname "$0")/../crates/sim/tests/data"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

cat >"$scratch/start.s" <<'END'
.globl _start
_start:
  la sp, vb_stack_top
  tail main
END
cat >"$scratch/link.ld" <<'END'
ENTRY(_start)
SECTIONS {
  . = 0x10000;
  .text : { *(.text*) }
  .rodata : { *(.rodata*) *(.srodata*) }
  . = ALIGN(0x1000);
  .data : { *(.data*) *(.sdata*) }
  .bss : { *(.sbss*) *(.bss*) }
  /DISCARD/ : { *(.comment) *(.riscv.attributes) }
}
vb_output = 0x10000000;
vb_exit = 0x10000004;
vb_stack_top = 0x20000000;
END
clang --target=riscv32-unknown-elf -march=rv32im -mabi=ilp32 -mno-relax -O1 \
    -ffreestanding -nostdlib -fuse-ld=lld -Wl,--build-id=none \
    -Wl,-T,"$scratch/link.ld" "$scratch/start.s" program.c -o program.elf

cat >"$scratch/host.c" <<'END'
#include <stdio.h>
unsigned char volatile vb_output;
unsigned volatile vb_exit;
END
sed 's/^  *vb_output = \(.*\);/  putchar(\1);/; s/vb_output = \(.*\);/putchar(\1);/' \
    program.c | cat "$scratch/host.c" - >"$scratch/program.c"
clang -m32 -O1 "$scratch/program.c" -o "$scratch/program" 2>/dev/null ||
    clang -O1 "$scratch/program.c" -o "$scratch/program"
"$scratch/program" >program.out
