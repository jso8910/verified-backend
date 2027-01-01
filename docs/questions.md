# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q578.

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
