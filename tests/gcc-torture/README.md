# GCC's torture tests

[Small programs](https://github.com/llvm/llvm-test-suite/tree/main/SingleSource/Regression/C/gcc-c-torture) from GCC's test suite, many of them made from a reported bug. A program calls `abort` if a result is wrong. `scripts/fetch-programs.sh` downloads the revision that the tests use, which stays outside this repository.

The test `gcc_torture` compiles the 1626 programs that GCC also runs, or [some of them](../../docs/testing.md#short-and-complete-versions), at `-O0`, `-O1`, `-O2` and `-Os`. They run in the simulator, and in QEMU if it has the ISA. Options for Clang come from the comments in each program and from the script beside it, which is only read. Four programs set an optimization level this way, which then replaces that of the test: `noinit-attribute`, `pr68381`, `pr68390` and `pr68532`.

Two lists name the programs that do not count, with the reason for each:

- [left-out.txt](left-out.txt): the program itself cannot work, for example because only GCC does what it expects.
- [known-failures.txt](known-failures.txt): it needs something that our compilers do not support yet.

[large.txt](large.txt) lists three programs that need so many instructions that they get a higher limit, and run less often in the short version.

The programs that do not count are compiled and run too, and the test fails if one of them works, or fails with another error than the list says.
