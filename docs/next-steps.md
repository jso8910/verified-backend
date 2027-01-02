# Next steps

The deterministic parts are built and tested. What is missing is the part that gives the project its purpose: an LLM that writes the rules, and a prover that decides whether to use them. This page says what to build, in which order, and how to know that each step is done. The designs are on pages of their own.

[Decisions](decisions.md) has what is already decided. What is not marked as decided, there or here, is Claude's proposal, and an open question until the designer approves it. [Questions](questions.md) lists what is open, and [progress](progress.md) what is in progress.

| Step | Result | Design | Needs |
|---|---|---|---|
| [1. Operands that must differ](#1-operands-that-must-differ) | ARM can multiply. Built | Below | |
| [2. Prover](#2-prover) | Rules can be proved, and proved rules need no `--allow-unproved`. Built | [Prover](prover.md) | 1 |
| [3. Work list](#3-work-list) | The tool says exactly what the LLM still has to write | [Work list](work-list.md) | |
| [4. Selection harness](#4-selection-harness) | LLMs can submit selection rules, and nothing else | [Harnesses](harnesses.md#selection-harness) | 2, 3 |
| [5. First experiments](#5-first-experiments) | A backend whose rules all come from an LLM, with measurements | Below | 4 |
| [6. Optimization harness](#6-optimization-harness) | Faster code for each ISA: larger patterns and `combine` rules | [Harnesses](harnesses.md#optimization-harness) | 2, 5 |
| [7. Is a peephole step worth it?](#7-is-a-peephole-step-worth-it) | A measurement. Nothing gets built | Below | 6 |

## What exists already

- **The rule format** and its parser, in `crates/rules`. See [rule files](rules.md).
- **The meaning of every operation** in a rule, in `operation.rs`, as `isa-spec` expressions. The instructions have such expressions too, so both sides of a rule can go to Z3.
- **A random tester**, `vb check-rules`. It is a quick filter before a proof, and its error messages show the kind of counterexample that the LLM should see.
- **[The work list](work-list.md)**, `vb work-list`: what the rules do not cover, for all constants, and which rules and instructions cannot be used.
- **Hand-written rules** for all eight ISAs, in [tests/unproved-rules](../tests/unproved-rules). They are the first test of the prover: it should prove them, or find mistakes in them.

## 1. Operands that must differ

**State: built.** Some instructions forbid the same register in two places. On the ARM7TDMI, `mul` must not have `Rd` = `Rm`, and `RdHi`, `RdLo` and `Rm` of `mull` must all differ (manual 4.7.1 and 4.8.1).

This design is decided (28 December 2026). The restriction belongs to the instruction, so it is in the ISA specification and [not in the rules](decisions.md#rule-files-).

1. **`isa-spec`** has a condition that fields differ, `fields_differ`. An encoding that breaks it is not an instruction, so [the assembler and disassembler](machine-code.md#how-it-works) refuse it and the simulator stops.
2. **The generator** marks the result `@earlyclobber`. LLVM's register allocator then never gives it the register of an input. This is slightly stricter than ARM needs, and LLVM's ARM backend does the same. The generator sometimes reuses the register of an input for a result on purpose, but not here.
3. **The rule check** [refuses a rule](rules.md#what-the-tool-works-out-itself) that forces two such operands into one register.
4. **The random tester** leaves out assignments of registers that cannot happen. The prover and the generator take this from `registers.rs` in `crates/rules`. The tester does not use that file. It follows [`choices.rs`](register-choices.md), so that it does not repeat a mistake of the prover ([decision](decisions.md#the-random-tester-and-the-choice-of-registers)).

## 2. Prover

[Its design](prover.md) says what it must prove, and how to test it.

**Done when** every hand-written rule is proved, or listed with the reason why not, and the time for each proof is measured. The default timeout comes from these times.

## 3. Work list

**State: built.** The list says at each entry [what one instruction can do](work-list.md#what-one-instruction-can-do).

**Done when** the tool finds, without help, that OpenRISC can rotate and that Lanai can count ones and zeros, and compiled programs use these instructions. Also, a set of rules only for required entries compiles all test programs, and removing any needed rule from it adds an entry (built).

## 4. Selection harness

[Its design](harnesses.md) covers both harnesses. This step builds the parts that both share, the [search](harnesses.md#the-search-runs-first) and the [selection harness](harnesses.md#selection-harness).

**Done when** the scripted client completes a toy ISA, and tests show that wrong, unproved and malformed submissions never reach the rules, also after a stop and restart. A run that reaches a rate limit continues without help, and one that reaches its budget stops.

## 5. First experiments

These are full runs. The agent that develops the tool runs them, but only when the designer tells it to (decided on 28 December 2026). When everything is ready, it says so, proposes the runs with a token budget for each, and waits. It runs them itself so that it sees all output. Afterwards it analyses the results, the logs and the [reports from agents](harnesses.md#reports-from-agents), and summarizes them for the designer.

The plan below is only about the selection harness, and was decided on 29 December 2026. The optimization harness gets a plan of its own for models before step 6, because its tasks are different. The main goal is to show that the tool works for any ISA. How cheap it can be comes second. Comparing models only serves to choose one.

### Stages

Each stage starts only when the designer says so, after seeing the results of the one before, with a proposed token budget for the next.

1. **Only the search, without an LLM,** on all eight ISAs. Report how many entries are left for each ISA. If few are left, propose fewer runs. This is also the baseline that shows what the LLM adds. On 30 December 2026, the designer ordered it for toyshort, toymin, toymixed, toyflags, RV32IM and OpenRISC, as soon as [#81](https://github.com/jso8910/verified-backend/pull/81) is merged. Lanai and ARM follow after they are measured, with an order of their own.
2. **`toymin` once with Haiku 5.5** ([done](harnesses.md#the-practice-run) on 30 December 2026), to test the harness: a practice run, whose results do not count. It shows whether agents understand the instructions, and where they get stuck. The designer allowed this one run on 30 December 2026 (Q224), as soon as two changes are merged: those to the runner (Q200 to Q205), and the answers about the harness (Q198, Q206, Q215, Q218).
   - **Entries:** all 54 required ones of the work list (24 for selection, 30 for frames), also those that the search could solve.
   - **Budget:** at most 5 million weighted tokens for everything together, which is 0.50 dollars at API prices, and at most 150,000 for each entry.
   - **Settings:** medium effort, which is the default of Haiku 5.5, and four agents at once. A new agent tries each entry that is still open once more, as decided.
   - **Afterwards:** Claude reads the whole log, and reports what agents misunderstood, which entries are unsolved and why, and what each entry cost. Changes to the prompts are only proposed.
3. **Three small runs** ([done](harnesses.md#the-three-small-runs) on 30 December 2026; changed on 30 December 2026, passed on by vb-advisor). The search finds nearly everything: [with its larger patterns](harnesses.md#the-run-with-only-the-search), no required entry is left on five of six ISAs, and 6 on toymin. So these runs replace the 18 that were planned, with Haiku, Sonnet and Opus three times each on two ISAs.
   - **One with Haiku 5.5 and one with Opus 5.6, on `toymin`,** where the search leaves the most open. They show whether an LLM can fill real gaps. They do not wait for ARM ([decided](decisions.md#order-of-the-work-and-long-tests) on 30 December 2026). [Which entries get an agent](decisions.md#the-search-inside-a-run) is decided.
   - **One with Haiku 5.5 without the search, on an ISA other than toymin.** It shows what the search is worth, and whether an LLM could manage alone. It is prepared first.
   - **Two more on `toymin`, with Sonnet 5.6,** with medium and with low effort (ordered by the designer on 30 December 2026, 22:35), and [a comparison of all four](harnesses.md#four-runs-on-toymin-compared). Both are done.
   - **The three runs** (Q323, decided and ordered on 30 December 2026). The first starts as soon as everything it needs is merged, the other two as soon as [#97](https://github.com/jso8910/verified-backend/pull/97) is merged too:

     | | Run 1 | Run 2 | Run 3 |
     |---|---|---|---|
     | Model | Haiku 5.5 | Haiku 5.5 | Opus 5.6 |
     | ISA | OpenRISC | `toymin` | `toymin` |
     | Search first | no | yes | yes |
     | Entries | all 54 required ones | about 21: 6 required, and 15 optional for which nothing fits in all cases | the same as run 2 |
     | Budget, weighted tokens | 5 million | 5 million | 5 million |
     | At most, at API prices | 0.50 dollars | 0.50 dollars | 20 dollars |

     Everything else is as in [the practice run](harnesses.md#the-practice-run): medium effort, four agents at once, at most ten entries for each, two attempts, 150,000 weighted tokens for each entry, and 60 seconds for each proof. OpenRISC is a real ISA, but LLVM has no backend for it, so a model can copy less from memory.
   - One run of each kind shows no differences between models for certain. **The large comparison of models moves to phase C,** where they matter more.
4. **One run on each of the four real ISAs** (RV32IM, ARM, OpenRISC and Lanai), with the search first (Q324, 30 December 2026, passed on by vb-advisor). The toy ISAs are left out. Each run is also [compared with a mature compiler](decisions.md#compared-with-other-compilers). A run is repeated only if its result looks strange. The model is Haiku, because Opus covered no entry in the third small run that Haiku did not in the second (Q325, the same day). Stage 5 uses what the large comparison of models in phase C shows.
   - **Ordered by the designer on 31 December 2026:** RV32IM, OpenRISC and Lanai, each once and one after the other. They start as soon as everything that they need is merged, and [the questions to three Haiku 5.5](decisions.md#what-the-prompt-says) show no serious problem. ARM follows as soon as its search works in main.
   - **ARM was ordered on 31 December 2026,** by the designer's own message (Q458): one run without a choice for larger patterns, and with 3,000 seconds for each pattern, so that it stops after its search. The result of the search is written down. If nothing is wrong with it, the same run continues and takes all larger patterns. The rest is as in the other three runs, with the entries that the search leaves open. All of its output is analysed.
   - **Settings:** at most 5 million weighted tokens for each run, and the entries that the search leaves open. Everything else is as in run 2.
   - **[RV32IM, OpenRISC and Lanai are done](harnesses.md#three-real-isas)** (31 December 2026): all 54 required entries are covered on each, and 105, 104 and 97 of all 105. The hidden half was drawn before anybody measured these rules. No program was compiled with them yet.
   - **If a result looks strange,** the designer is asked before the run is repeated.
5. **⚠ MicroBlaze is our unseen test ISA. If you develop the tool, stop here. Reading this makes the test worthless.** Only the author and the reviewer of its specification may continue, and later whoever analyses the runs. [The rules](decisions.md#the-isa-that-nobody-used).

   **The same model, three times on MicroBlaze**, which nobody used while building the tool. This is the real test of the goal. The tool does not change because of the results. Compare the benchmark programs also with [GCC's backend](decisions.md#the-isa-that-nobody-used).

No LLM can remember a backend for the toy ISAs, because they were invented for this project. Their hand-written rules are public, though, and later models could have seen them.

**Proposal, not decided yet: a second unseen ISA,** besides MicroBlaze (29 December 2026). An agent that never worked on the tool invents it, after the tool is frozen for the final runs. Then neither the tool nor the models can know it. It must be as difficult as a real one, and use only what the tool claims to support. Claude asks the designer about it with the plan for the final runs.

### Rules for all runs

- The LLM must not see the hand-written rules of the ISA that it works on, and [a run uses only its own rules](decisions.md#a-run-uses-only-its-own-rules).
- One model for each run, with its exact ID, and the same effort level for all models. The log has these and the version of Claude Code.
- All models start with the same open entries, because the search finds the same rules. They are compared entry by entry. Every run is reported, also failed ones. Three runs show how much results vary, but not small differences.
- The cost is recorded after each solved entry, so that models can be compared at any budget.

### What to evaluate

[`vb breakdown`](harnesses.md#the-breakdown-of-a-run) prints what the log of a run has of this. The tasks are evaluated separately, not only as one total:

- by kind: constants, loads and stores, comparisons and branches, frames and copies, arithmetic, and operations that the ISA has no instruction for
- required and optional entries
- by difficulty: the number of instructions in the shortest known solution

For each: entries solved, attempts, cost, and quality compared with the hand-written rule, where there is one. MicroBlaze has none. The report gives counts, not only percentages, because some groups are small.

For each run also: how much of the work list is proved, unknown or missing, tokens and time, whether all program tests pass, and the size and speed of [the benchmark programs](testing.md#benchmark-programs), with [the warning about them](../README.md).

### Is a cheaper model first worth it?

The large comparison of models has the data for this, without extra runs (decided on 29 December 2026). It was part of stage 3, and is [in phase C](#stages) since 30 December 2026. For each kind of task, compare starting with Haiku and moving up with starting with Sonnet:

- **Expected total cost**, including failed attempts. A high failure rate alone does not matter: at the same number of tokens for each entry, Haiku costs 10 to 20 times less than Sonnet, so solving about 1 entry in 10 could already pay for itself. A failed attempt can use more tokens than a successful one, up to the limit, so use the measured numbers.
- **Time.** Failed attempts take time too.
- **Quality of the rules.** The stronger model never sees an entry that Haiku solved badly.

The answer can differ by kind. Haiku might be good at constants and fail at comparisons, and would then start only the constants. The groups are small, so the result is a first estimate. It also assumes that the stronger model does as well after a failed attempt as from the start.

### Costs of the models

Dollars for a million tokens, from [Anthropic's price list](https://platform.claude.com/docs/en/about-claude/pricing) on 29 December 2026. Check it again before the runs.

| Model | Input | Output | Read from the cache | Write to it, 5 minutes | Write to it, 1 hour |
|---|---|---|---|---|---|
| Haiku 5.5, prompts up to 100,000 tokens | 0.10 | 0.50 | 0.01 | 0.125 | 0.20 |
| Haiku 5.5, longer prompts | 0.50 | 2.50 | 0.05 | 0.625 | 1 |
| Sonnet 5.6 | 2 | 10 | 0.10 | 2.50 | 4 |
| Opus 5.6 | 4 | 20 | 0.20 | 5 | 8 |

- **The weights of the budget depend on the model.** Input is 1 and output 5 for all three. Reading from the cache is 0.05 for Opus and Sonnet, and 0.1 for Haiku. Writing to it is 1.25 if it is kept for 5 minutes, which is [the default for our agents](decisions.md#the-runner), and 2 for an hour.
- **Models are compared in dollars at these prices**, not in weighted tokens. Input and output cost 20 times more with Sonnet than with Haiku, and 40 times more with Opus. Reading from the cache costs 10 and 20 times more.
- **Haiku's conversations must stay under 100,000 tokens.** A longer prompt costs 5 times more, and tokens from the cache count too. [Compaction](harnesses.md#budget-rate-limits-and-context) starts at 150,000, and Claude Code's setting cannot go below 100,000. Check whether that is enough. If not, propose a solution.

To add an ISA today, someone has to write its specification in Rust, and add it to `targets()` in `crates/cli/src/lib.rs`. Whether an LLM may also draft the specification is a separate question. No proof could check it, because every proof starts from it.

### Before the specification of MicroBlaze

Decided on 29 December 2026. This work comes after phase A. It needs no knowledge of MicroBlaze, and [nobody who does it may look at any](decisions.md#who-may-see-what).

- [The protection of the unseen ISA](decisions.md#the-warning): the output of the tool, the folders and the test for the warning.
- [Two new effects in `isa-spec`](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away): a register or flag that gets an unknown value, and a load whose value is thrown away. Estimate the work for both first.
- [Let LLVM move instructions if it is safe](decisions.md#may-llvm-move-such-instructions). Measure the gain and propose how first. Not urgent.

## 6. Optimization harness

[Its design](harnesses.md#optimization-harness) includes the [experiment](harnesses.md#experiment-areas-or-a-message-board) that compares two ways for agents to work at the same time.

**`combine` rules must keep [one value, one calculation](decisions.md#one-value-one-calculation):** a value that the replacement uses twice must not be calculated again by different selection rules.

[Areas are checked](decisions.md#areas-of-the-optimization-harness), by the server and by the orchestrator, and [attacks](decisions.md#attacks-on-the-harness) test that.

### Proposal: `search_sequence` also searches for operations

An idea of the designer from 29 December 2026, for the plan of this step. Not decided, and nothing is built for it. Today, `search_sequence` is planned only for instructions. It could also find or complete `combine` rules, which replace LLVM's operations by others: "`x * 10` with only shifts and additions", or the two constants in `(x << ?) + (x << ?)`. The answer compares the costs of both sides with the current selection rules.

**Benefit:**
- One such rule helps all programs and works with every selection rule. On RV32IM, `x * 10` costs 4 cycles today: 1 for the constant and [3 for the multiplication](instruction-costs.md). `(x << 3) + (x << 1)` costs 3. On ARM, one instruction can shift and add, so the gain is larger.
- The agent decides which pattern is worth it, and the tool finds the constants. So the LLM does not have to calculate them.
- It helps only where LLVM does not do the same already. Nobody has measured how often the visible programs have such places. This should come first, with a few hand-written rules.

**What LLVM does already,** read in LLVM 23.1.7:
- The rules for all targets in GlobalISel (`Combine.td`), which our compilers use, turn a multiplication by a power of two into a shift. I found none that splits one by another constant into shifts and additions.
- AArch64 has code of its own for this, for constants such as 3, 6 and 7 (`matchAArch64MulConstCombine`), and says that more cases are missing. RISC-V and x86 have it only for the older SelectionDAG (`decomposeMulByConstant`).
- So the gap is real for new targets. LLVM's many other rules for all targets already cover most simple identities.

**Effort,** if [B3a](progress.md#plan-for-phase-b) keeps making candidates apart from testing and proving them:

| Part | New work |
|---|---|
| Making candidates from operations | Small: the catalogue has the operations and their meanings |
| Filling in constants | None beyond the search for instructions, which needs it too |
| Testing and proving | None, if the prover takes `combine` rules, which this step needs anyway |
| Comparing costs | None beyond [the costs of `combine` rules](decisions.md#costs-before-the-proof) |
| A general condition, such as all `2^a + 2^b` | Small if the agent writes it, large if the search does: see below |
| Tests and the tool's description | Small |

**Who finds the general condition?** The search finds single examples, such as `x * 10` and `x * 12`. The rule should hold for all constants of this kind.

| | The agent generalizes (the designer's idea) | The search generalizes by itself |
|---|---|---|
| New work in the tool | Hardly any: the answer lists examples, and constants for which the search found nothing | A second search, over conditions and formulas for the constants |
| Which conditions are possible | Whatever [the rule format](rules.md) can say | Only the forms that somebody built in |
| Cost for each rule | Tokens, and an attempt or more | Time of the processor, no tokens |
| A condition that allows too much | The proof fails, with a counterexample | The same |
| A condition that allows too little | Right, but nobody notices, unless the tool checks which of its examples the rule covers | The same check decides it |
| Without an LLM | Nothing general is found | Works, so it would also show what the LLM adds |

**The proof is the difficult part in both cases.** Tried on 29 December 2026 on RV32IM, with a `rewrite` rule for all sums of two powers of two, and 20 seconds for the solver:
- The rule for the single constant 10 is proved in 0.03 seconds.
- A general rule with a condition that allows too much is refused at once, with a counterexample.
- **The right general rule is not decided in 20 seconds.** A multiplication by an unknown constant is hard for the solver.
- There are only 496 such constants. So the tool could prove a rule for each constant that its condition allows, if these are few. At 0.03 seconds each, this would take about 15 seconds. [Intermediate steps](harnesses.md#intermediate-steps) may help too. Neither has been tried. Proving each constant stays a part of this proposal, and the prover does not change for it now (the designer, 29 December 2026).
- The rule format has no way to say "the position of the highest bit". The tried rule calculates it from comparisons, which is hard to read.

**Recommendation:** build it as a second kind of candidate in `search_sequence`, without a tool of its own. First only fixed patterns with open constants, and up to three operations. The agent generalizes, and the tool shows which of its examples a rule covers. A search that generalizes is only worth it if agents often fail at this.

**First, a measurement** (agreed on 29 December 2026): how often the visible programs have such places, with a few hand-written rules. This stays a proposal until the designer has seen the numbers.

**Done when** a run on RV32IM and one on ARM improve programs that the agents never saw, compared with the result of the selection harness, and all program tests still pass. Tests show that a rule waits or is switched off when costs change, that two agents cannot overwrite each other's rules, and that the two example rules in [Costs](harnesses.md#costs) do not loop.

## 7. Is a peephole step worth it?

Decided on 29 December 2026. This is only a measurement, and nothing gets built.

**When:** after the first full runs of the optimization harness on RV32IM and ARM, with their final rules. Not earlier, because larger selection patterns and `combine` rules remove many redundancies by themselves. It needs no new run with an LLM.

**What:** a peephole rule replaces a few instructions by better ones after selection. An example is ARM's `sub` and then `cmp` with 0, which `subs` can replace. Real backends have handwritten C++ for this. Here it could be a third kind of rule, from instructions to instructions, which is proved like the others and found by the search or an LLM.

**How:** look at the most executed code of the visible benchmark programs on both ISAs, after all of LLVM's own cleanup. List the redundancies between instructions of different rules. For each one, say

- how many cycles it costs, as a share of the program, and
- whether a larger selection pattern or a `combine` rule could remove it, or only a peephole rule.

**Done when** the report gives the total gain that only peephole rules could reach, for each ISA. Then Claude asks the designer whether to build it, with a recommendation.

### Measured: what such steps are worth in LLVM's own backend

[Peephole steps bring little there, and a few combine rules bring much](llvm-combine-rules.md). This suggests that peephole rules are worth little for us too. [In our own code for RV32IM](slowest-places.md), none of the 25 places that lose the most cycles against Clang needs one. That was compared with Clang, so it does not show what both compilers miss. The other ISAs were not examined.

## After version 1

The first C features to support, in this order (decided on 29 December 2026):

1. Inline assembly with text. [The workaround for empty inline assembly](decisions.md#empty-inline-assembly) then goes away.
2. `__builtin_return_address` and `__builtin_frame_address`
3. Small vectors as arguments and results of functions, as each ABI says. [Calculations with vectors](decisions.md#calculations-with-vectors) are only half useful without them.
4. Division and conversion of `_BitInt` with more than 64 bits. LLVM's pass `ExpandIRInsts` can split such a division into other operations. Our compilers then stop, because they cannot count the leading zeros of a number with 128 bits. What is missing after that is not known.
5. Local variables with more alignment than the stack has, such as `_Alignas(16)`, by aligning the stack in functions that need it. LLVM's ARM backend does this. It also allows [the alignment of vectors that ARM's ABI asks for](decisions.md#applying-rules-).

**Optional instructions** (decided on 29 December 2026). A specification can say which instructions are optional, and a run says which of them its target has. Rules cannot use the others, and the simulator stops with an error if a program contains one. Today, [OpenRISC](unsupported.md#openrisc-chips-without-optional-instructions) needs a chip with all of those that its rules use.

## Smaller improvements

These do not block anything above:

- `loops_goto` at `-Os` became slower with the combiner on `toyshort` and `toyflags`, for unknown reasons.
- Loads could be part of larger patterns, for ISAs with arithmetic on memory.
- A model of the CPU's timing, inline assembly and debug information.

## Future wishes

Ideas of the designer for later. Nobody works on them now, and they need a design first.

- **A tool that finds the costs of instructions** (29 December 2026). The user describes a processor, for example by its name or the repository with its code, and an LLM agent answers with the timing of each instruction. Today, [the designer defines these numbers](decisions.md#combining-).
- **Rules that jump over their own instructions** (29 December 2026). Only the last instruction of a rule may jump. Look at this again if many ISAs lack rules for minimum, maximum or `select`, which such a jump could write on an ISA without conditional instructions. The prover would have to follow both ways.
- **A cheaper model first** (29 December 2026), an idea for the final product and not only an experiment. Start an entry with a cheaper model, and move up to a stronger one if it finds no rule within the token limit for an entry. A weaker model cannot make a rule wrong, because every rule is proved. Whether to start with Haiku, and for which kinds of tasks, depends on [the large comparison of models](#is-a-cheaper-model-first-worth-it). If Haiku fails so often that this does not pay off, start with Sonnet.
- **Compilers for a restricted ISA** (1 January 2027, "far far future"). The user restricts the ISA, also smaller things such as the allowed immediates or shift amounts, and our tool makes the compiler for the final ISA. While another tool still chooses the restrictions, that tool needs a different, faster estimate. Notes of Claude, not checked in depth:
  - A restriction only removes encodings. So most proofs of what a rule calculates should stay valid, but coverage, copies and registers must be checked again.
  - Values that only the linker knows, such as addresses and distances of jumps, are hard.
  - Something must always remain: a way to make any constant, memory accesses and jumps.

## Future experiments

The ideas are the designer's. Each run needs [the designer's own message](decisions.md#the-chat-that-may-pass-on-decisions) with its budget.

- **Two profiles for the same ISA** (29 December 2026). Generate one backend for each of two [profiles](decisions.md#test-programs), and test both on the hidden programs of both. This shows whether a specialized compiler is really better at its own kind of work, and how much it loses on the other. It needs enough programs of both kinds, the profiles and the optimization harness.
- **Runs of the optimization harness on ARM** (1 January 2027), after [the new search on ARM](decisions.md#rules-that-change-less) and the automatic removal of bad start rules.
- **Opus compared with Sonnet again** (2 January 2027), to see whether it reaches a little more. Without a date: [for now, runs use Sonnet](decisions.md#runs-of-the-optimization-harness). It needs a larger reserve for the final report, which took up to 1.38 million tokens of the 1 million reserved.
- **A run for one kind of application** (1 January 2027), such as signal processing. Optimize with programs of this kind, and see how much faster the compiler gets for signal processing in general. Claude's addition, only advice: compare general rules with the rules of such a run, on signal processing programs that neither run has seen. That may need more programs. It needs the [named profiles](decisions.md#test-programs), which are decided but not built.
