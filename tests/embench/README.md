# Embench

[Embench](https://github.com/embench/embench-iot) is a set of 19 small programs for embedded processors. Each one checks its own result. `scripts/fetch-programs.sh` downloads the revision that the tests use, which stays outside this repository. `scripts/e2e.sh ISA mc` does that too.

- `board.c`: the functions of a board that the programs call. The C library is [our small one](../libc).

The test `embench` compiles each program at `-O2` and `-Os`, runs it in the simulator, and also in QEMU if it has the ISA. It measures no speed.

[left-out.txt](left-out.txt) lists the programs that do not count, in [the format of the other lists](../gcc-torture/left-out.txt). This is only `md5sum`, on big-endian ISAs.
