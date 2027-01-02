# verified-backend

> **⚠ The benchmarks do not support general claims yet.** The optimization tunes compilers for [a fixed set of programs](docs/testing.md#benchmark-programs), mostly small ones for embedded systems. That is good enough for development. Nobody has checked yet whether they represent the programs that people will compile. **Any report about speed or size must say this**, until [that evaluation](docs/decisions.md#test-programs) is done.

Goal: given an ISA specification and an ABI, produce an LLVM backend. Rust code generates everything that follows mechanically from the inputs. An LLM supplies the rest as rules and instruction sequences, and each one is proved before it is accepted.

**Work in progress.** What exists:

- **The deterministic parts:** `vb generate` writes complete LLVM targets for RV32IM, ARM7TDMI, OpenRISC, Lanai and four toy ISAs. Their compilers pass [many tests](#what-is-tested).
- **The prover** decides with Z3 whether a rule is right for all inputs. 643 of the 644 hand-written rules, which are for tests, are proved.
- **Rules without hand-written ones for all four real ISAs.** A search finds most of them by itself, and [an LLM writes what it leaves open](docs/harnesses.md#three-real-isas): on RV32IM, 36 of 650. Every rule is proved. Haiku 5.5 did this for a few cents for each ISA.
- **The harness in which an LLM makes the generated code faster.** It has run on all four ISAs, [first on RV32IM](docs/harnesses.md#the-first-real-run-rv32im). A [comparison of three models](docs/harnesses.md#three-models-compared-on-rv32im) is in progress. With these rules, every one of GCC's torture tests that compiles gives the right result, and no proved rule has given a wrong program.

What is missing:

- **A test with [an ISA that the tool has not seen](#an-isa-that-the-tool-has-not-seen).** The four ISAs were used to build the tool.
- Speed and size like those of a mature compiler. With the rules of the first optimization run on RV32IM, programs needed [11% more cycles than with Clang](docs/harnesses.md#the-first-real-run-rv32im) at `-O2`, and 16% more bytes at `-Os`. On OpenRISC, they need about as many cycles as with GCC, but 22% more bytes.
- A check that the benchmarks represent real programs, and the final measurement with programs that no agent has seen.

Start with [the architecture](docs/architecture.md), which links to a page about each part.

## Why: compilers for one purpose

**This is a goal, not a result.** If a compiler backend is easy to generate, nobody has to share one that is a compromise for all programs. The same CPU could have several, each optimized for a different kind of work, such as signal processing or control code. Each could then make faster code for its own programs than a general one.

A specialized compiler can make other programs slower, but its rules cannot make them wrong, because each rule must be proved for all inputs before it is used. This holds for the rules only. The rest of the backend is [trusted and tested, not proved](docs/prover.md#what-is-trusted).

A [profile](docs/decisions.md#test-programs) will choose the kind of work, and [an experiment](docs/next-steps.md#future-experiments) will test the idea. Version 1 is for 32-bit integer CPUs, so work that needs floating-point or vector instructions, such as inference, has to wait.

## A few combine rules do nearly all of the work

**Most of the rules with which LLVM improves code in its RISC-V backend did nothing for our test programs.** We switched them off in Clang 23.1.7 for RV32IM, with GlobalISel:

- Of the 266 combine rules before legalization, 228 changed no program when they were switched off alone.
- With only ten of these 266, programs needed 0.3% more cycles than with all. Without any combine rules in the backend, they needed 9% more.
- Rules can depend on each other. Without one of them, programs are 10% slower. If a second one is missing too, nearly nothing changes.

So an efficient backend may need less work than it seems, except for the last 5 to 10% of performance. That is an interpretation, not a result: this is one ISA with about 30 mostly small programs, and the ten rules were chosen with the same programs. Clang's usual way for RISC-V, which doesn't use GlobalISel, needs 30% more cycles without its combines. [All numbers and limits](docs/llvm-combine-rules.md).

## Which LLM writes the best rules

**Sonnet 5.6 was about as good as Opus 5.6, for about a quarter of the price.** Three models improved the same 650 proved rules for RV32IM, in two runs each. Every new rule was proved before it was used, and GCC's torture tests found no wrong program.

| Mean of two runs | Cycles at `-O2` | Bytes at `-Os` | Cycles, hidden programs | Bytes, hidden programs | Cost of one run |
|---|---|---|---|---|---|
| Haiku 5.5 | -1.9% | -1.7% | -0.9% | -1.0% | $0.31 |
| Sonnet 5.6 | -5.8% | -4.7% | -3.3% | -4.6% | $13.44 |
| Opus 5.6 | -5.4% | -5.3% | -3.0% | -4.5% | $47.79 |

- The LLMs got measurements of one half of the benchmark. The hidden programs are the other half, which was measured once, after all runs. The rules help there too, but save fewer cycles.
- Much of the gain of Sonnet and Opus comes from removing three bad rules, not from writing new ones.
- **The limits:** two runs are few, and those of Opus differ by 3.5 percentage points. It is one ISA, and the benchmark has mostly small programs with short loops. [All numbers](docs/harnesses.md#three-models-compared-on-rv32im).

## An ISA that the tool has not seen

A tool that only works for the ISAs that it was built with has not reached the goal. So MicroBlaze is kept back as a test.

- **There are no results yet,** and its specification is not written.
- Its manual, specification, test details and failures are not used to build or change the tool. [The rules and all exceptions](docs/decisions.md#the-isa-that-nobody-used) are public.
- The tool stays the same because of the results. This section will give the commit of the tool that the runs used. If the tool changes later because of MicroBlaze, the results from before stay here, and MicroBlaze no longer counts as unseen.
- **The limit:** LLMs probably know MicroBlaze and its GCC backend from their training. So it is new for the tool, but not for the models. The toy ISAs are new for the models, but were used to build the tool.

## Where to read more

- What is decided, what is open and what to build next: [decisions](docs/decisions.md), [questions](docs/questions.md) and [next steps](docs/next-steps.md)
- ISA and ABI definitions: [isa-spec](https://github.com/jso8910/isa-spec)
- What is deterministic, and what an LLM does: [overview](docs/deterministic-or-llm.md)
- How rules are written: [rule files](docs/rules.md)
- What the generator refuses, and why: [unsupported ISAs and features of C](docs/unsupported.md)
- What is different from other LLVM backends: [differences](docs/llvm-differences.md)
- Working rules: [AGENTS.md](AGENTS.md)
- Sources: [attribution](docs/attribution.md)

## Use

```sh
cargo run -p cli -- model rv32im     # print what the generators know about a target
scripts/e2e.sh rv32im model          # compare that with the expected model
cargo run -p cli -- check-rules toymin tests/unproved-rules/toymin.rules   # test hand-written rules
cargo run -p cli -- work-list toymin tests/unproved-rules/toymin.rules     # what they do not cover
cargo run -p cli -- find-operations or1k   # what one instruction can do
cargo run -p cli -- prompt toymin "a constant"    # what an agent of the selection harness gets
cargo run -p cli -- prove toymin tests/unproved-rules/toymin.rules --seconds 60   # prove them
cargo run -p cli -- generate DIR rv32im or1k    # write LLVM targets to DIR
scripts/e2e.sh rv32im mc             # build LLVM with the targets and test them
```

The OpenRISC compiler needs [a chip with some optional instructions](docs/unsupported.md#openrisc-chips-without-optional-instructions), which an OR1200 with default settings does not have.

`cargo run -p cli -- list` prints the public ISAs. After an intended change of a model, read the difference and run the second command again with `--update`.

`generate` writes a complete target for LLVM, Clang and LLD: assembler, disassembler, linker support and C compiler. The parts of a target are listed in [llvm/README.md](llvm/README.md). The compiler needs rules for the target's instructions. The rules of finished runs are in [rules/](rules), with [the proofs of the prover from then](docs/harnesses.md#the-state-of-a-run). [Hand-written rules](tests/unproved-rules) for tests have [stored proofs](docs/prover.md#stored-proofs) beside them. `generate` needs `--rules DIR --allow-hand-written` for them, and `--allow-unproved` too for OpenRISC, where one rule has no proof.

**Use `-fomit-frame-pointer` with the compiler, together with `-O2` or `-Os`.** Clang leaves out frame pointers by itself only for processors in a list of its own, and generated targets are not in it. Without the option, each function sets up a frame pointer, which costs time, size and a register. All [measured programs](docs/harnesses.md#measuring-a-change) are compiled with it.

A command that names an unseen ISA prints only `passed` or `not passed` and
returns the matching exit status. This also applies to `work-list --json`.
`--show-unseen-details` is the option for authorized readers. It
prints the warning before any details. `generate` writes an unseen target only to
`target/unseen-isa`, and refuses it with `--rules`. The public end-to-end script
hides everything about them, but cannot build a compiler for them yet.
See [unseen ISA tests](docs/testing.md#unseen-isas).

## What is tested

Only the rules of a generated target are proved. Everything else is tested. `scripts/e2e.sh ISA mc` builds LLVM, which takes long the first time, and then runs these tests:

- **Assembler, disassembler and linker:** random instructions and values, compared with the ISA's syntax table and the ABI's relocations, and with an independent assembler if there is one. Hand-written cases are in [tests/asm](tests/asm).
- **Calls:** random C calls, compared with the ABI.
- **Instruction selection and stack frames:** random functions in LLVM's languages, run in a simulator.
- **C programs:** [small programs](tests/c), one for each topic, [GCC's torture tests](tests/gcc-torture), [TACLeBench](tests/tacle-bench) and [libraries of real devices](tests/device-libraries) at four optimization levels, and [Embench](tests/embench) at two. They run in the simulator, and for RV32IM, OpenRISC and ARM also in QEMU.

The simulator uses the same ISA specification as the generator. It finds mistakes in the generator, but not in the specification. QEMU can find both.

The model comes from the ISA specification and the ABI, which are trusted. Claims about all operand values are checked with Z3, and tests compare the model with runs of single instructions. The code that derives the model is tested, not proved.
