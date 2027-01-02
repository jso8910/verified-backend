# Architecture

**State: the deterministic parts are built, and so is most of the harness in which an LLM writes rules. All rules that the tests use are hand-written. `vb generate` refuses a rule without a stored proof, except with an option for tests.** The only complete rule set by an LLM is from [a practice run](harnesses.md#the-practice-run) on a toy ISA. Of the optimization harness, [the state](harnesses.md#the-state-of-an-optimization) and [a command that lets agents work on it](harnesses.md#starting-an-optimization) are built, but no real LLM has used it yet.

## What it does

The project turns an ISA specification, an ABI and a file of rules into an LLVM backend.

```
ISA specification + ABI ──> target model ──> generator ──> LLVM target ──> LLVM, Clang, LLD
                                 │               ↑
                                 └──> rules ─────┘
                                       ↑
              LLM harnesses ──> prover ┘          (built in part)
```

Everything that follows mechanically from the ISA specification and the ABI is generated. The rest is data: rules that say which instructions carry out an operation. LLMs will write them, and each one must be proved. Until then, the tests use hand-written rules.

## The parts

Every part has a document with the same sections: what it does, how it works, what is trusted, and how to test it.

| Part | Code | Document | State |
|---|---|---|---|
| Target model | `crates/model` | [Target model](target-model.md) | Built |
| Generator | `crates/emit` | [Generator](generator.md) | Built |
| Assembler, disassembler, object files, linker | `crates/emit/templates/MCTargetDesc`, `AsmParser`, `Disassembler`, `LLD` | [Machine code](machine-code.md) | Built |
| Choosing instructions | `Rules.cpp`, `LegalizerInfo.cpp` and others in `crates/emit/templates` | [Instruction selection](instruction-selection.md) | Built |
| Calls, stack frames, branches, delay slots, Clang | `CallLowering.cpp`, `FrameLowering.cpp` and others in `crates/emit/templates` | [Calls and frames](calls-and-frames.md) | Built |
| Rule files, their checks and the random tester | `crates/rules` | [Rules](rules.md) | Built |
| Work list | `crates/rules/src/work_list.rs` | [Work list](work-list.md) | Built |
| Search for rules | `crates/search`, `crates/source-hash` | [Search](search.md) | Finds what one or two instructions can do, and larger patterns for one instruction. `vb run search` makes a run with only these rules. |
| Which registers the compiler may choose | `crates/rules/src/choices.rs` | [Register choices](register-choices.md) | Built. The random tester and a test of the prover follow it. |
| Prover | `crates/prover` | [Prover](prover.md) | Single rules. Of proofs in steps: helper facts, unknown values, cases and steps in between |
| Stored proofs | `crates/proofs`, `crates/source-hash` | [Stored proofs](prover.md#stored-proofs) | Built. The proofs of the hand-written rules are beside their files. |
| LLM harnesses | `crates/harness`, `crates/server`, `crates/runner`, `prompts` | [Harnesses](harnesses.md) | The selection harness: the state of a run, the search that runs first, most tools, the MCP server, the prompts, the runner and [the breakdown of a run](harnesses.md#the-breakdown-of-a-run). In [a practice run](harnesses.md#the-practice-run), Haiku 5.5 covered all required entries of a toy ISA. Tools to run or compare instructions are missing, and only `submit_rule` takes steps for the prover. Of the optimization harness, [the state of an optimization](harnesses.md#the-state-of-an-optimization) is built. It [measures](harnesses.md#measuring-a-submission) and [accepts](harnesses.md#accepting-a-submission) submissions, and [an orchestrator](harnesses.md#leading-an-optimization) can lead agents in it. [`vb run optimization`](harnesses.md#starting-an-optimization) starts one, and writes [its final rules](harnesses.md#the-final-rules-of-an-optimization) with their proofs. |
| Instruction costs | `isa-spec`, `crates/sim`, `crates/rules` | [Instruction costs](instruction-costs.md) | Tables, simulator, the cost of a rule and [the choice of the cheapest rules](instruction-selection.md#applying-rules) built. |
| Changes to LLVM | `llvm/fixed.patch` | [LLVM patch](../llvm/README.md) | Built |
| Simulator | `crates/sim` | [Simulator](simulator.md) | Built |
| Toy ISAs | `crates/toy-isas` | [Toy ISAs](toy-isas.md) | Built |
| Tests of whole programs | `crates/programs`, `crates/cli/tests/mc`, `scripts`, `tests` | [Testing](testing.md) | Built |

The command line, `crates/cli`, only connects them. [The README](../README.md#use) shows its commands. A public ISA goes in `targets()` in `crates/cli/src/lib.rs`. The CLI keeps its unseen registry in [the output guard](testing.md#unseen-isas).

ISA specifications, ABIs, the evaluator and the interface to Z3 are in [isa-spec](https://github.com/jso8910/isa-spec), which has documents of its own.

Pages about the project as a whole:

- [What a proof depends on](trust.md): what must be right for a proof to mean anything, and what no proof covers
- [Decisions](decisions.md): what is decided
- [Questions](questions.md): what is open, and waits for the designer
- [Next steps](next-steps.md): what to build, in which order
- [Progress](progress.md): the log of building them, and what is in progress
- [Deterministic or LLM](deterministic-or-llm.md): who does what
- [Unsupported ISAs and features of C](unsupported.md) and [differences from other LLVM backends](llvm-differences.md)
- [What LLVM's own combine rules are worth](llvm-combine-rules.md): a measurement
- [Where our RV32IM code is slower than Clang's, and why](slowest-places.md): a measurement
- [Attribution](attribution.md)

## How it works

`vb generate` does this for each ISA:

1. **Derive the model.** `crates/model` finds out what each instruction does, and refuses ISAs that the generator cannot handle.
2. **Read the rules**, if there are any. `crates/rules` parses and checks them, and refuses a file that leaves an operation uncovered.
3. **Write the files.** `crates/emit` turns the model and the rules into tables, and fills the values into fixed C++ files.

`scripts/build-llvm.sh` then builds LLVM with the generated directory.

Two principles hold everywhere:

- **Each fact is derived once.** Only `crates/model` looks at what instructions do. The generator reads the model.
- **What changes with the ISA is data.** The C++ is the same for every ISA, apart from names and a few values, so people can review it once.

## What is trusted

`vb generate` asks for a stored proof of each rule. Tests switch this off with `--allow-unproved`. The backend as a whole is not proved. [What a proof depends on](trust.md) lists what stays trusted, how well it is checked, and what no proof covers.

## How to test

`cargo test` tests the Rust code. `scripts/e2e.sh ISA mc` builds LLVM and tests a generated target. See [testing](testing.md).
