# TACLeBench

[TACLeBench](https://github.com/tacle/tacle-bench) is a collection of 60 programs for research on execution times. `scripts/fetch-programs.sh` downloads the revision that the tests use, which stays outside this repository. Each program has [its own license](../../docs/attribution.md#licenses-of-taclebench).

The test `tacle_bench` compiles 55 of them, or [some of them](../../docs/testing.md#short-and-complete-versions), at `-O0`, `-O1`, `-O2` and `-Os`. They run in the simulator, and in QEMU if it has the ISA. Three in the folder `parallel` are not used, because they are made of several tasks. `susan` and `epic` are not even downloaded, because their licenses allow only some uses, such as research.

- Most programs check their results themselves, and return 0 if they are right.
- `fmref` and `powerwindow` check nothing. `*_result.c` prints their results, which must be the same as on the host.
- The check of `md5` is weak: it only counts bytes.
- [left-out.txt](left-out.txt) lists the programs that do not count, in [the format of the other list](../gcc-torture/left-out.txt).
