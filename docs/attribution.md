# Sources and attribution

- Jason Rosenzweig proposed the project: an LLM-guided compiler backend whose rules are each formally verified, built through a restricted tool. They made the decisions in [decisions.md](decisions.md).
- Claude planned the generator and coordinates its implementation. Claude and Gemini, through the agy command-line tool, implement separate units. Each pull request names its author.
- Claude wrote the initial documentation and the list of LLVM backend parts that the decisions answer.
- The toy ISAs, random ISA generator and rejected ISAs in [crates/toy-isas](../crates/toy-isas) were invented for this project. Gemini wrote them through the agy command-line tool, and Claude restructured them and rewrote the tests.
- [LLVM](https://llvm.org), Apache-2.0 with LLVM exceptions. The backend structure that this project targets. [llvm/fixed.patch](../llvm/fixed.patch) modifies LLVM, Clang and LLD 23.1.7 and has the same license. The test target in [llvm/test/dummy](../llvm/test/dummy) follows the structure of LLVM's Lanai target and LLD's MSP430 code. Claude wrote both. The machine numbers already in use were checked against `include/elf/common.h` in GNU binutils.
- The rule format and [crates/rules](../crates/rules) were written for this project by Claude, as were the stand-in rules in [tests/unproved-rules](../tests/unproved-rules) for toymin, OpenRISC, Lanai and ARM. Gemini wrote those for the other ISAs, through the agy command-line tool. The pattern notation is that of Lisp, which LLVM's TableGen patterns and Cranelift's ISLE also use.
- The model tests, the machine-code tests and the rule tester use [rand](https://github.com/rust-random/rand), and the command line uses [anyhow](https://github.com/dtolnay/anyhow). Both are under MIT or Apache-2.0.
- [Z3](https://github.com/Z3Prover/z3), MIT license, answers the solver queries, through the `isa-spec` repository.
- The sampler in `crates/model` mixes numbers with SplitMix64: Guy L. Steele Jr., Doug Lea and Christine H. Flood, [Fast Splittable Pseudorandom Number Generators](https://doi.org/10.1145/2660193.2660195), OOPSLA 2014. The constants are those of Sebastiano Vigna's public-domain version.
- The C++ templates in [crates/emit](../crates/emit) were written for this project by Claude. The assembly parser started as a longer version by Gemini. They use LLVM's interfaces, and follow the structure of LLVM's Lanai target and of LLD's MSP430 code. The way that the linker finds the high part for a low part follows the RISC-V psABI and LLD's RISC-V code.
- The Clang templates in [crates/emit/templates/Clang](../crates/emit/templates/Clang) follow Clang's Lanai, RISC-V and ARM targets. Gemini wrote them through the agy command-line tool, and Claude shortened and tested them.
- The GlobalISel target scaffolding templates and generator in [crates/emit](../crates/emit) follow LLVM's RISCV, Lanai and M68k targets, and were written by Gemini through the agy command-line tool.
- The rule tables were written for this project by Gemini, through the agy command-line tool, and Claude, who rewrote the C++ that applies them.
- Call lowering in [crates/emit](../crates/emit) follows LLVM's `RISCVCallLowering`, `ARMCallLowering` and `M68kCallLowering`. Gemini wrote a first version through the agy command-line tool, and Claude rewrote most of it and its tests.
- Instruction selection, legalization, branches and the placement of words near the code were written for this project by Claude. They use the interfaces of LLVM's GlobalISel and `BranchRelaxation`. The idea of words between the instructions follows LLVM's constant island passes, but shares no code with them.
- The combiner applies the rules in LLVM's `Combine.td`. Claude wrote the pass, which follows LLVM's `RISCVPreLegalizerCombiner`.
- Stack frames, spills, copies and the delay slot filler were written for this project by Claude. They use the interfaces and default code of LLVM's `TargetFrameLowering` and register scavenger.
- [crates/sim](../crates/sim) was written for this project by Gemini, through the agy command-line tool, and Claude, who simplified it and rewrote the tests. It reads programs with [`object`](https://github.com/gimli-rs/object), Apache-2.0 OR MIT.
- The programs in [tests/c](../tests/c) were written for this project by Gemini, through the agy command-line tool, and Claude, who fixed and checked them. `sha256.c` follows FIPS 180-4. The system calls in `tests/c/qemu` have the numbers of Linux. Claude wrote them.
- [Embench](https://github.com/embench/embench-iot), GPL-3.0-or-later, by Embecosm, the University of Bristol and others. The tests download and run it, and this repository contains none of it. Claude wrote the small C library for it in [tests/embench](../tests/embench).
- [QEMU](https://www.qemu.org), GPL-2.0, runs test programs if it is installed. It is an independent check of the ISA specifications.

Background only, nothing copied:

- Florian Drescher and Alexis Engelke, [Synthesizing Instruction Selection Back-Ends from ISA Specifications Made Practical](https://db.in.tum.de/~drescher/paper-isel-syn.pdf). Synthesized, solver-checked GlobalISel rules for AArch64 and RISC-V.
- Michael McLoughlin et al., [Scaling Instruction-Selection Verification against Authoritative ISA Semantics](https://doi.org/10.1145/3764383), OOPSLA 2025. Verification of Cranelift's instruction selection rules.
