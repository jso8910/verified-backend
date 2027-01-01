# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q619.

**Q612: does the prover also forget flags in rules that the compiler keeps together?** You decided that the prover forgets each flag that the next instruction does not read, according to our list (Q597). So a mistake in the list cannot lead to a proof of a wrong rule. The compiler keeps some instructions together as one pseudo-instruction, for example if one passes a carry to the next. The answer to Q597 does not say what happens in these rules.

- a) Nothing is forgotten there, because no other instruction can come in between.
- b) It forgets there too. If a later instruction reads the flag according to the list, it gets the value of the last write again. So a rule like "set the carry, load a value, add with carry" can still be proved.

**Recommended:** b, by the author and the coordinator. The same list decides which rules are kept together, so with a, the prover would trust the list that it should check. There is also a case that neither the prover nor the random tester would notice with a: an instruction sets a flag, and then a branch reads it that the list wrongly calls no reader. With a correct list, b refuses no correct rule.

**Source:** the author read the code of the prover, the tester and the compiler. Nothing of this was run yet. Whether b makes proofs slower is being measured, and you hear it before the merge if they get clearly slower.

**Waits:** the end of the change for Q597, from about this evening. It is built as b, and a is one more condition. The nine runs do not wait.

**Q613: do other names of values count when a rule is searched again?** `--search-again` replaces a rule that today's prover refuses. An old "proved" about exactly this rule then does not count as a contradiction (Q570). "Exactly" ignores the name of the rule today, but not the names of its values. Everywhere else, they no longer count either (Q606).

- a) They still count here. That is stricter. But if the run also proved the same rule once with other names, every later start reports a contradiction that is none, and refuses.
- b) They do not count here either, as in Q606.

**Recommended:** b, by the author and the coordinator. Both are the same rule for the prover. The other conditions of Q570 stay: the old answer must be from before the refusal, and from another version of the prover.

**Q614: what happens to the final files if a log cannot be read after they were written?** After writing its final rules, an optimization reads the logs of the others once more (Q604). If one is damaged at this moment, nobody knows whether a rule is contradicted, but the files are there already and say "proved".

- a) The command refuses, names the log, and says that nobody may use the files yet. They stay.
- b) It refuses too, and deletes the files.

**Recommended:** a, by the author and the coordinator. Older files of the same optimization may have been there before, and the next try refuses too, until somebody repairs or moves the log. The price: somebody who ignores the error can use these files.

**Source of Q613 and Q614:** the author read the code. Neither case has happened in a run.

**Waits:** the end of the change for Q604 to Q606, from about this evening. Until you answer, both are built as a, the stricter way for Q613. The nine runs do not wait.

**Q615 to Q618: details of the answer that shows where the time goes.** Agents of the optimization harness will see which share of the cycles each accepted rule takes (Q583, Q584). This is being built now, and stays off until you have seen its texts.

**Q615: what does "only while no submission waits" mean?** The shares are measured in the background, and only then (Q583).

- a) A measurement starts only if no submission waits for its next step. Checks and proofs that are already running do not count as waiting. If a submission needs its turn during the measurement, the measurement stops and starts again later.
- b) The same, but a measurement that has started is finished. A submission can then wait for it.
- c) Running proofs count as waiting too.

**Recommended:** a. With b, submissions get slower, and with c, the shares might almost never be measured. The price of a: if submissions come often, the numbers can stay old for long. The answer says how old they are.

**Q616: what do agents see if a program fails in this measurement?**

- a) No shares at all, and a sentence that says why, until a later measurement works.
- b) The old shares with their age, and a sentence about the failure.

**Recommended:** a. A failure means that the current compiler or the tool has a problem, so nobody should plan work with these numbers. If only the tool was stopped from outside, it tries once more, as for submissions.

**Q617: does the agent that writes the final report get the new tool too?** You named the agents and the orchestrator (Q283).

- a) No. It sees the shares in `list_rules`.
- b) Yes.

**Recommended:** a. It needs the share of single rules at most, and each additional tool makes its prompt longer.

**Q618: are the shares kept if the program is stopped and continued?**

- a) No. They are measured again, and until then, agents see "not known yet". Only failures are in the log.
- b) Yes, in a new kind of line in the log.

**Recommended:** a. Measuring again costs no LLM tokens, and the format of the log stays the same. The price: afterwards, nobody can see in the log which shares the agents saw, except in the answers of the tool themselves.

**Source:** the author read the code and the decisions. No times were measured yet.

**Waits:** the end of this change, from about tomorrow morning. Until you answer, each is built as recommended, because all four are easy to change. The nine runs do not have this tool.

**Q610: which way of making constants again gets built?** LLVM can calculate a cheap constant again where it is needed, instead of keeping it in a register or saving it in memory. The second trial (Q588) had a variant that helps on all eight ISAs. The numbers compare the means of all programs in our comparison with today's compiler: cycles at `-O2` / bytes at `-Os`.

| ISA | a) Both steps | b) The smaller change | c) Both steps and a new pseudo-instruction |
|---|---|---|---|
| RV32IM | -1.7% / -3.0% | -1.9% / -2.7% | -1.9% / -3.8% |
| ARM | -3.7% / -4.9% | -2.4% / -3.6% | -3.9% / -4.9% |
| OpenRISC | -1.0% / -1.5% | -1.2% / -1.9% | -0.9% / -0.8% |
| Lanai (rules by hand) | -1.3% / -4.2% | -1.2% / -4.4% | -1.5% / -5.3% |
| The four toy ISAs | -0.4 to -1.5% / -2.0 to -4.3% | -0.4 to -1.1% / -2.7 to -4.5% | toymin 0.0% / -2.3%, the others as a |

- a) LLVM may calculate constants again, also addresses in the stack, and counts some as cheap as a copy. Its pass `Localizer` moves constants to their uses, except those that are loaded from memory. In the trial, this variant is called DFk.
- b) The same without the addresses, and without counting constants as cheap as a copy (DAk).
- c) As a, and a constant of several instructions stays one pseudo-instruction until registers are chosen (DFkp). It gains nothing in cycles on toymin, and two existing tests need a change.
- d) Nothing is built.

**Recommended:** a, like the author of the trial. On RV32IM, it saves almost half of the instructions that store registers in memory or load them again in `tests/c` (8,188 before, 4,530 after, and 4,127 with Clang, without `long_branch.c`). The price: programs with floating point get up to 0.9% larger at `-Os` on RV32IM and 0.4% on OpenRISC.

**What is not tested:** the tests with C programs (`mc`) ran only with c, and not with a. All comparisons ran the programs, and none gave a wrong result because of our compiler. The final version is a change of the generated compiler: a strict review, tests on all eight ISAs, and deliberate mistakes.

**Q611: is the pseudo-instruction of c tried again later?**

- a) No.
- b) Yes, in a later trial, only for constants whose first instruction no other constant shares.

**Recommended:** a, until the size on RV32IM matters more. Compared with Q610 a, it saves 0.8% of the bytes there and 1.1% on Lanai, and nothing on ARM.

**Source:** the report of the second trial, measured on the server on 1 January 2027 with the rules of stage 4 on RV32IM, ARM and OpenRISC. I have not repeated the measurements.

**Waits:** building it, and nothing else. [The nine runs](progress.md#the-nine-runs-that-compare-three-models) do not wait for it, as you decided in Q603.
