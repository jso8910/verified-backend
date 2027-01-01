# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q581.

**Q578: may the second run on ARM continue after a correction in `crates/rules`?** The run is not stopped and goes on without an answer, but very slowly. The run on Lanai waits until it ends.

- **Corrected on 1 January 2027, 3:45:** the first version of this question said that one check blocks the run since 2:03. That check had ended by itself at 3:16, after 73 minutes, and its 16 rules were proved, measured and accepted. Since 3:18, the same agent has a second submission of 16 similar rules in the check.

- Such a check is about one submission of 16 rules that load constants, each with another condition on the constant. Nearly all its time goes into one question of [the work list](work-list.md): how many new values an access to the stack frame needs at once. Measured without an LLM, for the entry "`add` at any distance from `sp`": 123 seconds without these rules, 193 with two of them. In another measurement, it was 95 without and 326 with four. With eight or more, it did not end while the coordinator waited, at most 6 minutes. There are four such entries. The second check has the 16 accepted rules too, so it can take longer than the first. Nobody has measured how long.
- The run has 19 accepted changes and has used 46% of its budget. While everything waits for a check, the run costs almost nothing. No rule is wrong as far as we know.
- An agent makes this calculation faster, without changing any answer. That gets a strict review. [The order for the run](progress.md#the-second-run-on-arm-and-the-first-on-lanai) allows to continue "after a reviewed correction, within the same budget". But [an optimization does not continue](decisions.md#starting-and-continuing-an-optimization) if the parts that generate the compiler changed (Q454), and `crates/rules` is one of them. The reason of Q454 is that old and new measurements would be mixed.
- a) (recommended) Yes, once, for this run and this correction. The condition: the old and the new version generate exactly the same files of the compiler for the rules of this run, and all rules are proved again. Then no measurement can differ. The log names both versions. `--continue` needs a small option for this, which is part of the same review.
- b) No. The run goes on as it is, and waits for each such check. If that is too late for Lanai, there is no run on Lanai under the present order.
- c) No, and the run is stopped for good. Its 18 changes count, with a note that it did not end normally. Then a condition for Lanai does not hold, and Lanai needs a new order.
- Until the answer, the coordinator lets the run go on, because of Q550 a (point 1, "refuse or wait").

**Q579: does one check get a time limit?** The run on Lanai should have the answer before it starts. Today only the single questions to the solver have a limit, and the steps of one search, but not the whole check (read in the code). So another submission can block a run in the same way, even if this case gets fast.

- a) (recommended) Yes, 10 minutes, as a setting. Then the submission is refused, and its agent hears that the check took too long and that fewer rules, or fewer different conditions on constants, can help. Nothing is accepted without a complete check. The 10 minutes are a guess: the longest wait for an answer in this run was 9 minutes, except for this agent's. With this limit, its 16 rules, which were right and accepted, would have been refused. **The faster calculation alone does not change that:** a first version, not tested yet, needs 12.4 minutes for the whole list with them (measured on 1 January 2027, in one thread, with nothing kept from before and other programs running). The agent could submit them again in smaller groups, but the list gets slower with each group that is accepted. On a busy computer, a right submission could be refused.
- b) A limit for the number of questions to the solver. It does not depend on how busy the computer is, but nobody knows a good number yet.
- c) No limit, only the faster calculation.

**Q580: may the work list skip a question to the solver whose answer already follows from an earlier one?** The correction of the slow checks (Q578) waits for this before it is merged.

- The cause of the slow check, measured by its author for the entry "`add` at any distance from `sp`" without the 16 rules: 81 of 89 seconds are in the solver, for 152 questions. 141 of them ask about a condition that is already decided for the same constants. They come again because the list asks with more conditions the second time, so the whole question is another one, and [the kept answers](decisions.md#the-search-inside-a-run) (Q268) do not help.
- The correction remembers what is decided for a group of constants. If the group gets smaller, that still holds. By logic, the answer is the one that the solver would give.
- The one difference: today, such a repeated question can run out of time, and then the list has no answer and the rules are refused. That would not happen any more. So in rare cases, rules are accepted that are refused today, although nothing about them is unknown.
- a) (recommended) Yes. A test asks the solver anyway and compares, for the hand-written rules of all public ISAs and for random rules. The review is strict.
- b) No. Then the check stays slow, and only a limit (Q579) protects a run.
- What it brings: with the 16 rules, the whole list takes 12.4 minutes instead of 73 in the run. The two numbers are not measured in the same way, and the version is not tested yet. Most of the questions that are left are new ones. Their answers could perhaps be used for more cases too, if Z3 names the conditions that it needed. Nobody has tried that.

**Q571: may one half sentence that the designer has not seen stay in an explanation for agents?** Nothing waits for this any more: both ordered runs use it, because [what Claude may do while the designer cannot be reached](decisions.md#small-details-that-the-coordinator-may-settle) (Q550 a, points 2 and 3) covers it. The designer decides afterwards. If they decide otherwise, the results of the runs say so.

- `find_instructions` explains the signs in its answers. The approved text says: "An effect that begins with `if c:` happens only if `c` is not 0. Otherwise, its register keeps its value, or nothing is stored." Now, "unless the effect says what happens otherwise" follows.
- The reason: since [Q409](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away), the old sentence is false on Lanai. If the condition of some instructions is false, their flags are unknown, and the effect says so.
- The coordinator added it while joining the branches. An agent that did not write it checked both texts against the printed effects of all instructions (1 January 2027). On Lanai, the old one is false for 33 effects and the new one true for all 471. On ARM, none of the 2,449 effects says what happens otherwise, so both texts mean the same there. It recommends the new text.
- The prompts themselves are word for word the approved ones.
- a) (recommended) It stays.
- b) Another wording, or only for ISAs that need it. The results of the runs then say which text the agents had.

**Q572: what happens to the finished run if the prover contradicts itself about the new rule that replaces a refused one?** Nothing waits for this. It is about the start that [searches again for one rule](decisions.md#starting-and-continuing-an-optimization) (Q569), found in its review.

- It can happen in two cases: today's prover refutes the new rule right after the search has proved it (read in the code, not tried), or the log of the run has an old "wrong" about exactly this rule (tried by the reviewer). On Lanai, neither is expected: the log of `stage4-lanai` does not have this rule, and the start on a copy worked.
- a) (recommended) As it is now: the log of the run gets the contradiction, and nobody can start from this run any more. This is the strictest option, and nothing is hidden. But the run never had this rule.
- b) The start only stops with an error, and the run stays usable. Then the contradiction is stored nowhere.
- c) The log of the new optimization gets it, and the run stays usable. This needs a log of an optimization that never started, which does not exist yet.

**Q573 to Q577: how does an optimization write its final rules?** The building of this part waits for them, but no run does. Until it is built, [no result of an optimization counts as final](decisions.md#a-run-uses-only-its-own-rules) (Q567, Q568), and the accepted rules are only in the log. A planner wrote the task and found these questions. The coordinator checked the facts in the code, unless it says otherwise. Recommended: a for all five.

**Q573: where do the files go?** A selection run writes them to `rules/ISA/RUN/`.

- a) (recommended) `rules/ISA/RUN.NAME/`, such as `rules/arm7tdmi/stage4-arm7tdmi.second/`. The name of a run cannot have a point, so this cannot be mixed up.
- b) `rules/ISA/RUN/NAME/`. But the folder of a run is replaced as a whole, and must not have other files. So that code would have to change too.

**Q574: may `vb generate` accept a file with rules of several parts of the same run?** An optimization that starts from a stopped one has [rules of both](decisions.md#starting-and-continuing-an-optimization) (Q452). `vb generate` does not read logs, so it cannot know which parts are allowed.

- a) (recommended) It accepts every part of one run, and still refuses rules of two runs and hand-written ones. `vb breakdown` then compares the parts with the logs, and without this check no result is final.
- b) The file with the proofs also gets a list of the allowed parts, and `vb generate` compares them. This is one more format, and somebody who changes the file can change the list too.

**Q575: when is an optimization finished?** Nobody can start from a finished one (Q453).

- a) (recommended) If its work ends without a stop by the budget. If the budget is used up, it writes its proved rules too, but stays open, as a selection run does (Q225).
- b) Also if the budget is used up. Then nobody can start from it or raise its budget.

**Q576: how do the optimizations that have already ended get their files?** These are `first` on RV32IM, OpenRISC and ARM, and later `second` on ARM.

- a) (recommended) A new command `vb final-rules RUN/NAME`. It proves all rules again with today's prover, and works also if the compiler or the simulator has changed since then (Q454 refuses this for `--continue`), because it measures nothing. It uses no LLM. After Ctrl-C or an error it refuses.
- b) Only `--continue` with the same versions. Then old runs get no files, unless somebody builds the old version again.

With both, one risk stays: if today's prover refuses an old rule that was proved, the log of the run says so for good. So the coordinator tries it on a copy first.

**Q577: what if a rule of an optimization is contradicted later?** For selection runs, [the line in `ISA.proofs` is replaced at once](decisions.md#stored-proofs) (Q317).

- a) (recommended) The same, in the files of all optimizations of this run that have the rule.
- b) Only in the files of the run and of the optimization that finds it. Then `vb generate` still accepts the rule from the other files.
