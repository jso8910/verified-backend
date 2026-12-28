# Embench

[Embench](https://github.com/embench/embench-iot) is a set of 19 small programs for embedded processors. Each one checks its own result. `scripts/fetch-embench.sh` downloads the revision that the tests use, which stays outside this repository. `scripts/e2e.sh ISA mc` does that too.

- `include/`, `libc.c`: the few C library functions that the programs need.

The test `embench` compiles each program at `-O2` and `-Os`, runs it in the simulator, and also in QEMU if it has the ISA. It measures no speed.

`md5sum` does not run on big-endian ISAs. It reads the bytes of its message as words, and expects the result of a little-endian machine.
