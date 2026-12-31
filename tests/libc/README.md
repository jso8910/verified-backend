# A small C library

The few functions of the C library that the programs of others need: [Embench](../embench), GCC's torture tests, TACLeBench and the [device libraries](../device-libraries). It is linked with all test programs. There is no file system, and output goes to the simulator or QEMU, through [runtime.c](../c/runtime.c).

It is only for tests. A function that cannot handle its arguments calls `abort`, which ends the program with status 134.

`library.c` and `library_wide.c` in [tests/c](../c) compare it with the C library of the host.

**`memcpy`, `memmove` and `memset` copy or fill whole words** if all addresses are aligned, and otherwise single bytes ([decided](../../docs/decisions.md#more-programs-for-the-benchmark) on 30 December 2026). Libraries such as [picolibc](https://github.com/picolibc/picolibc/blob/main/libc/string/memcpy.c) copy words too. Unlike picolibc, ours copy one word in each step of the loop, not four. `memory_functions.c` in [tests/c](../c) tests them with all alignments, short and long, and overlapping. `cargo test -p cli --test memory_functions` runs it on this computer, also with 12 wrong versions, which it must find.
