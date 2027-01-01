# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q568.

**Q562, what remains: does "Lanai's flags after a false condition are unknown" (Q409) also mean `select`?** The effect is built now, and only its use for `select` depends on this. `select` has a condition too and can set flags. But it always writes its result, and the flags come from this result. So the writer and the coordinator read [Q409](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away) as not being about `select`.

- a) `select` is not meant, and its flags stay as they are.
- b) `select` is meant too, and its flags become unknown.

Recommendation: a.

**Q563: which form does the effect "this register or flag gets an unknown value" have in `isa-spec`?** [Q562](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away) decided that it is built now, but not its form. The writer waits for the answer since 31 December 2026, 21:25, and with it Lanai's flags (Q409). No run waits. All three forms can say what was decided for Lanai, for the carry flag after ARM's `muls` and for Lanai's `popc`. In all three, each execution gets a new unknown value.

- a) The existing effect "write a register" gets one more field: whether the value is known. If it is not, the register gets any value. An overwritten flag counts as overwritten without new logic. Risk: code that ignores the new field would take the value as known, and the compiler does not warn. So the writer goes through all of about 40 places by hand, and the strict review does it again.
- b) A second effect, "forget this register". The compiler then reports most places that do not handle it. But Lanai needs two effects for one flag, with opposite conditions, and two analyses must learn that they belong together. Otherwise the old flag counts as still needed.
- c) An unknown value as an expression, so that also single bits of a register can be unknown. This goes further than what was decided, and needs a new check that refuses unknown addresses and conditions. The writer knows of no instruction that needs it, but has not searched the manuals.

Two details belong to a): the description of such an instruction, which rule-writing agents see too, says `if COND: z = VALUE, otherwise z is unknown`. And when two forms of an instruction are compared, an unknown value is equal to nothing, which is the strict choice.

Source: the writer's reading of the code. Nothing of it is built or measured.

Recommendation of the writer and the coordinator: a, with both details.

**Q564: six settings for merging globals.** [Merging globals and type promotion](decisions.md#llvms-other-steps) are written and measured, but not reviewed yet. LLVM's pass GlobalMerge puts variables next to each other, so that one address in a register is enough for several of them. Their merge waits for this answer since 31 December 2026, 21:45, and for the answers about the processor. No run waits.

With option a everywhere, and both passes, compared with neither (rules of stage 4, means over the groups):

| ISA | Cycles at `-O2` | Bytes at `-Os` |
|---|---|---|
| RV32IM | -0.7% | -3.7% |
| ARM | -1.5% | -3.7% |
| OpenRISC | -0.5% | -3.0% |
| Lanai | -0.5% | -2.4% |

No mean of the four ISAs gets worse with both. Type promotion alone makes Lanai 0.05% larger at `-Os`, and nobody knows why yet.

1. **When to merge.** a) From `-O1` on, like LLVM's RISC-V backend. b) Only at `-Oz`, like its ARM backend below `-O3`. With b, nothing changes at `-O2` and `-Os`.
2. **Variables that other files can use.** a) They are merged too, like in both backends. b) Only `static` ones.
3. **Constants.** a) They are not merged, like in both backends. b) They are. Not measured.
4. **The largest size of merged variables.** a) Every load, store and addition reaches everything in it: 2047 bytes on RV32IM, 32767 on OpenRISC, 511 on Lanai, 255 on ARM. b) Only loads and stores of whole words do: 32767 on Lanai and 4095 on ARM, and the other two stay. Compared with a, b makes ARM 0.4% smaller at `-Os`, and nothing there worse. But it makes Lanai 0.4% slower at `-O2`, and 0.2% smaller at `-Os`.
5. **An ISA whose loads and stores have no such offsets.** a) Nothing is merged. b) What its additions reach counts. None of the eight ISAs is concerned.
6. **With Clang's option `-fdata-sections`,** the linker can leave out each unused variable, but merged ones only together. a) They are merged anyway, like in LLVM's RISC-V backend. b) They are not merged then. In one small program with a large unused table, merging left 408 bytes of data instead of 8. Our measurements do not use this option.

Sources: measurements of the writer with `vb compare-compilers`, and the source of the pinned LLVM for its backends, checked by the coordinator.

Recommendation of the writer and the coordinator: a for all six. "Q564: a" is enough as an answer.

**Q565: may the faster check for the warning "it is never used" take more steps than the limit?** [Q423](decisions.md#choosing-by-the-cost-of-whole-expressions) set 2,000 steps for one rule, and no warning if they are reached. A new version first tries up to 10 examples for each better rule, because this often shows quickly that the better rule alone is not enough. Each example has 2,000 steps of its own, which are not counted. Only the last commit of the branch `faster-checks` waits for this, since 31 December 2026, 22:07. The rest is reviewed and can be merged without it.

- a) Allow it as built (recommended by the reviewer and the coordinator). On ARM with the 3,033 rules of stage 4, making the work list takes 27 s and not 72 s, almost only because of this. Which rules get a warning stays the same. Only near the limit, the text can name one better rule where it named several. The review found no error in about 3,400 random sets of rules.
- b) Count these steps too. Then a rule near the limit can lose its warning.
- c) Leave the faster check out.

**Q566: should ARM get another run, and what changes before it?** [The first one](harnesses.md#the-third-real-run-arm) improved programs by only 0.1%, because of long answers, small limits and long waits. It used 27 of its 120 cents. Only a new run on ARM waits for this, since 31 December 2026, 22:27. **The start itself needs the designer's own message in the coordinator's chat,** with its budget.

1. **Another run?** a) Yes, once, after the corrections below are reviewed and merged, from the rules of stage 4 again, with the same budget of 12,000,000 weighted tokens and $1.20 (recommended). It would also be comparable with the other two ISAs. b) Start it with the rules at the end of the first run. Then its 18 new rules are kept, but the result no longer shows what one run brings. c) No, ARM stays as it is for now.
2. **May the orchestrator give an area less than the normal 400,000 tokens?** a) Not in this run: every area gets the normal limit, and the tool refuses a smaller one and says why (recommended). On OpenRISC it always left the normal limit by itself. This changes [the description](../prompts/optimization/orchestrator.md) of what it can choose. b) Yes, but at least 300,000. c) Yes, as now.
3. **May `find_instructions` write two things on ARM in a shorter way?** Today it uses [the notation of our rule files](decisions.md#details-of-the-selection-harness) for everything. In the log of the run, these two things were half of the characters of its answers on ARM (calculated from the log). The first is the condition of an instruction that only runs if a condition holds: 15 nested `select`, with about 650 characters, up to four times for one instruction. The second is the list of all shifts, such as `"lsl #1" (4), "lsl #2" (8), ...`, with about 2,000 characters.
   - a) Yes (recommended). An answer explains the conditions once and then writes `if cond:`. A list of shifts becomes a range, such as `lsl #1 to #31`, with a formula for the numbers. The test that compares each shown meaning with the simulator also reads the short form.
   - b) Only the ranges. Then the meaning stays completely in the notation of the rule files.
   - c) No. The answers then show fewer meanings at once, because of the new limit.

What comes before the run in any case, without a question, because it is decided or only a setting: a shorter limit for the answers of `list_rules`, and the same limit for `find_instructions`; the faster checks, which save time for each submission on ARM (the largest part of it only with Q565 a); and a new measurement of the waits, this time with four agents at once and without an LLM.

**Q567: when does the result of a run count, if the origins of its rules cannot be compared, or only in part?** [Q220](decisions.md#a-run-uses-only-its-own-rules) says that a wrong origin is an error, and that the result of the run then does not count. `vb breakdown` will compare the files of a run with its log. Three cases are not decided. Only the merge of this check waits for it, since 31 December 2026, 22:33. It is needed before a run whose results count. The facts come from the logs of our runs and from the code of the tool.

1. **The run has finished, but its files are not there.** This also holds for ten older runs, whose tool did not write the proofs yet.
   - a) Show everything, say at the top that the origins were not checked and why, and end with an error code (recommended). Nobody then takes an unchecked result for a checked one, and the tool does not claim a mistake that nobody found.
   - b) Say that the result does not count, as for a wrong origin.
   - c) Compare the copy of the files that is in the log. But this is not the file that `vb generate` uses.
2. **The run has not finished,** for example because it was stopped hard. Its log can then have rules that are not in the files yet.
   - a) Compare the files with the log up to the point where they were written last (recommended). Without such a point, say that there is nothing to compare, without an error code.
   - b) Compare them with the end of the log. Then a run that was stopped hard can look wrong, although nobody made a mistake.
3. **Somebody ran `vb prove` on the files later,** for example with a newer version.
   - a) Compare only the rules and their origins (recommended). A rule that somebody changed is still an error. Other answers and versions are not.
   - b) The files must be exactly those of the run. Then every later `vb prove` is an error.
