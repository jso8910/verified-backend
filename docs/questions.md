# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## The breakdown of a run with a contradiction: Q368

**Waits:** nothing. [#107](https://github.com/jso8910/verified-backend/pull/107) leaves the breakdown as it is until then.

**Q368: Does `vb breakdown` still print something for a run that ended because the prover contradicted itself?** [Q356](decisions.md#stored-proofs) says that the evaluation of a run refuses such a log. The scripts that compare results of runs do not exist yet, and will refuse it. But `vb breakdown` exists. Today it prints everything, and says that the run stopped for good because of a mistake in the tool (read in the code).
- **(a, recommended)** It still prints everything, with "The result of this run does not count" at the top, and ends with an error code. The numbers help to find the mistake, and show what the run cost.
- **(b)** It prints only an error with the line of the contradiction in the log.

## The tool `compile`: Q369, Q370 and Q373

**Waits:** nothing yet. The merge of [#101](https://github.com/jso8910/verified-backend/pull/101) goes on with today's behaviour. Needed before the first full run with an LLM. The reviewer found both cases. What is decided is in [the details of the selection harness](decisions.md#details-of-the-selection-harness) (Q266, Q314).

**Q369: A compiled program reaches the limit of 20 million instructions. What happens?** Then its output is not compared, so nobody knows whether the program is only slow, or never ends because of a mistake in the tool (read in the code). Today, the agent hears that the program was stopped, but the log does not mark it. Not checked: whether a program of `tests/c` can need that many with correct rules.
- **(a, recommended)** The answer stays, and the log and the breakdown mark it, so that somebody looks at it after the run.
- **(b)** The run stops, as for a wrong result.
- **(c)** Nothing changes.

**Q370: A build of LLVM failed, and somebody continues the run later with the same rules. Does the tool try this build again?** Q314 says that after a failure, it is only tried again with other rules. Today, the tool forgets the failure when the program ends, and tries again.
- **(a, recommended)** Yes, once each time that somebody continues the run. The reason may be gone, such as a full disk. This is an exception to Q314. If the build fails again, it costs at most two hours of the computer's time, and the agents go on in the meantime.
- **(b)** No. The tool remembers the failure on the disk. Then only another rule set starts a new build.

**Q373: Does `compile` say that its number of instructions may differ from the final compiler?** If a rule was removed, the compiler of the run can keep a register class that the final one does not have. This can change which registers LLVM chooses. `vb trial-rules` [warns about it](decisions.md#harnesses-for-the-llm) (Q315), but Q315 does not name `compile`, and today neither the agent nor the log hears it (read in the code). Not checked: how often this happens, and how much the numbers change.
- **(a, recommended)** Only the log says it, once for each such set of rules. The agent cannot do anything about it, and whoever reads the log sees which numbers are uncertain.
- **(b)** The answer to the agent says it too.
- **(c)** Nothing says it, as today. The final measurements use the final compiler anyway.

## The limit of combining steps: Q371

**Waits:** the last part of the piece that applies `combine` rules, from about 31 December, 5:00. It is decided that [the finished compiler has a limit, stops combining there, and the program stays correct](decisions.md#combining-).

An agent measured both compiler passes that combine operations, with all 43 programs of `tests/c` at `-O1`, `-O2` and `-Os` on toyshort and OpenRISC. It counted only LLVM's rules, because ours do not apply yet. Not measured: the benchmark programs, GCC's tests and other ISAs.

| | Most steps in one function | Most steps for each operation of the function |
|---|---|---|
| The pass where our rules will work | 1,742 | 0.70 |
| The earlier pass | 1,104 | 0.36 |

**Q371, part 1: How many steps may the pass make in one function?**
- **(a, recommended)** 7 steps for each operation that the function has at the start, ten times the most that was needed. Users see no message, and our tests fail at the limit. When our own rules apply, it is measured again, and you hear if the number is too low.
- **(b)** About 17,500 steps for every function. This is simpler, but in a function of 10 operations, two rules that undo each other stop only after 17,500 steps instead of 70.
- **(c)** Like (a), but users see a warning.

**Part 2: Which of the two passes gets the limit?** The earlier pass has only LLVM's own rules.
- **(a, recommended)** Only the pass where our rules work. If the earlier one stops too soon, a program may not compile: with 0 steps there, `tests/c/volatile_structs.c` gave a clear error (tried on toyshort). Any number can be too low if a function has enough such structures: one with six of them was refused with up to 5 steps (the review tried it on OpenRISC and toyshort). But then nothing stops an endless loop of LLVM's own rules in the earlier pass, as today.
- **(b)** Both. Then something must also remove unused operations after the earlier pass, so that this error cannot happen.

## The cost of whole expressions: Q374 and Q375

**Waits:** the corrections of [#112](https://github.com/jso8910/verified-backend/pull/112), from about 31 December, 1:00, and then the same search in the compiler. The strict review found both cases, with examples that it ran. What is decided is in [choosing by the cost of whole expressions](decisions.md#choosing-by-the-cost-of-whole-expressions).

**Q374: May a comparison use its last resort because the search is in the middle of a circle?** The last resort for a comparison without a rule is a branch around a copy. It is decided that it never wins against a rule. Example with invented costs: a rule writes `x < y` for 10 cycles, and two rewrites lead from `x < y` to `(select (x < y) 1 0)` and back. While the search looks for a way to write `x < y`, the select leads back to where it started, so for a moment it looks as if no rule can write it. Then its last resort counts, for 4 cycles. The other way round, the search finds 10. So the cost depends on where the search starts, and a branch wins against a rule.
- **(a, recommended)** The last resort only counts if rules cannot write this operation when nothing around it is being searched. Then the example always costs 10, as the decision says.
- **(b)** It stays as built, and the result depends on the order.
- **(c)** The last resort competes by its cost, so the example always costs 4. This changes the decision.

**Q375: What does a value cost that is already in a register?** For example, after a rewrite from `x + 0` to `x`. The code counts one copy, and the author's test, which tries every way, counts 0. The task says "a register costs 0", but no decision covers this case. Not checked: how often LLVM removes such copies.
- **(a, recommended)** 0 if any register will do. A copy only counts if the result must be in a certain register.
- **(b)** Always one copy. Then a `combine` rule from `x + 0` to `x` could look useless.

## The faster simulator and delay slots: Q372

**Waits:** the end of part B of [the faster simulator](decisions.md#order-of-the-work-and-long-tests), from about 31 December, 2:00.

**Q372: How does the slow version take over between a branch and its delay slot?** On some ISAs, the instruction after a branch still runs before the jump. If the fast version runs the branch, and the next instruction is an unusual case, the slow version must run it (Q182). But then the slow version in isa-spec does not know that a jump is waiting, because its field for that is private (read in the code). Q182 allows about 10 lines in isa-spec that make "effects, undefined cases and costs" readable, and this is something else.
- **(a, recommended)** isa-spec gets about 10 more lines to read and set the waiting jump. Its behaviour does not change, and all errors and rules for delay slots still come from the slow version.
- **(b)** Our simulator repeats these rules in about 25 lines. isa-spec stays as it is, but this is nearly a copy, and two errors no longer come from the slow version.
- **(c)** The slow version runs the branch again from a copy of the registers. isa-spec stays as it is and nothing is copied, but this takes about 40 lines that are harder to understand.

The next one is Q376.
