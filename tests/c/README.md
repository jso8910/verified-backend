# C test programs

Each program prints results about one topic. A test compiles it for a generated target and for the host, and compares what they print, so there are no files with expected output.

- `runtime.h`, `runtime.c`: start-up, printing and helpers. `memcpy` and its relatives are in [the small C library](../libc). With `-DVB_HOST`, printing uses the host's `putchar`.
- `library.h`: what `library.c` and `library_wide.c` share.
- `link.ld`: the linker script for the simulator, `crates/sim`, and for QEMU.
- `qemu/`: system calls for each ISA that QEMU has. QEMU knows the ISAs from its own source, so it can find mistakes in our specifications, which the simulator shares.
- `builtins.txt`: the files of LLVM's compiler-rt that a target without floating point needs. compiler-rt has no 32-bit multiplication in C, so `runtime.c` has one.

`scripts/check-c-tests.sh` compiles the programs for the host with Clang and its sanitizers, and checks that the output stays the same.

## Rules for programs

- No undefined behavior, and no output that depends on byte order, the size of `long` or pointers, the sign of `char`, alignment or addresses.
- Two things that C leaves to the compiler are assumed: `>>` copies the sign of a negative number, and floating point follows IEEE 754 with rounding to nearest. NaN prints as `nan`, whatever its bits.
- Inputs come from `volatile` variables or `noinline` functions, so that the compiler cannot calculate the results.
- At most about 2 million instructions on a target without multiplication, and 900 KiB of stack.
