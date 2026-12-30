# TACLeBench

[TACLeBench](https://github.com/tacle/tacle-bench) is a collection of 60 programs for research on execution times. `scripts/fetch-programs.sh` downloads the revision that the tests use, which stays outside this repository. Each program has [its own license](../../docs/attribution.md#licenses-of-taclebench).

The test `tacle_bench` compiles 55 of them, or [some of them](../../docs/testing.md#short-and-complete-versions), at `-O0`, `-O1`, `-O2` and `-Os`. They run in the simulator, and in QEMU if it has the ISA. Three in the folder `parallel` are not used, because they are made of several tasks. `susan` and `epic` are not even downloaded, because their licenses allow only some uses, such as research.

- Most programs check their results themselves, and return 0 if they are right.
- Some check nothing, or only a small part. For these, `*_result.c` prints the whole result, which must be the same as on the host: `duff`, `fmref`, `gsm_dec`, `gsm_enc`, `insertsort`, `petrinet`, `powerwindow` and `quicksort`.
- `md5` and `sha` calculate wrong digests on the host, because `long` has 64 bits there. So their `*_result.c` compares a digest with a published one. What `sha` itself calculates is wrong everywhere, because its function that copies memory leaves out most words.
- A test with an empty main function in each program shows which checks are strong enough. Five do not notice it: `md5` keeps its digests in local variables, so `md5_result.c` calls the calculation again. `ammunition`, `filterbank` and `prime` start with the result "right", and their main functions change it if a check fails. The net of `petrinet` has no marks at the start, so its right result is that nothing changes.
- `filterbank` checks only one of 256 numbers. Checking all of them needs half as many instructions again, and it is already one of the [large programs](large.txt).
- [left-out.txt](left-out.txt) lists the programs that do not count, in [the format of the other list](../gcc-torture/left-out.txt).
