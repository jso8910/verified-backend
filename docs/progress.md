# Progress

The log of building everything in [next steps](next-steps.md), coordinated by Claude. **[Section 1](#1-current-state) is enough to go on.** Everything after it is only for looking things up.

Each fact has one home, and this page links to it. Sections 1 and 2 are rewritten to stay current. The others only grow: nothing in them is deleted or reworded, and a mistake gets a correction with its date. Only the coordinator edits this page.

## 1. Current state

*2 January 2027, 3:40*

- **Phase:** B. Phase A is finished since 30 December 2026, 14:09 ([summary](#phase-a-steps-1-to-3)).
- **At most four agents write code, and three review,** until 3 January, 18:00, and then only small finishing work follows until 7 January ([details](#the-end-of-phase-a-and-more-agents)). At most two [helpers for the coordinator](#helpers-for-the-coordinator) come on top.
- **[The plan for phase B](#plan-for-phase-b)** is approved. B2, B4, B5, the first half of B1, the first piece of B9 and `run` of B12 are merged.
- **[A server for long tests](#3-instructions)** has passed its trial (30 December 2026): `mc` for toymin gives the same results there as here, and `vb generate` writes the same files for all eight ISAs. The first real jobs passed there on the same day, for the corrected prover: the complete `cargo test` (282 tests in 12 minutes) and `mc` for OpenRISC, with QEMU. Measurements of time stay on the designer's computer.
- **The first small test with a real LLM is done** (30 December 2026, 4:28): [both tests with Haiku passed](harnesses.md#the-first-runs-with-a-real-llm), for 2.3 cents together. The harness (B2, B4, B5) is merged, [#46](https://github.com/jso8910/verified-backend/pull/46). Most questions from the tests [are decided](decisions.md#the-runner), and not built yet.
- **[The practice run with Haiku](harnesses.md#the-practice-run) is done** (30 December 2026, 13:03, Q224): all 54 required entries of `toymin` are covered, for 5.3 cents, and the compiler with these rules passes `mc`. Its log and rules are in `~/Research/compiler/vb-runs/practice-1` on the designer's computer. [Six small changes](decisions.md#details-of-the-selection-harness) follow from it (Q258).
- **The coordinator's session was restarted** on 30 December 2026, 16:00, as the designer asked. The smaller limit for summaries takes effect since then. `waiting-messages.md` in `target/agent-tasks` says which agents work on what.
- **[The run with only the search](harnesses.md#the-run-with-only-the-search) is done** on seven ISAs (30 December 2026, 18:51 to 19:25, and Lanai from 20:28 to 20:45), without an LLM, as the designer ordered. No rule was wrong, and 43 to 50 of 54 required entries are covered. Its logs are in `~/Research/compiler/vb-runs/search-ISA` on the designer's computer. On `arm7tdmi`, the search ends since #126, so [stage 4](next-steps.md#stages) includes it.
- **The first runs with an LLM are [three small ones](next-steps.md#stages)** since 30 December 2026. Once everything for them is built, phase C gets priority. They need a proposal with a budget, and the designer's own message for each.
- **[The three small runs](harnesses.md#the-three-small-runs) are done** (30 December 2026, 22:28): every entry that an agent got is covered, for 2.8 cents, 2.9 cents and 1.38 dollars. So stage 4 uses Haiku. Two more with Sonnet 5.6 followed, and [all four on `toymin` are compared](harnesses.md#four-runs-on-toymin-compared). Their logs are in `~/Research/compiler/vb-runs/small-*` on the designer's computer. Any other run needs the designer's own message. The draw of the hidden half [may come after the start](decisions.md#test-programs). It waits for [the new programs](decisions.md#more-programs-for-the-benchmark).
- **The harness with `compile` is merged** ([#119](https://github.com/jso8910/verified-backend/pull/119), 31 December 2026, 1:25), with contradictions of the prover in a run, the limits of the search, and small corrections for trial builds.
- **The next compiler version is merged** ([#120](https://github.com/jso8910/verified-backend/pull/120), 31 December 2026, 1:34): the areas, the hook for `combine` rules, and the ten new benchmark programs with all lengths. `mc` has passed on all eight ISAs since then.
- **[The hidden half of the benchmark](testing.md#benchmark-programs) is drawn** (31 December 2026, 1:36), once and without an error. Its hash is public. Nobody has opened the secret file.
- **The version for stage 4 is merged** ([#121](https://github.com/jso8910/verified-backend/pull/121), 31 December 2026, 1:37): agents see costs, conditions on constants inside operands, and measuring a change. Three Haiku 5.5 answered the questions about the changed prompt (1:38, 2.7 cents). They understood it, and 27 of their 30 rules are proved. The other three used an operand name that our own question gave wrong. [Stage 4 on RV32IM, OpenRISC and Lanai is done](harnesses.md#three-real-isas) (3:07): all 54 required entries are covered on each, for 5.3, 6.6 and 10.3 cents. Compared with the hand-written rules, programs need 1% more cycles on RV32IM, 5% fewer on OpenRISC and 5% more on Lanai, where one rule had to be replaced (Q420). ARM waits for its search, and for the designer's answer about its larger patterns.
- **All parts of phase C may start** since 31 December 2026, 1:26 ([the order](decisions.md#harnesses-for-the-llm)). All questions until Q541 are answered. State at 14:35:
  - **Merged:** the first part of C6, accepting changes, and the first two parts of C8, agents that start during a run ([#123](https://github.com/jso8910/verified-backend/pull/123)); C4, one recipe for each benchmark program ([#125](https://github.com/jso8910/verified-backend/pull/125)).
  - **Merged since then:** the optimization harness with its tools, its orchestrator and its prompts ([#138](https://github.com/jso8910/verified-backend/pull/138), 12:09). It contains [#122](https://github.com/jso8910/verified-backend/pull/122), what the next agent gets ([#135](https://github.com/jso8910/verified-backend/pull/135)), and limits and examples of the prover ([#134](https://github.com/jso8910/verified-backend/pull/134)).
  - **The version for the practice run is merged** ([#140](https://github.com/jso8910/verified-backend/pull/140), 12:39): the start of `vb run optimization` ([#136](https://github.com/jso8910/verified-backend/pull/136)) and the answers about agents that get in each other's way ([#137](https://github.com/jso8910/verified-backend/pull/137)). A dry start without an LLM found that programs of the harness were run with the wrong machine number, so no optimization could start, and `compile` of the selection harness has failed for every program since #119. Both are corrected.
  - **[The practice run on OpenRISC](harnesses.md#the-practice-run-of-phase-c) is done** (12:39 to 12:52), once, as [the designer ordered](#the-practice-run-of-phase-c). The harness works, for about 16 cents, and the coordinator has read all of the output. GCC's complete tests passed with its final rules, without an LLM.
  - **`combine` rules with their costs [are merged](https://github.com/jso8910/verified-backend/pull/147)** (17:58), in the compiler and in the harness. This is the version of the first real runs.
  - **[The first real run of the optimization harness](harnesses.md#the-first-real-run-rv32im) is done** on RV32IM (18:17 to 19:07), once, as [the designer ordered](#the-first-real-runs-of-the-optimization-harness). Programs need 1.9% fewer cycles and have 2.2% fewer bytes at `-O2` than with the rules at the start, for about 66 cents. GCC's complete tests found no wrong program with the final rules. Its final report is missing, because one answer of a tool was too long. This is corrected (#149). The log and the final rules are on the designer's computer, in `~/Research/compiler/vb-runs/stage4-rv32im/first` and `target/agent-tasks/first-runs/rules-rv32im`.
  - **[The second one](harnesses.md#the-second-real-run-openrisc) is done** on OpenRISC (19:47 to 20:45), once, with version `3de5bff`. Programs need 0.65% fewer cycles at `-O2`, for about 54 cents, and GCC's complete tests found no wrong program. Its log is in `stage4-or1k/first` and its rules in `rules-or1k`, beside those of RV32IM. None of the three runs must be started from the beginning again.
  - **[The third one](harnesses.md#the-third-real-run-arm) is done** on ARM (21:36 to 22:16), once, with version `165cb1e` (#150). Programs need only 0.10% fewer cycles at `-O2`, for about 27 cents. No program was wrong, also not in GCC's complete tests. Long answers, small limits for the areas and long waits stopped most agents before they submitted anything. [A second run](decisions.md#more-details-of-the-optimization-harness) follows after corrections, and needs the designer's own message. The log is in `stage4-arm7tdmi/first` and the rules in `rules-arm7tdmi`. **The ordered runs are over,** so the merges that waited for them can start: the faster checks, the harness tests, the answers about the processor, and then merging globals and type promotion.
  - **The comparison with Clang and GCC [is merged](https://github.com/jso8910/verified-backend/pull/148)** (18:35). With the rules of stage 4, our programs need this much, divided by LLVM's own backend, or by GCC on OpenRISC (cycles at `-O2` and bytes at `-Os`, means over the groups): RV32IM 1.13 and 1.18, ARM 1.23 and 1.38, OpenRISC 0.99 and 1.22, Lanai 1.37 and 1.09.
  - **What LLVM's other steps are worth is measured** (18:31), on LLVM's own backends for RV32IM and ARM. All steps that were tried make the code 1.2% and 1.1% faster (`-O2`), and 3.0% and 2.0% smaller (`-Os`). Merging globals, type promotion and tail calls give most of it. [The designer decided](decisions.md#llvms-other-steps): merging globals and type promotion came after the answers about the processor.
  - **[The compilers answer LLVM's questions about the processor](decisions.md#llvms-other-steps), merge globals and promote types** ([#155](https://github.com/jso8910/verified-backend/pull/155), 1 January 2027, 0:17), and the checks of an optimization are faster. This contains #151.
  - **The version for the second run on ARM** is merged ([#156](https://github.com/jso8910/verified-backend/pull/156), 1 January 2027, 1:31). All conditions of [its order](#the-second-run-on-arm-and-the-first-on-lanai) hold, and the run started on this version at 1:33 (`1d80d93`). It is called `second`. One half sentence of an explanation was corrected under Q550 a, and the designer decides about it afterwards (Q571).
  - **[The second run on ARM](harnesses.md#the-fourth-real-run-arm-again) has ended normally** (1 January 2027, 6:42), by itself. Programs need 2.37% fewer cycles at `-O2` and have 2.11% fewer bytes at `-Os` than with the rules at the start. 20 of 29 submissions were accepted, so there are 3,259 rules instead of 3,033. It used 5.84 of 12 million weighted tokens. Two checks of one agent took 73 and 200 minutes, and nearly everything else waited for them (Q579, Q580). A first version of a correction exists (branch `faster-frame-values`, only on this computer, not tested yet). GCC's complete tests found no wrong program with the final rules, and the log is read. The comparison with Clang is missing: generating a compiler with these rules takes hours until the slow check is corrected. The log is in `stage4-arm7tdmi/second`, and the final rules are in `target/agent-tasks/first-runs/arm-second-final.rules`.
  - **The change for Lanai** is merged ([#157](https://github.com/jso8910/verified-backend/pull/157), 1 January 2027, 2:31), with a strict review. Its complete tests passed: 1,454 tests, and the C programs on all eight ISAs.
  - **The first run on Lanai is done** (1 January 2027, 7:06 to 10:15), once, as [the designer ordered](#the-second-run-on-arm-and-the-first-on-lanai). 8 of 13 submissions were accepted, for 0.19% fewer cycles at `-O2`. No rule gave a wrong program, also not in GCC's tests. It was stopped once because of a check without an end, and continued. One choice between two instructions of equal cost is worth about 4%, see Q591. [The results](harnesses.md#the-fifth-real-run-lanai). It is called `first`, and must never be started from the beginning again. Both ordered runs are finished, and no other run is ordered.
  - **After the real runs,** marks of rules in the compiled code, more tests of the prover and a larger search are merged ([#167](https://github.com/jso8910/verified-backend/pull/167), 1 January 2027, 11:34). Measuring where the time of programs goes can continue now.
  - **Since then also merged:** a limit of 10 minutes for a check of a submission, and a warning that is checked before an agent gets it ([#168](https://github.com/jso8910/verified-backend/pull/168), 11:59), and faster tests of optimizations ([#165](https://github.com/jso8910/verified-backend/pull/165), 12:35). In work on 1 January, 12:40: rules that overwrite an operand count as worse (Q591), operators that read no flag (#163, reviewed) and faster checks of large sets of rules (#166, reviewed), which are merged together, final rules of optimization runs (#169, Q573 to Q577 and Q594, corrections after its review), a warning about rules for library calls and cycles in `compile` (Q592, Q581), and a second small trial with constants (Q588).
  - **The version for [the nine runs](#the-nine-runs-that-compare-three-models) is merged** ([#175](https://github.com/jso8910/verified-backend/pull/175), 1 January 2027, 14:56). The designer has seen and approved all changed prompts. Starts with the fake client passed for all three models on `6b259f6`, which all these runs use. The first run (Haiku) started at 15:04. [The results so far](harnesses.md#three-models-compared-on-rv32im) have one line for each finished run. All six have ended, Opus 2 as the last one on 1 January at 23:59. GCC's tests passed for all six. Then the comparison is over, unless the designer wants a third run of Sonnet and Opus (Q666): [two runs for each model are enough](decisions.md#runs-of-the-optimization-harness).
  - **Since 16:50 also merged:** the prover forgets flags that an instruction does not need, and the gaps for contradictions between a run and its optimizations are closed ([#178](https://github.com/jso8910/verified-backend/pull/178)). The runs of the comparison do not use this.
  - **Since 18:58 also merged:** LLVM calculates constants again ([#176](https://github.com/jso8910/verified-backend/pull/176)). The runs of the comparison do not use this either.
  - **Since 20:38 also merged:** the command that measures the hidden half and prints only means, contradicted rules and circles in later runs, and the share of the cycles of each rule, which is still switched off ([#182](https://github.com/jso8910/verified-backend/pull/182)). The hidden half is measured only after the designer's own message, once the sixth run has ended.
  - **On 2 January also merged:** better rules of a new search for a finished run ([#179](https://github.com/jso8910/verified-backend/pull/179), 0:15), [the removal of bad rules of the start](harnesses.md#removing-rules-of-the-start) ([#185](https://github.com/jso8910/verified-backend/pull/185), 0:36; its first real pass is done), and an early end that is refused once, with the shares as an option of a run ([#186](https://github.com/jso8910/verified-backend/pull/186), 2:08).
  - **The last resorts compete with rules by cost** ([#187](https://github.com/jso8910/verified-backend/pull/187), 2 January 2027, 3:30; Q337, Q651 to Q653, Q669). With the rules of stage 4 on RV32IM, programs need 3.8% fewer cycles at `-O2` and 3.2% fewer bytes at `-Os`. On ARM, OpenRISC and Lanai, nothing changes. With the final rules of the Haiku runs it is 2.9% and 2.7% fewer cycles, with those of Opus 2 2.1%, and with those of Opus 1 and both Sonnet runs nothing.
  - **Next: [the six runs with Haiku](#the-six-runs-with-and-without-where-the-time-goes).** Everything that they need is merged, and `8569061` is their version. The one removal of bad start rules for all six (Q655) took out 19 rules, both starts with the fake client worked, and all complete tests have passed on this version. Some tests missed a time limit on a busy computer first, and passed when repeated on the same version. The first run, with "where the time goes", began on 2 January 2027 at 4:55. The others follow one at a time, each after GCC's tests and the analysis of the one before it.
    - **Run 1 of 6, with "where the time goes", is done** (4:55 to 5:13) and its log is read completely: nothing is wrong. Cycles at `-O2` −1.72%, bytes at `-Os` −1.37%. Of this, −0.96% and −0.74% come from the removal of bad start rules, and the rest from the agents (14 of 26 submissions accepted, 32 cents). GCC's tests: 5,677 of 5,677. The first numbers about the time came only after three minutes, and no gain above 0.01% came from them. Run 2, without it, started at 5:23.
  - **Choosing by the cost of whole expressions [is merged](https://github.com/jso8910/verified-backend/pull/144)** (C1, 15:15): the compiler and the work list take the rules that need the fewest cycles together.
  - **The changes after the practice run are merged** ([#142](https://github.com/jso8910/verified-backend/pull/142), 14:35): fewer questions for the orchestrator, shorter answers, and the texts of Q415. Steps of a proof in the optimization harness [are merged](https://github.com/jso8910/verified-backend/pull/141) (13:06), and no prompt offers them yet.
  - **[The protected test](decisions.md#the-isa-that-nobody-used) of the unseen ISA** passes again, also on the server. There, an earlier version had failed at another line once. This was not repeated, and its reason is not known.
  - **The list of the visible half** (Q402) is in git, `tests/visible-half.txt`. The command that wrote it ([#133](https://github.com/jso8910/verified-backend/pull/133)) never runs again. Single programs of these 23 groups may be measured now (Q403).
  - **Not started:** showing where the time of programs goes (C5, second part), and the message board (C11). The first runs do not need the last one. Random mixes of `combine` rules are part of the tests since #147, and have found no wrong result.
- **Proofs in steps (B9) are merged** ([#132](https://github.com/jso8910/verified-backend/pull/132), 31 December 2026, 9:20): `then`, stored steps, and `proofs` in `submit_rule`. All rules were proved again: 638 proved, none wrong, 1 without an answer. The limits for steps (Q465), and giving only the steps of the entries that an agent takes over (Q478), are built too.
- **[Stage 4](#stage-4-on-three-real-isas) is done on all four real ISAs.** The one run on ARM started on 31 December, 9:07, as the designer ordered. [Its search](harnesses.md#arm-the-result-of-the-search) ended at 10:08 without a problem. The same run continued with Haiku and all larger patterns, and ended at 10:46: all 54 required and 44 of 51 optional entries are covered, for 16.8 cents ([its result](harnesses.md#arm-the-result-of-the-agents)).
- **The compiler applies `combine` rules, and the simulator is faster** ([#124](https://github.com/jso8910/verified-backend/pull/124), 31 December 2026, 3:43). `mc` passed on all eight ISAs, on `495136c`, or for `toyshort`, `arm7tdmi` and `toymixed` on an earlier version with the same generated files.
- **Also open:** the last part for unseen ISAs, tests of a compiler ([#98](https://github.com/jso8910/verified-backend/pull/98)).
- **`mc` passed on main** on all eight ISAs, with everything merged until #73 (30 December 2026). On `toyshort`, one test ran out of time on the busy server and passed on the development computer. With everything until #93, it passed on all ISAs too. On `rv32im`, one test failed at first, because two tests wrote a file of the same name at the same time. The compiler was right. The tests are corrected, and all 39 pass there. The same at `bd1ab37`, with everything until #130 (31 December 2026, 7:46).
- After a merge, other branches merge a local branch such as `joined-45`, which has main's content and the history of the merged branch. All task files are in `target/agent-tasks` of the main checkout, which is not in git.

### How the work goes on

The most important rules in short. Each link has the designer's own words.

- **[The task](#the-prompt):** build everything in [next steps](next-steps.md). After phase A, write a summary, and go straight on with phase B (changed on 29 December 2026, before: stop). No full run of an LLM harness without the designer's order for that run, and [no small one before the review of B2](#start-of-b4-and-b5).
- **The designer decides.** New questions go in [questions](questions.md), with checked facts, options and a recommendation. Only [small details](decisions.md#small-details-that-the-coordinator-may-settle) are an exception. An answer goes in [decisions](decisions.md) at once, and to the agents word for word. The chat "vb-advisor" [may pass on answers](decisions.md#the-chat-that-may-pass-on-decisions), with four exceptions.
- **Agents:** Opus 5.6 with medium effort, and high effort for the prover, its review, and what decides whether a rule is accepted. Each has a worktree of its own. A task names the sections of decisions.md that it needs, not the whole file. The rules at the top of `AGENTS.md` hold for everybody.
- **[Large conversations](#four-changes-to-the-workflow) are expensive:** an agent with more than about 200,000 tokens gets no new piece of work. A fresh one gets a short handover.
- **A merge** needs a review by another agent, and [the short tests](decisions.md#order-of-the-work-and-long-tests). Prover, wrong programs and merges are also checked by the coordinator.
- **Nothing runs twice:** [one ISA first](#no-runs-that-show-nothing-new), and no test again that passed on the same code (`passed.sh`). It also says [which `mc` tests a change needs](decisions.md#order-of-the-work-and-long-tests). Finished branches are tested together. [Long tests](#long-tests-run-day-and-night) are on one list that runs day and night. Before that, check whether a merge waits for them.
- **[Usage](#the-usage-limit):** checked about once an hour. For the night of 29 to 30 December, [other limits hold](#the-night-of-29-to-30-december), and `night-plan.md` in `target/agent-tasks` says what starts next. Once a day, the designer gets one short message.
- **What waits for something else** is in `target/agent-tasks/waiting-messages.md`, and the rules for all agents are in `rules/` beside it: `all.md` for everybody, and one file each for writing, tests and reviews.

### Before phase B

[Decided](decisions.md#order-of-the-work-and-long-tests) on 29 December 2026. Nothing is added to this list without asking the designer.

| | Work | State | Waits for |
|---|---|---|---|
| 1 | Corrected specifications, [#32](https://github.com/jso8910/verified-backend/pull/32) | **Done** | – |
| 2 | Prover, [#30](https://github.com/jso8910/verified-backend/pull/30) | **Done.** `mc` passes on all eight ISAs, together with 10 and #34 | – |
| 3 | [Undefined values](decisions.md#undefined-values), [#36](https://github.com/jso8910/verified-backend/pull/36) | **Merged,** with the fixes for [values that are used twice](decisions.md#one-value-one-calculation) and for [undefined indexes of vectors](decisions.md#an-undefined-index-of-a-vector). `mc` passes on OpenRISC, ARM and toyshort, and runs on main for the other five ISAs | – |
| 4 | Work list, [#29](https://github.com/jso8910/verified-backend/pull/29) | **Merged.** `mc` passed on OpenRISC, ARM, toyshort and Lanai. On main, it passed on the other four too, and so did the other 16 random sets of rules | – |
| 5 | [Exact check of the stack pointer](decisions.md#the-stack-pointer-inside-a-rule), [#44](https://github.com/jso8910/verified-backend/pull/44) | **Merged,** with the corrections of the prover. `mc` passes on OpenRISC, ARM and toyshort, and runs on main for the other five ISAs | – |
| 6 | [Inputs for narrow conditions](decisions.md#random-inputs-for-narrow-conditions) | **Merged,** [#66](https://github.com/jso8910/verified-backend/pull/66) | – |
| 7 | [Stored proofs](decisions.md#stored-proofs), then a proposal for the default time limit | **Merged,** [#66](https://github.com/jso8910/verified-backend/pull/66). The proposal is missing | Times on a computer that does nothing else |
| 8 | Finding operations, [#39](https://github.com/jso8910/verified-backend/pull/39) | **Merged.** [B3a](#plan-for-phase-b) continues it (`pair-search`) | – |
| 9 | [Costs of instructions](decisions.md#costs-of-instructions), and preferring [rules that change less](decisions.md#rules-that-change-less) | **The specifications and the simulator are done,** [isa-spec #20](https://github.com/jso8910/isa-spec/pull/20) and [#37](https://github.com/jso8910/verified-backend/pull/37). The cost of a rule and [the new order](decisions.md#rules-that-change-less) are merged, [#50](https://github.com/jso8910/verified-backend/pull/50), and so are the marks for [registers that nobody reads](decisions.md#registers-that-nobody-reads), [#48](https://github.com/jso8910/verified-backend/pull/48). **Done,** except `mc` on five ISAs | – |
| 10 | Known crashes, [#33](https://github.com/jso8910/verified-backend/pull/33) | **Done.** `mc` passes on all eight ISAs | – |
| 11 | GCC's tests and TACLeBench | **Merged,** [#66](https://github.com/jso8910/verified-backend/pull/66) | – |
| 12 | [Clear errors](decisions.md#c-features-that-are-refused), with the calls of mathematics functions such as `modf`, and [internal errors](decisions.md#internal-errors-of-the-compiler) | **Merged,** [#66](https://github.com/jso8910/verified-backend/pull/66) | – |
| 14 | Trial for the marks of [the check at the end](decisions.md#the-check-at-the-end-of-each-compilation) | **Done** (branch `trial-marks`): the marks survive | – |
| 15 | [Random mixes of rules](decisions.md#rules-together) | **Merged,** [#66](https://github.com/jso8910/verified-backend/pull/66) | – |

13 and 16 moved [beside phase B](#beside-phase-b) on the same day. Then all tests on all ISAs run once, and the phase gets its summary. Phase B goes on without a stop.

### Beside phase B

| Work | Must be finished | State |
|---|---|---|
| **[Mistakes found by a review of main](#a-review-of-main):** five cases in which proved rules give wrong programs, and perhaps a sixth, two for new ISAs, six that stop with an error | The wrong programs: before the first run with a real LLM, also a small one | **The wrong programs are corrected,** [#45](https://github.com/jso8910/verified-backend/pull/45). The rest follows: tests for four checks, a pseudo-instruction with a fixed result, and clear errors. The documents (points 11 to 15) are corrected on main |
| [Missing tests](#checked-findings-of-other-models): calculations with all operators and opposite branches with a condition in generated C++, and conditions that are neither 0 nor 1 | The first one before the first run with a real LLM, also a small one | **The first two are merged,** [#40](https://github.com/jso8910/verified-backend/pull/40). The third is built on the branch of 6. That branch has the first one too, and keeps only one version |
| [Check at the end of each compilation](decisions.md#the-check-at-the-end-of-each-compilation) | [May be after the first full run](decisions.md#order-of-the-work-and-long-tests) | [All details are decided](decisions.md#details-of-the-marks) |
| [Full cargo-mutants run](decisions.md#one-full-run) | Its important part [before the runs whose results count in the end](decisions.md#order-of-the-work-and-long-tests) | Runs in parts since 29 December 2026. The rest starts after the joint version |
| [Independent check of the specifications](decisions.md#independent-checks-of-the-isa-specifications) | For Lanai before the first full run on it | RV32IM and ARM are merged, [isa-spec #18](https://github.com/jso8910/isa-spec/pull/18). For Lanai, the programs from Google's backend work, [#34](https://github.com/jso8910/verified-backend/pull/34) is merged. Another model compared the other 154 forms with the manual, and found no new mistake. **Done.** |
| [The fact about division](decisions.md#a-fact-about-division), [#35](https://github.com/jso8910/verified-backend/pull/35), and then [whole numbers after a timeout](decisions.md#proof-timeouts-) | Any time. The search (B3) profits from it | **Both are merged,** [#49](https://github.com/jso8910/verified-backend/pull/49). `remu` and `rems` are proved. The harness does not log the method yet (Q215) |
| [A faster simulator](decisions.md#order-of-the-work-and-long-tests): measure, then propose | Before B6 | Measured, and tried on the branch `sim-trial`. Decided. Part A is [merged](https://github.com/jso8910/verified-backend/pull/42), and so is [part B](https://github.com/jso8910/verified-backend/pull/124) |
| [Calculating constants again](decisions.md#undefined-values) instead of storing them on the stack: measure with a small trial, then tell the designer | Any time | The trial is done (1 January 2027), and a second one follows (Q588). In the functions of `tests/c` on RV32IM, our code has 7,783 saves and reloads of registers, and Clang's 3,968 |
| [Empty inline assembly](decisions.md#empty-inline-assembly) | Any time | Not started |
| [Calculations with vectors](decisions.md#calculations-with-vectors) | Any time after 10 | Not started |
| 13. [Large structures](decisions.md#large-structures-passed-by-value), and [calls with very many arguments](decisions.md#calls-with-very-many-arguments) | After 10, may be after the first full run | The first part is built, [#56](https://github.com/jso8910/verified-backend/pull/56), and waits for its review |
| 16. [Csmith](decisions.md#test-programs) | After 12, may be after the first full run | Not started |
| Longer versions of GCC's tests, random mixes and Csmith | Any time | |
| [The cost](decisions.md#what-the-manuals-leave-open) of the strict choices on Lanai and OpenRISC, [the known limits](decisions.md#details-of-proofs) of Q49 and Q50 in the documentation, and tests for seven mistakes in unit 1 | Any time | Not started |

### Plan for phase A

This is the first plan, with the content of each unit. [The list above](#before-phase-b) has the current order.

Each unit is one subagent and one pull request in each repository that it changes. Units in the same wave run at the same time.

| Wave | Unit | Step | Repository | Content |
|---|---|---|---|---|
| 1 | 1. Registers that must differ | 1 | both | The condition in `isa-spec`, `@earlyclobber`, the rule check, the tester, `mul`, `mulhu` and `mulhs` for ARM. Also the space in TableGen's constraints, which two such results need. |
| 1 | 2. Questions to the solver | 2 | both | One function for "is this always true?", with a time limit as an argument. `crates/model` changes to it, and gets the code that turns a sequence of instructions into expressions. High effort. |
| 1 | 3. Catalogue of operations | 3 | verified-backend | The meaning of each new operation, and the C++ that makes it legal if there is a rule for it |
| 2 | 4. Prover | 2 | verified-backend | `crates/prover` and `vb prove`: `select` and `rewrite` rules, the four answers, counterexamples checked by the evaluator, one wrong rule for each row of [the table](prover.md#what-needs-care). One definition of [undefined results](decisions.md#prover) for the prover and the random tester. High effort. |
| 2 | 5. Work list | 3 | verified-backend | All constants and offsets, what frames, spills and copies need, rules that are never used, optional entries, output for programs, instructions that no rule can use and why |
| 2 | 8. Corrections to the specifications | 1, 2 | both | Added on 29 December 2026. A required reason for [effects that are not described](decisions.md#prover), and the error that shows it. Also ARM's other instructions that forbid equal registers, such as `swp` and loads that write back the address: the search of phase B tries every instruction, so the specification must not allow these. |
| 3 | 6. Records and tests of the prover | 2 | verified-backend | Stored proofs, `vb generate` without `--allow-unproved`, automatic changes to correct rules, every input of a toy ISA, splitting into cases, measured times. High effort. |
| 3 | 7. Finding operations | 3 | verified-backend | Compares every instruction form with every operation, and proves the matches |

- [Deliberate mistakes in our own code](decisions.md#deliberate-mistakes-in-our-own-code) check the tests: [one full run](decisions.md#one-full-run) in the background once the prover is final, which the phase does not wait for. After that, changed lines are checked for each change, [also after its merge](decisions.md#mistakes-of-authors-and-reviewers).
- Unit 7 finds only what one instruction does. Sequences belong to the search in step 4.
- The default timeout is a question for later: the times of unit 6 come first, then a proposal.
- Two things in existing code must not reach the prover. `Z3EquivalenceManager` ignores some writes to the stack, and the prover must report every write. The random tester skips inputs for which a replacement is undefined, and unit 4 fixes that.
- LLVM builds run one at a time, because of the lock in `scripts/build-llvm.sh`.
- `llvm/fixed.patch` does not change.

The phase is done when the three "Done when" paragraphs in [next steps](next-steps.md) hold, and `scripts/e2e.sh ISA mc` passes for all eight ISAs.

### Plan for phase B

**State: approved on 29 December 2026,** with [these additions](decisions.md#harnesses-for-the-llm). Phase B is [step 4](next-steps.md#4-selection-harness), and the preparation of [step 5](next-steps.md#5-first-experiments). [Harnesses](harnesses.md) has the approved design. Each unit is one agent and one pull request, reviewed by another agent. No unit starts a full run with an LLM.

| Wave | Unit | Content | Needs |
|---|---|---|---|
| 1 | B1. Rules from a file | One pseudo-instruction for each description, and `llc` reads the rules for a trial from a file. A test compares its output with that of the final compiler. | 3, 4 |
| 1 | B2. State of a run. **Built** (`run-state`), and joined with 4. It gets its last tests, then a review | Submitting one or more rules, with [the check of `vb generate`](decisions.md#harnesses-for-the-llm), checking and removing them, the log, stopping and continuing, `rules/ISA/RUN/`. All tools as plain functions, and the scripted client that plays an agent in `cargo test`. | 4. The part with stored proofs waits for 7, and the one with costs for 9 |
| 1 | B3a. First part of the search | All single instructions and sequences of two, with the constants in them, and instructions read as larger patterns. It extends 8 instead of repeating it, so 8 comes directly before it (29 December 2026). | 4, 8. It starts after B4 and B5 |
| 1 | B3b. Rest of the search | A time limit for each entry, `search_sequence`, and the connection to costs, stored proofs and the state of a run. High effort, but it is not trusted. | B3a, B2, 7, 9 |
| 2 | B4. Server and prompts. **Being built** (branch `mcp-server`) | The MCP server over HTTP with a key for each run, progress messages, limits for the size of a submission, `vb prompt` and `prompts/selection/agent.md`, which also names [the limit for frames](decisions.md#legalization). It also shows [the built-in facts](decisions.md#facts-and-the-proof-helper). | B2 |
| 2 | B5. Runner. **Being built** (branch `runner`) | Starts the agents, counts weighted tokens, pauses at a rate limit, continues, gives an entry to a second agent, and stops at the budget. Small tests with Haiku 5.5 on toymin. | B2 |
| 2 | B6. `compile` and the benchmark | The tool `compile`, the file that lists the benchmark programs and their kinds, and the hidden half, with a proposal for its two limits | B1, B2, 11 |
| 3 | B7. Attacks | [The attacks on the harness](decisions.md#attacks-on-the-harness), by an agent that wrote none of it. Also: [what the proof helper added](decisions.md#details-of-the-selection-harness) must not show in earlier attempts | B4, B5, B6 |
| After the first full run, if it is not ready earlier ([decided](decisions.md#order-of-the-work-and-long-tests)) | B8. Evaluation | Scripts that turn the logs of a run into the breakdown for `docs/runs/`, tested with runs of the scripted client. It also groups [proofs that stayed unknown or needed the helper](decisions.md#facts-and-the-proof-helper), and entries that were given up because of [the limit for frames](decisions.md#legalization). It counts [refused submissions by reason](decisions.md#refused-submissions-in-the-reports), and accepted rules for each million tokens. | B2, B5 |
| 3 | B9. Intermediate steps | [Four kinds of steps](harnesses.md#intermediate-steps) that an agent can use, each proved separately, and `prompts/proofs.md`. High effort. Built in parallel, and finished before the runs of phase C. [No run of phase B waits for it](decisions.md#harnesses-for-the-llm). | B2, and the translation to whole numbers |
| [Only if a run shows the need](decisions.md#built-only-if-a-run-shows-the-need) | B11. Proof helper | [A second agent for slow proofs](decisions.md#facts-and-the-proof-helper), tested with the scripted client and an attack. The first full run does not wait for it. | B5, B9 |
| 3 | B12. The rest of `check` | [Comparing instructions with instructions, and running them on given values](decisions.md#details-of-the-selection-harness). Running on given values must be finished before the first full run, and before the small tests that compare how well agents work. Comparing comes later ([decided](decisions.md#details-of-the-selection-harness)). | B2, 5 |
| Before the specification of MicroBlaze | B10. Protection of the unseen ISA. **The first part is merged,** [#47](https://github.com/jso8910/verified-backend/pull/47). The rest is [decided](decisions.md#the-warning), and not built | [What the tool prints about it, its folders, and the test for the warning](decisions.md#the-warning), tested with a toy ISA that is marked as unseen | – |

The numbers without a B are the pieces in [the list for phase A](#before-phase-b).

**At the same time,** as places for writers become free:

- What is listed under [beside phase B](#beside-phase-b), with its deadlines: the check at the end of each compilation, large structures and Csmith, perhaps after it
- [Two new effects in `isa-spec`](next-steps.md#before-the-specification-of-microblaze), after an estimate of the work
- **⚠ MicroBlaze is our unseen test ISA. If you develop the tool, stop here. Reading this makes the test worthless.** Only the author and the reviewer of its specification may continue, and later whoever analyses the runs. [The rules](decisions.md#the-isa-that-nobody-used). After B10 and the two new effects: its specification, by an agent that does nothing else, its review by another one, and the comparison with GCC

**Then I stop.** The report asks about [a second unseen ISA](next-steps.md#5-first-experiments). It has the runs in their order, starting with only the search on all eight ISAs, a token budget for each, and the settings that need measurements first: the time for each entry in the search, the limit of tokens for each entry, the effort level, and the limits for the hidden half.

**Done when** [step 4's conditions](next-steps.md#4-selection-harness) hold, all attacks fail, and everything with the deadline "before the first full run" is finished.

**Main risks:** B1 changes how every rule becomes code, so it runs all tests on all eight ISAs. The search may find so much that few entries are left for LLMs. That would be a good result, but the comparison of models would then need other tasks.

## 2. Open questions

New ones go in [questions](questions.md), with options, a recommendation and what they block. This section lists them with links.

Four questions are open: Q675, what the tool for patterns counts, and Q672, LLVM's scheduler before register allocation, for both of which nothing waits, and Q673 and Q674, what the estimate for a shortened conversation may do, for which the Sonnet run of Q648 waits. [The one measurement of the hidden half](harnesses.md#the-same-runs-on-the-hidden-half) is done.

Q402 to Q532, Q534 to Q577 and Q579 to Q671 are answered, and Q533 was withdrawn, because [a decision of 29 December](decisions.md#combining-) had answered it. Q578 was withdrawn too, because the run it was about ended by itself ([section 4](#4-decisions)). The next question is Q676.

Comes again later: how many runs [the experiment](decisions.md#runs-of-the-optimization-harness) of the optimization harness has, and the model of its orchestrator.

## 3. Instructions

### The prompt

Given by the designer on 28 December 2026, word for word:

~~~text
Read AGENTS.md, docs/architecture.md, docs/decisions.md, docs/next-steps.md,
docs/prover.md, docs/work-list.md, docs/harnesses.md and docs/deterministic-or-llm.md.
You coordinate building everything in docs/next-steps.md, including both LLM harnesses.

First, two small tasks:
- Create docs/progress.md as described under "Records", including this prompt.
- Add scripts/fetch-llvm.sh, which clones LLVM at the pinned revision into $VB_ROOT if it
  is not there, like scripts/fetch-embench.sh. Keep LLVM a separate clone: no submodule,
  and no LLVM source files in this repository.

Then work in three phases. Before each one, give me a plan to approve, and list every
open question you need me to answer for it.
  A. Steps 1 to 3: registers that must differ, the prover, and the work list.
  B. Step 4: the search, the MCP server, the runner and the selection harness.
     Then prepare step 5. When everything is ready, stop, propose the runs in order with
     a token budget for each, and wait. Run step 5 yourself, but only when I tell you to.
     Analyze it as described under "Analyzing full runs". Then summarize the results, and
     say what they suggest changing in the tool and in the plan for step 6.
  C. Step 6: the optimization harness. Start only after step 5 has run and I have seen
     the results. Its full runs also need my go-ahead.

LLM use:
- Never start a full harness run unless I tell you to start that run.
- Test mostly with the scripted client. Real LLM tests are small Rust tests marked
  #[ignore], with Haiku 5.5 (claude-haiku-5-5), toymin, one or two entries and a small
  fixed token budget. They test the harness, not how good the LLM is.
- You and your subagents may run these small LLM tests without asking me. Run them
  whenever you change the harness or its client, and report the result.
- Put all agent and orchestrator prompts in prompts/. When you first write one, point it
  out to me with its path. This is only a notice: do not stop or wait for my answer.

Analyzing full runs:
- Watch and analyze all output, including the logs and the agents' reports. Logs can be
  huge, so do not skim or silently truncate them. Use scripts to count and extract, and
  read the rest in parts.
- Before you write any summary, save a structured breakdown to docs/runs/, one file for
  each run: the setup (ISA, model, commit, settings), the outcome of every work-list
  entry, attempts per rule, failures grouped by cause with counts and examples, tokens
  spent against the budget, test and Embench results, and the grouped agent reports.
- Base the summary on that file. Say which logs you did not read in full. Keep the raw
  logs on disk, outside git, and record where they are.

Subagents:
- Run at most 3 subagents at once that write code, plus 1 reviewer, on Opus 5.6
  (claude-opus-5-6) with medium effort. Use fewer if the work is not independent. Never
  use an older Opus. If you can only choose "opus", check that it means 5.6.
- Exception: for the prover (step 2) and for reviewing it, use Opus 5.6 with high effort.
- Give every subagent, reviewers included, a git worktree of its own (isolation:
  "worktree"). That only covers verified-backend. For work in isa-spec, create a worktree
  of that repository and tell the subagent its path. Nobody else works in your checkout.
- Pull main after every merge, and push main before you start a subagent. This applies to
  both repositories.
- Remove a worktree and its LLVM build once its pull request is merged. Remove only those
  that you or your subagents created, and check first that nothing in them is unsaved.

The LLVM patch:
- Do not change llvm/fixed.patch unless it is completely necessary, which means that
  nothing in our own templates, generator or scripts can solve the problem. A subagent
  must ask you first. The pull request must explain why there was no other way.
- All worktrees share one LLVM source, so a changed patch breaks the builds of all others
  until they have it too. If it must change:
    1. Let running LLVM builds finish, and tell all other subagents not to start any.
    2. Make the change in a pull request of its own, with nothing else in it. Have it
       reviewed, test it with scripts/check-llvm-patch.sh, and merge it first.
    3. Immediately have every active worktree merge main, before anyone builds again.

Commits and review:
- Commit your own work directly to main, without a pull request or review: docs/progress.md,
  answered decisions, docs/runs/, other documents and small fixes. Before you push code,
  run cargo fmt --check and all relevant tests. Leave larger code changes to subagents.
- Each unit that a subagent builds gets a pull request in verified-backend or isa-spec.
- Before merging it, have a fresh subagent review it: one that did not work on the change
  and does not get the implementer's reasoning. Give it the pull request's branch, the
  diff, AGENTS.md and the relevant docs/*.md. Its worktree starts on main, so it must
  first check out the latest commit of the branch (git checkout --detach origin/BRANCH).
  It must check the diff against those documents, look for bugs, weakened checks and
  design decisions that I did not approve, and run the relevant tests itself, including
  new ones. Fix what it finds, and have large fixes reviewed again.
- Never weaken, skip or delete a test, loosen a check, or raise a limit just to make
  something pass. If a test is really wrong, explain why in the pull request.
- Merge it yourself once the review is resolved and all relevant tests pass. If a check
  fails and you can't fix it properly, ask me.
- If a unit changes both repositories, merge isa-spec first. Then pin verified-backend to
  the merged commit on isa-spec's main, run the tests again, and merge verified-backend.
- Keep each part's page in docs/ current in the same change as its code.

Records:
- Every fact has one home. docs/progress.md only links to it, with one line each:
    - decisions: docs/decisions.md, with the date
    - open questions: the "Open" section of docs/decisions.md, each with its options, your
      recommendation, and what it blocks. If the details are in a part's page, link there.
    - designs: the part's page in docs/
    - full runs: docs/runs/
- docs/progress.md is the log of this work. Someone with no other context must be able to
  continue from it. It has two kinds of sections.
  Rewritten to stay current:
    1. current state: phase, what is in progress, and what comes next
    2. links to all questions that are open now
  Append only. Never delete, shorten or reword old entries. If one was wrong, add a
  correction with the date:
    3. this prompt, word for word, and any later instructions that change it
    4. links to decisions, in the order I made them
    5. merged pull requests: what changed, which tests ran, and what the review found
    6. problems: failed attempts and why, known bugs, and tests that were skipped
    7. the summary of each phase
- When I answer a question, do all of this in one commit: record the decision in
  docs/decisions.md, remove the question from its "Open" section, update every page that
  called it open or a proposal, and move its link in docs/progress.md from 2 to 4.
- Never remove an open question for any other reason, unless I say so.
- Only you edit docs/progress.md, not the subagents. Update it right after every merged
  pull request, and whenever I decide something.
- After your conversation is condensed, or in a new chat, read docs/progress.md first.

Summaries:
- At the end of each phase, tell me what works, what was tested and how, and what is
  still missing. Also save it in docs/progress.md, because I may not read it right away.
- At the very end, give me one broad summary of the whole project with the same three
  points. Write it for someone who has not read the earlier ones. Include the results of
  all full runs, the decisions I made along the way, and anything that failed, was
  skipped or is only partly tested.
~~~

### Later instructions

- **28 December 2026, on open questions.** In the designer's words: "let me know at any point if there are any other questions which need to be dealt with later, because i want to avoid the run stopping overnight. you can ask them nonblocking (perhaps open up a file with them so i can easily see them) and ill respond. try to surface questions early if possible". So open questions now have their home in [questions](questions.md), not in the "Open" section of decisions.md, and include those of later phases.
- **29 December 2026, on answered questions.** "once you document the responses to the questions and if the questions are fully resolved, make sure to remove them from questions.md!"
- **29 December 2026, on test programs.** "we need more test programs than just embench. start looking for a larger and more comprehensive testsuite which would work with our setup"
- **29 December 2026, on claims.** The benchmarks are good enough for development, "but not yet for general claims. but this should certainly be flagged in advance of any writeup or report." This applies to every summary of this work too.

### Working without the designer

Given on 29 December 2026, word for word. It holds until the designer's next message, and then ends:

~~~text
I'm going to sleep for a few hours. Until my next message, work without waiting for me.
This is a temporary exception to the rule on design decisions in AGENTS.md. Do not change
that rule, and pass this exception on to subagents only as "ask the coordinator".

If a new question comes up:
- If the choice is easy to undo, use your recommended option for now. If it affects what
  counts as proved or valid, use the strictest option, which refuses more.
- Keep the question open in docs/questions.md, marked "provisional", with what you chose,
  why, the commit, and how to undo it. Put it in a commit of its own if possible. It is
  not a decision until I approve it.
- If it is hard to undo, or you are unsure, stop only that part and work on something else.

You may:
- finish wave 1, and continue with waves 2 and 3 of phase A
- merge pull requests after a fresh review and all their tests pass, isa-spec first
- then do the other work listed for before phase B, such as adding GCC's tests and
  TACLeBench, and ignoring prefetching

You may not:
- change or reinterpret a decision that I already made
- start phase B or any full LLM run. If phase A is done, write its summary and the plan
  and questions for phase B, then stop
- change llvm/fixed.patch
- weaken, skip or delete a test to make it pass
- force-push, rewrite history, or delete branches, worktrees or files that you or your
  subagents did not create
- change anything outside verified-backend, isa-spec and their build folders
- use paid services, or install system packages

If something fails three times for the same reason, write down what you tried and move on.
Do not end your turn while allowed work is left. If you hit a usage limit, continue after
it resets. Commit and push finished work often, and keep docs/progress.md current.

When I am back, start with a short summary: what was merged, every provisional choice to
approve or undo, what is blocked, and which tests did not run or failed.
~~~

### The main checkout and heavy jobs

Given on 29 December 2026:

- **The main checkout in `~/Research/verified-backend` is always current.** The designer reads the documents there. After every push to main and every merge, it is updated with `git pull --ff-only`. `publish.sh` and `update-main.sh` in `target/agent-tasks` do this.
- **Links to files for the designer** are relative to the main checkout, and written while the coordinator works in it, because only short links open for them.
- **Everything heavy has a limit** for memory and time, in the scripts and tests themselves. Only a few heavy jobs run at once, for all agents together.

### Facts in questions

Given on 29 December 2026, after [Q56](decisions.md#applying-rules-) was approved for a wrong reason:

> From now on, facts in a question that my decision depends on must be checked first, with the source named, such as the section of the manual or the test that was run. If something is not checked, say so in the question.

### A shorter way to phase B

Given on 29 December 2026, as approval of the coordinator's proposal: a second reviewer, [end-to-end tests on three ISAs before a merge and on five after it](decisions.md#order-of-the-work-and-long-tests), large structures and Csmith beside phase B, and the plan with the questions for phase B now. This changes the limit of one reviewer in the prompt above.

The designer's corrections on the same day:

> One correction to the tests before a merge: use OpenRISC, ARM and toyshort, not RV32IM. RV32IM, ARM and toyshort are all little-endian and have no delay slot, so mistakes with big-endian or delay slots would only show up after the merge. RV32IM runs directly after the merge with the other four.
>
> If a run after a merge fails, fixing it comes before merging anything else that changes the C++ templates.
>
> Undefined values and the stack pointer check: decide now which one merges first. The other one then merges main and repeats the tests of the prover before its own merge.
>
> Csmith and large structures must be finished before the first full run with an LLM.

### Division and intermediate steps

Given on 29 December 2026, word for word:

~~~text
Two related things: the division fact (Q64), and stronger intermediate steps for agents.
The times below come from small Z3 queries that I had written by hand, not from our prover.
Check them with our own code, and tell me if something does not hold.

# 1. Division fact, right after the merge of the prover

This replaces the order of attempts in the decision on Q64. No new tool is needed.

- Stop the two 32-bit Z3 runs.
- Add a translation from 32-bit expressions to whole numbers (Int in Z3), written once, in
  the prover. For now it needs only +, -, *, unsigned / and %, constants and comparisons.
  - Every value lies between 0 and 2^32 - 1.
  - It is exact: results wrap around, so a sum becomes (x + y) mod 2^32. Never assume that
    something does not overflow.
  - Division by 0 gives what the specification says.
  - An operation that it does not know is refused, never approximated.
- Unsigned: prove a = (a / b) * b + a % b for b other than 0 with this translation. Z3 took
  0.1 s.
- Signed: derive it from the unsigned fact with 32 bits, one query for each of the four
  combinations of signs, with unknown values for the unsigned quotient and remainder. Build
  the queries from the specification's own riscv_signed_divide and riscv_signed_remainder.
  Do not write the formula again, and do not use bvsdiv or bvsrem. Each took 0.02 s. All
  four in one query gave no answer in 14 s, so rems needs these cases too.
- These proofs run in the normal tests. The formula stays in one place, as decided.
- remu and rems must then be proved, and wrong versions of them still refused.
- This is a pull request of its own. It must not hold up the longest chain of phase A.

Tests of the translation, because a mistake in it could prove a wrong rule:
- all pairs of values with small widths, against the evaluator, for every operation
- random and extreme values with 32 bits
- wrong facts that are true for whole numbers but not with wrapping around, such as
  a + 1 > a. They must be refused.
- deliberate mistakes in the translation, such as a missing mod
docs/trust.md lists the translation as trusted, and says why it is right: SMT-LIB defines
these operations on bits by whole numbers.

# 2. The tool tries whole numbers by itself

- If nobody chose a method, the tool tries bits first. If that times out and the translation
  knows every operation of the claim, it tries whole numbers. The other steps for timeouts,
  starting with splitting into cases, come after that.
- This needs no LLM, so the search profits too.
- An example of a wrong rule is replayed with the evaluator, as always.
- The answer says which method worked and how long each took.

# 3. Intermediate steps, in unit B9 of phase B

"A step in between" and "cases" stay. Add:
- Helper facts: a statement with variables and an optional condition. It is proved for all
  values first. Later steps name it and say which values to put in. The tool then assumes
  "if the condition holds, the fact holds", so a forgotten condition does no harm. A fact
  may only use facts that were proved before it.
- Unknown values: the agent names a part of the expression, and the tool replaces it
  everywhere by a value about which only the named facts are known. If the proof succeeds,
  it holds for the real value too. If it fails, the answer is "unknown" and never "wrong",
  because the example may be impossible.
- Whole numbers: the agent chooses bits or whole numbers for each step, and the tool
  translates. Extend the translation with shifts by constants, masks of the lowest bits,
  cutting out and extending bits, choices, and signed comparisons. If whole numbers are not
  possible, the answer names the operation that prevents it, so that the agent can move it
  into a step of its own.
- Induction over one variable: the agent names a fact, a variable and its largest value. The
  tool builds the start (0) and the step (from n to n + 1, only below the largest value),
  with all other variables fixed, and proves both. I know of no rule that needs it, so build
  it last and keep it small.

Rules for all of them:
- An agent can use every kind of step from its first submission on, not only after a
  timeout. This changes the decision that intermediate steps are for timeouts.
- The agent never writes a query, and never the final claim. The tool builds that from the
  rule itself, and checks that the steps together prove exactly this claim.
- Only a proof of every step makes the rule count as proved. The stored proof contains the
  steps and facts, so that it can be repeated.
- Limits for the number of steps, the size, the time of each step and the total time are
  settings. Propose values after measuring.
- The answer names the step that failed, and why.
- Facts belong to the run that proved them, and agents see each other's facts exactly when
  they may see each other's rules. The division fact is general mathematics and part of the
  prover, so every run may use it.

Tests, without an LLM:
- The scripted client proves remu and rems with the built-in division fact switched off.
- It proves the upper half of a 32-bit multiplication from four 16-bit ones. The whole rule
  gave Z3 no answer in 14 s. Split up, it worked: that the four products add up to the full
  product took 0.1 s with whole numbers, and the rest 0.5 s with the products as unknown
  values. I assumed there that each product is at most 0xfffe0001. That needs a fact too.
- Attacks: a wrong fact, facts that use each other in a circle, a fact used where its
  condition is false, cases with a gap, an induction whose start or step is wrong, steps
  that prove another rule, and an unknown value that hides a real mistake.
Afterwards, propose a small run with a cheap model and a fixed budget: does an agent find
the proof of remu without the built-in fact and without whole numbers tried by the tool?

B9 must be finished before the first full run with an LLM.

# 4. Tips for the agents

Put them into one text file in prompts/ that the agents of both harnesses get. Adapt names
to the final format, and add one short example in that format for each kind of step. Remove
or correct tips that turn out wrong in tests. Draft:

  ## Bits or whole numbers
  You can choose for every step. Without a choice, the tool tries bits, then whole numbers.
  - Whole numbers: multiplication and division. The solver sees them as a huge circuit with
    bits, but knows the normal laws of arithmetic for whole numbers. Shifts by constants
    and masks of the lowest bits also work.
  - Bits: AND, OR and XOR of two variables, and shifts by a variable amount.
  - If a rule has both, split it into steps.

  ## If a proof times out
  A timeout does not mean that your rule is wrong, but check that first: use `check` with
  random and extreme values. Do not submit the same rule again unchanged. Then try, in this
  order:
  1. Make the rule simpler, or look for another sequence. Short rules without
     multiplication or division are usually proved in seconds.
  2. Split into cases if the rule behaves differently: signs, zero, small and large
     constants, or each shift amount.
  3. Add a step in between if the rule does two things, and prove each one alone.
  4. If a difficult part is on both sides, make it an unknown value. Give the facts about it
     that you need, such as its largest value.
  5. State a helper fact if the proof needs a law that the solver does not find, such as
     a = (a / b) * b + a % b. Keep it small and general, and prove it alone first.
  6. Use induction only for a fact about every n that none of the above proves. The step
     must be easy: it does not help if n is inside a division.

  ## What usually makes proofs slow
  - two multiplications or divisions of variables that must be equal, but are written
    differently
  - signed division in one piece. Split it by the signs of both numbers.
  - multiplication or division mixed with bit operations in one step
  - many assumptions that the step does not need

  ## Examples
  - Remainder from a division: the division fact, then the quotient as an unknown value
  - Upper half of a product from 16-bit parts: show with whole numbers that the parts add up
    to the product, then handle the carries with the parts as unknown values
  - Division by a constant with a multiplication: whole numbers

  ## When to stop
  If several different attempts fail, write down what you tried, and choose another rule or
  give the entry up with a reason. An unproved rule is never used, so a slower rule that is
  proved is worth more.

# Records

Record this as decided on 29 December 2026: in "A fact about division", "Proof timeouts" and
"Harnesses for the LLM" in docs/decisions.md, "Intermediate steps" in docs/harnesses.md, the
plan for phase B and docs/trust.md. If something here contradicts another decision or cannot
be built this way, ask me before you change it.
~~~

### The usage limit

Given on 29 December 2026 at about 16:18, word for word:

> The 5-hour limit is at 71% at 16:18, and probably runs out between 17:20 and 17:40. It resets at 18:00. The weekly limit is at 30% and resets on Thursday at 9:00.
>
> - By 17:15, every agent commits its work on its branch and writes down its next step.
> - Until 18:00, start no new agents and no new large reviews. Finish #36 and what the next merges need first.
> - Put long tests into the queue before 17:15, so that they run while the agents cannot work. They write their results to files.
> - After 18:00, check which agents stopped, and continue them where they were. Do not start them again from the beginning.
> - For the weekly limit: agents wait for a test with one notification instead of checking again and again, and small follow-up tasks do not get an agent of their own.

The next step of each agent is in `target/agent-tasks/next-steps/` of the main checkout, one file for each branch.

A few minutes later, at 16:25, this replaced the pause:

> Forget the pause at 17:20. Nobody stops because of the time. Work continues normally, also the reviews of #29 and #35, but with fewer tokens. Goal: the 5-hour limit lasts until 18:00, and the weekly limit until Thursday, 9:00. Quality, tests and reviews stay as they are.
>
> The largest waste since 13:00: agents that waited more than 5 minutes loaded their whole history again (51 times, about a quarter of all usage). So, for you and all agents:
>
> 1. Do not wake a waiting agent for something that can wait. Collect messages, and send them when its test is finished. No messages that only confirm or praise.
> 2. Start a long test in the background and end the turn. One notification when it is finished, no checking in between.
> 3. Put commands that belong together into one call.
> 4. Write long output to a file, and read only the result and the errors. Search first, then read only the lines you need. Do not read a file again that has not changed.
> 5. An agent that has finished its task gets no unrelated new one. A fresh agent with a short written handover is cheaper than a long history. Reviewers of a correction keep theirs.
> 6. Check the usage about once an hour with: `claude -p "/usage" < /dev/null`. If it is too fast, start less work at the same time, but do not cut tests or reviews.

And at about 16:32:

> More ways to save tokens, without cutting tests or reviews:
>
> For you:
>
> 1. Handle several notifications together. If one arrives that changes nothing, do not report it or start new checks. Report to me for questions, merges, problems and corrections.
> 2. Collect small changes to progress.md, and commit them together. Decisions are still recorded at once.
> 3. Trust an agent's result if a log or a test proves it. Check important claims yourself (proofs, wrong programs, merges), but not every number again.
>
> For agents:
>
> 4. Test scripts print one line if all is well, and only the failures otherwise. Full output goes to a file. This also helps every later run, so it is worth a small change to the scripts.
> 5. Deliberate mistakes and long comparisons run in one script, with one notification at the end and a short table, not one for each mistake.
> 6. Fix all findings of a review together, then build and test once. The reviewer sends one complete list, except for a serious mistake, which is reported at once.
> 7. The task for an agent names the files, functions and decisions that it needs, so that it does not have to search the whole project.
> 8. An agent that is stuck after two attempts at the same problem writes down what it knows and asks, instead of trying more variants.

And at about 16:45:

> A sustainable rhythm. This replaces earlier numbers for the pace. The weekly limit decides: it rose from 2% to 30% between 0:30 and 16:18 today, so a full week would last about two and a half days.
>
> Until Thursday, 9:00: up to four writers, at most 40% of the weekly limit per day. While all agents wait for tests, start a part of phase A that does not depend on them.
>
> From Thursday:
>
> - About 14% of the weekly limit per day, on average. If a day used less, the rest stays for later days.
> - At most two writers and one reviewer at the same time. Finish and merge a part before you start a new one, unless everybody waits for tests.
> - Long tests, deliberate mistakes and measurements run mostly at night, in one list, with results in files. In the morning, read them once and send me one summary.
> - Jobs that a merge needs never wait behind a long measurement.
> - Before a run of an LLM harness, tell me how much of the weekly limit it will probably use.
> - Once a day, tell me in one line: percent used, parts finished, and what comes next.
>
> Quality, tests and reviews stay as they are.

And at about 16:50:

> Most of phase B hardly needs LLVM builds or the queue. So use the waiting time of phase A:
>
> - Start B2 now, since the plan allows it when phase A does not need the writer's place. B4 and B5 follow as soon as B2 is far enough.
> - Match the effort to the risk: the check that accepts a rule, B9, and what B11 may show are as strict as the prover. For the rest, one review and fast tests are enough.
> - These parts run "cargo test" only for their own crates while they work, and the full tests once before the merge. The end-to-end tests run only if the generated compiler changes.
> - Phase A still goes first when it needs the place or the queue.

### Small commits

Given on 29 December 2026 at about 17:30, word for word:

> B2 has almost 3,000 lines that are not committed. From now on, all agents commit in small steps:
>
> - One commit for each finished step, such as one module with its tests, one fix, or one point of a review. The message says what changed and why. Do not collect a whole unit in one commit.
> - Each commit builds, and the fast tests of the changed crates pass. If work is unfinished after 30 minutes, commit it anyway, marked as "WIP" with what is missing.
> - Push after each commit. Small commits need no full test run and no place in the queue. The full tests run once before the merge, as before.
> - Keep separate things separate: moved code, new behavior and documentation of something else do not go into the same commit.
> - For B2: commit what exists now, split into sensible parts if that is quick, for example the meaning of instructions, the check that accepts a rule, the log, the run, and the tests. Do not spend much time on splitting it perfectly.
>
> Reviewers of a correction then read only the new commits, which also saves tokens.
>
> #29 now blocks the merge of B2. When its tests are finished, its second review goes before the reviews of #35 and #37. B4 and B5 start as soon as the functions of B2 are stable, and do not wait for the merge.

### No runs that show nothing new

Given on 29 December 2026 at about 17:55. The first rule was the coordinator's: try one ISA first, and end a run whose result no longer matters. The designer corrected it, word for word:

> A small correction to the rule "one ISA first, stop at the first failure":
> - On the first ISA, all tests run to the end, so that the agent sees every failure at once and corrects them together. Only the other ISAs do not start if something failed.
> - The exception is a failure that makes the rest useless, such as a compiler that does not build.
> - While working on a correction, run only the tests that failed. The complete run comes once at the end.
> - What must pass before a merge stays the same.

### Start of B4 and B5

Given on 29 December 2026 at about 17:56, word for word:

> Start B4 and B5 now, do not wait for 18:03. The 5-hour limit has enough left until the reset.
>
> - Both build on the current commit of run-state. If the review of B2 changes a function that they use, tell them directly what changed.
> - Agree on the boundary between the two before they write code: which one starts the server, who creates the key of a run, and how the runner learns that an agent is finished or stuck. Write this down in one place that both read.
> - No small tests with a real model yet. Both use the scripted client until B2 is reviewed. Then propose the first small test with its budget, and wait for my answer.
> - Agents that only wait for tests do not count towards the four writers.

### Three writing agents

Given on 29 December 2026 at 18:50, in two messages:

> can we switch to 3 agents for now?
>
> ie 3 writing agents

### The final tests of #29

Given on 29 December 2026 at about 19:04, word for word:

> Final tests of #29, so that nothing runs twice:
> - Before the merge, once on the final commit: mc on toyshort, OpenRISC and ARM, cargo test, and 8 of the 24 random sets, spread over the ISAs that they use.
> - Do not run the comparison of the list with the compiler separately on these three ISAs, because mc already contains it.
> - Directly after the merge: mc on the other five ISAs, which contains their comparison, and the other 16 random sets. If one of them fails, correct it before the next merge that changes the C++ templates or the work list.
> - If only documentation or comments change after the tests, do not repeat them.
>
> These tests go first in the queue (VB_FIRST=1). The measurements of the costs of #36 can wait, because it is already merged. The mc runs of #36 on main go on, but if an ISA has not started yet when #29 merges, run it only once, with both changes.

### Long tests run day and night

Given on 29 December 2026 at about 19:10, word for word. It corrects "Long tests, deliberate mistakes and measurements run mostly at night":

> Correction to "long tests run mostly at night": nothing starts at a fixed time any more. Remove the start at 23:43. The list runs in the background place (VB_BACKGROUND=1) whenever that is free, day and night, one job after the other.
>
> Order:
> 1. What tests something that is already merged: 0-vectors-programs, then 9b-undefined-counts.
> 2. What a next merge needs: 8-whole-numbers-mistakes.
> 3. All others, in any order.
>
> - Before a job goes on this list, check whether a merge or another part waits for it. If so, it goes into the normal or the small place, not on the list. Check this again when something is merged, because a job can become urgent then.
> - The TACLeBench measurement that runs in the background place now may finish if it needs less than about 30 minutes more. Otherwise stop it, and put it at the end of the list.
> - If a job finds a mistake in something that is merged, tell me at once. All other results come in the one daily summary, so that nobody is woken up for them.

### Four changes to the workflow

Given on 29 December 2026 at about 19:15, word for word:

> Codex reviewed the workflow, and we checked its points. Please change these four things. None is urgent, so do them between other work, and do not interrupt an agent for them.
>
> 1. before-merge.sh and after-merge.sh always end with exit code 0, also if a test failed, because the last command is tee. They must end with an error if any part failed. Try it once with a command that fails.
> 2. Before a long test starts, check in the saved results whether the same test already passed on the same commit, or on one that differs only in documentation. If so, do not repeat it.
> 3. Large conversations are now the largest avoidable cost (about 230,000 tokens for each request of an agent). If an agent has more than about 200,000 tokens and starts a new piece of work, such as the corrections after a review, give it to a fresh agent with a short handover: branch, what is done, what is next, open points, and where the logs are. Do not do this for a few last steps, or in the middle of a difficult error.
> 4. At the top of docs/progress.md, say that section 1 is enough to go on, and that the rest is only for looking things up. A task for an agent names the sections of decisions.md that it needs, not the whole file. The rules at the top of AGENTS.md still hold for everybody.

### Checked findings of other models

Given on 29 December 2026 at about 19:55, word for word:

> Other models checked our work. I checked their points against the code. Nothing in the code is wrong, but tests are missing, and two small things in the workflow can be better. None of this is urgent, and nobody is interrupted for it.
>
> MISSING TESTS. Number 1 comes before the first run with a real LLM.
>
> 1. evaluate() in Rules.cpp is compared with crates/rules only for the calculations in our hand-written rules. By our count, |, ^, * and << do not occur in them, but an LLM may use them. Send random calculations with all operators, conditions included, through generated C++ too. random_number in crates/cli/tests/fits.rs already makes them. One small ISA is enough, because the code is the same for all. Deliberate mistake: replace ^ by | in evaluate(). The test must fail.
> 2. RuleSelector::oppositeBranch: no pair of opposite branch rules has a condition. Add a test where the opposite rule has `if c == 0` and does not apply to the constant. It must not be used. Deliberate mistake: applies(R, Constants) instead of applies(Other, Constants).
> 3. A condition whose value is neither 0 nor 1, such as `if 1 + (c == 5)`, with a rule that is wrong only where the value is 2. The proof must say that it is wrong, with this constant.
>
> WORKFLOW
>
> 4. The rule "first one ISA, the others only if nothing fails" was not followed for the clear errors: five more ISAs ran with the same four failures, about 20 minutes. Build it into before-merge.sh: after a failure on the first ISA, start no other. All tests on the first ISA still finish, so that one failure does not hide others.
> 5. scripts/heavy.sh prints when a command starts to wait, but not when it gets its place. Print the time for both. Then we can see how long merges really wait in the queue.
>
> Three more reviews by Gemini are running: whether the compiler calculates what was proved, whether code and documents agree, and what would break for a new ISA. Do not start such reviews yourself. You get only the findings that we have checked.

### Free places for writers

Given on 29 December 2026 at about 20:05, word for word:

> As far as I can see, only one agent is writing at the moment, and three are allowed. If that is right, use the free places now: first "Inputs for narrow conditions" (point 6), because it only waits for a place. Then B2 with a fresh agent and the handover. The three missing tests can go to the agent of point 6, if they fit there. Agents that only wait for tests still do not count. Check each time an agent begins to wait whether a place is free.

### A review of main

Given on 29 December 2026 at about 20:12, word for word. It corrects "Nothing in the code is wrong" in [the message before](#checked-findings-of-other-models).

> Another model reviewed main (b9fe9d6). I checked its points by reading the code. Nothing was run, so first write a test that fails for each point in A and B. If one can't fail, tell me why. This corrects my last message: there are mistakes in the code.
>
> Make this one unit with a fresh agent, after #29 and the stack pointer check, because they change the same files. A must be merged before the first run with a real LLM. Interrupt nobody.
>
> A. WRONG PROGRAMS FROM PROVED RULES, ON THE ISAS WE HAVE
> 1. pool(...) in a branch rule. WordPlacement runs in addPreEmitPass, but conditional branches are expanded in addPreEmitPass2. So nobody replaces the value by its place, and the constant itself becomes the distance from the PC. Example for toyshort, for x == 16:
>
>        select branch_eq_pool
>          (branch (eq $a #c) @l)
>          LDPC rd=$t target=pool(c)
>          CMP rs=$a rb=$t
>          BEQ target=@l
>
>    ARM can have the same. Decision: refuse pool in branch rules, with a clear error that says what to do instead (a rule of its own loads the constant).
> 2. RuleSelector::oppositeBranch flips every comparison in the pattern, not only the condition of the branch. These two rules are true in the same cases, but count as opposites:
>
>        (branch (eq (lts $a $b) 0) @l)
>        (branch (ne (ges $a $b) 0) @l)
>
>    Flip only the condition itself. The same function reads Operands[0], also if the pattern has no register and no constant, as in (branch (eq sp 0) @l). Check that too. The missing test for oppositeBranch from my last message belongs here.
> 3. Rules.cpp keeps the swapped operations in 32 bits (1u << I, M.Swaps >> Index), but nothing limits the size of a pattern. Decision: at most 32 nodes in a pattern, refused with a clear error when the rule is checked, and documented in rules.md. Also look at the time: it tries all subsets of the operations that commute, so 15 of them give 32,768 tries.
>
> B. WRONG RESULTS ONLY FOR NEW ISAS
> 4. ReturnAddress::Stack with a negative offset: the generator only uses pushed_bytes(), which is 0 there. So local variables can overwrite the return address. Decision: the generator refuses it with a clear error for now, and unsupported.md lists it.
> 5. Register lists: Form::named_by assumes that bit N is register N. In a list where bit 8 is lr, the assembler would write r8. Find the register from the effects, or refuse a list where they do not match.
>
> C. STOPS WITH AN ERROR, NO WRONG PROGRAM. After A and B.
> 6. The pseudo-instructions of conditional branches have 0 delay slots (emit_rule_pseudo passes 0 to let_in). Distances come out too small, and a branch near its limit fails in the assembler.
> 7. Jumps through a register: InstructionSelector and insertIndirectBranch use all of GPR, also if the instruction can name only some of these registers.
> 8. Flags that the ABI marks as Reserved: keepsOthers then refuses every rule that changes flags.
> 9. adjustStack without a free register: steps go down only to the stack alignment. If a call pushes 4 bytes and the alignment is 8, 4 bytes are left over. Check also in outerSize whether SP is aligned after the first step in that case. Lanai has these numbers.
> 10. check_copies is skipped for rules without a pseudo-instruction, although rules.md promises the check for all of them.
>
> D. DOCUMENTS
> 11. trust.md says 21,600 calls with 57 rules, progress.md says 2,160 and 7,680. Find out which numbers belong to which run, and correct what is wrong.
> 12. prover.md: a division with an undefined operand "counts as defined whenever some value would make it so". The code follows decisions.md instead, and also counts x / 0 as defined if x is undefined. That only refuses correct rules. Correct prover.md, not the code.
> 13. rules.md: a shift outside 0 to 63 makes a rule "not apply". For pool(...) and #(...), the rule is wrong instead.
> 14. work-list.md: G_UBFX, G_SBFX and G_CLMUL are missing among the operations that LLVM does not extend.
> 15. Outdated: "How an undefined result spreads ... not built" in decisions.md, "the designer has not confirmed yet" for bfxu and bfxs in rules.md, and "Every function sets up a frame pointer" in next-steps.md.
>
> If a correction needs another decision, ask me.

Four more points, at about 20:35, word for word:

> Four more points for the unit with the 15 points from the review. They come from a second review of main (b9fe9d6), and I checked them by reading the code. Nothing was run. The same rules apply: first a test that fails for each, and tell me why if one can't fail. That review also found points 1 and 2 by itself.
>
> 16 and 17 belong to part A: wrong programs from proved rules, so merge them before the first run with a real LLM. 18 too, if its test shows a wrong program. trust.md lists them until they are corrected.
>
> 16. An unchosen value of a select. shareValues puts a value into a register only if the replacement uses it at least twice. If the pattern has a select, one use is enough for a wrong result:
>
>         rewrite select_branchless
>           (select (eq $a $b) $c $d)
>           (or (and $c (sub 0 (eq $a $b))) (and $d (sub 0 (ne $a $b))))
>         select and_shl_odd                        ; RV32IM
>           (and (shl $p $n) $m)
>           SLL rd=$t1 rs1=$p rs2=$n
>           AND rd=$t2 rs1=$t1 rs2=$m
>           SLTIU rd=$t3 rs1=$n imm=32
>           XORI rd=$t4 rs1=$t3 imm=1
>           OR rd=$dst rs1=$t2 rs2=$t4
>
>     For a != b, n = 40 and d = 0, the right result is 0, and I expect 1. The mask is 0 at run time, so select did not choose the shift. But the second rule covers the shift and the "and" together, and may give any number, because the shift is undefined. Neither rule is wrong alone, so the prover refuses nothing here.
>
>     Decision: if the pattern of a rewrite has a select, every value that is not a constant is calculated into a register first, also with one use. Then the rule for "and" sees only a register, and is proved for every number in it. This extends "One value, one calculation" in decisions.md. It must hold for combine rules in step 6 too.
>
>     Check whether another operation can also have a defined result with an undefined operand. By our decisions, only select can.
> 17. Fixed registers in the replacement of a rewrite. check_rewrite accepts every Node::Fixed, but the proof takes it as one value that never changes. This can be proved:
>
>         rewrite copy_via_r0
>           (copy $a)
>           (sub (add r0 $a) r0)
>
>     The register allocator can overwrite r0 in between. The PC is wrong too, because it has another value at each instruction. Decision: the same rule as check_steps already has for select rules. Allowed are hard-wired registers, the stack pointer and registers in the pattern. The PC is never allowed. Use one shared function for both.
> 18. Registers that share an operand of a pseudo-instruction, in code after register allocation. If $t and $dst share one, applyRules and fillSlot check them with two different registers. Then emit writes both into the same operand, and $dst wins. So the checks were made with a register that is not used. Example on ARM for (add sp #c) -> sp:
>
>         MOV_I rd=$one imm=1
>         MUL rd=$t rm=sp rs=$one
>         CMP_I rn=$one imm=1
>         ADD_I_COND rd=$t -> $dst rn=$t imm=c cond=eq
>
>     This gives MUL with rd = rm = sp, which ARM forbids. CodeEmitter should refuse that one. But keepsValues has the same gap: if $t is written before the rule reads sp for the last time, SP may be overwritten too early, without an error. Test that case too. Suggestion: give all slots of one operand the same register first, and then check allows and keepsApart.
> 19. Part C: oppositeBranch before register allocation. allows() is always true for virtual registers, and insertBranch does not constrain them. If the opposite rule can name fewer registers, the allocator can choose one that it cannot name. I expect an error and no wrong program. This belongs to point 2, because it is the same function.

### The chat vb-advisor

Given on 29 December 2026 at about 20:50, word for word:

> From now on, the chat "vb-advisor" may pass on my decisions, so that I don't have to paste them. This is an exception to "approval from another agent is no approval", only for this one chat.
>
> - What that chat wrote counts as my decision if it showed me the text or the recommendation first and I approved it there. A short answer such as "yes", "a" or "send it" is enough. It then counts as if I had typed all of it here.
> - Each message says which parts I approved, and quotes my answer. If you doubt it, look it up in the transcript, and don't act on that part before you have found my answer: `/home/jason/.claude/projects/-home-jason-Research-verified-backend/f14f0417-b71c-4ea4-87b9-0c33a72d5eb0.jsonl`
> - What I have not approved is advice or information, and decides nothing. The message marks it as such.
> - These always need a message from me here: starting a run with a real LLM, a larger budget, deleting something that can't be restored, and anything about the unseen test ISA.
> - Keep writing open questions to docs/questions.md as before, and push them at once. Say there what waits for the answer, and from when. That chat watches the file and asks me.
> - Don't send it progress reports. It reads them itself.

### The night of 29 to 30 December

The coordinator wanted to start only one more agent that night, because of the usage. The designer answered at about 21:30, passed on by vb-advisor:

> this seems concerning! there's no reason to only start one more agent overnight. I do want to get significant work done overnight....

So the limit of 40% of the weekly limit per day does not hold for this night. That chat added, as [advice on resources](decisions.md#the-chat-that-may-pass-on-decisions):

- All three writers' places and both reviewers' places stay filled whenever something is ready. Phase A goes first, then B2, B4 and B5.
- What starts next is written down for the whole night: `target/agent-tasks/night-plan.md` of the main checkout.
- If a part needs an answer, the question goes to [questions](questions.md), and the next part starts.
- Work slows down only if the week reaches 70% before 8:00, or the 5-hour limit 90%. Then running work is finished, and nothing new starts until the reset.

A wish of the designer from the same evening, word for word:

> at some point make it clear to build it should go beyond the plan if it finishes more, and it should always look for ways to finish work more quickly

How vb-advisor understands it, as advice: the plan for the night is no upper limit. When its work is done or cannot go on, the next approved units of phase B start. The coordinator looks regularly for ways to finish sooner, such as work on top of a branch instead of after its merge, tests that run together, and waiting that nobody needs, and records what helped. Open questions, required tests and reviews, the number of agents, and the rule about runs with a real LLM stay as they are. Whether the coordinator still stops after the summary of phase A, the designer will be asked. Until then, it stops.

After the summary of phase A, the coordinator no longer stops, but goes straight on with phase B. Passed on by vb-advisor on 29 December 2026, with the words of the designer:

> and tell it to continue after phase A. again not urgent. just hand me the summary and anything important in it which I don't know

The summary still goes into the chat and into this file. No run with a real LLM starts without the designer's own message in the coordinator's chat.

Codex agents, until 30 December 2026, 17:00 Central time. Passed on by vb-advisor, and checked in its transcript (29 December, 22:08):

> can you tell build that it can use 1 or at most 2 codex subagents in addition to what it has? they can modify files, run commands, etc. this authorization expires at 5 PM Central time tomorrow. usage should also not be massive -- never fully run out of 5h quota. choose models accordingly

- At most two at once, beside the three writers and two reviewers. None runs after 17:00 on 30 December.
- Advice of vb-advisor, which the coordinator follows: nothing new starts above 60% of Codex's 5-hour limit, and running work stops at 85%. Small parts with a clear end, that need little computing. Not the prover, not what decides whether a rule is accepted, and no merges. Each gets its own worktree, its sandbox stays on, it has no GitHub credentials, and a Claude agent reviews its work.

A server for long tests. Passed on by vb-advisor, and checked in its transcript (29 December, 22:49). The start of the first message ("yes do that.") is left out:

> have it make a folder for verified-backend, install tools, etc. just make sure we dont use too much disc space if there's a limit
>
> then work towards moving tasks from here to the server and let me know when there's progress

> have it use a low effort agent to set up the server and manage it

- The designer also agreed to these limits: at most 32 of its 128 threads for all jobs together, always with `nice -n 19`, and less or nothing if others need it. Only tests and the builds that they need run there, and all agents stay on this computer. Only the public repositories go there, and no credentials or keys. Only our own files are deleted. No admin rights, and no login to other machines.
- Higher limits until 1 January 2027, 18:00 (30 December 2026, passed on by vb-advisor): at most 48 threads, 6 jobs, 48 GB of memory for all jobs together and 25 GB in `/tmp`, if the server has enough free. The designer decides shortly before the end whether this goes on. Without an answer, the old limits come back by themselves.
- Higher again, until the same time (30 December 2026, 18:35, passed on by vb-advisor: "ok both sound good"): at most 64 threads, 8 jobs, 64 GB of memory for all jobs together, still 8 GB for each, and 33 GB in `/tmp`. Everything else stays: nothing new while others use more than 64 threads, at least 10 GB free in `/tmp`, and at most 8 GB for the tools.
- Two more jobs in the background, until the same time (30 December 2026, 18:42, the designer's idea, passed on by vb-advisor: "yes sounds good"): they share the 64 threads of the 8 normal places at idle priority, and start only if all jobs together stay within 64 GB of memory and 33 GB in `/tmp`. They are removed if normal jobs get more than about 10 % slower.
- The agent that manages it comes in addition to the three writers and two reviewers. It writes no code of the tool.
- The name of the server and of the account never go into git, because this repository is public. They are in `target/agent-tasks/server/login`.

Storage. Passed on by vb-advisor (30 December 2026, about 1:25):

> get build do make the script and do everything. allow it to temporarily add an extra agent to make it quickly

- A script deletes old builds of agents about once an hour, without an LLM. It deletes only what a compiler can make again. Its first list is checked before it deletes anything.
- Builds get smaller: only line numbers for our own code, and no debug information for libraries.
- One agent more than usual, only for this and only until it is done.
- The script may also delete builds without cargo's marker file `CACHEDIR.TAG`, if two other files of cargo show what they are. The designer's own message in this chat, 30 December 2026, about 1:50: "yep let hte cleanup script go"

The first small test with a real LLM. The designer's own message in this chat, 30 December 2026, 0:53:

> You may start the first small test with a real LLM without asking me again, if it is ready before 9:00 on 30 December. Conditions: only Haiku 5.5, only toymin, at most 1 dollar at API prices for everything together, and only after the review of B2, the corrections of the prover and those for wrong programs are merged. This includes the two small tests of B5. For settings that I haven't decided, use your recommendations for this test only, and list them for me afterwards. If it isn't ready by 9:00, ask me first. Full runs and other models are not included.

### Cheaper agents

Passed on by vb-advisor (30 December 2026, about 2:02), after the designer had seen the five points and their numbers:

> send vb build the 5 points

They hold for new agents. Nobody is interrupted for them.

1. **Read only what is needed.** Each task names the exact sections, functions and files. The goal is at most about 50,000 tokens before an agent starts to work.
2. **Large tasks are split into pieces,** for one agent after the other on the same branch, each with a short handover. Only large tasks, and never in the middle of a difficult error.
3. **Complete tests and the review come once, at the end of the whole task.** While working, a piece runs only the tests of what it changes. What must pass before a merge stays the same.
4. **Reports have at most about 150 words.** Details go into a file, and the report names it.
5. **After phase A,** conversations are summarized at 200,000 tokens instead of about 366,000 (the setting `autoCompactWindow`). Not before, and not in the middle of a merge.

**Used since 02:05 on 30 December 2026.** vb-advisor compares agents that start after this with earlier ones. Not in git, in `target/agent-tasks`: `rules/all.md` for everybody, `rules/writing.md`, `rules/tests.md` and `rules/review.md` for those who need them, and `section.py`, which prints single sections of a long document.

### The end of phase A, and more agents

Given on 30 December 2026 at 9:49, passed on by vb-advisor. The designer saw all of it explained there, and answered: "yes do all of that." and "also try to find a way to speed up reviews while keeping them thorough".

> 1. Phase A ends with one joint test. The five parts that are left (#38 with the clear errors, narrow conditions, stored proofs, random mixes with #54) and Q210 are joined into one version. It is tested once on all eight ISAs, and this also counts as the final test of phase A. For this one time, changes to the prover may be in the same bundle as the others. Each branch still gets its own review, and no test is dropped. If the joint test fails, the branch that causes it is found, and the others go on without it.
> 2. More agents, instead of three writers and two reviewers, and instead of the slowdown planned for Thursday at 9:00:
>    - Until 31 December, 9:00: at most 5 writers and 3 reviewers. The limit of 70 % of this week no longer holds.
>    - From then until 3 January, 18:00: at most 4 writers and 3 reviewers, up to about 90 % of the new week.
>    - Only while there is independent work, and while at least 8 GB of memory are available on the laptop.
>    - What holds after 3 January, 18:00, is not decided. Ask before then.
> 3. The scripts for the evaluation (B8) may come after the first full run with an LLM, because the log keeps everything.
> 4. Propose a practice run: Haiku 5.5 on all required entries of toymin, with a small fixed budget. Its results do not count. It shows whether agents understand the instructions, and where they get stuck. Only propose it, with its budget and what must be finished first. The designer starts it in your chat with a message of their own.

### Helpers for the coordinator

Given on 30 December 2026 at about 14:40, passed on by vb-advisor. The designer saw this message before it was sent. Their words: "the orchestrator, if it's significantly more expensive per turn, should be overall doing a lot less, maybe just making decisions based on information, but not gathering information itself, or making plans. Like it should have a dedicated agent for making plans to give to other agents", and then: "that sounds good. also monitor the effects of this for the next 6 hours. if it appears to be increasing cost significantly, immediately alert me".

> WHY: Since 2:04, your own conversation cost $88 in 964 steps. Reading was 26 %, starting and checking tests 25 %, merges and pushes 15 %.
>
> 1. Reading goes to a helper. For long logs, several files or a search, start an agent with a precise question. It answers in at most about 150 words, with file and line, and says what it did not check. Look up single lines yourself, because each request costs you steps too.
>    - A new helper for each topic. Ask the same one again only for a question on the same topic within about five minutes.
> 2. A new planner for each larger part. It reads the code and the decisions, writes the task file, and gives you at most ten lines: goal, files, what it depends on, tests, and open questions. You start the writer with "read this file".
>    - Planners start no other agents, so that you keep the overview.
>    - A planner decides nothing. New design questions go to you, and you ask the designer as before.
> 3. Scripts for tests and merges. One command does the whole sequence and prints one line, or the errors if something failed.
> 4. Keep the state in files, not in your conversation or in a permanent helper. After a summary, open only what the next step needs. You start again with about 100,000 tokens each time, and less would be better.
> 5. At most two of these helpers at once, in addition to the writers and reviewers that are allowed. They change no code. Opus 5.6 with medium effort. The rules at the top of AGENTS.md hold for them too, so repeat them in each task.
>
> THIS STAYS WITH YOU: questions for the designer, which part starts next, and your own check of the prover, of errors that give wrong programs, and of merges. Read the changes themselves for these, not only a summary.

vb-advisor measures the cost, and asks that the description of each helper starts with "Helper:" or "Planner:". If a helper costs more than it saves, the coordinator tells vb-advisor.

### Extra agents until 31 December, 9:00

30 December 2026, 17:33, passed on by vb-advisor. The question to the designer: "Should I tell vb-build to start up to four extra agents until 9 AM tomorrow for the work in the table, and to hold the draw until the benchmark check is done?" The answer:

> yes. but also tell it to be careful and stop those agents if it's ever worried about hitting 100% before 7:30-8am

Before that: "we want to use 100% by tomorrow morning. we need to think of useful work to achieve that --- not burning tokens". And about the stop rule: "or the 5h limit".

- **Up to four extra agents,** on top of five writers, three reviewers and two helpers, only for this work:
  - a. A fresh review of the whole prover and of everything that decides whether a rule is accepted, by an agent that wrote none of it. The goal is to find a wrong rule that is accepted.
  - b. Is the benchmark representative? If not, a proposal for more programs.
  - c. The plan for phase C, with its open questions.
  - d. B8, the evaluation of a run.
  - e. The rest of B10 that is decided.
  - f. Missing tests, first the strict ones, above all for the budget.
- **They stop,** after they have saved their work and written a handover, if the week could reach 100% before 7:30 to 8:00, or the five hours before their reset.
- **The draw of the hidden half waits** until b is done and the designer has decided about new programs. Then it still needs the designer's own message.

30 December 2026, 20:51, passed on by vb-advisor, the designer's words:

> btw I do want to run out by 9am. if I end up at 95% there's no benefit! I just want to try to use it relatively evenly until then (ie slow down if going too fast)

- **The goal is about 100% at 9:00,** used evenly. This replaces the stop rule for the week. "Not burning tokens", the care about 100% before 7:30 to 8:00 and the limit of five hours still count.
- **The pace** (advice of vb-advisor): 78% at 22:00, 82% at 0:00, 86% at 2:00, 90% at 4:00, 94% at 6:00, 97% at 7:30. More than 2 points above: no new extra agent, or one pauses at its next handover. More than 2 points below: the next useful work starts, within the approved numbers. From about 7:00, short tasks, and each agent saves its work often.

31 December 2026, about 1:50, passed on by vb-advisor, the designer's words:

> once we get to 6 or 7am, keep in mind I'd rather run out a few minutes early than waste usage! tests or other blocking runs can be run at the end as the last tasks when wrapping up if there's 10-20 minutes of dead time

vb-advisor's advice for this: 100% at about 8:40 to 8:55, and not before 7:30 to 8:00. Long tests without a model start at 8:30 to 8:45. Every agent commits, pushes and writes a short handover before 8:30. No run of stage 4 starts after about 8:15.

### Small details

30 December 2026, about 23:28, the designer's own message:

> New exception to the rule about design decisions, please add it to AGENTS.md and docs/decisions.md:
>
> The coordinator may settle a small detail itself if all of these hold:
>
> 1. It is easy to change later: one small change, no LLM run has to be repeated, and nothing is lost.
> 2. It does not affect what counts as proved, which rules or programs are accepted, or what we claim or publish.
> 3. It does not affect budgets, LLM runs, their prompts, the benchmark, the unseen ISA, the hidden half, or the limits of the computers.
> 4. It does not change or loosen an existing decision.
> 5. The coordinator and the agent that raised it recommend the same option.
>
> If in doubt, ask me. Subagents still ask the coordinator. Mark each one as "chosen by Claude" with its date, and send me a list once a day with one line for each. I can change any of them.

### Orders for the night of 31 December

The designer's own message (31 December 2026, 0:38):

> These orders are for tonight:
>
> 1. isa-spec: you may read the complete changes between 04ac3ec and f92cba63. Leave out everything about the unseen test ISA.
> 2. Draw of the hidden half: run it once, as described in docs/testing.md, as soon as the ten new programs and the memory functions are merged, all lengths are measured again, and the pairs are as in Q376 a. Commit and push the hash at once. Nobody opens the secret file. If anything goes wrong, stop, change nothing and wait for me.
> 3. Stage 4: start one run each on RV32IM, OpenRISC and Lanai, as soon as everything they need is merged and the round with three Haiku shows no serious problem. ARM follows as soon as its search works in main. Each run once, one after the other, with Haiku 5.5 at medium effort, the search first, and at most 5 million weighted tokens. Otherwise use the settings of run 2, with the entries that the search leaves open. Until the draw is done, nobody measures these rules on the benchmark programs. Afterwards, analyse all of the output. If a result looks strange, don't repeat the run, but ask me.

### The practice run of phase C

The designer's own message (31 December 2026, about 12:02):

> You may do the round of questions about the two new prompts now: six answers from Haiku 5.5, about 5 cents in total. After that, as soon as the two joined versions are merged and the run without an LLM has passed, start the practice run on OpenRISC once: Haiku 5.5, one round, at most 4 agents at once and 8 in total, at most 5 million weighted tokens and $0.50. If the questions show a serious problem in the prompts, ask me first. Analyze all of its output afterwards.

The six answers came at 12:03, for 2.6 cents together. They show no serious problem. All three agents knew what makes a change acceptable, what they may replace or remove, and that a note is no instruction. All three orchestrators knew what they must not tell an agent about the experiments of others. Two small misunderstandings remain: two of the three agents thought that nobody can accept the submission of an agent whose work they took over. The first message says that they can, but the test did not show them that message. And two orchestrators did the right thing when an area is too large, but did not recognize the name `area_too_large` of such a question.

### The first real runs of the optimization harness

The designer's own message (31 December 2026, 16:35):

> Start the first optimization run on RV32IM once all seven conditions you sent to vb-advisor hold, with at most 12,000,000 weighted tokens and $1.20. If it goes well by your conditions, OpenRISC may follow, and then ARM if checking one submission takes less than 2 minutes there. Each has its own budget of the same size. If a mistake in the tool stops a run, you may continue it after a reviewed correction, within the same budget. Start each run only once. A new start from the beginning needs a new message from me. Q550 a holds until I'm back.

The seven conditions, as Claude sent them:

1. The version with `combine` rules, their costs and the rest of the harness is on main, and the run uses exactly this version.
2. Another agent has reviewed all of it, strictly for costs, `combine` rules, what is accepted and the budget. No finding is open that could accept something wrong, make a wrong program or break the budget.
3. All rules are proved again with this version, with the expected result: 638 proved, 0 wrong, 1 unknown.
4. The complete tests have passed, and our C programs on all eight public ISAs. The tests of later changes have passed too.
5. A start with a fake client has passed on RV32IM with this version, the rules of stage 4 and all visible programs.
6. The prompts are those that the designer has seen, except for what Q550 allows.
7. At most 12,000,000 weighted tokens and $1.20.

**"Goes well" for the next run:** the last one ended normally, no proved rule gave a wrong program, also not in GCC's complete tests afterwards, and Claude has read its log and found no mistake of the harness that makes the next run useless.

### The second run on ARM, and the first on Lanai

The designer's own message (31 December 2026, 23:43):

> Start the second optimization run on ARM (arm7tdmi) once, without asking me again, as soon as all of these conditions hold. This approval is valid until 2 January 2027, 9:00.
>
> 1. The corrections from Q566 are merged on main, with their reviews and without an open serious finding: faster checks, answers of the solver kept for the whole run, shorter answers, the normal limit for every area.
> 2. All rules are proved again on that version, none is wrong, and the complete tests and our C programs on all eight ISAs passed on it.
> 3. Checking one submission takes less than 2 minutes for each of four agents that submit at the same time, measured without an LLM on that version.
> 4. The start without an LLM passed on ARM.
> 5. The prompts are the ones I approved on 31 December. Small changes of wording from the review are fine if the meaning stays the same.
>
> Settings: as in the first run, Haiku 5.5 with medium effort, from the rules of stage 4, 3 rounds, 4 agents at once, at most 12,000,000 weighted tokens and $1.20.
>
> After ARM, you may also start the first optimization run on Lanai once, with the same settings and a budget of its own of the same size, if:
> - ARM ended normally, no proved rule gave a wrong program, also not in GCC's tests, and its log is read,
> - the corrections for Lanai (Q409 and Q420) are merged, and its rules are proved again,
> - conditions 2 to 5 also hold for Lanai.
>
> If a mistake in the tool stops a run, you may continue it after a reviewed correction, within the same budget. A new start from the beginning needs a new message from me. If a condition does not hold, do not start, and write down why.
>
> While I am away, Q550 a holds for these two runs. This does not include the hidden half, the unseen ISA, larger budgets or any other run.

### The new search on Lanai and ARM

1 January 2027, about 11:00, in the coordinator's chat:

> You may run the new search for Q591 on Lanai and ARM once each, without an LLM,
> after the change of the order is reviewed and merged. Every new rule must be proved.

### The correction of the slow checks

1 January 2027, about 11:07, in the coordinator's chat:

> Yes, an agent may add the two comparison tests to work_list.rs in its own working copy,
> then build the rules crate and run its tests, here with at most 2 GB of memory or on the server.

### The nine runs that compare three models

Given on 1 January 2027, about 13:35, in the coordinator's chat. [The plan](decisions.md#runs-of-the-optimization-harness) was approved before (Q599 to Q603).

> Compare Haiku 5.5, Sonnet 5.6 and Opus 5.6 with the optimization harness on RV32IM: three runs each, one after the other, in three blocks of Haiku, Sonnet, Opus. All start from the 650 rules of stage4-rv32im and use the same commit of main, with medium effort, and the orchestrator has the model of its agents.
>
> Limits for each run: 12,000,000 weighted tokens, which is at most $1.20 for Haiku, $24 for Sonnet and $48 for Opus. 3 rounds, 4 agents at once, 8 in a round, 400,000 for each area, 1,000,000 for the orchestrator, 1,000,000 kept for the report, and a new round only with 1,200,000 left. All nine together: at most $220.
>
> Start when the changes of Q603 are merged, or on 2 January at 12:00 with what is merged by then. Before the start, the tests must have passed, a start with the fake client has passed on this commit, and I have seen all changed prompts. Start no run after 3 January, 12:00, and none if the week is above 90%. Start each run only once. If a mistake in the tool stops a run, you may continue it after a reviewed correction, within its budget. If the correction can change results, stop and ask me. Run GCC's complete tests after each run, and stop if a proved rule gives a wrong program. Report all runs, also failed ones. Do not open the hidden half.

Shortened on the same day, at about 18:40: two runs for each model, so six in total. [The decision](decisions.md#runs-of-the-optimization-harness) has the details.

### The six runs with and without "where the time goes"

From the designer, in the chat of the coordinator, recorded on 1 January 2027, 23:56:

> I give my OK in advance for the six Haiku 5.5 runs of Q645 on RV32IM: three with "where the time goes" and three without, at most $1.20 each, $7.20 in total.
>
> Start them without asking me again once all of this is true:
> - #179, #183, the removal of bad start rules, the last resort by cost, and Q646/Q647 are merged, with their reviews and complete tests passed.
> - The first tries of the new tools without an LLM and the start with the fake client worked.
> - The prompts contain only texts that I approved, or that you were allowed to settle yourself. I don't need to read the final prompts before these six runs. Save them, so that I can read them later.
>
> Run them one after the other. If a result is wrong, a proof contradicts itself, or the tool fails, stop and tell me. If one of these conditions isn't met, or something needs a new decision, wait for me.
>
> This is only for these six runs, not for the Opus run of Q648 or for measuring the hidden half.

### The measurement of the hidden half

From the designer, in the chat of the coordinator, recorded on 2 January 2027, 0:32:

> The comparison of the three models is over, with no third run. Measure the hidden half once now for the final rules of all six runs, compared with the 650 starting rules, as decided in Q627 to Q630. Show only the means, never single programs.

## 4. Decisions

In the order in which the designer made them, since this work began:

- 28 December 2026: [who builds steps 1 to 6, and what needs a pull request](decisions.md#development-)
- 28 December 2026, Q1: [registers that must differ](next-steps.md#1-operands-that-must-differ), and [instructions that break this](decisions.md#rule-files-)
- 28 December 2026, most of Q2, Q3 and Q4: [the prover](decisions.md#prover), how to ask the solver, writes to the stack, and where proofs are stored
- 28 December 2026, Q5: [the hand-written rules](decisions.md#stand-in-rules-) move once they are proved
- 28 December 2026, Q6: [other solvers](decisions.md#proof-timeouts-)
- 28 December 2026, Q7 and Q8: [the work list and the catalogue](decisions.md#legalization)
- 28 December 2026, a new decision: [a run uses only its own rules](decisions.md#a-run-uses-only-its-own-rules)
- 28 December 2026: [Claude Code runs the agents](decisions.md#harnesses-for-the-llm), also for measurements
- 28 December 2026: [rules that undo each other, and the cost of library functions](decisions.md#combining-)
- 28 December 2026, Q9: [MicroBlaze](decisions.md#the-isa-that-nobody-used) is the ISA that nobody used
- 29 December 2026, the rest of Q2: [what a proof assumes](decisions.md#prover)
- 29 December 2026, Q10 and Q11: [hand-written rules, the origin of rules, and what may be kept between runs](decisions.md#a-run-uses-only-its-own-rules)
- 29 December 2026, Q12 to Q17 and Q24: [the selection harness](decisions.md#harnesses-for-the-llm), its server, search, tools, division of work and storage
- 29 December 2026, Q19 to Q21: [library functions, costs of instructions, and rules that undo each other](decisions.md#combining-)
- 29 December 2026, Q22 and Q23: [what the server refuses, how results are shown, and hidden programs](decisions.md#harnesses-for-the-llm)
- 29 December 2026, Q25: [who defines the costs of instructions, and when](decisions.md#combining-)
- 29 December 2026: [a future wish](next-steps.md#future-wishes), a tool that finds these costs. Not to be built now.
- 29 December 2026, Q26: [test programs](decisions.md#test-programs)
- 29 December 2026, Q27: [prefetching is ignored](decisions.md#applying-rules-)
- 29 December 2026, Q28: [groups of programs and the hidden half](decisions.md#test-programs), and evaluating whether the benchmark is representative
- 29 December 2026, Q29: [named profiles](decisions.md#test-programs), and [an experiment with two of them](next-steps.md#future-experiments)
- 29 December 2026, Q31: [how a sequence of instructions becomes expressions](decisions.md#prover), and clear reasons for refused instructions
- 29 December 2026, Q18: [the first full runs](next-steps.md#5-first-experiments), their stages, models, evaluation and costs, and [an experiment that starts with Haiku](next-steps.md#future-experiments)
- 29 December 2026: [MicroBlaze is also compared with GCC](decisions.md#the-isa-that-nobody-used)
- 29 December 2026: correction to Q18. Starting with a cheaper model is [an idea for the product](next-steps.md#future-wishes), not only an experiment, and [stage 3](next-steps.md#is-a-cheaper-model-first-worth-it) decides about it
- 29 December 2026: [deliberate mistakes in our own code](decisions.md#deliberate-mistakes-in-our-own-code) check the tests, and there is no long stress test
- 29 December 2026, Q32: [details of registers that must differ](decisions.md#rule-files-)
- 29 December 2026, Q33: [how the deliberate mistakes are made](decisions.md#deliberate-mistakes-in-our-own-code), with cargo-mutants and a time limit
- 29 December 2026, Q34 and Q36: [fixed-point operations are left out, and the names of the new operations stay](decisions.md#legalization)
- 29 December 2026, Q35: [how an undefined result spreads](decisions.md#prover)
- 29 December 2026, Q30: [two operands that are only read and must differ](decisions.md#rule-files-) are refused with a clear reason
- 29 December 2026: [the table of operations shows LLVM's names](decisions.md#legalization), and a test checks it
- 29 December 2026, Q40: [LLVM's wrong combining rule](decisions.md#a-wrong-combining-rule-in-llvm) is not applied to saturating shifts
- 29 December 2026, all provisional choices are approved, with changes to Q45, Q47 to Q50, Q53, Q55 and Q58:
  - Q38, Q39, Q49 to Q51, Q53, Q54: [details of proofs](decisions.md#details-of-proofs)
  - Q43 to Q47, Q55: [what the manuals leave open](decisions.md#what-the-manuals-leave-open), and two [new effects](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away) for after phase A
  - Q48: [when LLVM may move instructions](decisions.md#may-llvm-move-such-instructions)
  - Q58: [the stack pointer inside a rule](decisions.md#the-stack-pointer-inside-a-rule), and a test with interrupts for whole programs
  - Q41, Q42: [two groups of operations](decisions.md#legalization)
  - Q52, Q56, Q57: [copies of the stack pointer, and alignment](decisions.md#applying-rules-)
- 29 December 2026, Q67: [large structures](decisions.md#large-structures-passed-by-value) are passed in memory, after the prover is merged
- 29 December 2026, Q59 and Q61: [which programs are left out](decisions.md#test-programs), and why
- 29 December 2026, Q60: [empty inline assembly](decisions.md#empty-inline-assembly) as a temporary workaround
- 29 December 2026, Q62: [one name for a symbol and a label](decisions.md#details-of-proofs) is refused
- 29 December 2026, Q63: [random inputs before the solver](decisions.md#random-inputs-and-the-prover), and a mode that always runs both
- 29 December 2026, Q64: [a fact about division](decisions.md#a-fact-about-division), proved once
- 29 December 2026, Q65: [a higher step limit for TACLeBench](decisions.md#test-programs)
- 29 December 2026, Q66: [C features that are refused](decisions.md#c-features-that-are-refused), and what never happens silently
- 29 December 2026, Q68: [the stack pointer as a result](decisions.md#the-stack-pointer-inside-a-rule), directly after the merge of the prover and before phase B
- 29 December 2026, Q69: [calculations with vectors](decisions.md#calculations-with-vectors), after the known crashes
- 29 December 2026, Q37: [costs of instructions](decisions.md#costs-of-instructions), with the exact cost of each multiplication in the simulator
- 29 December 2026, the final version of Q33: [one full run](decisions.md#one-full-run) of cargo-mutants, of at most 10 hours, once the prover is final. After that, [only changed lines, before each merge](decisions.md#deliberate-mistakes-in-our-own-code), and no check at the end of a phase
- 29 December 2026, Q70: [the random tester is corrected](decisions.md#random-inputs-and-the-prover), and counts skipped inputs
- 29 December 2026, Q71: [independent checks of the ISA specifications](decisions.md#independent-checks-of-the-isa-specifications), at once
- 29 December 2026, Q72: [rules together](decisions.md#rules-together): an argument, a check, then random mixes and hard conditions. Also [internal errors](decisions.md#internal-errors-of-the-compiler).
- 29 December 2026, Q73: Csmith at [the end of phase A](decisions.md#test-programs)
- 29 December 2026, Q74: [attacks on the harness](decisions.md#attacks-on-the-harness) before its first full run
- 29 December 2026: [rules that change less](decisions.md#rules-that-change-less) are preferred
- 29 December 2026: [a measurement after step 6](next-steps.md#7-is-a-peephole-step-worth-it) shows whether peephole rules are worth it
- 29 December 2026, Q75: [the check at the end of each compilation](decisions.md#the-check-at-the-end-of-each-compilation) is always switched on, if it costs at most 2%
- 29 December 2026: four agents may write code until one of them finishes, then three again
- 29 December 2026, Q76: more than 1,000 skipped inputs for each one that passed are ["nearly all"](decisions.md#random-inputs-and-the-prover)
- 29 December 2026: [better random inputs for narrow conditions](decisions.md#random-inputs-for-narrow-conditions), after the merge of the prover and still in phase A
- 29 December 2026, Q77: [ARM aligns vectors to their size, at most to 8](decisions.md#applying-rules-), if the trial works
- 29 December 2026, Q78: [vectors as arguments and results](decisions.md#calculations-with-vectors) stay an error in version 1
- 29 December 2026, Q79: [TrueBit's interpreter](decisions.md#independent-checks-of-the-isa-specifications) is a second check for Lanai, only locally
- 29 December 2026, Q80: large `_BitInt` division stays an error, and is [on the list for later](next-steps.md#after-version-1)
- 29 December 2026, Q81: [undefined shifts in programs from Google's backend](decisions.md#independent-checks-of-the-isa-specifications) write a meaningless value, only in this check. TrueBit's interpreter may run, locked in.
- 29 December 2026, Q82: [an undefined value becomes 0](decisions.md#undefined-values), directly after the merge of the prover
- 29 December 2026, Q83 and Q84: [two more undefined or forbidden cases on Lanai](decisions.md#what-the-manuals-leave-open)
- 29 December 2026: [one more try with TrueBit's interpreter](decisions.md#independent-checks-of-the-isa-specifications), and what happens if it fails
- 29 December 2026: [the order of the work before and beside phase B, and rules for long tests](decisions.md#order-of-the-work-and-long-tests)
- 29 December 2026, Q85: [Lanai's `subb`](decisions.md#independent-checks-of-the-isa-specifications), and a second run of the interpreter
- 29 December 2026, Q86: [vectors on ARM are aligned like their elements](decisions.md#applying-rules-), and vectors of `_Bool` are an error
- 29 December 2026, Q87: [short and complete versions of GCC's tests and TACLeBench](decisions.md#order-of-the-work-and-long-tests)
- 29 December 2026, Q88 and Q89: [three missing costs, the form of the tables, and tables that belong to a processor](decisions.md#costs-of-instructions), which adds to Q37
- 29 December 2026: [a shorter way to phase B](decisions.md#order-of-the-work-and-long-tests). A second reviewer, end-to-end tests on three ISAs before a merge and on five after it, large structures and Csmith beside phase B, and the plan for phase B now
- 29 December 2026: [the fact about division is proved with whole numbers](decisions.md#a-fact-about-division), which replaces the attempts of Q64, and [stronger intermediate steps](harnesses.md#intermediate-steps)
- 29 December 2026: [the plan for phase B](#plan-for-phase-b) is approved
- 29 December 2026, Q90: [the cost of `l.adrp`](decisions.md#costs-of-instructions), [what an OpenRISC chip needs](unsupported.md#openrisc-chips-without-optional-instructions), and [optional instructions after version 1](next-steps.md#after-version-1)
- 29 December 2026, Q91 to Q95 and Q97: [details of the harnesses](decisions.md#harnesses-for-the-llm)
- 29 December 2026, Q96: [who checks the specification of the unseen ISA](decisions.md#the-isa-that-nobody-used)
- 29 December 2026, Q98 to Q101: [details of the check of the stack pointer](decisions.md#the-stack-pointer-inside-a-rule)
- 29 December 2026, Q102 to Q104: [stored proofs](decisions.md#stored-proofs)
- 29 December 2026: [MicroBlaze is documented as the unseen ISA, and protected](decisions.md#the-isa-that-nobody-used), with a log of exceptions
- 29 December 2026: [up to four agents write code at once](decisions.md#order-of-the-work-and-long-tests)
- 29 December 2026: [the fact about division stays](decisions.md#a-fact-about-division), [which facts agents see, a helper for slow proofs, and what is evaluated after a run](decisions.md#facts-and-the-proof-helper)
- 29 December 2026: [the order of the two new effects was influenced by the unseen ISA](decisions.md#was-anything-built-or-decided-because-of-microblaze), as the designer reported
- 29 December 2026, Q105 to Q107: [details of facts and the proof helper](decisions.md#facts-and-the-proof-helper)
- 29 December 2026: [costs are compared before the proof](decisions.md#costs-before-the-proof), which changes that only proved rules wait because of their cost
- 29 December 2026: [MicroBlaze still counts as unseen](decisions.md#log-of-exceptions), with the listed exceptions
- 29 December 2026: [areas of the optimization harness are checked](decisions.md#areas-of-the-optimization-harness), and what agents see of each other's rules
- 29 December 2026, Q108 to Q110: [size, several rules and constants when costs are compared](decisions.md#costs-before-the-proof)
- 29 December 2026, Q111: [when the orchestrator is asked about scope](decisions.md#areas-of-the-optimization-harness), rules that belong together, and the restrictions on areas as a trial
- 29 December 2026: [MicroBlaze still counts as unseen after the accident](decisions.md#log-of-exceptions), and searches leave its folder out
- 29 December 2026, Q112: [a copy that only one rule needs](decisions.md#legalization) in the work list, and [the same check for every submission](decisions.md#harnesses-for-the-llm)
- 29 December 2026, Q113: [a cost for a single form of an instruction](decisions.md#costs-of-instructions)
- 29 December 2026, Q114 and Q115: [AND, OR and NOT as whole numbers](decisions.md#a-fact-about-division), and [the time for whole numbers](decisions.md#proof-timeouts-)
- 29 December 2026, Q116: [large test programs](decisions.md#test-programs), and [what happens if the short version takes too long](decisions.md#order-of-the-work-and-long-tests)
- 29 December 2026, Q117: [entries that the work list cannot decide are open](decisions.md#legalization)
- 29 December 2026, Q118: [calls with very many arguments](decisions.md#calls-with-very-many-arguments) get a clear error first, and work later
- 29 December 2026: [shorter waiting for tests, and a faster simulator](decisions.md#order-of-the-work-and-long-tests)
- 29 December 2026, Q119: [the lowest bits and zeros in front as whole numbers](decisions.md#a-fact-about-division)
- 29 December 2026, Q120: [seven large programs take turns on three ISAs only](decisions.md#order-of-the-work-and-long-tests), until the simulator is faster
- 29 December 2026, Q121: [a value that a replacement uses twice is calculated once](decisions.md#one-value-one-calculation)
- 29 December 2026, Q122: [the cost of the fix for undefined values](decisions.md#undefined-values) is accepted, and calculating constants again is measured later
- 29 December 2026, Q123: [rules for frames may need at most three new values at once](decisions.md#legalization)
- 29 December 2026, Q124: [the index of a vector gets a `freeze`](decisions.md#an-undefined-index-of-a-vector) if it is not constant
- 29 December 2026, Q125: [constants are left out](decisions.md#one-value-one-calculation) when a value is calculated only once
- 29 December 2026, Q126 to Q129: [C features that have no effect](decisions.md#c-features-that-have-no-effect) become an error, a warning or a part of the documentation
- 29 December 2026, Q130 to Q137: [details of the selection harness](decisions.md#details-of-the-selection-harness)
- 29 December 2026, Q138: [the stack pointer stays aligned in every function](decisions.md#the-stack-pointer-inside-a-rule)
- 29 December 2026, Q139 and Q140: [when unwinding is an error, and `-fdenormal-fp-math`](decisions.md#c-features-that-have-no-effect)
- 29 December 2026, Q141: [line numbers are removed before instruction selection](decisions.md#line-numbers-and-debug-information)
- 29 December 2026, Q142: [the libraries of the server](decisions.md#harnesses-for-the-llm), and which requests it refuses
- 29 December 2026, Q143 to Q147: [the runner](decisions.md#the-runner): counting tokens, the time of the cache, the second attempt, rate limits, the log and the environment of an agent. Also one small test with a real model for long calls
- 29 December 2026, Q148: [when the tool searches for operations that one instruction can do](decisions.md#operations-that-one-instruction-can-do)
- 29 December 2026: [`setpriv` is a dependency of the runner](decisions.md#the-runner), so that no agent goes on without it
- 29 December 2026, Q151 and Q152, and four more changes: [what the prompt of the selection harness says](decisions.md#what-the-prompt-says)
- 29 December 2026, Q149: [`-fstack-usage` keeps the line of the function](decisions.md#line-numbers-and-debug-information), if the code stays the same
- 29 December 2026, Q150: [optional entries that are not decided](decisions.md#legalization)
- 29 December 2026, Q153: [the size of a submission](decisions.md#attacks-on-the-harness), and one entry at a time
- 29 December 2026, Q154: [the examples in the prompt](decisions.md#what-the-prompt-says), and the names of special registers in the first message
- 29 December 2026, Q155: [the limit of the search for operations](decisions.md#operations-that-one-instruction-can-do)
- 29 December 2026, Q156 and Q157: [needed rules in a replacement, and searching for instructions](decisions.md#details-of-the-selection-harness)
- 29 December 2026, Q158 to Q160: [the stack pointer on an ISA whose calls push the return address](decisions.md#the-stack-pointer-inside-a-rule), with an exception to Q138 for functions without a frame
- 29 December 2026, Q161: [the solver's limit when the compiler is generated](decisions.md#target-model-)
- 29 December 2026, Q162: [no step from one unaligned stack pointer to another, also in the proof](decisions.md#the-stack-pointer-inside-a-rule)
- 29 December 2026, without a question: [refused submissions by reason, and accepted rules for each million tokens](decisions.md#refused-submissions-in-the-reports). Whether entries for frames and addresses get an example is [decided after the first small test](decisions.md#what-the-prompt-says).
- 29 December 2026, Q163: [the proof allows a rule whose first and last stack pointer are both unaligned](decisions.md#the-stack-pointer-inside-a-rule), and trust.md says so
- 29 December 2026, without a question: [what is refused after a review of main](decisions.md#mistakes-found-by-a-review-of-main), `pool` in branch rules, patterns with more than 32 nodes, and a return address with a negative offset
- 29 December 2026, without a question: [values of a pattern with a `select` are calculated first](decisions.md#one-value-one-calculation), and [fixed registers in a `rewrite`](decisions.md#mistakes-found-by-a-review-of-main) follow the same rule as in a `select` rule
- 29 December 2026, without a question: [the chat "vb-advisor" may pass on decisions](decisions.md#the-chat-that-may-pass-on-decisions)
- 29 December 2026, Q164 to Q168, passed on by vb-advisor: [the order of rules that fit](decisions.md#rules-that-change-less)
- 29 December 2026, Q169, passed on by vb-advisor: [registers that nobody reads are marked as dead](decisions.md#registers-that-nobody-reads)
- 29 December 2026, passed on by vb-advisor: [finished branches are tested together, and `mc` runs only as far as a change can affect it](decisions.md#order-of-the-work-and-long-tests). [That chat may correct the coordinator on resources](decisions.md#the-chat-that-may-pass-on-decisions). The unit with the [mistakes from the review of main](decisions.md#mistakes-found-by-a-review-of-main) starts before the merge of the stack pointer check.
- 29 December 2026, Q170, passed on by vb-advisor: [an instruction that overwrites a fixed register and reads it](decisions.md#an-instruction-that-overwrites-a-fixed-register-and-reads-it) is refused
- 29 December 2026, Q171 to Q173, passed on by vb-advisor: [the random tester and the choice of registers](decisions.md#the-random-tester-and-the-choice-of-registers), [entries that can no longer be decided](decisions.md#harnesses-for-the-llm), and [when the tool asks about the stack pointer](decisions.md#costs-before-the-proof)
- 29 December 2026, Q174, passed on by vb-advisor: [registers inside a pseudo-instruction](decisions.md#rules-that-change-less)
- 29 December 2026, Q175, passed on by vb-advisor: [a register that is 0 only by convention](decisions.md#what-the-prompt-says)
- 29 December 2026, Q176 and Q177, passed on by vb-advisor: [averages of ARM's factors](decisions.md#costs-of-instructions)
- 29 December 2026, Q178 and Q179, passed on by vb-advisor: [calls of `setjmp`](decisions.md#calls-of-setjmp), and [two fixed registers for operands that must differ](decisions.md#rule-files-)
- 29 December 2026, Q180, Q181 and three more, passed on by vb-advisor: [an instruction that reads the same value twice](decisions.md#an-instruction-that-reads-the-same-value-twice), [the file with stored proofs](decisions.md#stored-proofs), and [lighter tests for phase B, `mc` once for each batch of merges, and what goes first](decisions.md#order-of-the-work-and-long-tests)
- 29 December 2026, Q182, passed on by vb-advisor: [a faster simulator](decisions.md#order-of-the-work-and-long-tests)
- 29 December 2026, Q183: [builds and tests of the unseen ISA](decisions.md#the-warning)
- 30 December 2026, Q184: [no answer about the stack pointer when a run continues](decisions.md#details-of-the-selection-harness), passed on by vb-advisor
- 30 December 2026, Q185: [the version of Z3 in a saved search result](decisions.md#operations-that-one-instruction-can-do), passed on by vb-advisor
- 30 December 2026, Q186 and Q187: [calls over a limit in the log, and rewrites that lead back to themselves](decisions.md#harnesses-for-the-llm), passed on by vb-advisor
- 30 December 2026, Q188: [the time limit of one test of whole numbers](decisions.md#proof-timeouts-), passed on by vb-advisor
- 30 December 2026: [the complete test with every choice of registers](decisions.md#the-random-tester-and-the-choice-of-registers) asks about every tenth right rule, passed on by vb-advisor
- 30 December 2026, Q189 to Q192: [details of the marks](decisions.md#details-of-the-marks), passed on by vb-advisor
- 30 December 2026, Q193 and Q194: [hints for loops, and options after `-Xclang`](decisions.md#c-features-that-have-no-effect), passed on by vb-advisor
- 30 December 2026, Q195: [Git treats the files of the unseen ISA as binary files](decisions.md#the-warning), the designer's own message
- 30 December 2026, 21 questions at once, passed on by vb-advisor (the designer: "all good except 214", with questions about Q196, Q202, Q212, Q218 and Q220):
  - Q197: [loops are marked, so that programs' own vectors still work](decisions.md#c-features-that-have-no-effect). Q199: [the warning for `-g`](decisions.md#line-numbers-and-debug-information)
  - Q198, Q208 and Q215: [details of the selection harness](decisions.md#details-of-the-selection-harness), and [the limit of a second test](decisions.md#proof-timeouts-)
  - Q200, Q201 and Q203 to Q206: [the runner](decisions.md#the-runner)
  - Q207: [what the tester says about narrow conditions](decisions.md#random-inputs-for-narrow-conditions). Q211 and Q217: [the random tester and the choice of registers](decisions.md#the-random-tester-and-the-choice-of-registers)
  - Q209: [the number of additional registers](decisions.md#rules-that-change-less). Q210, Q216 and Q219: [registers that never change, the return address and reserved flags](decisions.md#details-of-proofs)
  - Q213: [two ways to prove one rule](decisions.md#stored-proofs). Q221: [a file from two runs](decisions.md#a-run-uses-only-its-own-rules). Q222: [copies of large structures](decisions.md#large-structures-passed-by-value)
- 30 December 2026, the last seven open questions, passed on by vb-advisor (the designer: "ok all of that sounds good. as long as all the ones in the table are ones you've explained in more detail and I approved, send them off"):
  - Q196: [at most 10 operations with operands that can be swapped](decisions.md#mistakes-found-by-a-review-of-main). Q202: [a limit in dollars for each process](decisions.md#the-runner)
  - Q212: [whole numbers for `select` rules only through steps](decisions.md#proof-timeouts-). Q223: [the form of the steps](harnesses.md#intermediate-steps)
  - Q214: [`wrong` wins over `proved`](decisions.md#stored-proofs). Q218: [giving up because of the limit for frames](decisions.md#legalization). Q220: [the origin of a rule must match the log](decisions.md#a-run-uses-only-its-own-rules)
- 30 December 2026: [phase A ends with one joint test, more agents until 3 January](decisions.md#order-of-the-work-and-long-tests), B8 may come after the first full run, and Claude proposes a practice run. Passed on by vb-advisor
- 30 December 2026: [deliberate mistakes can run after a merge](decisions.md#mistakes-of-authors-and-reviewers), and at most five for each review of less critical code. For most code, only the reviewer tries them. Passed on by vb-advisor
- 30 December 2026: phase B gets shorter. [Large structures, Csmith and the check at the end of each compilation may come after the first full run, and the run with only the search as soon as the search is ready](decisions.md#order-of-the-work-and-long-tests). [Induction is not built](harnesses.md#intermediate-steps). `compile` stays before the first full run. The designer also wishes that quick and less important work gets little effort. Passed on by vb-advisor
- 30 December 2026: Q225 to Q227: [the end of a run](decisions.md#the-runner). Q228: [values that count for the limit for frames](decisions.md#legalization). Q229: [the number of seeds](decisions.md#rules-together). [The thorough tests of B1 run after its merge](decisions.md#harnesses-for-the-llm). Passed on by vb-advisor
- 30 December 2026: Q230 to Q233: [details of B1](decisions.md#harnesses-for-the-llm). Q234: [a repeated proof that runs out of time](decisions.md#stored-proofs). Q236: [registers that a value cannot have](decisions.md#details-of-proofs). [`compare` comes later, and no sequences of three for now](decisions.md#details-of-the-selection-harness). Passed on by vb-advisor
- 30 December 2026: [no run of phase B waits for the steps in proofs, and the instructions for agents name what is not built yet](decisions.md#harnesses-for-the-llm). Passed on by vb-advisor
- 30 December 2026: Q237, Q238, Q245: [contradictions in stored proofs](decisions.md#stored-proofs), Q237 replaces Q234. Q239, Q240: [the answer to `/usage`, and examples that the evaluator cannot run](decisions.md#the-runner). Q241 to Q243: [three more limits](decisions.md#attacks-on-the-harness). Q244: [`too_many_values` only for frames](decisions.md#legalization). [The first full run does not wait for cargo-mutants](decisions.md#order-of-the-work-and-long-tests). Passed on by vb-advisor
- 30 December 2026: Q235: [no stored answers about an unseen ISA](decisions.md#stored-proofs)
- 30 December 2026: Q246, Q247: [contradictions in the file with stored proofs](decisions.md#stored-proofs). Passed on by vb-advisor
- 30 December 2026: Q248: [how many values a store for frames needs](decisions.md#legalization). Passed on by vb-advisor
- 30 December 2026: Q224: [the practice run with Haiku](next-steps.md#stages) may start as soon as both changes that it needs are merged. The designer's own words in the coordinator's chat: "Q224: a. Start the practice run with Haiku 5.5 on toymin with these numbers as soon as both changes are merged."
- 30 December 2026: Q249: [the size of one rule](decisions.md#attacks-on-the-harness). Passed on by vb-advisor
- 30 December 2026: Q250 to Q257, passed on by vb-advisor, which asked whether to send its recommended answers and to have the README updated. The designer's word: "sure".
  - Q250: [ten entries for each agent](decisions.md#details-of-the-selection-harness) in the practice run
  - Q251: [values between two instructions](decisions.md#details-of-proofs) are never in a register that never changes
  - Q252: [three details of `run`](decisions.md#details-of-the-selection-harness)
  - Q253: [very many far jumps to one place](decisions.md#branches-and-words-near-the-code-)
  - Q254: [`cargo test` fails for a contradiction](decisions.md#stored-proofs) in a stored proof
  - Q255: [four details of the limits for agents](decisions.md#attacks-on-the-harness)
  - Q256: [when the random tester stops](decisions.md#random-inputs-for-narrow-conditions) for a narrow condition
  - Q257: [a number inside a name](decisions.md#a-number-inside-a-name)
- 30 December 2026: Q258: [what changes after the practice run](decisions.md#details-of-the-selection-harness). Passed on by vb-advisor: "ok 4 and 6 sound good"
- 30 December 2026: Q259 to Q265, all as recommended, passed on by vb-advisor. The designer's words: "Qs look good" and "other qs are also good".
  - Q259: [what `run` refuses](decisions.md#details-of-the-selection-harness)
  - Q260, Q261, Q264: [what a step can name](harnesses.md#intermediate-steps)
  - Q262: [the limit for the rules of one entry](decisions.md#attacks-on-the-harness)
  - Q263: [three details of the build for trials](decisions.md#harnesses-for-the-llm)
  - Q265: [`wrong` and `not-sp` are stored at once](decisions.md#stored-proofs)
- 30 December 2026: Q266, a for all six points: [`compile`](decisions.md#details-of-the-selection-harness). Passed on by vb-advisor: "1. good as long as "test program" ≠ benchmark / 2. good / 3. good / 4. the "not yet" should either interrupt the agent later when it's ready, or tell the agent it will be ready later explicitly / 5-6 good". vb-advisor showed the designer an addition to point 3: without `function`, only an overview.
- 30 December 2026: Q267: [`compile` can wait](decisions.md#details-of-the-selection-harness) for a new build of LLVM. Passed on by vb-advisor: "yes 267 is good"
- 30 December 2026: Q268 to Q270, all as recommended: [the search inside a run](decisions.md#the-search-inside-a-run). Passed on by vb-advisor: "yes all good" (Q268, Q269) and "all parts are good" (Q270). vb-advisor told the designer that point 1 of Q270 changes an earlier decision: all found rules stay, not only the cheapest for each entry.
- 30 December 2026: Q271, a for all five points: [which programs count, and how the hidden half is chosen](decisions.md#test-programs), with two additions by vb-advisor that the designer saw. Also the plan for [a trial of a stochastic search](decisions.md#the-search-inside-a-run), an idea of the designer. About both, passed on by vb-advisor: "sure all sounds good"
- 30 December 2026: Q272, 1 b and a for the others: [four details after the practice run](decisions.md#details-of-the-selection-harness), and what "nothing fits" means. Q273 a: [what counts as floating point](decisions.md#test-programs), which corrects Q271, because that question left out a fact. Passed on by vb-advisor: "Qs sound good"
- 30 December 2026: Q274, 1 a, 2 a, 3 b (not as recommended) and 4 a: [details of the run with only the search](decisions.md#the-search-inside-a-run). Q275 a: [a refusal says only what is certain](decisions.md#details-of-the-selection-harness). Q276, all a: [limits of proofs with unknown values and cases](harnesses.md#intermediate-steps). Passed on by vb-advisor: "yes all good"
- 30 December 2026: Q277, all a: [how the hidden half is chosen](decisions.md#test-programs), in detail. Passed on by vb-advisor: "ok that all sounds good". An additional rule in the designer's settings of Claude Code is not decided, so these stay as they are.
- 30 December 2026: Q278 b, changed (not as recommended): [a test protects the groups of the benchmark](decisions.md#test-programs). Its hash covers the groups and not the numbers of instructions. Q279 a: [two more tries after a crash of the prover](decisions.md#the-search-inside-a-run). Passed on by vb-advisor: "278 and 279 sound good", after it had explained both with an example and recommended b for Q278.
- 30 December 2026, with the recommended answers and two additions, passed on by vb-advisor ("all Qs look good", after an explanation of each with an example): Q280 a: [four parts of phase C may start beside phase B](decisions.md#harnesses-for-the-llm). Q281 a and c, Q282 a: [choosing by the cost of whole expressions](decisions.md#choosing-by-the-cost-of-whole-expressions), with a measurement at `-Os` as an addition. Q284 a: [only totals of the hidden half before the last run](decisions.md#test-programs), and the command closes the secret file again as an addition. Q285 a: [speed at `-O2`, size at `-Os`](decisions.md#harnesses-for-the-llm). Q294 a: [the breakdown of a run](decisions.md#the-breakdown-of-a-run).
- 30 December 2026, about 18:00, in the chat: "Start the run with only the search on the six fast ISAs as soon as #81 is merged. Afterwards, analyse all of its output." The proposal named toyshort, toymin, toymixed, toyflags, RV32IM and OpenRISC, about 35 minutes together, without an LLM.
- 30 December 2026: Q283, in a version of the designer instead of a, b or c: [an overview of the time spent on each rule, and a tool that lets agents ask about their own patterns](decisions.md#harnesses-for-the-llm). The designer's words, passed on by vb-advisor: "for 283 I worry about manually labeling patterns. perhaps the patterns can be submitted by the LLM? or things can be more simple: x amount of time spent on y types of instructions", and "yesh" to this version.
- 30 December 2026, passed on by vb-advisor ("yes on all questions", after an explanation of each with an example): all open questions, Q286 to Q301, with the recommended answers, and these additions or limits:
  - Q286 to Q292: [areas](decisions.md#areas-of-the-optimization-harness) and [runs of the optimization harness](decisions.md#runs-of-the-optimization-harness). Addition to Q292: a new optimization may start from the rules that a stopped one has accepted.
  - Q293: only the first two stages. The size of the experiment and the model of its orchestrator stay open. Every run still needs the designer's own message.
  - Q295 to Q297: [more programs for the benchmark](decisions.md#more-programs-for-the-benchmark), the pairs 1, 2 and 4 first. Addition: why the newest version of micro-ecc does not compile.
  - Q298, Q299, Q301: [`combine` rules](decisions.md#combining-). Q300: [undefined operands](decisions.md#one-value-one-calculation), with an additional test for exactly the example.
- 30 December 2026, passed on by vb-advisor ("both good"): Q302 a, [half of the time limit for checking the cases of a proof](decisions.md#proof-timeouts-), and Q303 a, [the states of the entries after the search in the log](decisions.md#the-breakdown-of-a-run).
- 30 December 2026, the designer's own message: Q304 a, Q305 a and Q306 a, [tests of a compiler for a marked ISA, and which files need the warning](decisions.md#the-warning).
- 30 December 2026, passed on by vb-advisor ("yes tell vb the first LLM run may start before the draw"): [the first full run with an LLM may start before the draw](decisions.md#test-programs), with three conditions. This changes the decision that the hidden half is chosen before the first run.
- 30 December 2026, passed on by vb-advisor ("307 is good"): Q307 a, [the ten new programs may still be ported and measured during the first full run](decisions.md#test-programs), with fixed names and groups. The designer decides about a program that does not work, without knowing results of the run.
- 30 December 2026, passed on by vb-advisor ("all Qs sound good"), Q308 to Q313 a and Q314.1 to Q314.7 a: [a contradiction about the stack pointer ends a run](decisions.md#stored-proofs), [new register classes need a new trial build](decisions.md#harnesses-for-the-llm), [a run takes larger patterns, with 10 minutes for all proofs of one pattern](decisions.md#the-search-inside-a-run), [the linker leaves out unused functions](decisions.md#more-programs-for-the-benchmark), [the work list skips questions that an example answers](decisions.md#the-search-inside-a-run), and [the details of `compile`](decisions.md#details-of-the-selection-harness).
- 30 December 2026, the designer's own message: "Start the search-only run for Lanai."
- 30 December 2026, passed on by vb-advisor ("agree. also message board comparison can wait until C."): [three small runs replace the 18 runs of stage 3](next-steps.md#stages), the large comparison of models moves to phase C, and phase C gets priority once everything for the small runs is built. Open, asked with the proposal: whether stage 4 stays, and how its model is chosen.
- 30 December 2026, passed on by vb-advisor ("that Q sounds good"): Q315 c, [a warning about additional register classes](decisions.md#harnesses-for-the-llm), and [the trial of a stochastic search](decisions.md#the-search-inside-a-run) also tries open optional entries and to make a few existing sequences cheaper.
- 30 December 2026, passed on by vb-advisor: the goal for the week's usage is about 100% at 9:00 on 31 December, used evenly ([section 3](#extra-agents-until-31-december-900)).
- 30 December 2026, passed on by vb-advisor ("all Qs sound good."), a for all: Q316.1 to Q316.4, [which entries get an agent after the search](decisions.md#the-search-inside-a-run), Q317, [the files of a run whose proof is contradicted later](decisions.md#stored-proofs), and Q318, [more fixed numbers in the search](decisions.md#the-search-inside-a-run). This starts no run with an LLM.
- 30 December 2026, passed on by vb-advisor ("ok sure. but also I want you to look into these things! it seems like B is being slowed down by a bunch of bullshit that doesn't need to be done and I want to get as much done as possible by the third (but not compromising quality)."): [a shorter way to the three small runs](decisions.md#order-of-the-work-and-long-tests).
- 30 December 2026, passed on by vb-advisor ("agree on all the Qs and stuff."): Q319 b, [what counts as a contradiction](decisions.md#stored-proofs), Q320.1 a, Q320.2 a and Q321 a, [two limits of the search in a run](decisions.md#the-search-inside-a-run), and Q322 a, [proofs that depend on the memory in use](decisions.md#proof-timeouts-). For Q321, the designer had an idea that is no decision: "maybe an LLM could decide which rules are useful? simple yes and no for all? idk maybe that's a dumb idea. they can also just remove rules later in the optimize stage lol". It can come up again when ARM's larger patterns are measured.
- 30 December 2026, about tests, passed on by vb-advisor: "this needs to be fixed. we are running too many unnecessary tests. it's like a bureaucracy". vb-advisor prepares a proposal. Until then, no decided test changes, and no test starts that no merge or decision waits for.
- 30 December 2026, about tests again, passed on by vb-advisor: "also we don't need to run complete tests on everything! incremental tests are often fine". [Tests that fit the change](decisions.md#order-of-the-work-and-long-tests).
- 30 December 2026, 21:35, the designer's own message: "Q323 a. Start run 1 as soon as everything it needs is merged. Start runs 2 and 3 as soon as #97 is merged too." [The three runs](next-steps.md#stages).
- 30 December 2026, passed on by vb-advisor ("yes those qs are good"): Q324 a and Q325 a, [stage 4 and its model](next-steps.md#stages), and Q326 a, [an entry that was only partly searched](decisions.md#the-search-inside-a-run).
- 30 December 2026, passed on by vb-advisor ("I agree on all the Qs"): Q327 a to Q332 a (both parts of Q330), [the areas of the optimization harness](decisions.md#areas-of-the-optimization-harness), which may be built beside phase B, and Q333 a to Q338 a, [choosing by the cost of whole expressions](decisions.md#choosing-by-the-cost-of-whole-expressions), with a condition for Q336: a fixed limit of steps, and tests with rules that go in circles or keep growing.
- 30 December 2026, passed on by vb-advisor ("on 330: if this is the case, the areas of the other agents have to be accessible to the agents"): [all agents can read the lists of all areas](decisions.md#areas-of-the-optimization-harness). This changes the decision of 29 December.
- 30 December 2026, passed on by vb-advisor ("can we make it explicit that, in addition to quality and correctness, speed of work is also a high priority?"): [speed of work](decisions.md#order-of-the-work-and-long-tests).
- 30 December 2026, 21:45, the designer's own message ("yes"): `AGENTS.md` says this too, and asks for the tests that a change can affect instead of the complete `cargo test`.
- 30 December 2026, passed on by vb-advisor ("339 sounds good"): Q339 a, [the register with the return address](decisions.md#details-of-proofs).
- 30 December 2026, passed on by vb-advisor ("agree with all"): Q340 a, [the size of a word near the code](decisions.md#choosing-by-the-cost-of-whole-expressions), Q341 a and Q342 a, [rules that fit no area](decisions.md#areas-of-the-optimization-harness).
- 30 December 2026, passed on by vb-advisor ("yes" to "Should I tell vb-build that you choose option a for Q343?"): Q343 a, [micro-ecc signs once with P-192](decisions.md#more-programs-for-the-benchmark).
- 30 December 2026, passed on by vb-advisor ("Qs are good"): Q344 a, [a rule that was refused, but is needed](decisions.md#areas-of-the-optimization-harness), Q345 a and Q346 a, [the 10 minutes for one pattern](decisions.md#the-search-inside-a-run).
- 30 December 2026, 22:35, the designer's own message: "Start two more runs with Sonnet 5.6 on toymin, one with medium effort and one with low. Use the same 21 entries, search results, budget and other settings as runs 2 and 3. Then compare all four runs on toymin by rule length, cycles, cost and time." [The comparison](harnesses.md#four-runs-on-toymin-compared).
- 30 December 2026, passed on by vb-advisor ("all sounds good" to "Should I tell vb-build that you choose option a for Q347 through Q357?"), a for all: Q347 and Q349, [the prompt](decisions.md#what-the-prompt-says), Q348, Q353 and Q354, [the warning about unused rules, the stochastic search and names of options](decisions.md#the-search-inside-a-run), Q350 to Q352, [areas](decisions.md#areas-of-the-optimization-harness), and Q355 to Q357, [contradictions in a run](decisions.md#stored-proofs). This starts no run with an LLM.
- 30 December 2026, the designer's own message: [the coordinator may settle small details](decisions.md#small-details-that-the-coordinator-may-settle), if five conditions hold.
- 30 December 2026, passed on by vb-advisor ("all new Qs are good" to "Should I tell vb-build that you choose option a for Q358 through Q366, and for Q367 option a in the tool and b in the finished compiler?"): Q358 a to Q365 a, [the pass for `combine` rules](decisions.md#details-of-the-pass-for-combine-rules), Q366 a, [the new programs in the short tests](decisions.md#order-of-the-work-and-long-tests), Q367 a in the tool and b in the finished compiler, [the limit of steps](decisions.md#choosing-by-the-cost-of-whole-expressions). Claude had recommended a for both parts of Q367.
- 30 December 2026, passed on by vb-advisor ("yes" to "should I tell vb-build that you approve only rerunning programs whose compiled file changed, and letting agents keep working during a measurement?"): [shorter measurements](decisions.md#harnesses-for-the-llm) in the optimization harness.
- 31 December 2026, passed on by vb-advisor ("all sounds good" to "Should I tell vb-build that you choose option a for all eight, Q368 through Q375, including both parts of Q371?"): Q368 a, [the breakdown of a run with a contradiction](decisions.md#stored-proofs). Q369 a, Q370 a and Q373 a, [details of `compile`](decisions.md#details-of-the-selection-harness). Q371 a for both parts, [the limit of combining steps](decisions.md#details-of-the-pass-for-combine-rules). Q372 a, [delay slots in the faster simulator](decisions.md#order-of-the-work-and-long-tests). Q374 a and Q375 a, [the cost of whole expressions](decisions.md#choosing-by-the-cost-of-whole-expressions).
- 31 December 2026, the designer's own messages: the texts of [`compile`](decisions.md#details-of-the-selection-harness) for agents are approved as shown. An agent may review [#100](https://github.com/jso8910/verified-backend/pull/100) by reading its complete diff, without everything about the unseen test ISA.
- 31 December 2026, passed on by vb-advisor ("sounds good." to "Should I tell vb-build that you choose option a for Q376, and option b with the name "DeviceLibraries" for Q377?"): Q376 a and Q377 b, [the new benchmark programs](decisions.md#more-programs-for-the-benchmark). Claude had recommended a for Q377.
- 31 December 2026, all with the recommended answers, passed on by vb-advisor ("all good" to "Should I tell vb-build that you choose option a for Q378 through Q381, so that building the measurement part can start right away?"): Q378 to Q381, [measuring a change](decisions.md#harnesses-for-the-llm) in the optimization harness, which may start beside phase B.
- 31 December 2026, 0:38, the designer's own message: [orders for the night](#orders-for-the-night-of-31-december). [The draw of the hidden half](decisions.md#test-programs), [stage 4](next-steps.md#stages), and reading the changes of `isa-spec` for the faster simulator.
- 31 December 2026, passed on by vb-advisor ("95% is good. perhaps at the end you can output a prompt for codex to do some work, and then I can resume Claude on the 7th"): [how the new week is used](decisions.md#order-of-the-work-and-long-tests). About 95% until 3 January, 18:00, is confirmed by the designer's own message at about 1:21: "Yes, use up to about 95% of the new week by 3 January at 18:00." The path of vb-advisor for 95%: 37% on 1 January at 9:00, 66% on 2 January at 9:00, 88% on 3 January at 9:00, 95% at 18:00. More than 3 points above it: nothing new starts. By about 15:00 on 3 January, everything is merged, or pushed with a short handover.
- 31 December 2026, 1:26, passed on by vb-advisor ("agree" to "Should I send vb-build these five points, plus the rule that only the final joined version gets a complete test and that everything outside those three strict areas gets just one short review?"): [all other parts of phase C may start, with an order](decisions.md#harnesses-for-the-llm), [about 15 points of the new week are for runs with an LLM](decisions.md#order-of-the-work-and-long-tests), and fewer complete tests and reviews (the same page).
- 31 December 2026, with the recommended answers, passed on by vb-advisor ("all good" to "should I tell vb-build that you choose option a for Q385 and Q386, and option b for Q384 and Q382?"): Q382 b, [`vb prove` and files that a run replaces](decisions.md#stored-proofs). Q384 b, [when the warning about rules that are never used is checked](decisions.md#harnesses-for-the-llm). Q385 a and Q386 a, two details of [choosing by the cost of whole expressions](decisions.md#choosing-by-the-cost-of-whole-expressions).
- 31 December 2026, the designer's own message: "Q383 b: a fresh agent that does nothing else, before or afterwards, reads only crates/cli/tests/unseen.rs. It answers only yes or no: does the file say anything about the unseen test ISA itself, beyond its name? It names no details. If the answer is yes, change nothing and ask me." The answer was no ([log of exceptions](decisions.md#log-of-exceptions)).
- 31 December 2026, 1:45, passed on by vb-advisor ("all sounds good" to "Should I tell vb-build that you choose option a for Q387 through Q401?"): Q387 a to Q401 a, [details of the optimization harness](decisions.md#details-of-the-optimization-harness). This starts no run with an LLM.
- 31 December 2026, 9:05, the designer's own message: Q480 a, [the protected test](decisions.md#the-isa-that-nobody-used), and Q458, [the one run of stage 4 on ARM](next-steps.md#stages). 9:07, the designer's own message: [the coordinator may settle more small details](decisions.md#small-details-that-the-coordinator-may-settle) of the optimization harness.
- 31 December 2026, in the morning, passed on by vb-advisor ("yes" to "Should I tell vb-build that you choose option b for Q422, Q479 and Q481 and option a for all the others from Q402 through Q482 except Q458 and Q480, that the Lanai run isn't repeated, and that its rules should be proved again after the change from Q409?"): Q402 to Q457, Q459 to Q479, Q481 and Q482. Each question was shown with one or a few sentences and the recommended option, and not with its full text. This starts no run with an LLM.
  - [The visible half, and what may be measured](decisions.md#test-programs): Q402, Q403 and Q451.
  - The optimization harness: [its details](decisions.md#more-details-of-the-optimization-harness) (Q404 to Q406, Q408, Q411, Q417, Q422 b, Q435 to Q439, Q450, Q459 to Q464, Q467, Q468, Q471 to Q473 and Q481 b), [accepting after a take-over and the queue](decisions.md#details-of-the-optimization-harness) (Q426 and Q479 b), [starting and continuing](decisions.md#starting-and-continuing-an-optimization) (Q452 to Q454 and Q475), [areas](decisions.md#areas-of-the-optimization-harness) (Q424, Q433, Q434, Q449, Q469 and Q470), [limits against attacks](decisions.md#attacks-on-the-harness) (Q421 and Q425), and [where the time goes](decisions.md#harnesses-for-the-llm) (Q428 to Q432).
  - [The runner](decisions.md#the-runner): Q407, Q416, Q427 and Q440. [The prompt](decisions.md#what-the-prompt-says): Q415.
  - [Choosing by the cost of whole expressions](decisions.md#choosing-by-the-cost-of-whole-expressions): Q410, Q412, Q413, Q418, Q419 and Q423. Q412 replaces the answer to Q386.
  - The prover: [Q414 and Q420](decisions.md#details-of-proofs), with the run on Lanai, and [Lanai's flags](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away) (Q409). [Stored proofs](decisions.md#stored-proofs): Q442 to Q444, Q466, Q474 and Q482. [Steps of a proof](decisions.md#steps-of-a-proof-in-a-submission): Q445 to Q448, Q455, Q456 and Q465, and [what other agents see](decisions.md#facts-and-the-proof-helper), Q457 and Q478.
  - [The search](decisions.md#the-search-inside-a-run): Q441, Q476 and Q477.
- 31 December 2026, in the morning, passed on by vb-advisor ("all 3 Qs look good" to "Should I tell vb-build that you choose option a for Q483, Q484 and Q485?"): Q483 a and Q484 a, [logs with contradictions at a start](decisions.md#starting-and-continuing-an-optimization), and Q485 a, [a lost session of the orchestrator](decisions.md#details-of-the-optimization-harness).
- 31 December 2026, in the morning, passed on by vb-advisor ("I agree with b. all others look good" to "Should I tell vb-build that you choose option b for Q486 and Q490, and option a for Q487, Q488, Q489, Q491 and Q492?"): Q486 b, Q487 a to Q489 a, Q490 b, Q491 a and Q492 a, [the message board](decisions.md#the-message-board). Claude had recommended a for Q486.
- 31 December 2026, in the morning, passed on by vb-advisor ("ah sounds good for both" to "Should I tell vb-build that you choose option a for Q493 and option b for Q494?"): Q493 a and Q494 b, [accepting after a take-over](decisions.md#details-of-the-optimization-harness).
- 31 December 2026, in the morning, passed on by vb-advisor ("both sound good" to "Should I tell vb-build that you choose option b for Q495 and option a for Q496?"): Q495 b and Q496 a, [the assumptions of long proofs](decisions.md#details-of-proofs).
- 31 December 2026, in the morning, passed on by vb-advisor ("sure" to "Should I tell vb-build that you choose option a for Q497?"): Q497 a, [a larger budget after the end of an optimization](decisions.md#the-runner).
- 31 December 2026, in the morning, passed on by vb-advisor ("I approve all of the above" to "Should I tell vb-build that both sentences are OK, and that you choose option a for Q498 and option a for both parts of Q499?"): the text of [the reports about areas](decisions.md#areas-of-the-optimization-harness) (Q470), Q498 a about [stored proofs](decisions.md#stored-proofs), and Q499 1a and 2a about [the limits for steps](decisions.md#steps-of-a-proof-in-a-submission).
- 31 December 2026, in the morning, passed on by vb-advisor ("yes" to "Should I tell vb-build that you choose option a for both parts of Q500 and both parts of Q501?"): Q500 1a and 2a about [checked rules for the next agent](decisions.md#the-runner), and Q501 1a and 2a about [the number of proofs at once](decisions.md#the-runner).
- 31 December 2026, in the morning, passed on by vb-advisor ("all good" to "Should I tell vb-build that you choose option b for Q503 and option a for Q502, Q504 and Q505?"): Q502 a, Q503 b, Q504 a and Q505 a, [limits of the search by cost](decisions.md#choosing-by-the-cost-of-whole-expressions).
- 31 December 2026, about 10:45, passed on by vb-advisor ("yes."): Q506 a and Q507 a, [addresses of symbols and the search for an example](decisions.md#details-of-proofs)
- 31 December 2026, about 10:55, passed on by vb-advisor ("508 is good"): Q508 a, [undecided candidates of complete searches stay](decisions.md#the-search-inside-a-run)
- 31 December 2026, about 11:10, passed on by vb-advisor ("ok. but maybe for the proof helper and switching off llvm rules they should be mentioned in the prompt as things excluded"):
  - Q509 a and Q510 a, [answers of the orchestrator](decisions.md#areas-of-the-optimization-harness)
  - Q511 to Q514, option a, [submissions and waiting](decisions.md#runs-of-the-optimization-harness), and Q515 a, [the pass for `combine` rules](decisions.md#details-of-the-pass-for-combine-rules)
  - the number for Q503: at most 1,000 operations in one calculated constant
  - costs of library calls, the proof helper and switching off a rule of LLVM are [built only if a run shows the need](decisions.md#built-only-if-a-run-shows-the-need)
- 31 December 2026, about 11:25, passed on by vb-advisor ("yes but explain 517 better. what do you mean by 'searching again with the outermost operation'" to "Should I tell vb-build that you choose option b for Q516 and option a for Q517, and that your answer to Q510 stays the same after the correction?"): Q516 b, [answers of the orchestrator](decisions.md#areas-of-the-optimization-harness), Q517 a, [a limit inside a larger expression](decisions.md#choosing-by-the-cost-of-whole-expressions), and Q510 a stays, although the text of the question had wrongly said that an agent could still appeal after a no of the orchestrator
- 31 December 2026, about 11:45, passed on by vb-advisor ("sure." to "Should I tell vb-build that you choose option a for Q518?"): Q518 a, [how far the comparison for `combine` rules looks](decisions.md#details-of-the-pass-for-combine-rules)
- 31 December 2026, the exact words of the designer's own two messages about Q480 and Q458, which the line above on this day names:
  - "Q480 a: a fresh agent that does nothing else in this project, before or afterwards, may open crates/cli/tests/unseen.rs, and no other protected file. It may change only the place where the test looks for the compiled library, and run the test. If the cause is something else, or it would have to change what the test checks, it changes nothing and says only that. It names no details."
  - "Q458: 1a and 2a, with one search instead of two. Start the one run of stage 4 on ARM without a choice for larger patterns, and with 3,000 seconds for each pattern, so that it stops after its search. Write down the result of the search. If nothing is wrong with it, continue the same run and take all larger patterns. The rest is as in the other three runs: Haiku 5.5 at medium effort, at most 5 million weighted tokens, once, with the entries that the search leaves open. Analyse all of its output."
- 31 December 2026, about 12:05, passed on by vb-advisor ("sure 519 and 520 are good" to "Should I tell vb-build that you choose option a for Q520 and for both parts of Q519, and suggest the extra sentence for the orchestrator that no tool shows yet where time is lost?"): Q519 a for both parts, [the prompts of the practice run](decisions.md#runs-of-the-optimization-harness), and Q520 a, [registers between two rules](decisions.md#choosing-by-the-cost-of-whole-expressions)
- 31 December 2026, about 12:10, passed on by vb-advisor ("yes"): today, the usage may be up to 10 points above [the path](decisions.md#order-of-the-work-and-long-tests), only for the reviews and corrections of the costs (`costs-3`, #112) and of the `combine` rules, the steps of a proof in `submit_change`, and the practice run with what it needs. Smaller tasks wait until the usage is back at the path. Less is used on 1 and 2 January instead. The 95% by 3 January, 18:00, the 15 points for runs with an LLM, and the number of agents stay.
- 31 December 2026, about 12:25, passed on by vb-advisor ("sounds good." to "Should I tell vb-build that you choose option a for Q521, and that the tool should search the same way as the compiler?"): Q521 a, and yes to its second part ([decision](decisions.md#choosing-by-the-cost-of-whole-expressions)).
- 31 December 2026, about 12:45, passed on by vb-advisor ("yes." to "Should I tell vb-build that you choose option a for both parts of Q522, and that Q521 stays as it is despite the longer worst case?"): Q522 a for both parts, and Q521 a stays, with about 2.8 s in the worst case for one expression after a limit ([decision](decisions.md#choosing-by-the-cost-of-whole-expressions)).
- 31 December 2026, about 13:10, passed on by vb-advisor ("all sounds good" to "Should I tell vb-build that you choose option a for Q523, Q524, Q525 and Q527 and option b for Q526, and that the first RV32IM run doesn't wait for raising the budget?"):
  - Q523 a, [questions of one idea](decisions.md#more-details-of-the-optimization-harness), and Q524 a, a report as news for the orchestrator
  - Q525 a and Q526 b, [the comparison before a `combine` rule](decisions.md#details-of-the-pass-for-combine-rules)
  - Q527 a, [new `select` rules](decisions.md#runs-of-the-optimization-harness)
  - the first real run on RV32IM does not wait for the raise of its budget. This does not start the run
- 31 December 2026, about 13:15, passed on by vb-advisor ("sure." to "Should I tell vb-build that all of these new texts are OK as written?"): the wording of Q415, points 2 to 7 ([decision](decisions.md#what-the-prompt-says)), and the other texts after the practice run: the message at 80% of an agent's limit, some refusals, and the texts for Q523 and Q524. The complete final prompts still come to the designer before the run on RV32IM.
- 31 December 2026, recorded at 13:19, passed on by vb-advisor ("sure" to "Should I tell vb-build that you choose option a for Q528 and Q529?"): Q528 a, [answers to agents about programs that did not change](decisions.md#runs-of-the-optimization-harness), and Q529 a, [a rule that joins an open question](decisions.md#more-details-of-the-optimization-harness)
- 31 December 2026, recorded at 13:26, passed on by vb-advisor ("sure" to "Should I tell vb-build that you choose option a for Q530?"): Q530 a, [which rules a new `select` rule is compared with](decisions.md#runs-of-the-optimization-harness)
- 31 December 2026, recorded at 13:32, passed on by vb-advisor ("yes" to "Should I tell vb-build that these eight new texts are OK as written?"): the last eight texts after the practice run. They tell agents and the orchestrator what Q523, Q524, Q528 and Q529 decided.
- 31 December 2026, recorded at 13:38, passed on by vb-advisor ("yes" to "Should I tell vb-build that you choose option a for Q531, and that the sentence can change to 'They passed'?"): Q531 a, [answers hold for one area](decisions.md#areas-of-the-optimization-harness), and one corrected sentence in the description of `work_list`
- 31 December 2026, recorded at 13:49, passed on by vb-advisor ("yes." to "Should I tell vb-build that both new texts and the extra sentence are OK as written?"): two new texts about the choice by cost in `prompts/shared/rule-format.md`, "Ranges" and "Warnings", and one more sentence after the first: "So a rule for a larger pattern is mostly useful only if it saves cycles, registers or bytes compared with separate rules." They go in with the merge of `costs-3`, not before.
- 31 December 2026, recorded at 13:52, passed on by vb-advisor. The designer's own idea: "when we test with a real ISA, can we benchmark (for analysis after the fact) against the real llvm backend?", and "sure. and we can do gcc for openrisc" to the question whether ARM and Lanai are compared too, with four versions and without the agents seeing the numbers: [the comparison with other compilers](decisions.md#compared-with-other-compilers)
- 31 December 2026, recorded at 13:56, passed on by vb-advisor ("sure. and we can run the comparisons" to "Should I tell vb-build that you choose option a for Q532, so it may download the package and unpack it into its own folder?"): Q532 a, [GCC for OpenRISC, and the go-ahead for the comparisons](decisions.md#compared-with-other-compilers). It is downloaded, its signature is good, and it compiled one small program.
- 31 December 2026, recorded at 14:36, passed on by vb-advisor ("sure" to "Should I tell vb-build that you choose option a for all seven questions, Q534 to Q540?"): Q534 a, Q535 a and Q536 a, [changes that no visible program notices](decisions.md#runs-of-the-optimization-harness); Q537 a, [rules at the start that reach the limit of steps](decisions.md#combining-); Q538 a, Q539 a and Q540 a, [the comparison with other compilers](decisions.md#compared-with-other-compilers)
- 31 December 2026, recorded at 14:41, passed on by vb-advisor ("sure. and let me know how long until llvm comparison will be done" to "Should I tell vb-build that you choose option a for Q541?"): Q541 a, [constants and casts below the limit of 4 operations](decisions.md#details-of-the-pass-for-combine-rules)
- 31 December 2026, recorded at 14:43, passed on by vb-advisor ("yes" to "Is it OK for the LLVM comparison to keep running, even though we're slightly above the usage plan?"): the comparison with other compilers goes on, although the permission of today for more usage does not name it. For all other work, the path holds as before.
- 31 December 2026, recorded at 15:48, passed on by vb-advisor ("agree with 542 and 543" to "Should I tell vb-build that the new texts are OK as written, and that you choose option a for Q542 and Q543?"): Q542 a, [measured programs have no frame pointer](decisions.md#compared-with-other-compilers), and Q543 a, our file of the program `quicksort` is corrected. The new texts of `combine-harness` are not approved with this.
- 31 December 2026, recorded at 15:55, passed on by vb-advisor ("all ok." to "Should I tell vb-build that the new texts are OK as written, that switching off old `combine` rules only gets built after the first run, that the run waits for the `combine` rules, and that you choose option a for Q544?"): the new texts of `combine-harness`; [switching off is built after the first run](decisions.md#runs-of-the-optimization-harness); [the first real run waits for `combine` rules](decisions.md#order-of-the-work-and-long-tests); Q544 a, [`compile` without a frame pointer](decisions.md#compared-with-other-compilers)
- 31 December 2026, recorded at 16:03, passed on by vb-advisor ("sure. make sure we're making progress towards the final runs tonight! it would be amazing if we don't even have to run over the weekend. btw I will be potentially inaccessible from 6pm onwards so let's try to get any approvals for anything after then done preemptively to avoid waiting" to "Should I tell vb-build that you choose option a for Q545 and for both parts of Q546, and that the plan for the RV32IM run with at most $1.20 is OK?"): Q545 a, [our part of `quicksort` prints all vectors](decisions.md#compared-with-other-compilers); Q546 1a and 2a, [ideas that waited, at the end of a round](decisions.md#more-details-of-the-optimization-harness); [the numbers of the first real run](decisions.md#order-of-the-work-and-long-tests). This does not start the run.
- 31 December 2026, recorded at 16:35, passed on by vb-advisor ("final prompts are ok with the extra sentences. Qs are good." to "should I tell vb-build that all the new prompt texts are OK, including the two corrected sentences and my extra sentence about LLVM, and that you choose option a for every part of Q547 to Q553?"): the final prompts, with one more sentence about combining rules of LLVM; Q547 a, Q552 a and Q553 a, [changes that no visible program notices](decisions.md#runs-of-the-optimization-harness); Q548 a, [when a submission waits](decisions.md#details-of-the-optimization-harness); Q549 a, [rules that need each other](decisions.md#areas-of-the-optimization-harness); Q550 a, [what Claude may do while the designer cannot be reached](decisions.md#small-details-that-the-coordinator-may-settle); Q551 a, [ideas that waited, without areas](decisions.md#more-details-of-the-optimization-harness)
- 31 December 2026, 16:35, the designer's own message: [the order for the first real runs](#the-first-real-runs-of-the-optimization-harness), on RV32IM, and under conditions on OpenRISC and ARM
- 31 December 2026, recorded at 16:39, passed on by vb-advisor ("y" to "Should I tell vb-build that you choose option a for Q554?"): Q554 a, [estimated costs, and rules outside of an area](decisions.md#areas-of-the-optimization-harness)
- 31 December 2026, recorded at 16:45, passed on by vb-advisor ("yes" to "Should I tell vb-build that all five texts are OK as written, and that it can settle similar short texts tonight on its own if they only explain your decisions?"): the five short answers for agents about Q547, Q549, Q552 to Q554 and `list_rules`. For tonight, the coordinator may settle similar short texts that only explain decisions. They go in the daily list.
- 31 December 2026, recorded at 17:02, passed on by vb-advisor: [the run of cargo-mutants](decisions.md#one-full-run) may go on until all mistakes are tried, as long as it blocks no work and does not take all the compute on the server.
- 31 December 2026, recorded at 17:02, passed on by vb-advisor ("extend until Jan 2"): the higher limits for the server hold until 2 January 2027, 18:00. The designer named only the day, so the hour is the same as before. Nothing else about these limits changes.
- 31 December 2026, recorded at 17:22, passed on by vb-advisor ("let's do 2 right now — how difficult will it be?. plan for 3 later. and 4 is peephole? yes let's look at that later but not do now" to a list whose point 2 was "Answer LLVM's questions about the processor automatically"): [the generator answers what LLVM asks about the processor](decisions.md#what-llvm-asks-about-the-processor). A plan for scheduling (3) comes later, and the peephole step (4) stays the measurement of step 7. Q555 and Q556 are open.
- 31 December 2026, recorded at 17:31, passed on by vb-advisor ("yes all sound good." to "Should I tell vb-build: fewest instructions first (Q555), answers from the ISA description (Q556), and turn on the extra step if the benchmark shows it helps (Q557)?"): Q555 a, Q556 a, Q557 a, [what LLVM asks about the processor](decisions.md#what-llvm-asks-about-the-processor)
- 31 December 2026, recorded at 17:36, passed on by vb-advisor ("yes" to "Should I ask vb-build to do that measurement for RV32IM and ARM once tonight's RV32IM run has started, and then show you which steps are worth building?"): a measurement of what LLVM's other steps are worth. LLVM's own backends for RV32IM and ARM compile the programs with one step switched off at a time, such as shrink wrapping, tail calls and conditional instructions. Nothing is built before the designer has seen the table.
- 31 December 2026, recorded at 18:03, passed on by vb-advisor ("yes" to "Should I tell vb-build to go with a for Q558, so every number that needs just one instruction to compare?"): Q558 a, [what LLVM asks about the processor](decisions.md#what-llvm-asks-about-the-processor). If the bytes at `-Os` get worse on an ISA with all five settings, the designer sees it before the merge.
- 31 December 2026, recorded at 18:43, passed on by vb-advisor ("yes" to the question quoted there): [LLVM's other steps](decisions.md#llvms-other-steps). Merging globals and type promotion are built after the processor answers, tail calls come later, and the effect of GlobalISel on Clang's own code is measured now.
- 31 December 2026, recorded at 20:43, passed on by vb-advisor ("all Qs sound good how are things going?" to "Should I tell vb-build to go with all four?"): Q559 b now and c later, and Q560 a, [what LLVM asks about the processor](decisions.md#what-llvm-asks-about-the-processor). Q561 b, [an argument for the next part of a list of rules](decisions.md#more-details-of-the-optimization-harness). Q562 1a and 2a, [Lanai's unknown flags](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away). Whether Q409 means `select` too was not shown to the designer before, and stays open.
- 31 December 2026, recorded at 22:43, passed on by vb-advisor ("prompt hints are good. qs are good. what needs to be done" to "Should I tell vb-build to go with all seven recommendations, including the shorter descriptions on ARM, and prepare the second ARM run without starting it?"):
  - What remained of Q562, and Q563 a with a type of its own for the value: [unknown values](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away)
  - Q564 a for all six: [merging globals](decisions.md#llvms-other-steps)
  - Q565 a: [the faster check for a warning](decisions.md#choosing-by-the-cost-of-whole-expressions)
  - Q566 1a, 2a and 3a, with two conditions and two changes of prompts: [a second run on ARM](decisions.md#more-details-of-the-optimization-harness), which is not started yet
  - Q567 a for all three, with the addition that an unchecked result does not count as final: [the origin of rules](decisions.md#a-run-uses-only-its-own-rules)
- 31 December 2026, recorded at 23:14, passed on by vb-advisor ("sounds good" to "Should I tell vb-build to go with both?"):
  - Q568 a for all four: [the origin of rules](decisions.md#a-run-uses-only-its-own-rules)
  - Q564, point 6, is now b: [no merging of globals with `-fdata-sections`](decisions.md#llvms-other-steps)
- 31 December 2026, recorded at 23:42, passed on by vb-advisor ("all good." to "Are the changed prompts for the second ARM run OK, including small wording changes from the review as long as the meaning stays the same?"): [the prompts for the second run on ARM](decisions.md#more-details-of-the-optimization-harness). This does not start the run.
- 1 January 2027, recorded at 0:21, passed on by vb-advisor ("569 is good." to "Should I tell vb-build to go with that for Lanai?"): Q569 a, [the start searches again for one rule](decisions.md#starting-and-continuing-an-optimization)
- 1 January 2027, recorded at 0:42, passed on by vb-advisor ("yes" to "Should I tell vb-build to go with a, so the old 'proved' no longer counts for exactly this rule and the old log stays unchanged?"): Q570 a, [the replaced rule](decisions.md#starting-and-continuing-an-optimization)
- 1 January 2027, recorded at 11:05, passed on by vb-advisor ("all sounds good" to "Should I tell vb-build to go with the recommendations for Q571 to Q577 and Q579 to Q592, including the new search for Lanai and ARM and the small trial with multiplications?"). The second part of Q589 had not been shown, so it is open:
  - Q571 a, Q579 a, Q580 a, Q581 a and Q590 b: [more details of the optimization harness](decisions.md#more-details-of-the-optimization-harness)
  - Q572 a and Q573 to Q577 a: [starting, continuing and the final rules](decisions.md#starting-and-continuing-an-optimization)
  - Q582 to Q585 a, Q586 yes to all four, Q587 a: [where the time goes](decisions.md#harnesses-for-the-llm)
  - Q588 1a, 2a and 3 yes: [constants again, a second trial](decisions.md#undefined-values)
  - Q589, first part, a: [the better check of flags](decisions.md#what-llvm-asks-about-the-processor)
  - Q591 a for both parts: [a rule that overwrites an operand is worse](decisions.md#rules-that-change-less)
  - Q592 a, and a small trial of c, only as a measurement: [rules for library calls](decisions.md#details-of-the-pass-for-combine-rules)
- 1 January 2027, recorded at 11:06, passed on by vb-advisor ("sure" to "Should I tell vb-build to go with a for the second part of Q589, so the test allows this one harmless mark?"): [the better check of flags](decisions.md#what-llvm-asks-about-the-processor)
- 1 January 2027, recorded at 11:32, passed on by vb-advisor ("yes" to "Should I tell vb-build to go with a for Q593, so all three cases count?"): Q593 a, [copies that are always necessary count too](decisions.md#rules-that-change-less)
- 1 January 2027, recorded at 12:33, passed on by vb-advisor ("yes." to "Should I tell vb-build to go with a for Q594 and c for Q595?"):
  - Q594 a: [an optimization reads the logs of all others before it writes its final rules](decisions.md#starting-and-continuing-an-optimization)
  - Q595 c: [the work list compares Rust and the solver directly](decisions.md#more-details-of-the-optimization-harness). The designer sees the numbers first if a list takes more than about 5% longer.
- 1 January 2027, recorded at 12:40, passed on by vb-advisor ("yes" to "Should I tell vb-build to go with a for Q596 and Q597 and b for Q598, and to prepare the proposal for comparing Haiku, Sonnet and Opus on RV32IM, without starting anything?"):
  - Q596 a: [the breakdown and `combine` rules](decisions.md#starting-and-continuing-an-optimization)
  - Q597 a: [the prover forgets flags that the next instruction does not read](decisions.md#what-llvm-asks-about-the-processor). The designer sees the numbers first if proofs get clearly slower.
  - Q598 b: [one warning for many rules](decisions.md#details-of-the-pass-for-combine-rules). The designer sees the text before the next run.
  - A proposal for [comparing three models](decisions.md#runs-of-the-optimization-harness) in the optimization harness. Nothing is started.
- 1 January 2027, recorded at 13:35, passed on by vb-advisor ("all sounds good" to "Should I tell vb-build to go with a for Q609, and with the recommendations for Q599 to Q608, without that starting any AI runs?"):
  - Q609 a: [a value between two rules counts as overwritten](decisions.md#choosing-by-the-cost-of-whole-expressions), and the sentence of Q520 is corrected. So the merge of #170 waits for no answer any more.
  - Q599 b, Q600 a, Q601 a, Q602 a, Q603 a: [the comparison of three models](decisions.md#runs-of-the-optimization-harness). This answer ordered no run. [The order](#the-nine-runs-that-compare-three-models) came a few minutes later from the designer.
  - Q604 a, Q605 a, Q606 a: [contradictions that another optimization finds](decisions.md#starting-and-continuing-an-optimization). For Q605, the designer heard that the reviewer recommends b, and why.
  - Q607 a, Q608 a: [the rules of the new search on Lanai and ARM](decisions.md#rules-that-change-less).
- 1 January 2027, recorded at 14:21, passed on by vb-advisor ("all good" to "Should I tell vb-build to go with the recommendations for Q610 to Q618, so a everywhere except b for Q612 and Q613?"):
  - Q610 a, Q611 a: [constants that are calculated again](decisions.md#undefined-values)
  - Q612 b: [what the prover forgets](decisions.md#what-llvm-asks-about-the-processor)
  - Q613 b, Q614 a: [contradictions that another optimization finds](decisions.md#starting-and-continuing-an-optimization)
  - Q615 a, Q616 a, Q617 a, Q618 a: [where the time goes](decisions.md#harnesses-for-the-llm)
- 1 January 2027, recorded at 14:21, from the designer in the coordinator's chat: "I have seen the changed prompts for the nine runs on RV32IM, and all six changes are fine, including the new sentence about warnings (text 2). You may start as soon as the other conditions of my order hold." So [the nine runs](#the-nine-runs-that-compare-three-models) wait only for the tests, the merge and a start with the fake client.
- 1 January 2027, recorded at 16:00, passed on by vb-advisor ("ok all good." to "Should I tell vb-build to go with b for Q621 and Q624, and a for Q619, Q620, Q622, Q623 and Q625?"):
  - Q619 a, Q620 a: [contradictions that another optimization finds](decisions.md#starting-and-continuing-an-optimization)
  - Q621 b: [constants that are calculated again](decisions.md#undefined-values). Before answering, the designer heard what "moving" means: the load goes to the use, so it can end up inside a loop.
  - Q622 a: [the search for circles](decisions.md#choosing-by-the-cost-of-whole-expressions). The designer heard that 3,000 steps missed 2 circles in the measurement and 10,000 none.
  - Q623 a, Q624 b, Q625 a: [the rules of the new search on Lanai and ARM](decisions.md#rules-that-change-less)
- 1 January 2027, recorded at 16:02, passed on by vb-advisor ("yes all good." to "Should I tell vb-build to go with a, so a rule can't change a flag that a function has to restore?"): Q626 a, [flags that a function must restore](decisions.md#details-of-proofs)
- 1 January 2027, recorded at 16:05, passed on by vb-advisor ("yes" to "Should I ask vb-build to build the command for the hidden half now and prepare the exception as a question, without measuring or opening anything?"): [the command](decisions.md#test-programs) may be built with invented programs. Measuring, opening or reading anything of the hidden half is not approved.
- 1 January 2027, recorded at 16:08, passed on by vb-advisor ("yes" to "Should I tell vb-build to go with a for Q627 to Q630, and suggest adding -O3 to the final correctness tests and -O1 and -O3 to the final comparison with LLVM?"):
  - Q627 a to Q630 a: [the nine runs on the hidden half](decisions.md#test-programs), once. This does not start the measurement.
  - [`-O3` in the final tests](decisions.md#test-programs), and [`-O1` and `-O3` in the final comparison](decisions.md#compared-with-other-compilers)
- 1 January 2027, recorded at 16:29, passed on by vb-advisor ("all good" to "Should I tell vb-build to build the simpler version for the hidden half without opening the secret file, and to go with a for Q636?"):
  - Q631 to Q635: [the command](decisions.md#test-programs) takes the hidden groups from the public lists and never opens the secret file. It measures only them (Q631 b). Q633 a, Q635 a. Q632 and Q634 have no purpose any more, and the coordinator starts the command instead of the designer (Q629). Nothing is measured before the designer's own message after the ninth run.
  - Q636 a: a warning after `--continue`
- 1 January 2027, recorded at 17:48, passed on by vb-advisor ("Qs look good" to "Should I tell vb-build to go with a for Q637, Q638 and all three parts of Q639?"):
  - Q637 a: [a rule with several instructions can count as a replacement](decisions.md#runs-of-the-optimization-harness)
  - Q638 a and Q639 1a, 2a, 3a: [how the nine runs are measured on the hidden half](decisions.md#test-programs). This starts nothing: the measurement, and a second one, need the designer's own message in the coordinator's chat.
- 1 January 2027, recorded at 17:59, passed on by vb-advisor ("yes good." to "Should I tell vb-build to go with a for both Q640 and Q641?"):
  - Q641 a, a correction to Q637, and Q640 a: [when a rule counts as a replacement, also in `vb better-rules`](decisions.md#runs-of-the-optimization-harness)
  - Two measurements without an LLM. vb-advisor measures with a script of its own how much the combining rules and peephole steps of LLVM's own RISC-V backend are worth, also random parts of the rules. Only with the visible programs, and only means. A helper of the coordinator compares our code with LLVM's in the slowest spots, later, when the 5-hour limit has room. Nothing gets built from this. [The first one is finished](llvm-combine-rules.md). The designer's words: "let's run experiments, comparing different versions of the riscv backend", "I also agree with the other experiments you mentioned", and "can't we just create a simple script to do it and let it run in the background?"
- 1 January 2027, recorded at 18:13, passed on by vb-advisor ("yeah that sounds good" to "Should I tell vb-build to go with a for Q642?"): Q642 a, [what exactly is compared when a rule counts as a replacement](decisions.md#runs-of-the-optimization-harness)
- 1 January 2027, recorded at 18:42, passed on by vb-advisor: [two runs for each model instead of three](decisions.md#runs-of-the-optimization-harness). The designer asked "do we need all 3 runs of each? maybe just 2?", and answered "yes" to "Should I tell vb-build to stop after the second block, and to ask you about a third run only if Sonnet and Opus end up within one percentage point of each other?" So Haiku 3, Sonnet 3 and Opus 3 do not start, and the measurement on the hidden half can come after the sixth run.
- 1 January 2027, recorded at 19:19, passed on by vb-advisor:
  - "yeah" to "Should I ask vb-build to run that comparison after the sixth run, and to include Clang with GlobalISel as a second reference?": [a new comparison with Clang on RV32IM](decisions.md#compared-with-other-compilers)
  - "I think all 5 suggestions sound good." to five proposals about how the optimization harness starts and ends. Only writing them as exact questions is approved, and nothing gets built or started before the answers.
  - [What LLVM's own combine rules are worth](llvm-combine-rules.md) stands near the top of the README.
- 1 January 2027, recorded at 19:46, passed on by vb-advisor ("all sounds good" to "Should I tell vb-build to go with a for Q649, c for Q643 and Q647, and b for Q644, Q645, Q646 and Q648?"):
  - Q649 a: [registers are also compared for a result in the stack pointer](decisions.md#harnesses-for-the-llm)
  - Q643 c: [no warning for a `rewrite` if the tool finds no other way](decisions.md#harnesses-for-the-llm)
  - Q646 b: [which rules are used more or less, if a submission makes programs slower](decisions.md#harnesses-for-the-llm)
  - Q644 b, Q645 b, Q647 c and Q648 b: [what follows from the comparison of three models](decisions.md#runs-of-the-optimization-harness). Q645 and Q648 are only plans, and start no run.
- 1 January 2027, 20:48, passed on by vb-advisor: [Q650 a](decisions.md#harnesses-for-the-llm) (a rule can only be removed if it is unnecessary in both comparisons). The designer's words were "I agree, but can you explain the issue. what is \"both ways\"?", and vb-advisor explains it to them.
- 1 January 2027, 20:52, passed on by vb-advisor: Q337 changes from a to b: [a last resort is compared with the rules by its cost](decisions.md#choosing-by-the-cost-of-whole-expressions). The designer's words: "why does the compiler prefer something worse to something better? the fallback uses fewer registers and fewer cycles", and then "yes. / and compare how much faster it makes some of the generated compilers".
- 1 January 2027, 21:27, passed on by vb-advisor ("all Qs sound good" to "Should I tell vb-build to go with the recommendations for Q651 to Q658, and to plan an experiment where the compiler picks the cheapest of these branch patterns, including inverted ones?"):
  - Q651 a, Q652 a, Q653 a: [a last resort that wins by its cost](decisions.md#choosing-by-the-cost-of-whole-expressions).
  - Q654 c, Q655 a, Q656 1a and 2a: [removing bad rules before a run](decisions.md#runs-of-the-optimization-harness).
  - Q657 b, Q658 1a and 2a: ["where the time goes"](decisions.md#harnesses-for-the-llm).
  - The plan for more patterns of a branch is the designer's own idea. Only the plan is approved.
- 1 January 2027, 22:11, passed on by vb-advisor ("sure sounds good." to "Should I tell vb-build to go with a for Q659, Q660 and Q661?"):
  - Q659 a: [first measure LLVM's scheduler before register allocation](decisions.md#runs-of-the-optimization-harness) on all four real ISAs. Then the designer decides.
  - Q660 a, Q661 a: [a trial of cheaper branches](decisions.md#runs-of-the-optimization-harness), never merged, after the runs of Q645 and Q648.
- 1 January 2027, 22:20, passed on by vb-advisor ("yes I agree. with Q and adding ideas to future work."):
  - Q662 b: ["where the time goes"](decisions.md#harnesses-for-the-llm) is measured again from the start after every new build of LLVM.
  - Three ideas go on the list of [future work](next-steps.md#future-experiments): runs on ARM, an experiment with signal processing, and compilers for restricted ISAs. Nothing of it is built or started.
- 1 January 2027, 22:52, passed on by vb-advisor ("ok sounds good."): Q663 a, with [another wording](decisions.md#details-of-the-optimization-harness) of the sentence about comparisons in both prompts.
- 1 January 2027, 23:52, passed on by vb-advisor ("sounds good."): Q664 a, [library functions that fail because of the tool](decisions.md#details-of-the-optimization-harness) are treated like programs. Not built yet.
- 2 January 2027, 0:30, from the designer in the chat of the coordinator: Q666 a, no third run for Sonnet and Opus, and [the order to measure the hidden half once](#the-measurement-of-the-hidden-half).
- 2 January 2027, 0:31, passed on by vb-advisor ("good on all qs"): Q665 1a and 2a, [the six runs of Q645](decisions.md#runs-of-the-optimization-harness) all have the table of Q646 and alternate. Q666 a again. Q667 a, [the budget counts a shortened conversation at once](decisions.md#the-runner). Q668 a, [the refusal of an early end](decisions.md#runs-of-the-optimization-harness) names the notes of each area and how to read them.
- 2 January 2027, 0:41, passed on by vb-advisor: Q669 a ("yes sounds good"), [at most 1,000 branches for a `select` inside each other](decisions.md#choosing-by-the-cost-of-whole-expressions). And [Sonnet instead of Opus for planned runs](decisions.md#runs-of-the-optimization-harness) ("also let's replace opus runs with sonnet. / we may want to consider reevaluating later (eg seeing if opus can perhaps pull a tiny bit extra performance) but for now this is what we should do"). This changes the one run of Q648, and starts no run.
- 2 January 2027, 2:17, passed on by vb-advisor: [how often each rule is used, and a tool for the cycles of a pattern](decisions.md#harnesses-for-the-llm), come soon, with a normal review ("let's do this soon"). Q670 a and Q671 a ("agree"): only with `--with-shares`, and the agent of the final report does not get the tool.

## 5. Merged pull requests

- 29 December 2026: [isa-spec #13](https://github.com/jso8910/isa-spec/pull/13), `ca62e8b`. An instruction form can require that two register fields differ, and ARM's multiplications do. One function says whether a word is a given form.
- 29 December 2026: [isa-spec #14](https://github.com/jso8910/isa-spec/pull/14), `bb1bd45`. One function asks Z3 whether an expression is always true under assumptions, with a complete example if not. In the second review, 10,046 proofs about sequences of instructions held in 3.4 million concrete runs.
- 29 December 2026: [verified-backend #25](https://github.com/jso8910/verified-backend/pull/25), `fedc329`. Rules respect registers that must differ or must not be shared, also after register allocation and for the stack pointer. Three reviews. `mc` passed on all eight ISAs.
- 29 December 2026: [verified-backend #27](https://github.com/jso8910/verified-backend/pull/27), `3a2bd80`. LLVM's special integer operations in rules, with their exact meaning and when they are undefined, and a stricter check for missing rules. `mc` passed twice on all eight ISAs. The coordinator checked its last fix, a fresh reviewer everything before it.
- 29 December 2026: [verified-backend #26](https://github.com/jso8910/verified-backend/pull/26), `8822ba6`. `crates/model` turns a sequence of instructions into expressions, and `prove` answers a claim about it. Two reviews and a short check of the last fix. 151 tests passed on the merged version, and `mc` 18 of 18 on all eight ISAs.
- 29 December 2026: [isa-spec #15](https://github.com/jso8910/isa-spec/pull/15), `0eb0f44`. The specifications forbid what the manuals forbid, and say when a result is not defined, with [provisional choices](decisions.md#what-the-manuals-leave-open). Two reviews. The reviewer's own definition of ARM agrees for all words that it covers, and for 5.2 million `ldm` and `stm`. The manual of RV32IM was not compared again.
- 29 December 2026: [verified-backend #28](https://github.com/jso8910/verified-backend/pull/28), `addfbf2`. A claim about instructions fails if a case can happen that the manual does not define, and names the reason. The simulator stops at such a case, and LLVM may not move these instructions ([Q47](decisions.md#what-the-manuals-leave-open), [Q48](decisions.md#may-llvm-move-such-instructions)). One review, which found nothing to fix. 159 tests passed, and `mc` 19 of 19 on all eight ISAs.
- 29 December 2026: [verified-backend #31](https://github.com/jso8910/verified-backend/pull/31), `c6c0bd9`. The model lists only undefined cases that can happen, so five of Lanai's instructions lose LLVM's flag for them. A program tests this flag. A fresh reviewer compared the list with about 1.5 million runs of the evaluator. `cargo test` passes with 159 tests, and `mc` on all eight ISAs. For ARM, Lanai and OpenRISC, `mc` ran on the branch, which has the same code.
- 29 December 2026: [isa-spec #16](https://github.com/jso8910/isa-spec/pull/16), `ff83126`. Four more cases that the manuals leave open are refused or marked. `cargo test` passes with 291 tests on `a4ad39e`, and only a document changed after that. A fresh reviewer compared the decoders before and after on 4.5 million random words for each of ARM, Lanai and OpenRISC. The fix that it asked for, `l.nop 0x0`, was checked by the coordinator.
- 29 December 2026: [verified-backend #32](https://github.com/jso8910/verified-backend/pull/32), `36e077e`. It pins isa-spec #16, and one wrong use of a relocation is refused. `cargo test` passed with 162 tests on the branch, and the tests of the crates `rules` and `model` again on the merged version. `mc` passed for ARM, Lanai and OpenRISC on a commit with the same generated targets. It did not run for the other five ISAs, because their targets are the same as before.
- 29 December 2026: [verified-backend #36](https://github.com/jso8910/verified-backend/pull/36), `b1001f9`. Every use of a value in a rule reads the same number: undefined values become 0, a value that a replacement uses twice is calculated once, and an undefined index of a vector element is fixed. The last corrections after its review changed only tests and documents. `cargo test` passes with 233 tests, `mc` on OpenRISC, ARM and toyshort, and the new test for undefined values on all eight ISAs. Without the fixes, it fails on all eight. [The cost](https://github.com/jso8910/verified-backend/pull/36) over 180 to 182 programs on these three ISAs is at most 0.06% more instructions, almost all of it from the constant 0. Single programs change more: `loops_goto` at `-O1` on ARM runs 4.2% more.
- 29 December 2026: [verified-backend #37](https://github.com/jso8910/verified-backend/pull/37), `e662f04`. The simulator counts the clock cycles of a program, with the exact cost of each multiplication. A fresh reviewer counted five small programs on ARM, OpenRISC and Lanai by hand and found no wrong count. `cargo test` passes with 235 tests on the branch, and the simulator's tests again together with #36. `mc` passes on OpenRISC and ARM, and runs on main for the others. The simulator may be a few percent slower: 7% in one unfavourable loop, measured on a busy computer.

Committed directly to main:

- 28 December 2026: `scripts/fetch-llvm.sh`, with the pinned revision in `llvm/revision`. Tested with a full download, an interrupted one, an existing source and a wrong revision. The patch applied to the new download. `cargo fmt --check` and `cargo test` passed. LLVM was not built from the new download.
- 29 December 2026: `847c20e`, three of the small points from the last review of unit 1. Target models are derived somewhat faster, and three comments are correct. All models are unchanged, and `cargo test` passes with 151 tests. The tests for seven mistakes that nothing noticed are still missing.
- 29 December 2026: `5114a4a`, [limits for memory and time](testing.md#limits-for-memory-and-time) after the crash. `cargo test` passes with 160 tests, `scripts/check-c-tests.sh` passes, and `mc` on all eight ISAs, all with the limits.

- 29 December 2026: [verified-backend #30](https://github.com/jso8910/verified-backend/pull/30), `8657a46`. The prover: `vb prove` decides with Z3 whether a `select` or `rewrite` rule holds for all inputs, and the evaluator checks each example of a wrong rule.
  - **Reviews:** several, by agents that tried to break it with rules of their own. [The problems](#6-problems) list what they found. The last one found no false proof, and its look at the merge with #32 found nothing to change.
  - **Tests on the merged code:** `cargo test` passes with 231 tests. 578 of 581 hand-written rules are proved, and `remu`, `rems` and `clmul` on OpenRISC are unknown. Of 14,402 changed rules, 480 are still proved and harmless, as an LLM agent read them, and no person. `mc` passes on ARM and OpenRISC, and two parts of it on toyshort.
  - **Known gaps:** [undefined values](trust.md#2-the-prover), and [the stack pointer inside a rule](decisions.md#the-stack-pointer-inside-a-rule).

- 29 December 2026: [verified-backend #33](https://github.com/jso8910/verified-backend/pull/33), `ee5d313`. Valid C that stopped the generated compilers now compiles.
  - **Review:** by an agent that wrote none of it, with nothing left to fix. It found [one more crash](#6-problems) that #33 did not cause, which goes into item 12 of [the list](#before-phase-b).
  - **Tests on the code that was merged:** `cargo test` passes with 231 tests, and 25 long ones are not part of it. `mc` passes on OpenRISC, ARM and toyshort, 20 of 20 each. The other five ISAs run after the merge, together with #34, which changes the generated compiler only for Lanai.

- 29 December 2026: [verified-backend #34](https://github.com/jso8910/verified-backend/pull/34), `0c53906`. `scripts/e2e.sh lanai mc` also compiles our C programs with Google's Lanai backend and runs them in our simulator. The comparison of ARM and RV32IM with QEMU is pinned.
  - **Review:** by an agent that wrote none of it. It corrected two sentences that claimed too much.
  - **Tests:** `cargo test` passes with 233 tests. `mc` passes on OpenRISC, ARM and toyshort, 21 of 21 each. On Lanai, 20 of 21 passed on the first joined version. The other one was corrected, and passes. Its corrections by the coordinator had no second reviewer: the check for `-g` applies only to our compiler, and three more programs are listed that Clang compiles wrongly, with their causes.
  - **What it says:** 89 of Lanai's 243 forms ran, and are checked as far as the programs use their results.

- 29 December 2026: [isa-spec #20](https://github.com/jso8910/isa-spec/pull/20), `04ac3ec`. Each instruction of the eight ISAs has a cost in clock cycles.
  - **Review:** by an agent that wrote none of it. All 1,276 costs are right, and two small points were corrected.
  - **Tests:** 311 pass and 2 are ignored. The tests noticed all 19 deliberate mistakes.
- 29 December 2026: [#29](https://github.com/jso8910/verified-backend/pull/29), `aaf2f9f`. `vb work-list` says exactly which operations and constants the rules of an ISA still lack, and `vb generate` refuses rules with a gap. The compiler also selects copies of the stack pointer with the rules, and `-g` no longer changes the code.
  - **Review:** two, by agents that wrote none of it. The first one's points were corrected. The second one found no wrong list and no wrong code, but a limit of the solver could be hidden in the list. This is corrected.
  - **Tests:** `cargo test` passes on the merged code (258). `mc` passes on OpenRISC, ARM and toyshort. The list and the compiler agree for 8 random sets of rules. Tests notice 7 of 7 deliberate mistakes.
  - **Still running on main:** `mc` on the other five ISAs, and 16 more random sets.
  - **Finished on main on 30 December 2026:** `mc` passed on the other five ISAs, and the list and the compiler agree for the 16 other random sets. On toyflags, Clang first needed more than 120 seconds for one file while the computer was very busy (`long_branch.c` at `-O0`). The test passed when it ran again.
- 29 December 2026: [#40](https://github.com/jso8910/verified-backend/pull/40), `933f0d8`. Tests for calculations and opposite branches in the generated C++, written by a Codex agent. They change no code of the tool.
  - **Tests:** the new stage `scripts/e2e.sh toyshort rules` passes, and fails with each of the two deliberate mistakes. The check whose code moved passes on OpenRISC, ARM and toyshort.
- 30 December 2026: [#42](https://github.com/jso8910/verified-backend/pull/42), `b90a433`. Part A of the faster simulator: the machine is checked once, and a program keeps its first state. Loading and running 15 programs on ARM needs 13 times fewer instructions of the computer, with the same results, steps and cycles.
  - **Tests:** `cargo test` (285), and `mc` on ARM, toyshort and Lanai, all on the server.
- 30 December 2026: [#44](https://github.com/jso8910/verified-backend/pull/44), `bbf1e0a`. The check of the stack pointer, and the corrections of the prover. A rule that moves the stack pointer in several steps is checked after each step, also if only its result can be there. Six ways to prove a wrong rule are closed. All of them were about which registers LLVM can choose.
  - **Tests:** `cargo test` (288). 349,361 short rules of a small toy ISA with every choice of registers, and 9,000 random rules: none is proved although it is wrong. 619 of 622 hand-written rules are proved, as before. `mc` on OpenRISC, ARM and toyshort. Two reviews.
  - **Left:** cargo-mutants on the changed lines goes on in the background. After the first 50 mistakes, one needs a test before the end of phase A. All changed rules run again too.
- 30 December 2026: [#45](https://github.com/jso8910/verified-backend/pull/45), `70509af`. Corrections for rules that were accepted, or proved, although the compiler could make wrong programs of them. They come from [the review of main](#a-review-of-main). The review of these corrections found a crash of the compiler with proved rules, which was on main too. It is corrected in the same pull request.
  - **Tests:** `cargo test` (294), `mc` on ARM, OpenRISC and toyshort, and more than 660,000 calls of random functions in the review, without a wrong result.
  - **Left:** four checks have no test that notices a mistake in them. A pseudo-instruction with a fixed register as its result does not tell LLVM that the register is overwritten early. [Trust](trust.md#5-known-gaps-today) names this gap.
- 30 December 2026: [#46](https://github.com/jso8910/verified-backend/pull/46), `18bff9a`, instead of #41 and #43. The selection harness: the state of a run in one log, the server for the agents' tools, the runner, and the instructions for the agents, joined with the corrected prover.
  - **Tests:** `cargo test` (454), and the runner's tests on the server too. All 520 generated files are the same as before, so `mc` did not run. Three reviews, the last one of the join. It found no way to accept a rule without the complete check.
  - **Then the two small tests with Haiku 5.5** on toymin, with the designer's permission of 30 December. Both passed.
  - **Left:** the budget is checked only when an answer is complete (Q201).
- 30 December 2026: [#48](https://github.com/jso8910/verified-backend/pull/48), `b5f72fd`. The compiler marks [registers that nobody reads](decisions.md#registers-that-nobody-reads) as dead, so LLVM can move and join more instructions.
  - **Tests:** `cargo test` together with #35 (478), and `mc` on OpenRISC, ARM and toyshort. The generated files of these three are the same after the join with main. cargo-mutants: 7 of 7 deliberate mistakes noticed. The review found nothing to correct.
  - **Measured:** Embench needs 1.9% fewer cycles on toyflags and 0.16% fewer on OpenRISC. The worst single case is `interp` with `-Os` on OpenRISC, with 2.47% more.
  - **Left:** `mc` on Lanai, RV32IM, toymin and toymixed runs together with the next merges. On toyflags it passed after the join.
- 30 December 2026: [#47](https://github.com/jso8910/verified-backend/pull/47), `8385a81`. Commands and tests don't show anything about an ISA that is marked as unseen, unless they get an option for it. A Codex agent wrote it, and Claude agents reviewed it twice.
  - **Tests:** the complete `cargo test` and `mc` for toymin before the last corrections, which changed only documents and one text. Then its own tests together with the newest main.
  - **Left:** [two known gaps](testing.md), files in a folder with the name of the ISA such as `rules/ISA/RUN`, and the commands of the harness. Until then, the rule for searches in `AGENTS.md` stays as it is.
- 30 December 2026: [#50](https://github.com/jso8910/verified-backend/pull/50), `5c0bd34`. If several proved rules fit, the compiler takes the one with [the fewest cycles, then the fewest additional registers, bytes and flags](decisions.md#rules-that-change-less). The cycles come from the tables of the processors.
  - **Tests:** `cargo test` (471) and `mc` on OpenRISC, ARM and toyshort. The number of additional registers is the same as in a calculation that tries every choice, for about 100,000 rules of two and three instructions. Of the hand-written rules, only one winner changed, on ARM.
  - **Corrected after the review:** a correct rule with a number that can be neither 0 nor all ones was refused, because its cost failed. No hand-written rule was affected.
  - **Left:** `mc` on the other five ISAs, small gaps in tests, and Q209.
- 30 December 2026: [#39](https://github.com/jso8910/verified-backend/pull/39), `b2b64c0`. `vb find-operations` compares each instruction with each operation, and proves the matches as rules. `vb work-list --seconds` shows them.
  - **Tests:** `cargo test` together with #49 (517). Two reviews and one of the join. It finds 52 rules for toymin and 86 for RV32IM with 60 seconds for each proof. All 520 generated files stayed the same, so `mc` did not run.
  - **Left:** before a run uses saved results, the hash must also notice a specification from a local folder. Agents see `not_searched` until B3a.
- 30 December 2026: [#49](https://github.com/jso8910/verified-backend/pull/49), `ae62289`, with #35. The prover knows [the fact about division](decisions.md#a-fact-about-division). If bits run out of time, it asks again with [whole numbers](decisions.md#proof-timeouts-).
  - **Tests:** the same 517. 635 of the 636 hand-written rules are proved, all with bits. Only `clmul` on OpenRISC is not, after 60 seconds.
  - **Review:** no wrong proof. The translation gave the evaluator's value for all pairs of numbers with 4 to 6 bits, and for 49,040 random expressions.
  - **cargo-mutants:** 47 deliberate mistakes that compile, 5 not noticed. Four of these can only change the time or make a proof harder. The fifth is a check of examples that never fails while the translation is right, and gets a test.
  - **Left:** the long test with changed rules runs on main. Three small tests are missing.
- 30 December 2026: [#53](https://github.com/jso8910/verified-backend/pull/53), `deb2adf`. [The test with every choice of registers](register-choices.md#every-choice-of-registers) asks the prover about short rules of a tiny ISA, and compares each answer with every choice that the compiler could make.
- 30 December 2026: [#54](https://github.com/jso8910/verified-backend/pull/54), `ec730c2`. LLVM's register scavenger can use a place on the stack twice if the rule for the access needs a register itself. Now only rules that need no other register apply there, or the compiler stops with an error. `mc` passed on toyshort, OpenRISC and ARM.
  - **Result:** 363,185 rules, and none is proved although it is wrong. Of the 86,653 right ones, it asked about 8,657: 8,023 are proved, 610 are refused, and 24 got no answer in time.
  - **Tests:** `cargo test` (521). One review, whose points are corrected. 8 deliberate mistakes and the five old ones of the prover are all found.
  - **Left:** the complete list runs once more with the prover of #49.
- 30 December 2026: [#64](https://github.com/jso8910/verified-backend/pull/64), `f9ce160`, contains #58 and #60. The runner requires an effort level, notices stuck agents, has a second limit in dollars, and only starts if the subscription is used. The harness stops at a contradiction between the solver and the evaluator, and has a report of its own for `too_many_values`.
  - **Tests:** the complete `cargo test` of the joined version (553). One prover test got no answer in 60 seconds on the busy computer, and passed alone. Two reviews, all points corrected.
  - **Not tested:** a real limit in dollars, and `/usage` with paid credits on. **Not built:** Q240.
- 30 December 2026: [#66](https://github.com/jso8910/verified-backend/pull/66), `b2bc263`: the joint version of phase A. It contains #38, #51, #52, #55, #57 and #62, the stored proofs, the clear errors and the corrections of the mixes. [The tests](#phase-a-steps-1-to-3).
- 30 December 2026: [#69](https://github.com/jso8910/verified-backend/pull/69), `fbd4860`, contains #59 and #63. [Whole numbers](prover.md#whole-numbers) know shifts, masks, bit ranges, choices and signs. [Attacks on the harness](decisions.md#attacks-on-the-harness): unproved rules, broken or very large input, and access to entries of others. Two reviews found no wrong proof and no way around the check. The complete `cargo test` passed, and all proofs were made again.
- 30 December 2026: [#73](https://github.com/jso8910/verified-backend/pull/73), `961a5fd`, contains #68, the first half of B1. Rules that need the same registers and flags share one description in LLVM, so a changed rule seldom needs a new build. The assembly of 2,304 comparisons is the same as before. The complete `cargo test` and `mc` passed on seven ISAs. On `toyshort`, one large program ran out of time on the busy server. The same test passed on the development computer. Our pass that places words near the code takes 57% of its time, and gets faster next.
- 30 December 2026: [#75](https://github.com/jso8910/verified-backend/pull/75), `a627021`, contains #65, #67 and #71. [Helper facts](prover.md#helper-facts-of-an-agent) in proofs are the first piece of B9, and `run` is the first part of B12. More tests cover places where deliberate mistakes stayed unnoticed. Reviews found no way to prove a wrong rule. All proofs were made again, and the complete `cargo test` passed. The generated compilers are the same, so `mc` did not run again.
- 30 December 2026: [#78](https://github.com/jso8910/verified-backend/pull/78), `dd6000f`, contains #72. The work list asks the solver each question only once, and is two to three times as fast on ARM. A review compared 71 changed sets of rules on four ISAs: the results are the same. All proofs were made again, and the complete `cargo test` passed (655 tests). The generated compilers are the same (552 files), so `mc` did not run again.
- 30 December 2026: [#79](https://github.com/jso8910/verified-backend/pull/79), `2337122`, contains #74. [tests/benchmark.txt](../tests/benchmark.txt) lists the 74 programs of Embench and TACLeBench in 42 groups, and the tests fail if a suite has other programs. It changes only tests and documents, so the generated compilers stay the same. The complete `cargo test` passed (659 tests on the server, and those of the runner here). The tests of Embench, TACLeBench and GCC passed on ARM and toyshort, those of the first two also on OpenRISC.
- 30 December 2026: [#80](https://github.com/jso8910/verified-backend/pull/80), `81320d3`: the script that chooses [the hidden half of the benchmark](testing.md#benchmark-programs). **It has not run for real yet.** A review found that the secret file could be read while it was written, and four deliberate mistakes that no test noticed. All are corrected. The complete `cargo test` passed (667 tests on the server, and those of the runner here), and the tests of Embench and TACLeBench passed on toymin. The generated compilers stay the same, because no code for them changed.
- 30 December 2026: [#88](https://github.com/jso8910/verified-backend/pull/88), `fede963`, contains #70, #77 and #81. `vb run search` runs the search without an LLM, and a run starts with its rules. The search also tries sequences of two instructions, and larger patterns with one instruction. After the practice run, a refusal names all known problems, and the agents have [new instructions](../prompts/selection/agent.md). All proofs were made again, and the complete `cargo test` passed (715 tests). The generated compilers are the same as before, so `mc` did not run.
- 30 December 2026: [#83](https://github.com/jso8910/verified-backend/pull/83), `8d7e0c9`. `vb breakdown` turns the log of a run into [tables for its evaluation](decisions.md#the-breakdown-of-a-run) (B8).
- 30 December 2026: [#93](https://github.com/jso8910/verified-backend/pull/93), `37bdfc4`, contains #82, #84, #86 and #89. Compiling and running programs is in a crate of its own, for the tool `compile`. The pass that places words near the code no longer crashes LLVM when a branch does not reach its target, and is faster. The work list uses stored proofs, and a rule has at most 50 instructions. The search on Lanai ends after 268 seconds. All proofs were made again, and the complete `cargo test` passed (733 tests on the server, and those of the runner here). `mc` passed on ARM, OpenRISC and toyshort with the same generated files.
- 30 December 2026: [#105](https://github.com/jso8910/verified-backend/pull/105), `eca8f2e`, contains #91, #94 and #95. A run searches before its agents start, `--entries` names the entries, and a run writes down its proofs. Tested: the crates of the harness and the tests of `cli` that use them, no `mc`.
- 30 December 2026: [#97](https://github.com/jso8910/verified-backend/pull/97), `bbb705a`. A run takes the rules for larger patterns too. Known loss: they hide 78 shorter rules for stores on RV32IM and toymixed, until rules are chosen by their cost. Tested as #105.
- 30 December 2026: [#110](https://github.com/jso8910/verified-backend/pull/110), `a821eda`, contains #76, #85, #87 and #92. Rules can be tried without building LLVM again, output about unseen ISAs goes only to marked files, and the work list is about twelve times as fast for a large rule set. Tested: the complete `cargo test` (one test had a mistake of its own, and passes since its correction), and `mc` for toyshort. For ARM and OpenRISC, `mc` passed on an earlier joined version with the same generated files. The other five ISAs follow.
- 30 December 2026: [#115](https://github.com/jso8910/verified-backend/pull/115), `f7bac65`, contains #96, #99, #103 and #106. An agent can split a proof into steps with cases and unknown values. Four compiler errors with right rules are corrected. One type has all numbers of a rule. The tool reads, tests and proves `combine` rules, but no compiler applies them yet. Tested: all proofs again (638 proved, 1 unknown, 0 wrong), the complete `cargo test` (812 tests on the server, and one here that needs this computer's version of Z3), and `mc` for toyshort, ARM and OpenRISC. The other five ISAs follow.
  - **Finished on 31 December 2026:** `mc` passed on the other five ISAs too, on the same code.
- 31 December 2026, 1:25: [#119](https://github.com/jso8910/verified-backend/pull/119), `3ed56e0`, contains #101, #107, #111 and #113. Agents can compile sample programs, a run ends for good if two answers of the prover contradict each other, and the proofs of one pattern in the search have one limit together. Tested on `e22bcd0`: the complete `cargo test` on the server (863 tests), the tests of the runner here, and all proofs again.
- 31 December 2026, 1:34: [#120](https://github.com/jso8910/verified-backend/pull/120), `7d7752a`, contains #90, #102, #104, #108, #109 and #114. Areas for the optimization harness, a place in the compiler where `combine` rules will be applied, and ten programs of real devices with all lengths. Tested on `c08ddd1`: the complete `cargo test` (893 tests), all proofs again (638 proved, 0 wrong, 1 unknown), and `mc` on `toyshort`, `arm7tdmi` and `rv32im`. The other five ISAs run on main.
  - **On main, 31 December 2026:** `mc` passed on `or1k`, `toymin`, `toyflags` and `toymixed`. On `lanai`, one test failed, and not because of our compiler: Google's own backend compiles `memmove` wrongly, which the new program `memory_functions` notices. The test lists it as a known mistake now. The coordinator first gave a wrong reason for it, which a test on the server showed. The right one led to [Q409](questions.md).
- 31 December 2026, 1:37: [#121](https://github.com/jso8910/verified-backend/pull/121), `04f2b31`, contains #100 and #117. Agents see the costs of instructions and rules, conditions on constants inside operands work in the compiler, and two sets of rules can be compared on a list of programs. Tested on `86f6b7d`: the tests of `emit`, `programs`, `harness`, `server` and `runner`, those of `cli` that it can affect, and `mc toyshort`. For the other seven ISAs, the generated compiler is the same as before.
- 31 December 2026, 3:03: [#123](https://github.com/jso8910/verified-backend/pull/123), `58fb28a`. The code of a run no longer belongs to the selection harness alone, so the optimization harness can use it. New agents can start during a round, and a reserve of the budget is kept for the final report. It also corrects two mistakes that the selection harness had: agents could wait forever after a rate limit without a time of reset, and `--continue` could go on after the budget had stopped a run.
- 31 December 2026, 3:43: [#124](https://github.com/jso8910/verified-backend/pull/124), `495136c`, contains #116 and #118. Most instructions run in a faster version in the simulator, which is tested and not proved. The compiler can apply proved `combine` rules after the legalizer, but `vb generate` and the selection harness still refuse them. Pins isa-spec #21. Tested on `6e1c245`: the complete `cargo test` (924 tests) and all proofs again (638 proved, 0 wrong, 1 unknown). `mc` on `toyshort`, `arm7tdmi` and `toymixed` ran for an earlier version with the same generated compilers.
- 31 December 2026, 4:10: [#125](https://github.com/jso8910/verified-backend/pull/125), `8ba9465`, C4 part 2. Each benchmark program has one recipe, which `mc` and measuring use. Programs can be measured by the names that the caller gives, and nothing uses this yet. Tests on this version: the crates `programs`, `harness` and `server`, and of `cli` its unit tests, `arguments`, `breakdown` and `search`. `mc` on toymin before the last join: 2618 programs before and after, with the same linked files. The review found nothing that had to change. `mc` on other ISAs did not run for this change.
- 31 December 2026, 5:58: [#127](https://github.com/jso8910/verified-backend/pull/127), `9eb49cc`. Tests and small corrections that are needed before runs whose results count. When a run continues, new answers of the prover are compared with each other too. An unknown name in `--entries` is refused before the search. A folder that is reached through a link after a folder that does not exist yet is protected too. Tests: all of `runner`, `server` and `harness`, and those of `cli` that use them. One test still fails if seven other programs run on each processor.
- 31 December 2026, 6:12: [#128](https://github.com/jso8910/verified-backend/pull/128), `36ea989`. One more test in `crates/rules/tests/rules.rs`, found by a reviewer's deliberate mistake: a value in the return address counts as the result only after the instruction that writes it. The test file passed.
- 31 December 2026, 7:00: [#126](https://github.com/jso8910/verified-backend/pull/126), `f3026c0`. The search ends on ARM in one process, in 47 minutes and with 0.8 GB on the server. Tests: the complete `cargo test` on `02b3329` (935 passed, and one failed because of a race in the test itself, which is corrected), then those of `harness`, `server`, `search`, `rules` and `runner`, and three files of `cli`, on `bb20ee9`. The generated files are the same as before for all eight ISAs. Five missing tests follow. [Q458](questions.md) is about the run on ARM.
- 31 December 2026, 7:07: [#130](https://github.com/jso8910/verified-backend/pull/130), `ebde90e`. Only a test: its six commands run side by side, which takes 58 to 68 s instead of 102 s, with the same checks. The test passed on `96e4a54`.
- 31 December 2026, 7:46: the machine-code tests (`mc`) of main at `bd1ab37`, with the code of [#130](https://github.com/jso8910/verified-backend/pull/130), passed on RV32IM, ARM, OpenRISC, Lanai, `toyflags`, `toymixed` and `toyshort`, 50 tests each. `toymin` had passed for [#125](https://github.com/jso8910/verified-backend/pull/125) already.
- 31 December 2026, 9:20: [#132](https://github.com/jso8910/verified-backend/pull/132), `d461210`, contains #129 and #131. An agent can give the prover steps for a rule: facts, cases, `unknown`, and values in between (`then`). They are stored with the proof, and `vb prove` repeats them. It also never saves over a file that somebody replaced (Q382). Strict reviews found no wrong proof. Tests on `ed1acd7`: all proofs again (638 proved, 0 wrong, 1 unknown), and the complete `cargo test` (1,012 passed). The generated compiler does not change, so `mc` did not run again.
- 31 December 2026, 9:57: [#133](https://github.com/jso8910/verified-backend/pull/133), `40f06fe`. The command that writes the names of the visible half to `tests/visible-half.txt` (Q402). It opens the secret file once, and has never run on it. All tests of `cli` passed on the server (136). A strict review found nothing to correct.
- 31 December 2026, 12:09: [#138](https://github.com/jso8910/verified-backend/pull/138), `03a59b1`, contains #122, #134 and #135. The optimization harness accepts or refuses changes by their measurements, and has an orchestrator and prompts, but no command yet. An agent that replaces another one gets the rules that were only checked. The prover shows that the assumptions of a proof are possible, and `vb prove` forgets old proofs before it stops. All rules were proved again: 638 proved, none wrong, 1 without an answer. The complete `cargo test` passed on the server (1,163 tests), and the runner's 155 tests on the development computer. No real LLM has used the optimization harness.
- 31 December 2026, 12:39: [#140](https://github.com/jso8910/verified-backend/pull/140), `c8472b4`, contains #136 and #137. `vb run optimization` starts and continues a whole optimization. Rules that touch another area, refusals, appeals and comments follow Q424 to Q426, Q433, Q434, Q449, Q509, Q510 and Q516. Programs run with the machine number of their compiler. Tests on the exact code: `a_real_practice` with the real LLVM, and those of `harness`, `server`, `runner`, `cli` and the protected test. Three deliberate mistakes in the answers were not noticed. The code is right, and the tests follow.
- 31 December 2026, 13:06: [#141](https://github.com/jso8910/verified-backend/pull/141), `83b3b7b`. `submit_change` of the optimization harness takes the steps of proofs, as `submit_rule` does. Only the agent that has the submission sees them. No prompt offers them yet. GitHub had merged the same change as [#139](https://github.com/jso8910/verified-backend/pull/139) into an old branch, so it was merged again into main.
- 31 December 2026, 14:35: [#142](https://github.com/jso8910/verified-backend/pull/142), `fa3980c`. New rules of one idea with the same outermost operation and note are one question (Q523, Q529), and an answer holds for one area (Q531). Answers are shorter (Q524, Q528), and texts changed (Q415, except number 6). One strict review, whose two findings are corrected. All rules were proved again: 638 proved, none wrong, 1 without an answer. The complete `cargo test` passed at `9b9ec01`, except one outdated test. It is corrected at `154208f`, where all 118 tests of its target passed. Five deliberate mistakes were noticed.
- 31 December 2026, 15:15: [#144](https://github.com/jso8910/verified-backend/pull/144), `aba61a9`, choosing by the cost of whole expressions (C1), with the search of [#112](https://github.com/jso8910/verified-backend/pull/112). The compiler takes the rules with the fewest cycles for a whole expression, and the tool predicts this with the same search. Three strict reviews found mistakes, and all are corrected. `scripts/compare-costs.sh`: 13,303 expressions with 463 sets of rules, no difference between the two searches. All rules were proved again: 638 proved, none wrong, 1 without an answer. The complete `cargo test` passed at `f01a189` (1,290 tests, one of them only when it ran alone, because of its time limit), and `mc` on ARM, OpenRISC and toyshort (52 each). Compared with the old choice, `tests/c` needs 0.65% fewer cycles on ARM and 0.23% more on toymixed, and at most 0.05% more or less on the others.
- 31 December 2026, 17:58: [#147](https://github.com/jso8910/verified-backend/pull/147), `15db4bd`, `combine` rules with their costs, for the compiler and for agents (closes #143 and #146). The compiler applies a proved `combine` rule only where the function gets cheaper, and the harness accepts one only if it can be worthwhile. Several strict reviews found mistakes, and all are corrected. All rules were proved again: 638 proved, none wrong, 1 without an answer. `scripts/compare-costs.sh`: 13,306 expressions, no difference. The complete `cargo test` passed at `da74cea`, except one proof that reached its time limit on the busy server and passed alone. `mc` passed on five ISAs at `1d4805e`, whose generated files are the same, and once more on `rv32im`. On ARM, OpenRISC and toyshort, it had passed only on a slightly older version, where toyshort's compiler had another test rule. There it passed again on the merged version (18:16). Only documents changed after `da74cea`.
- 31 December 2026, 18:35: [#148](https://github.com/jso8910/verified-backend/pull/148), `fbf085f` (closes #145). `vb compare-compilers` compares our compiled code with that of Clang and GCC, and the tool knows that one value in two places is in one register. All rules were proved again: 638 proved, none wrong, 1 without an answer. `scripts/compare-costs.sh`: 13,308 expressions, no difference. The complete `cargo test` passed on the server (1,372 tests, one unstable test only when it ran alone), and `mc` on RV32IM. The generated files are the same as before. A strict review asked the real compiler 3,392 more questions, without constants: 5 answers differ, all from an older gap where the tool finds no way or a dearer one. Its correction and two tests follow.
- 31 December 2026, 19:47: [#149](https://github.com/jso8910/verified-backend/pull/149), `3de5bff`. `list_rules` shows at most 30,000 characters and says how to see the rest, so that the list no longer fills a conversation. One short review, which recommended the number and a clearer text. The tests of `harness`, `server` and `cli` passed on the server.
- 31 December 2026, 21:35: [#150](https://github.com/jso8910/verified-backend/pull/150), `165cb1e`. All output of a stopped agent counts for the budget, and `list_rules` shows a long list in parts (Q561). One strict review of the budget and a short one of the list. Their findings are corrected: a log line without a limit, and a note that could lead an agent through the whole list. The tests of `harness`, `server`, `runner` and `cli` passed, and a start with a fake client on ARM.
- 1 January 2027, 0:17: [#155](https://github.com/jso8910/verified-backend/pull/155), `e0f7bbf` (closes #151). The compilers answer LLVM's questions about the processor for all ISAs, and LLVM's passes GlobalMerge, TypePromotion and LoopTermFold run. The checks that an optimization repeats take less time, and its tests too. Three strict reviews. Findings: a crash with very large vectors, corrected, and missing tests, added. All rules were proved again: 638 proved, none wrong, 1 without an answer. The complete `cargo test` passed on the server (1,399 tests), and `mc` on all eight ISAs. On OpenRISC, one test failed at first, because two tests wrote a file of the same name at the same time. They have different names now.
- 1 January 2027, 1:31: [#156](https://github.com/jso8910/verified-backend/pull/156), `ea63b4e` (closes #152, #153 and #154). A run keeps the solver's answers about the work list. Agents read shorter answers, and every area gets the normal limit. Lanai's flags can be unknown, and the evaluation of a run compares the origins of its rules with the log. With `-fdata-sections`, no globals are merged. It uses isa-spec #22.
  - **Reviews:** strict for the solver's answers, the unknown flags and the origins. Findings: no wrong answer, and missing tests. Three were added. Two more, about how the unknown flags fit together with #155, come with the next change.
  - **Tests** on `cd05a4c`, and only documents changed after that: 638 rules proved, 0 wrong, 1 unknown (`clmul` on OpenRISC, as before). The complete `cargo test` with 1,436 tests, and `mc` on all eight ISAs.
  - **Time on ARM without an LLM:** four submissions at the same time were answered after 7 to 35 s, and completely proved and measured after 32 to 77 s. One of them waited for a reason instead, because a rule costs more, as in the first run. The program needed at most 1.9 GB of memory.
- 1 January 2027, 2:31: [#157](https://github.com/jso8910/verified-backend/pull/157), `db684ea`. The start of an optimization can search again for a rule that today's prover refuses. Lanai needs this for one rule
- 1 January 2027, 11:34: [#167](https://github.com/jso8910/verified-backend/pull/167), `4b2af8a`. Four changes together: marks that say which rule wrote an instruction (#160), contradictions of the prover in a selection run (#159), more tests of the prover (#158), and numbers from -31 to 31 in the search (#161). Each had a review. 638 rules were proved again, none is wrong, and 1 has no answer. The complete tests passed (1,477, and 166 of the runner), and `mc` on all eight ISAs, for ARM, RV32IM and OpenRISC on `958124e`, an earlier version with the same generated files.
- 1 January 2027, 11:59: [#168](https://github.com/jso8910/verified-backend/pull/168), `3f57424`. A check of a submission in the optimization harness ends after 10 minutes (#162, Q579), and in the selection harness the warning that a rule is never used is checked first (#164, Q348, Q384, Q590). Each had a review, and so had the joined version. All tests of `harness`, `server`, `runner` and `cli` passed. Afterwards, only corrections in `harness` and `runner` came, and the tests of these parts passed again. On the busy server, one proof in `--test scripted` first ran out of time and passed alone.
- 1 January 2027, 12:35: [#165](https://github.com/jso8910/verified-backend/pull/165), `2731e1f`. The tests of optimizations take about 18% less time. Only tests and a document changed. A short review tried five deliberate mistakes, and the tests noticed all. The tests of `harness` passed on the server, except one known proof that ran out of time there and passed alone. The runner's agent tests first failed here in 15 cases while several other jobs overloaded this computer, all about times and stops. They passed on the same code afterwards, all 166.
- 1 January 2027, 14:56: [#175](https://github.com/jso8910/verified-backend/pull/175), `6b259f6` (closes #163, #166, #169, #170 and #171). The version for [the nine runs](#the-nine-runs-that-compare-three-models). Flags are read per operator (Q559 c, Q589), the work list asks the solver fewer questions (Q580), rules that overwrite fewer operands come first (Q591), an optimization writes its final rules (`vb final-rules`, Q594, Q596), one warning covers many rules (Q592, Q598), and `compile` shows cycles (Q581). Each had its own review, strict for the first four.
  - **Tests** on `d8cc471`, and only documents changed after that: 642 rules proved, 0 wrong, 1 unknown (`clmul` on OpenRISC, as before). The complete `cargo test` with 1,544 tests, and the protected test. The comparison of costs (13,322 expressions, no difference) and `mc` on all eight ISAs passed on `784413b`, which generates the same files for every ISA.
  - **Two tests of `harness` needed other examples,** because #166 answers their questions without the solver. The branch of #166 had not run the tests of `harness`. Since then, a change of `crates/rules` also runs them.
- 1 January 2027, 16:50: [#178](https://github.com/jso8910/verified-backend/pull/178), `14cafeb` (closes #172, #173 and #174). The prover gives each flag that the next instruction does not need an unknown value (Q597, Q612), contradictions between a run and its optimizations are noticed in both directions (Q604 to Q606, Q613, Q614), and the work list compares all conditions of a case for its example (Q595 c), which found no mistake. New tests notice seven mistakes in the rule check that no test had noticed. Each of the first three had a strict review.
  - **Tests** on `f6f60b6`, and afterwards only tests, one entry in the list of known failures, and documents changed: 642 rules proved, 0 wrong, 1 unknown (`clmul` on OpenRISC, as before), the complete `cargo test`, and the protected test. All ISAs get the same generated files as before, so `mc` did not run again. On the new tests: `rules` and the test `text` of `cli`.
  - **One test of the runner failed once,** `children_of_an_agent_end_with_it`, in the minute in which Sonnet 1 started. It passed five times afterwards. The test has a race, which will be corrected, and this version does not change the runner.
- 1 January 2027, 18:58: [#176](https://github.com/jso8910/verified-backend/pull/176), `352a4c7`. LLVM may calculate constants and addresses in the stack frame again, and moves constants to their uses (Q610, Q611, Q621). With rules from stage 4 (on Lanai the hand-written ones), this gives 1.8% fewer cycles at `-O2` on RV32IM, 3.7% on ARM, 0.9% on OpenRISC and 1.4% on Lanai, and 1.5% to 4.9% smaller code at `-Os`. Only tested, not proved: this is LLVM's work. On main, the tests of whole programs then passed on the other five ISAs too (19:34, 69 tests each).
- 1 January 2027, 20:38: [#182](https://github.com/jso8910/verified-backend/pull/182), `8e2b333`: [#177](https://github.com/jso8910/verified-backend/pull/177), [#180](https://github.com/jso8910/verified-backend/pull/180) and [#181](https://github.com/jso8910/verified-backend/pull/181) together. Shares of the cycles (switched off), contradicted rules in later runs, a limit for the search for circles, flags that a function must restore, and `vb hidden-half`. The complete tests passed, except two tests that ran out of time on the busy server: one passed alone, and one was corrected without a higher limit and then passed. The generated files are the same as before for all eight ISAs, so `mc` ran only on RV32IM. Not tested: `vb hidden-half` with real programs of a hidden group. No other agent has reviewed the small correction of the test yet.
  - **A test rule and a rule of LLVM undid each other** in `random_mixes` on toyshort, up to the limit of steps. No program was wrong. Main can do the same with a small program. Only the test rule `distribute` changed, and its form with two registers is no longer tested.
  - **Tests:** the complete `cargo test`, and `mc` on OpenRISC, ARM and toyshort, all on `7c241d6`. Then the tests that the two later corrections affect, on all eight ISAs for the last one, and the protected test on `d493abf`. `mc` on the other five ISAs runs after the merge.
- 2 January 2027, 0:15: [#179](https://github.com/jso8910/verified-backend/pull/179), `eed9f78`. `vb better-rules` takes better rules of a new search into a finished run. A rule is now compared in two ways before it replaces another one or is removed (Q649, Q650): with the rules that can replace it everywhere, and with all rules, like the real compiler. Two reviews, the second one strict. The tests of `harness`, `runner` and `cli` passed on the server, and the protected test and all tests of the runner here. The generated compiler is the same, so `mc` did not run again. **Not used on a real run yet:** a new rule that fits more constants can still beat a cheaper last resort, which the next change of the compiler corrects.
- 2 January 2027, 0:36: [#185](https://github.com/jso8910/verified-backend/pull/185), `55d8194`, with #183. [The tool removes rules of bad optional operations](harnesses.md#removing-rules-of-the-start) before the agents start (Q644), and the shares of the rules are measured with a real compiler. Two reviews for the removal and one for the shares. All tests of `harness`, `runner` and `cli` passed, and the protected test. Removing rules with a real compiler is tried next, without an LLM.
- 2 January 2027, 2:08: [#186](https://github.com/jso8910/verified-backend/pull/186), `d7c3898`, with [#184](https://github.com/jso8910/verified-backend/pull/184). The tool refuses the first `end_run` if much of the budget is left (Q647, Q668), a slower submission shows the rules whose share changed most (Q646), the shares are an option of a run (`--with-shares`, Q665), and a library function that fails because of the computer is tried once more (Q664). Four reviews. The tests of `harness`, `server`, `runner` and `cli` passed, the protected test too, and a practice with the real compiler on toymin, with and without the option. One proof ran out of time on the busy server and then passed alone.
- 2 January 2027, 3:30: [#187](https://github.com/jso8910/verified-backend/pull/187), `8569061`. All five kinds of last resort compete with the rules by cost, in the compiler and in the tool (Q337 b, Q651 to Q653), with at most 1,000 `select` branches inside each other (Q669) and the new sentence about comparisons (Q663). Answers found inside a circle of rewrites are kept too, because one set of proved rules needed about 300 times as many steps without this. Also corrected: `llc` could stop with an assertion if a `rewrite` turns a copy into a `select`. Two strict reviews. Passed before the merge: the tests of `rules`, `emit`, `harness` and `server`, `mc` on RV32IM, ARM, OpenRISC and `toyshort`, and the comparison of the costs of tool and compiler (23,039 expressions, 0 differ). Two tests with time limits failed on the busy server and passed alone.

## 6. Problems

- 29 December 2026, known bug: `pr58365.c` of GCC's torture tests, at `-O2` for RV32IM, fails an assertion in LLVM (`Res.getLLTTy(*getMRI()).isScalar() == ...`). It should compile, or be refused with an error that names the problem. Found with an older build while looking for [more test programs](decisions.md#test-programs). Not analyzed yet.
- 29 December 2026: the tests `fixups`, `objects` and `other_assembler` wrote the same temporary files at the same time, and failed at random. Unit 1 found and fixed it. Work without that fix can still hit it.
- 29 December 2026: the review of unit 1 found two older mistakes that matter for the prover. The list of possible registers left out a choice that LLVM makes, so a proof could have missed a case. And a pseudo-instruction could lack `@earlyclobber`, so that the compiler stopped with an error. Both are being fixed in unit 1. No wrong code was found.
- 29 December 2026: unit 3 found that Clang puts a branch for 0 around `ctlz` and `cttz`, also if the instruction of the ISA handles 0. LLVM assumes that these operations are expensive. A hook of the target could tell it otherwise. Nobody works on this yet.
- 29 December 2026: the cause of the crash with `pr58365.c`. LLVM's optimizer copies a structure with a `volatile` member as one vector, such as `<5 x i32>`, also in plain C. `splitStore` in `LegalizerInfo.cpp` treats it as a scalar, and an assertion fails. Tried from `-O1` up for RV32IM, ARM and Lanai. A vector of 4 words gives the error "unable to legalize instruction", which does not name the problem either. `-O0` works. The fix waits for unit 3, which changes the same file.
- 29 December 2026: the review of unit 2 found no wrong answer of the solver function, in 4,473 random claims about real instructions. But callers could get a false proof in two easy ways: two sequences used the same names for different values, and a question with a wrong width was answered with the state before the sequence. Both are being fixed. The tests had missed 9 of the reviewer's 26 deliberate mistakes that matter, so tests are added too.
- 29 December 2026, known gaps after unit 1: no test catches it if `keepsDistinct` is removed from `fillSlot` or from `oppositeBranch` in the C++ templates. Its author found no program that needs them. And `registers.rs` leaves out that equal values can share a register, which unit 4 must handle in the prover.
- 29 December 2026: the review of unit 3 found older problems that this unit did not cause:
  - [A combining rule of LLVM](decisions.md#a-wrong-combining-rule-in-llvm) gives wrong results for saturating shifts.
  - `-g` with a 64-bit variable stops the compiler at `-O1` and `-O2`: "unable to map instruction: DBG_VALUE". For example, `long long f(int a){ long long x=a; x*=3; return x; }`. `-g` should only give a warning. To fix together with the `volatile` structures.
  - Counting zeros or ones and reversing bytes or bits of a 48-bit number cannot be legalized.
- 29 December 2026: the second review of unit 1 found an older bug that gives silently wrong code. After registers are allocated, `Rules.cpp` applied a rule to the stack pointer without checking that the result may share a register with an operand. A correct rule for adding a large constant then destroyed the stack pointer. No rule file has such a rule, but a run could find one, and the prover would accept it. Being fixed in unit 1, with that rule as a test.
- 29 December 2026: the specifications define some results that a manual calls undefined or meaningless, such as the carry flag after ARM's `muls`, or `l.div` by 0 on OpenRISC. A rule that relies on them would be proved, but wrong on real hardware. No hand-written rule is known to do so. Unit 8 fixes this, with [provisional choices](decisions.md#what-the-manuals-leave-open).
- 29 December 2026: with unit 1, deriving ARM's target model takes about 30% longer, 13.3 s instead of 9.9 s of CPU time. The reviewer found the reason: `samples` in `crates/model/src/form.rs` checks every sample with `is_encoding`, but only forms with registers that must differ need it.
- 29 December 2026: small points left from the last review of unit 1. Correct the sentence about copies of the stack pointer at `can_be_given` in `crates/rules/src/registers.rs`. Say at `becomes` in `InstructionSelector.cpp` that its limit to `GPR` keeps the stack pointer out of pseudo-instructions, which is needed for correct code. Test that two results of one instruction, the frame pointer, the return address, and the table rows of pseudo-instructions and tied operands are handled: seven deliberate mistakes there were not noticed. Perhaps keep the reviewer's brute-force test.
- 29 December 2026: 28 of 116 runs of C programs on Lanai execute a shift that the manual does not define. See [Q47](decisions.md#what-the-manuals-leave-open).
- 29 December 2026: the work list found programs that do not compile for `toyshort`, because LLVM copies the stack pointer to `lr`. See [Q52](decisions.md#applying-rules-).
- 29 December 2026: with one build shared by several branches, compare the generated targets with `diff -r` first. If they are identical, the build of the other branch can be used for `mc`, with `VB_BIN`.
- 29 December 2026: **the first version of the prover accepted a wrong rule**, found by its review before it was merged. A load into a register that is always 0 was not noticed, because `isa-spec` says that it reads nothing. The random tester missed it too. See [Q53](decisions.md#details-of-proofs).
- 29 December 2026: **two proved rules could give a wrong program together**, found by the same review and confirmed on ARM. A copy that `Rules.cpp` inserts between two instructions of a rule could destroy the flags. So the prover relied on something that nothing guaranteed. See [Q54](decisions.md#details-of-proofs).
- 29 December 2026: if a rule for copies is missing, the generated compiler calls itself without end instead of giving an error. `vb generate` refuses such rules, so this should not happen. The review of unit 5 checks it.
- 29 December 2026: first run of GCC's tests, 1,626 programs at four levels on RV32IM and OpenRISC. No wrong result points to our compiler. New: `__builtin_mul_overflow` with 64 bits and some stores of more than 64 bits stop the compiler with "unable to legalize instruction". Our start-up code passes no `argc`. All three are being fixed.
- 29 December 2026: a third false proof, found by the author of the prover and fixed before the merge (`2bde06c`). If a symbol and a label had the same name, they counted as one address. One name for both is refused now.
- 29 December 2026: on OpenRISC, a far jump borrowed the frame pointer and restored it from a wrong place, in functions with an object of variable size. Fixed on the branch `prover` (`377055b`). It was found by reading the generated code, not by a program with a wrong result.
- 29 December 2026: the review of the last gaps in the specifications found that `isa-spec` #16 made the assembler refuse `l.nop 0x0`. Not merged yet, and being fixed. The programs of the review are in `target/agent-tasks/review-8b`.
- 29 December 2026, second run of GCC's tests, with fixes that are not committed yet: 5,625 of 5,749 runs pass on RV32IM and 5,742 of 5,873 on OpenRISC, in the simulator and in QEMU, without the programs on the list. The rest are known crashes, one option that the test forgot, and none is a wrong result of the compiler. TACLeBench on RV32IM: 220 of 220 in QEMU, 219 in the simulator because of its step limit. The other six ISAs have not run.
- 29 December 2026: `susan` from TACLeBench gave another result on OpenRISC than on this computer. The reason is unknown, and it is not run again before Q61 is answered.
- 29 December 2026: 110 small C files on RV32IM and OpenRISC show that many rare C features end in a fatal error of LLVM with a stack dump instead of a clear message. None gives wrong code. What is decided is being fixed, and [Q66](decisions.md#c-features-that-are-refused) asks about the rest.
- 29 December 2026: `cargo test` failed on the prover's branch at `1cdd243`, because one list of expected results did not have a new rule. Corrected in `7295846`. The author had run only some of the tests after adding the rule.
- 29 December 2026: 120 small files with mathematics functions, on RV32IM and OpenRISC. Without special options, only `modf` and `modff` stop the compiler. It was only checked that the files compile. They are in `target/agent-tasks/unit-9b`, with the results.
- 29 December 2026, 10:02: **the computer ran out of memory.** One clang process used more than 16 GB, and Linux ended it together with the coordinator and all subagents. All commits were pushed afterwards, and files that were not committed are on `backup-2026-12-29-known-crashes` and `backup-2026-12-29-more-programs`. The cause is our backend: GCC's test `pr23135` passes structures of 128 KB by value, and on ARM the time grows much faster than their size. 32 KB take 12 seconds at `-O1`, and LLVM's own ARM compiler needs no measurable time for 128 KB.
- 29 December 2026: the second review of the prover found that the check "a rule writes the stack pointer only once" misses rules where the compiler chooses the stack pointer for `$dst`. ARM's hand-written rule `add_late` has the same gap. It matters only with interrupts. With a rule made for it, the compiler really moved the stack pointer 1024 bytes too high for a moment. Of the hand-written rules, 24 could do this by the rules of the prover, if the copies count that the compiler inserts itself: on ARM `add_late`, `select_product` and ten for `select`, and twelve for `select` on toymixed. OpenRISC and RV32IM are not fully checked yet. The compiler never uses these rules that way today, because it only puts results of additions and copies in the stack pointer. See [Q68](decisions.md#the-stack-pointer-inside-a-rule).
- 29 December 2026: why `susan` differed on OpenRISC is found, and it is not our compiler. Line 283 depends on a macro for the byte order that nothing defines, and lines 290 and 464 convert numbers that do not fit their type. With limited values, OpenRISC and LLVM's own big-endian MIPS compiler agree. `susan` and `epic` are removed on the branch `more-programs`, so the benchmark has 74 programs in 42 groups there.
- 29 December 2026: `-g` stops the compiler with an assertion in `freeRegisters` on RV32IM and `toymin` at `-O1`, for `void g(void); void f(int x) { if (x) g(); }`. A commit on `known-crashes` probably fixes it, which is not tested yet.
- 29 December 2026: the test of automatically changed rules did not notice every contradiction. If the prover said "can never apply" and random inputs found an example, it only counted that. It is a failure now, on the coming branch `random-first`. 1,571 changed rules of toymin, toyshort and toyflags show no contradiction. Random inputs find an example for 1,311 of them in 0.2 seconds together, where the solver needs about 80.
- 29 December 2026: GCC's tests ran completely on ARM, on the branch `more-programs`, with no wrong result. 5743 of 5786 pass in QEMU and 5740 in the simulator, without the programs on the lists. What fails: prefetching and four other programs that wait for `known-crashes`, three programs with [large structures passed by value](decisions.md#large-structures-passed-by-value), and three at `-O0` that need more than 500 million instructions in the simulator, because this ARM divides with a library function. The last three need a decision on the limit, once they are measured on all ISAs.

- 29 December 2026: the second review of the prover, at `1cdd243`, found no false proof except the [known one about the stack pointer](decisions.md#the-stack-pointer-inside-a-rule), with about 330 rules by hand. The random comparison for all eight ISAs and its deliberate mistakes still run. It found again that `clang -g` crashes for a function with a large frame, without wrong code.

- 29 December 2026: a trial compared ARM's instructions with QEMU, 17,191 random cases, and found no mistake in the specification. It compared 613 of the 614 forms that never write the PC. For the 301 others, it saw only cases without a jump. [A permanent comparison](decisions.md#independent-checks-of-the-isa-specifications) is decided. The program is in `target/agent-tasks/arm-qemu` of the main checkout, and is no permanent test.
- 29 December 2026: cargo-mutants finds 1,072 mistakes in the critical files here. The sample was stopped early, because others needed its place. The tests without a mistake take 371 seconds in the background share, and the one mistake that was tried needed 229 seconds. At this speed, all would take about 34 hours with two at once, and not 10.
- 29 December 2026, for the fact about division: Z3 proved it for unsigned numbers of 16 bits in 153 seconds, and did not finish for signed ones in 30 minutes. 32 bits still run.

- 29 December 2026: GCC's tests on Lanai found a mistake in our simulator, and none in the compiler. It started programs with a stack pointer that is a multiple of 8. On Lanai, a call pushes the return address, so functions expect 4 below that, and everything on the stack was shifted by 4. Only `alloca-1` at `-O0` noticed. It is corrected on the branch `more-programs`. 5739 programs pass on Lanai. The rest waits for `known-crashes` or needs more than 500 million instructions.

- 29 December 2026: a test of the compiler did less than it seemed. It prefers three rules that change flags, but in its random functions at `-O2` only one of them was in the final code. Now a test on the branch `random-first` fails if one of them is not used.
- 29 December 2026: the full run of the changed rules will take about half an hour in the background share, estimated from about 200 rules for each of four ISAs. toymixed is not measured. Samples showed no contradiction. It starts on the final code, after the tester is [corrected](decisions.md#random-inputs-and-the-prover).
- 29 December 2026: on ARM, our pass that places words near the code needed 5.5 of 12.6 seconds for `long_branch`, which has one huge function. In three other programs it needed 1 to 6% of the time. Its time probably grows with the square of the size of a function. Not urgent.

- 29 December 2026: TACLeBench on Lanai has no wrong result. 198 of 208 pass in the simulator. The other 10 need more than 500 million instructions: `ammunition` and `pm` at all levels, `mpeg2` and `test3` at `-O0`.

- 29 December 2026: Q56 said that none of our ABIs says anything about vectors. That was wrong: those of RISC-V, ARM and OpenRISC do. Nobody had checked it before the question. Q77 asks again.

- 29 December 2026: the change for Q56 on `known-crashes` had a bug of its own. Clang stores a vector of 3 elements as 4, but the object had room for only 3, so the store overwrote the next 4 bytes. Its author found it before the review. Main never had it. GCC's extension does not allow such vectors, only Clang's own.

- 29 December 2026, review of the prover with the random tester (ff3a23e and 1cdd243): no false proof on random rules for all eight ISAs, and no contradiction for 1,796 proved rules with 4,000 inputs each. Two mistakes of the tester were already known (Q70). A long run continues correctly after it is killed. Not noticed by any test: `CanBorrow` in `Branches.cpp` always true, and `check_stack_pointer` without implicit writes of the stack pointer. The author looks at both. Mistakes put into the Rust code are still being tried.

- 29 December 2026: the reasons in all questions since 28 December were checked, after Q56. Wrong: "no emulator for Lanai exists" (Q79 asks again), and the reason about `_BitInt` was incomplete (Q80). Wrong without an effect on a decision: "no ISA that we know forbids the same register in two inputs" (Q30), although ARM's `swp` does, which no rule may use anyway. "A real ISA like toyshort is Thumb-1" (Q52), although Thumb-1 can copy the stack pointer to `lr`. The table of costs said that a leading sign shortens all of ARM's multiplications, which is wrong for `umull` and `umlal`, and is corrected. Not read again: the restrictions from the manuals of ARM and Lanai, which name their pages and were reviewed, and the manual of the OR1200.

- 29 December 2026: the costs of the OR1200 were checked against its manual again, as the designer asked. All are right. The newer manual also gives 32 cycles for a division, which came from another core before.

- 29 December 2026: Q79 said that TrueBit's interpreter is wrong because shifts to the right never set the carry flag. That is right, and the coordinator had not looked into the manual: "Right shifts clear C" (section RR). Its real mistakes, from reading: `sel`, `subb`, flags of `and`, `or` and `xor`, `scc` with a false condition, and the addresses of two instructions.
- 29 December 2026: auto mode refused to compile and run TrueBit's interpreter. It waits for the designer's permission, and nobody tries another way.
- 29 December 2026: two likely bugs in Google's Lanai backend in LLVM, found by its programs. A store to a stack frame over 32 KB overwrites its own value (`LanaiRegisterInfo::eliminateFrameIndex`), and variable arguments that are small structures are read wrongly. A search in LLVM's issues found neither. They do not affect our compilers.

- 29 December 2026: the reviewer of the prover found that LLVM's `undef` can have a different value at each use, so a proved rule that uses an input twice can give a wrong program. `freeze` is wrong for the same reason, also on main. Confirmed by the coordinator, see Q82.
- 29 December 2026: a rule with each of the other 100 ARM forms that copy the SPSR was tried too. All are refused.

- 29 December 2026: the last review of the prover (`random-first`, 15175fb) found no false proof, with 119 more rules at edges of their conditions. The random tester missed three wrong rules that the solver found. That is its known weakness with rare inputs. #30 waits for Q82 and for the complete tests after #32.

- 29 December 2026: TrueBit's interpreter was compiled and run in the sandbox. Then the safety check of Claude Code blocked the next step, which leaves two kinds of cases out of the comparison and runs it again. There is no result yet. The designer has the exact command and decides.

- 29 December 2026: TrueBit's interpreter ran 30,990 cases for 178 of Lanai's 243 forms, without a mistake in our specification. 2,267 results differ, all explained: five mistakes of the interpreter, `subb` ([Q85](decisions.md#independent-checks-of-the-isa-specifications)), and the load that Q83 forbids. It refuses 43 forms. 65 forms, almost all jumps, had no case because of a mistake in our draft of the test. A second run needs the designer's permission. Nothing is recorded yet.
- 29 December 2026: with undefined shifts allowed only there (Q81), 115 of 120 programs in `tests/c` and all 36 runs of Embench from Google's Lanai backend are right. The other five are the two known bugs of that backend. These programs run 89 of the 243 forms. 59 forms are covered by neither source.

- 29 December 2026: Claude Code's safety check blocked the second run of TrueBit's interpreter before it started. It is given up for good, as decided. The draft and the downloaded copy are removed. The first run compared 135 of Lanai's 243 forms, and showed no mistake of ours. Of all forms, the programs from Google's backend never run 154. 81 are covered by neither. The ten forms of `subb` come on top, because the interpreter calculates them differently.
- 29 December 2026: GCC's tests and TACLeBench ran completely on seven ISAs, without a wrong result of our compiler. They found six kinds of errors while compiling, one mistake in our simulator and three in our test scripts. Seven to twelve programs need more steps than allowed on Lanai and the toy ISAs, above all `ammunition` and `pm`.

- 29 December 2026: the review of isa-spec #18 found that two of ARM's forms, `LDR_RRX_PC_COND` and `LDR_RRX_PRE_PC_COND`, were never executed in the comparison with QEMU, because their condition was false in every recorded run. So 887 forms were compared, and not 889. The test must notice this from now on.

- 29 December 2026: GCC's tests and TACLeBench have run completely once on all eight ISAs, before the merge of #32. No program got a wrong result because of our compiler. In the simulator, for all levels together:

  | ISA | GCC's tests that pass | Waits for #33 | Over 500 million instructions | Other | TACLeBench that passes | Over the limit |
  |---|---|---|---|---|---|---|
  | ARM | 5740 of 5786 | 37 | 3 | 6 | 219 of 220 | 1 |
  | Lanai | 5739 of 5786 | 37 | 9 | 1 | 198 of 208 | 10 |
  | toymin | 5740 of 5786 | 37 | 9 | 0 | 210 of 220 | 10 |
  | toyflags | 5737 of 5786 | 37 | 12 | 0 | 198 of 208 | 10 |
  | toyshort | 5737 of 5786 | 37 | 9 | 3 | 210 of 220 | 10 |
  | toymixed | 5744 of 5786 | 33 | 9 | 0 | 211 of 220 | 9 |
  | RV32IM, with older lists | 5625 of 5749 | 33 | 0 | 91 | 219 of 220 | 1 |
  | OpenRISC, with older lists | 5742 of 5873 | 37 | 0 | 94 | 207 of 208 | 1 |

  "Other" is a known gap or solved since then: large structures on ARM, the stack in our simulator on Lanai, a copy of the stack pointer on toyshort that the work list solves, and mostly vectors on RV32IM and OpenRISC. Only `alloca-1` on Lanai has passed again since.

- 29 December 2026: the full run of all changed rules, on the final commit of the prover (`04814ea`), with 5 seconds for each. No wrong rule counts as proved, and the solver and the random tester never disagreed. OpenRISC is still running, and `cargo test` covers toymin, toyflags and toyshort. An LLM agent read the lists of rules that are still proved, and no person has.

  | ISA | Changed rules | Refused before the proof | Wrong | Can never apply | Unknown | Still proved |
  |---|---|---|---|---|---|---|
  | RV32IM | 933 | 67 | 816 | 0 | 4 | 46 |
  | Lanai | 1334 | 437 | 833 | 4 | 0 | 60 |
  | ARM | 1568 | 585 | 905 | 0 | 23 | 55 |
  | toymixed | 1203 | 154 | 1002 | 0 | 2 | 45 |

  On the same commit, 578 of the 581 hand-written rules are proved. `remu`, `rems` and `clmul` on OpenRISC are unknown.

- 29 December 2026, a correction to the complete runs of GCC's tests and TACLeBench: a review showed that they say less than the entry above claims.
  - **Six TACLeBench programs return "correct" although their calculation is broken or missing:** `gsm_enc`, `gsm_dec`, `sha`, `md5`, `petrinet` and `insertsort`. So their runs show only that they do not crash. They get checks of their own.
  - **A listed failure was accepted whatever the error was,** also a wrong result or a crash. The lists now have to name the expected error. The reviewer compiled the 148 listed programs for OpenRISC and Lanai, and most errors fit their reasons.
  - **Of the ten programs that wait for #33, three need something else too:** `pr65369`, `pr79737-1` and `pr79737-2`. `20010518-2` on OpenRISC waits for it in addition.
  - Two tests could overwrite each other's program file, such as `statemate` of TACLeBench and Embench. Nobody saw this happen.

- 29 December 2026: the runs of Z3 for the fact about division with bits are stopped. 16 bits unsigned took 153 s, 16 bits signed gave no answer in 1800 s, and 32 bits gave none in about an hour. With whole numbers, small questions written by hand take 0.02 s for the unsigned fact and 0.02 to 0.04 s for each of the four signed cases. Z3 refuses `a + 1 > a`, as it should. This was not checked with the project's own code yet.

- 29 December 2026: the review of #33 found a crash in valid C that #33 did not cause. From `-O1` on, a signed bit-field of 33 to 55 bits stops RV32IM, ARM and toymin with an error, if its width is no multiple of 8 and another member uses the free bytes behind it. It never gives wrong code, and is fixed with the clear errors.
- 29 December 2026: two tests run at the same time and wrote the same file `crc32-Os.elf`, one for `tests/c` and one for Embench. That can make `mc` fail, or give a wrong size, without a real mistake. #34 gives them different names.

- 29 December 2026: the review of #34 put 13 mistakes into Lanai's specification, one at a time. The programs from Google's backend noticed 9. Three of the others are in instructions that no program contains, and the fourth is the carry flag of shifts, although shifts run. So a form that ran is only checked as far as the program uses its results. The reader who compares 154 forms with the manual should also look at the flags of the other 89.
- 29 December 2026: the fact about division is proved with the project's own code: 0.14 s for unsigned with whole numbers, and at most 0.07 s for each of the four signed cases. All four in one question take 9 to 12 s. 580 of 581 hand-written rules are proved with it, and only `clmul` stays unknown.
- 29 December 2026: the test queue got long because too many commands claimed priority. Now only the units on the longest chain may do that.
- 29 December 2026: a call with very many arguments stops the generated compilers, such as one with 257 on toyshort. [It is fixed later](decisions.md#calls-with-very-many-arguments). RV32IM fails in one program with 600, and Lanai in one with 8,300. The review of #29 found it.
- 29 December 2026: #33 and #34 passed their tests alone, but one test failed on Lanai with both. #33 checks that `-g` does not change the object file, and #34 runs the same programs with the installed Clang, which does write debug information. The check now applies only to our own compiler.
- 29 December 2026: where the time in the test queue goes, from systemd's log of 174 heavy commands between 11:00 and 15:55. Together they used about 53% of the processors. While it runs, a command uses only 2.9 of 16, because the end-to-end tests start only 4 threads (`in_parallel` in `crates/cli/tests/mc/run.rs`). Of 123 commands of more than a minute, half stayed below 1.5 GB, 90% below 3.7 GB, and 8 needed more than 4 GB. Linux also shows 20 to 40% waiting for the disk, but the disk is idle, so this is free time too.
- 29 December 2026: **three proved rules together give a wrong program,** found by the review of the undefined values with rules that it wrote for this. No hand-written rule is affected. The proof gives an operand one value, but a rewrite that uses it twice lets the compiler calculate it with two different rules. [The fix](decisions.md#one-value-one-calculation) is decided.
- 29 December 2026: Google's Lanai backend aligns a vector on the stack to 16 bytes, but the stack only to 8, and then calculates some addresses wrongly (`volatile_structs`). LLVM's issues with "Lanai" in the title have no report of it. Nothing was reported to LLVM.
- 29 December 2026: LLVM's GlobalISel limits a variable index of a vector without a `freeze` (`clampVectorIndex`), and its older instruction selector has one. With our proofs, a program could then read or write outside of the vector: [the fix](decisions.md#an-undefined-index-of-a-vector). Nothing was reported to LLVM.
- 29 December 2026: **the reviewer of #36 showed the wrong program for [undefined indexes of vectors](decisions.md#an-undefined-index-of-a-vector).** With 57 proved rules that it wrote for this, LLVM IR for RV32IM reads and writes at unmapped addresses. With a `freeze` on the index, 2,160 calls gave no wrong result, and neither did 7,680 calls of functions with many other operations. Not covered: other ISAs, division, floating point, fixed point, saturating shifts and unusual widths.
- 29 December 2026: in functions that call nothing, the stack pointer is not always aligned as the ABI requires, and the proof for the stack pointer would assume that it is: [the decision](decisions.md#the-stack-pointer-inside-a-rule). No wrong program is known.
- 29 December 2026: with only the required rules, `-g` changes the code of one program on ARM and toyshort. The cause is in LLVM's GlobalISel: [the decision](decisions.md#line-numbers-and-debug-information). Nothing was reported to LLVM.
- 29 December 2026: a general rule for multiplications by all sums of two powers of two is not decided in 20 seconds, while the one for the constant 10 takes 0.03 seconds. [What this means for step 6](next-steps.md#6-optimization-harness).
- 29 December 2026: Gemini compared 154 forms of Lanai with the manual, in a folder of its own. It found all five mistakes that the coordinator had hidden in its copy, and nothing new. The report is not in git: `target/agent-tasks/lanai-manual/report.md`.
- 29 December 2026: **the test of long calls passes with a real model** (Claude Code 2.1.358, Haiku 5.5, one run, 0.05 cents by its own `total_cost_usd`). A tool that sends nothing for 70 seconds and one that works for 6 minutes with progress messages both give the agent their answer, with the settings of the runner. All writes to the cache were for 5 minutes. **The call of 6 minutes outlasted the cache,** so the next request read nothing from it and wrote all 1,660 tokens again. A long proof does the same in a real run. The model did not think, so the test says nothing about summaries of its thinking.
- 29 December 2026: after #36 and #37, `mc` on Lanai failed in `installed_clang`. The new check for undefined values also read the output of Google's compiler, which has no such output, because it selects instructions in LLVM's older way. The check is only for our own compiler now. #36 was tested on Lanai only with its own test, and this ISA is one of the five that run after the merge.
- 29 December 2026: **another model found [mistakes in merged code](#a-review-of-main),** by reading it. In three cases, proved rules give wrong programs on ISAs that we have. No test had found them, because none of the hand-written rules has such a form. Our reviews of the pull requests had missed them too.
- 29 December 2026: a second review of main found two more such cases, a `rewrite` of a `select` and fixed registers in a `rewrite`, and perhaps a third. The first is a gap in [the correction of #36](decisions.md#one-value-one-calculation), which looked only at values with two uses.
- 29 December 2026, about 20:50: **the review of the stack pointer check found that the prover can prove a wrong rule,** also on main ([known gaps](trust.md#5-known-gaps-today)). `Run::is_needed` in `crates/prover/src/select.rs` says that the old value of the register that a rule writes is needed before every step, also the one that overwrites it. If that step changes a value in place, two values are placed in one register, and the proof then assumes that they are equal. So it covers too few cases. The same mistake makes the prover stop at some correct ARM rules that move `sp` in steps. The coordinator confirmed it by reading the code. Until it is corrected, no other change of the prover is merged.
- 29 December 2026, about 21:20: **a second way to prove a wrong rule,** found by the agent that corrects the first one. One instruction overwrites a fixed register with another value and also reads it. The prover, the random tester and LLVM treat this differently. The coordinator confirmed it by reading the code, and asked Q170. [Such rules will be refused](decisions.md#an-instruction-that-overwrites-a-fixed-register-and-reads-it). The prover on main says "proved" for three rules of this form. None of the 621 hand-written rules on main has it, checked with the model.
- 29 December 2026, about 21:35: **a third way to prove a wrong rule,** found by the reviewer of the first correction, also on main ([known gaps](trust.md#5-known-gaps-today)). The prover takes a fixed register as still in use after the compiler has copied it. The coordinator confirmed it by reading the code. No hand-written rule has this form. All three mistakes come from the same part of the prover, which says where values are before an instruction. So that part is now described completely first, and then compared with the code.
- 29 December 2026: the numbers of random calls for undefined values belong to three different runs of the review of #36, all on RV32IM and without a wrong result: 2,160 calls with vector indexes, 7,680 calls of functions with many other operations, and 21,600 calls of functions without vectors, with a set of 57 rules. [What is trusted](trust.md#3-what-a-proof-assumes-about-the-compiler) has the last one.
- 29 December 2026: **what made the evening slow, and what helped.** From about 22:00, the 16 processors were the limit, with a load of 50 to 60 and up to 14 agents.
  - One new test program took 4.7 GB with 16 solvers at once. Everything beside the queue has a common limit now (6 processors, 8 GB), and the two normal places of the queue get four times as much weight.
  - Every new worktree compiled the same libraries again. A finished copy brings the first build of `cli` from 156 to 35 seconds.
  - Deliberate mistakes that need only the tests of one crate no longer use the queue.
  - Units start on top of a finished branch instead of after its merge. This holds for the stored proofs, the search for rules, the new order of rules, whole numbers, and the join of the server.
- 30 December 2026: after #44, `installed_clang` failed on Lanai, on main. The other 23 tests passed. #44 runs all C programs with [simulated interrupts](simulator.md#interrupts), also those that Google's compiler made. At the end of a function, Google's code reads below the stack pointer, where an interrupt can overwrite the value. These programs run without interrupts again. #44 had not run on Lanai before its merge, because Lanai is one of the five ISAs that run after a merge.
- 30 December 2026: the checkouts on the server contained `docs/unseen-isa/exceptions.md`, although nothing about the unseen ISA belongs there. No test used it. New checkouts leave out this folder, and it is removed from the old ones. The server's copy of the public repository still has the file in its history, and the designer was asked about that.
- 30 December 2026: seven tests of the runner failed on the server only. A program that a script starts in the background ignores SIGINT, and passes this on to every program that it starts. So the agents never got the request to stop. The runner is being corrected.
- **31 December 2026: some tokens of stopped agents did not count.** If an agent had to stop while it began another answer, the runner ended its process without reading the lines that it had already printed. So the count could only be too low. The runs on RV32IM and OpenRISC are not affected: all of their 71 and 45 processes were read up to their last message. Corrected in #150: every stop reads the rest for at most 5 seconds, and the log says if a count can still be too low.

## 7. Summaries

### Phase A: steps 1 to 3

*30 December 2026, for main at `b2bc263`*

**What works**

- **Step 1, operands that must differ:** ARM multiplies. Rules respect registers that must differ or that a rule must not share, also after register allocation.
- **Step 2, the prover:** 638 of the 639 hand-written rules are proved. `clmul` on OpenRISC has no answer after 60 seconds, and is listed as not proved. `vb generate` refuses a rule without a stored proof, except with an option for tests.
- **Step 3, the work list:** it names everything that the rules of an ISA do not cover yet, for all constants and offsets. The search found by itself that OpenRISC can rotate, and that Lanai counts ones and zeros. The hand-written rules have both instructions, and compiled programs use them. That a program uses a rule *from the search* was not tested in one step. That comes with the first run with only the search.
- **Costs:** each ISA has a table of cycles for one published processor, and the compiler takes the cheapest rule that fits.
- **Errors:** features of C that are not supported give a clear error with the line, and no wrong program.

**What was tested, on all eight ISAs**

| Test | Result |
|---|---|
| Complete `cargo test` | 596 tests on the server and 96 timed ones on the development computer passed |
| Programs: 168 compiled C programs, 36 or 38 of Embench, 63 to 74 of TACLeBench, and 1,946 to 1,996 of GCC's | Each works, or is on a list with the reason why not. In the simulator, and for the real ISAs except Lanai also in QEMU |
| 210 programs for each ISA with a random choice among the rules that fit, few registers, large frames and short jumps | They found four mistakes in the generated compilers. Three are corrected, and the fourth, an endless compilation, is a clear error now |
| Random tester against prover | They know registers from separate code, and agree |

The final test had two failures. On RISC-V, five programs were refused with another error text than their list had. The list was corrected, and the test passed. On toyshort, one program reached the time limit of a compilation on the busy server. It passed alone on the development computer, in 27 of the allowed 120 seconds.

**What reviews and tests found:** the largest group were proved rules that still gave wrong programs, because the code around them broke an assumption of the proof ([#45](https://github.com/jso8910/verified-backend/pull/45)). [Problems](#6-problems) has every case.

**What is not proved:** the generated C++, LLVM, the specifications, the prover itself and Z3. [What is trusted](trust.md) has the whole list. The tests can miss mistakes there.

**About speed:** the marks for registers that nobody reads save 1.9% of the cycles of Embench on toyflags and 0.16% on OpenRISC. The worst single program needs 2.5% more. Our programs are mostly small ones for embedded systems, and nobody has checked whether they represent what people compile. So these numbers support no general claim.

**What is missing, and does not stop phase B**

- A proposal for the default time limit of proofs, and a table of the slowest tests.
- The important part of the run with deliberate mistakes in our own code (cargo-mutants). It must be finished before the runs whose results count.
- [Everything beside phase B](#beside-phase-b): large structures, Csmith, vectors, and the check at the end of each compilation.
- [A list of small tasks](#four-changes-to-the-workflow), such as missing tests that deliberate mistakes showed.

### Stage 4 on three real ISAs

31 December 2026, 3:07. [The section with all numbers](harnesses.md#three-real-isas).

**What works:** the search and Haiku 5.5 together cover all 54 required entries on RV32IM, OpenRISC and Lanai, and 105, 104 and 97 of all 105 entries. The three runs cost 22 cents together. Every rule is proved.

**What is not tested:** no program was compiled with these rules. They are measured next, against the hand-written ones. The benchmark is only partly representative (good for small loops), and the search tries only one and two instructions.

**What is missing:** `mulhs` on OpenRISC and `bitreverse` on Lanai have rules that the prover could not decide in time. Lanai has no instructions for multiplication and division. ARM has not run. [Q414 to Q416](questions.md) are about what the logs showed.

ARM followed on the same day, 10:46: [its result](harnesses.md#arm-the-result-of-the-agents).
