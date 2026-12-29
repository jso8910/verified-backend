# Next steps

The deterministic parts are built and tested. What is missing is the part that gives the project its purpose: an LLM that writes the rules, and a prover that decides whether to use them. This page says what to build, in which order, and how to know that each step is done. The designs are on pages of their own.

[Decisions](decisions.md) has what is already decided. What is not marked as decided, there or here, is Claude's proposal, and an open question until the designer approves it. [Questions](questions.md) lists what is open, and [progress](progress.md) what is in progress.

| Step | Result | Design | Needs |
|---|---|---|---|
| [1. Operands that must differ](#1-operands-that-must-differ) | ARM can multiply | Below | |
| [2. Prover](#2-prover) | Rules can be proved, and proved rules need no `--allow-unproved` | [Prover](prover.md) | 1 |
| [3. Work list](#3-work-list) | The tool says exactly what the LLM still has to write | [Work list](work-list.md) | |
| [4. Selection harness](#4-selection-harness) | LLMs can submit selection rules, and nothing else | [Harnesses](harnesses.md#selection-harness) | 2, 3 |
| [5. First experiments](#5-first-experiments) | A backend whose rules all come from an LLM, with measurements | Below | 4 |
| [6. Optimization harness](#6-optimization-harness) | Faster code for each ISA: larger patterns and `combine` rules | [Harnesses](harnesses.md#optimization-harness) | 2, 5 |

## What exists already

- **The rule format** and its parser, in `crates/rules`. See [rule files](rules.md).
- **The meaning of every operation** in a rule, in `operation.rs`, as `isa-spec` expressions. The instructions have such expressions too, so both sides of a rule can go to Z3.
- **A random tester**, `vb check-rules`. It is a quick filter before a proof, and its error messages show the kind of counterexample that the LLM should see.
- **A list of missing operations**, `RuleSet::missing`.
- **Hand-written rules** for all eight ISAs, in [tests/unproved-rules](../tests/unproved-rules). They are the first test of the prover: it should prove them, or find mistakes in them.

## 1. Operands that must differ

Some instructions forbid the same register in two places. On the ARM7TDMI, `mul` must not have `Rd` = `Rm`, and `RdHi`, `RdLo` and `Rm` of `mull` must all differ (manual 4.7.1 and 4.8.1). `isa-spec` cannot say this yet, and accepts such instructions as valid.

This design is decided (28 December 2026). The restriction belongs to the instruction, so it goes in the ISA specification and [not in the rules](decisions.md#rule-files-).

1. **`isa-spec`:** a condition that two fields differ, used by ARM's multiplications. Encodings that break it are not instructions.
2. **Generator:** marks the result `@earlyclobber`. LLVM's register allocator then never gives it the register of an input. This is slightly stricter than ARM needs, and LLVM's ARM backend does the same. The generator sometimes reuses the register of an input for a result on purpose, and must not do that here.
3. **Rule check:** refuses a rule that forces two such operands into one register, for example by naming the same fixed register for both.
4. **Random tester and prover:** leave out assignments of registers that cannot happen.

**Done when** the ARM rules have `mul`, `mulhu` and `mulhs`, all ARM checks pass, and a test shows that a rule which forces equal registers is refused.

## 2. Prover

[Its design](prover.md) says what it must prove, and how to test it.

**Done when** every hand-written rule is proved, or listed with the reason why not, and the time for each proof is measured. The default timeout comes from these times.

## 3. Work list

[Its design](work-list.md) makes the list depend on the ISA.

**Done when** the tool finds, without help, that OpenRISC can rotate and that Lanai can count ones and zeros, and compiled programs use these instructions. Also, a set of rules without required entries compiles all test programs, and removing any needed rule from it adds an entry.

## 4. Selection harness

[Its design](harnesses.md) covers both harnesses. This step builds the parts that both share, the [search](harnesses.md#the-search-runs-first) and the [selection harness](harnesses.md#selection-harness).

**Done when** the scripted client completes a toy ISA, and tests show that wrong, unproved and malformed submissions never reach the rules, also after a stop and restart. A run that reaches a rate limit continues without help, and one that reaches its budget stops.

## 5. First experiments

These are full runs. The agent that develops the tool runs them, but only when the designer tells it to (decided on 28 December 2026). When everything is ready, it says so, proposes the runs with a token budget for each, and waits. It runs them itself so that it sees all output. Afterwards it analyses the results, the logs and the [reports from agents](harnesses.md#reports-from-agents), and summarizes them for the designer.

1. **`toymin`**, the smallest ISA. This tests the harness more than the LLM.
2. **The other toy ISAs.** They were invented for this project, so no LLM can remember a backend for them. The hand-written rules are public, though, and later models could have seen them.
3. **RV32IM, OpenRISC, Lanai and ARM.** Compare with the hand-written rules, and RV32IM also with LLVM's own backend.
4. **[MicroBlaze](decisions.md#the-isa-that-nobody-used), an ISA that nobody used while building the tool.** This is the real test of the goal. Do not look at its results while changing the tool.

The LLM must not see the hand-written rules of the ISA that it works on, and [a run uses only its own rules](decisions.md#a-run-uses-only-its-own-rules).

Measure for each run: how much of the work list is proved, unknown or missing, the number of attempts for each rule, tokens, cost and time, whether all program tests pass, and the size and speed of Embench. Repeat runs, because an LLM's answers vary. The comparison is what [the search](harnesses.md#the-search-runs-first) finds without an LLM. It shows what the LLM adds.

To add an ISA today, someone has to write its specification in Rust, and add it to `targets()` in `crates/cli/src/lib.rs`. Whether an LLM may also draft the specification is a separate question. No proof could check it, because every proof starts from it.

## 6. Optimization harness

[Its design](harnesses.md#optimization-harness) includes the [experiment](harnesses.md#experiment-areas-or-a-message-board) that compares two ways for agents to work at the same time.

**Done when** a run on RV32IM and one on ARM improve programs that the agents never saw, compared with the result of the selection harness, and all program tests still pass. Tests show that a proved rule waits or is switched off when costs change, that two agents cannot overwrite each other's rules, and that the two example rules in [Costs](harnesses.md#costs) do not loop.

## Smaller improvements

These do not block anything above, except that step 1 needs the first:

- The generator writes invalid TableGen if a rule has two results or temporary values that need `@earlyclobber`. TableGen refuses the space after the comma. No hand-written rule needs this yet.
- Every function sets up a frame pointer, although most do not need one.
- `loops_goto` at `-Os` became slower with the combiner on `toyshort` and `toyflags`, for unknown reasons.
- Loads could be part of larger patterns, for ISAs with arithmetic on memory.
- A model of the CPU's timing, inline assembly and debug information.

## Future wishes

Ideas of the designer for later. Nobody works on them now, and they need a design first.

- **A tool that finds the costs of instructions** (29 December 2026). The user describes a processor, for example by its name or the repository with its code, and an LLM agent answers with the timing of each instruction. Today, [the designer defines these numbers](decisions.md#combining-).
- **Rules that jump over their own instructions** (29 December 2026). Only the last instruction of a rule may jump. Look at this again if many ISAs lack rules for minimum, maximum or `select`, which such a jump could write on an ISA without conditional instructions. The prover would have to follow both ways.

## Future experiments

- **Two profiles for the same ISA** (29 December 2026). Generate one backend for each of two [profiles](decisions.md#test-programs), and test both on the hidden programs of both. This shows whether a specialized compiler is really better at its own kind of work, and how much it loses on the other. It needs enough programs of both kinds, the profiles and the optimization harness.
