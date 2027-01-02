# Sources and attribution

- Jason Rosenzweig proposed the project: an LLM-guided compiler backend whose rules are each formally verified, built through a restricted tool. They made the decisions in [decisions.md](decisions.md), and proposed much of the [harnesses](harnesses.md): the equivalence checker and superoptimizer as tools, the swarm and the orchestrator, benchmarks for each submission, rounds, notes, areas and the message board.
- Claude planned the generator and coordinates its implementation. Claude and Gemini, through the agy command-line tool, implement separate units. Each pull request names its author.
- Claude wrote the initial documentation and the list of LLVM backend parts that the decisions answer.
- The toy ISAs, random ISA generator and rejected ISAs in [crates/toy-isas](../crates/toy-isas) were invented for this project. Gemini wrote them through the agy command-line tool, and Claude restructured them and rewrote the tests.
- [LLVM](https://llvm.org), Apache-2.0 with LLVM exceptions. The backend structure that this project targets. [llvm/fixed.patch](../llvm/fixed.patch) modifies LLVM, Clang and LLD 23.1.7 and has the same license. The test target in [llvm/test/dummy](../llvm/test/dummy) follows the structure of LLVM's Lanai target and LLD's MSP430 code. Claude wrote both. A test runs programs that the Lanai target in Clang, written by Google, compiled. The machine numbers already in use were checked against `include/elf/common.h` in GNU binutils.
- The rule format and [crates/rules](../crates/rules) were written for this project by Claude, as were the stand-in rules in [tests/unproved-rules](../tests/unproved-rules) for toymin, OpenRISC, Lanai and ARM. Gemini wrote those for the other ISAs, through the agy command-line tool. The pattern notation is that of Lisp, which LLVM's TableGen patterns and Cranelift's ISLE also use.
- The meanings of the operations in `crates/rules` come from LLVM's documentation: `GenericOpcode.rst`, `LangRef.md`, and comments in `ISDOpcodes.h`. Claude wrote them as expressions. The stand-in rules for OpenRISC use well-known ways to count, swap and reverse bits in parallel, and to average without overflow, written again from memory.
- [The work list](work-list.md) and [results of the search](search.md#saved-results), and the list of pseudo-instructions of [a compiler for trials](generator.md#a-compiler-for-trials), are written as JSON with [serde](https://github.com/serde-rs/serde) and [serde_json](https://github.com/serde-rs/json), both under MIT or Apache-2.0.
- The MCP server uses [rmcp](https://github.com/modelcontextprotocol/rust-sdk), Apache-2.0, the official Rust library for the Model Context Protocol, with [hyper](https://github.com/hyperium/hyper), [hyper-util](https://github.com/hyperium/hyper-util) and [tokio](https://github.com/tokio-rs/tokio), all under MIT. [schemars](https://github.com/GREsau/schemars), MIT, describes the arguments of the tools.
- The runner uses [rustix](https://github.com/bytecodealliance/rustix), under Apache-2.0 with the LLVM exception, Apache-2.0 or MIT, to send signals. [signal-hook](https://github.com/vorner/signal-hook), under Apache-2.0 or MIT, and [nix](https://github.com/nix-rust/nix), under MIT, let agents receive SIGINT also if the runner ignores or blocks it. The runner starts agents with `setpriv` from [util-linux](https://github.com/util-linux/util-linux), which must be installed and is not part of this project, and runs them with [Claude Code](https://code.claude.com/docs) by Anthropic.
- Claude wrote the prompts in [prompts](../prompts) for this project.
- The model tests, the machine-code tests and the rule tester use [rand](https://github.com/rust-random/rand), and the command line uses [anyhow](https://github.com/dtolnay/anyhow). Both are under MIT or Apache-2.0.
- Claude wrote [crates/search](../crates/search) for this project. The script for the hidden half of the benchmark and `crates/source-hash` use [sha2](https://github.com/RustCrypto/hashes), under MIT or Apache-2.0. `crates/source-hash` makes the hash for the version of the tool, those of [stored proofs](prover.md#stored-proofs) and the fingerprint of a compiler for trials.
- Claude wrote [crates/prover](../crates/prover) for this project. Treating products as unknown numbers first is a common technique in equivalence checking, known as uninterpreted functions.
- [Z3](https://github.com/Z3Prover/z3), MIT license, answers the solver queries, through the `isa-spec` repository. The prover also asks it directly, about whole numbers, with the [z3](https://github.com/prove-rs/z3.rs) crate, MIT license, and reads Z3's version with it.
- The sampler in `crates/model` mixes numbers with SplitMix64: Guy L. Steele Jr., Doug Lea and Christine H. Flood, [Fast Splittable Pseudorandom Number Generators](https://doi.org/10.1145/2660193.2660195), OOPSLA 2014. The constants are those of Sebastiano Vigna's public-domain version.
- The C++ templates in [crates/emit](../crates/emit) were written for this project by Claude. The assembly parser started as a longer version by Gemini. They use LLVM's interfaces, and follow the structure of LLVM's Lanai target and of LLD's MSP430 code. The way that the linker finds the high part for a low part follows the RISC-V psABI and LLD's RISC-V code.
- The Clang templates in [crates/emit/templates/Clang](../crates/emit/templates/Clang) follow Clang's Lanai, RISC-V and ARM targets. Gemini wrote them through the agy command-line tool, and Claude shortened and tested them.
- The GlobalISel target scaffolding templates and generator in [crates/emit](../crates/emit) follow LLVM's RISCV, Lanai and M68k targets, and were written by Gemini through the agy command-line tool.
- The rule tables were written for this project by Gemini, through the agy command-line tool, and Claude, who rewrote the C++ that applies them.
- Call lowering in [crates/emit](../crates/emit) follows LLVM's `RISCVCallLowering`, `ARMCallLowering` and `M68kCallLowering`. Gemini wrote a first version through the agy command-line tool, and Claude rewrote most of it and its tests.
- Instruction selection, legalization, branches and the placement of words near the code were written for this project by Claude. They use the interfaces of LLVM's GlobalISel and `BranchRelaxation`. The idea of words between the instructions follows LLVM's constant island passes, but shares no code with them.
- The order of costs for loops (fewer instructions, then fewer registers), the pass LoopTermFold and its place follow LLVM's RISC-V backend, `RISCVTTIImpl::isLSRCostLess` and `RISCVPassConfig`. That external variables are merged too and the places of GlobalMerge and TypePromotion follow `RISCVPassConfig` and `ARMPassConfig`. The place of Localizer follows `AArch64PassConfig`. Claude wrote the code that finds the answers in the ISA description.
- The combiner applies the rules in LLVM's `Combine.td`. Claude wrote the pass, which follows LLVM's `RISCVPreLegalizerCombiner`.
- Stack frames, spills, copies and the delay slot filler were written for this project by Claude. They use the interfaces and default code of LLVM's `TargetFrameLowering` and register scavenger.
- [crates/sim](../crates/sim) was written for this project by Gemini, through the agy command-line tool, and Claude, who simplified it and rewrote the tests. It reads programs with [`object`](https://github.com/gimli-rs/object), Apache-2.0 OR MIT.
- The programs in [tests/c](../tests/c) were written for this project by Gemini, through the agy command-line tool, and Claude, who fixed and checked them. `sha256.c` follows FIPS 180-4. The system calls in `tests/c/qemu` have the numbers of Linux. Claude wrote them.
- The program `LIFETIMES` in [setjmp.rs](../crates/cli/tests/mc/setjmp.rs) follows the one in [LLVM's issue 235647](https://github.com/llvm/llvm-project/issues/235647) by the GitHub user ChoKyuWon. The correction for the mark follows [LLVM's pull request 240861](https://github.com/llvm/llvm-project/pull/240861).
- [Embench](https://github.com/embench/embench-iot), GPL-3.0-or-later, by Embecosm, the University of Bristol and others. The tests download and run it, and this repository contains none of it. Claude wrote the board's functions in [tests/embench](../tests/embench).
- [GCC's torture tests](https://gcc.gnu.org), GPL-3.0-or-later, by the GCC developers, in the copy of [LLVM's test suite](https://github.com/llvm/llvm-test-suite), whose own list of tests that Clang cannot run also helped to find reasons. The tests download and run them, and this repository contains none of them.
- [TACLeBench](https://github.com/tacle/tacle-bench), by Heiko Falk and others, with [a license for each program](#licenses-of-taclebench). The tests download and run it, and this repository contains none of it. Claude wrote the files in [tests/tacle-bench](../tests/tacle-bench) that print results.
- Ten libraries by others, which the tests download and run with small programs that Claude wrote, in [tests/device-libraries](../tests/device-libraries). This repository contains none of them. The licenses were read in the files themselves:
  - [littlefs](https://github.com/littlefs-project/littlefs), BSD 3-clause, by the littlefs authors and Arm Limited
  - [lwIP](https://github.com/lwip-tcpip/lwip), BSD 3-clause, by the Swedish Institute of Computer Science and others. Its header `ppp_impl.h`, by Marc Boucher and Global Election Systems Inc., allows every use if the notice stays. `memp_std.h` has no notice of its own, so that of the whole library holds.
  - [jsmn](https://github.com/zserge/jsmn), MIT, by Serge Zaitsev
  - [printf](https://github.com/mpaland/printf), MIT, by Marco Paland
  - [micro-ecc](https://github.com/kmackay/micro-ecc), BSD 2-clause, by Kenneth MacKay
  - [heatshrink](https://github.com/atomicobject/heatshrink), ISC, by Scott Vokes
  - [libcanard](https://github.com/OpenCyphal/libcanard), MIT, by Pavel Kirienko and other contributors of OpenCyphal, with [cavl2.h](https://github.com/pavel-kirienko/cavl), MIT, by Pavel Kirienko
  - [CMSIS-NN](https://github.com/ARM-software/CMSIS-NN) and [CMSIS-DSP](https://github.com/ARM-software/CMSIS-DSP), Apache-2.0, by Arm Limited
  - [Monocypher](https://github.com/LoupVaillant/Monocypher), BSD 2-clause or CC0, by Loup Vaillant, Michael Savage and Fabio Scotoni
- The test vectors in these programs come from [RFC 6979](https://www.rfc-editor.org/rfc/rfc6979), section A.2.3, by Thomas Pornin, and [RFC 8439](https://www.rfc-editor.org/rfc/rfc8439), section 2.8.2, by Yoav Nir and Adam Langley.
- Claude wrote the small C library in [tests/libc](../tests/libc) for these programs. The idea that `memcpy` and its relatives copy words comes from C libraries such as [picolibc](https://github.com/picolibc/picolibc). None of their code is used.
- [GCC](https://gcc.gnu.org) 15.2.0 for OpenRISC, GPL-3.0-or-later with the GCC Runtime Library Exception, from the package `or1k-elf-gcc` of Arch Linux, with [GNU binutils](https://www.gnu.org/software/binutils), GPL-3.0-or-later. [A comparison](testing.md#compared-with-a-mature-compiler) runs it. For RV32IM, ARM and Lanai, the comparison runs the installed [Clang](https://clang.llvm.org), Apache-2.0 with LLVM exceptions. This repository contains none of them. Claude wrote the scripts in [scripts/or1k-gcc](../scripts/or1k-gcc).
- [QEMU](https://www.qemu.org), GPL-2.0, runs test programs if it is installed. It is an independent check of the ISA specifications.
- [TrueBit's Lanai interpreter](https://github.com/TrueBitProject/lanai), revision af91efbfb38880c0d5a93918ff66ad6a3cefb51b, no license. It ran once, only locally, [to compare single instructions](trust.md#lanai-forms-that-are-not-checked-independently), and was removed again. None of its code is in our repositories. Which description of Lanai its authors used is not known.
- Gemini Neon (High), through the agy command-line tool, compared [154 instruction forms of Lanai](trust.md#lanai-forms-that-are-not-checked-independently) with Google's manual. No text of it is included.

Background only, nothing copied:

- Sources of the [instruction costs](instruction-costs.md), only the numbers: the documentation of [Ibex](https://github.com/lowRISC/ibex) (lowRISC, Apache-2.0), ARM Limited's ARM7TDMI Technical Reference Manual (ARM DDI 0210C), the OpenRISC 1200 IP Core Specification (version 0.13, by Damjan Lampret and Julius Baxter, from [openrisc/or1200](https://github.com/openrisc/or1200)), the data sheet of the ARM7TDMI for the time of long multiplications, and LLVM's Lanai backend.
- The [comparison with published numbers](instruction-costs.md#compared-with-published-numbers) used [CoreMark](https://github.com/eembc/coremark) (EEMBC, Apache-2.0, with an agreement about the use of its name) with Ibex's port and options, and the numbers in Ibex's README and in a paper by Noam Gallmann and others at CARRV 2021. This repository contains none of their code.
- Eric Schkufza, Rahul Sharma and Alex Aiken, "Stochastic Superoptimization" (STOKE), ASPLOS 2013: the idea for the planned [trial of a stochastic search](decisions.md#the-search-inside-a-run). The trial may build on `stoke.rs` in Jason Rosenzweig's project [TAILOR](https://github.com/jso8910/isa_minimization), branch `ai-rewrite`, which Codex wrote without code of STOKE.
- Florian Drescher and Alexis Engelke, [Synthesizing Instruction Selection Back-Ends from ISA Specifications Made Practical](https://db.in.tum.de/~drescher/paper-isel-syn.pdf). Synthesized, solver-checked GlobalISel rules for AArch64 and RISC-V.
- Michael McLoughlin et al., [Scaling Instruction-Selection Verification against Authoritative ISA Semantics](https://doi.org/10.1145/3764383), OOPSLA 2025. Verification of Cranelift's instruction selection rules.
- Cristian Cadar, Daniel Dunbar and Dawson Engler, "KLEE: Unassisted and Automatic Generation of High-Coverage Tests for Complex Systems Programs", OSDI 2008: the idea to ask a solver only about the conditions that share an unknown with the question, in [the search for the cheapest way](instruction-costs.md#the-cheapest-way-to-write-an-expression). Named from memory, and not looked up again.

## Licenses of TACLeBench

As each program states it. Some programs also contain files of a C library with their own notices, such as that of Sun's mathematics library, which allows every use if the notice stays.

| Programs | License |
|---|---|
| `bitcount`, `bsort`, `complex_updates`, `countnegative`, `fft`, `fir2dim`, `iir`, `matrix1`, `ndes`, `petrinet`, `prime`, `recursion`, `st`, `statemate`, `cover`, `duff` | May be used, modified and distributed freely |
| `binarysearch`, `insertsort`, `ludcmp`, `minver`, `adpcm_dec`, `adpcm_enc` | The same, but the SNU-RT Benchmark Suite must be acknowledged |
| `cosf`, `cubic`, `deg2rad`, `isqrt`, `rad2deg` | Free without restrictions |
| `fac` | Public domain |
| `bitonic`, `filterbank`, `audiobeam`, `fmref` | MIT |
| `lms` | ISC |
| `pm` | BSD 3-clause |
| `rijndael_dec`, `rijndael_enc` | Two conditions like those of BSD 2-clause, by Brian Gladman |
| `lift` | GPL-3.0-or-later |
| `powerwindow`, `quicksort`, `dijkstra`, `test3` | GPL, without a version |
| `ammunition` | GPL 2 and LGPL 2 |
| `sha` | LGPL, and may be used freely |
| `jfdctint`, `cjpeg_transupp`, `cjpeg_wrbmp` | The Independent JPEG Group's, for any purpose if it is acknowledged |
| `md5` | RSA Data Security's, which must be named |
| `g723_enc` | Sun's, for unrestricted use |
| `gsm_dec`, `gsm_enc` | Any use if the notice stays, by Jutta Degener and Carsten Bormann |
| `huff_dec`, `huff_enc` | Free, but David Bourgin's name must stay in the source |
| `anagram` | May be distributed freely if changes are marked, by Raymond Chen |
| `mpeg2`, `h264_dec` | Free of charge, by the MPEG Software Simulation Group and the ITU. Both warn that commercial video software may need patent licenses. |
| `epic` | Only for education and research. Distribution and commercial use need permission of M.I.T. and the authors. **Not used and not downloaded.** |
| `susan` | Only for research. It must not be sold, and the header must stay. **Not used and not downloaded.** |
