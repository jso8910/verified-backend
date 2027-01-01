# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q593.

**Q579: does one check get a time limit?** Only the merge of this limit ([#162](https://github.com/jso8910/verified-backend/pull/162), reviewed) waits, and no run. But without it, one submission can block a run for days.

**Why it came up:** the first run on Lanai stood still from 7:08 to 10:00 on 1 January 2027. One agent had submitted three rewrites that split a multiplication by a constant again and again. The search for rewrites that lead back to each other did about 9 steps per second in a measurement on the server, and its limit is 1,000,000 steps: about 30 hours, for the first of several questions. Claude built option a, only in the harness, and let it be reviewed. Then the same run went on with it, as its [order](progress.md#the-second-run-on-arm-and-the-first-on-lanai) and [Q550 a](decisions.md#small-details-that-the-coordinator-may-settle) allow. It ended normally at 10:15. **No result depends on the answer:** the agent gave up its submission before the 10 minutes were over, so the limit refused nothing.

Three details of option a:

1. The limit holds for the steps that look at all rules: the work list, the search for rewrites that lead back to each other, and the comparison of costs. Random tests and proofs have limits of their own and do not count. Otherwise, a submission with many right rules could be refused.
2. A calculation that was given up cannot be stopped from outside, so it goes on and keeps one processor busy. With the fourth one, the run stops and can be continued. The number 4 is a guess. It protects the memory of the computer.
3. If a submission already waits because of its costs and a later check of it takes too long, it goes on waiting, as today when the solver has no answer in time.

**An earlier case:** in the second run on ARM, two checks of one agent took 73 and 200 minutes, and nearly everything else waited. Each was about 16 rules that load constants, each with another condition on the constant. Today only the single questions to the solver have a limit, and the steps of one search, but not the whole check (read in the code). So each such submission can block a run, even if one case gets fast.

- a) (recommended) Yes, 10 minutes, as a setting. Then the submission is refused, and its agent hears that the check took too long and that fewer rules, or fewer different conditions on constants, can help. Nothing is accepted without a complete check. The 10 minutes are a guess: the longest wait for an answer in the run on ARM was 9 minutes, except for this agent's. With this limit, both of its submissions, which were right and accepted, would have been refused. **The faster calculation alone does not change that:** a first version, not tested yet, needs 12.4 minutes for the whole list with the first 16 rules (measured on 1 January 2027, in one thread, with nothing kept from before and other programs running). The agent could submit them again in smaller groups, but the list gets slower with each group that is accepted. On a busy computer, a right submission could be refused.
- b) A limit for the number of questions to the solver. It does not depend on how busy the computer is, but nobody knows a good number yet.
- c) No limit, only the faster calculation.

**Q580: may the work list skip a question to the solver whose answer already follows from an earlier one?** The correction of the slow checks (Q579) waits for this before it is merged. No run waits for it, but the comparison of ARM's final rules with Clang does: `vb generate` makes the whole work list too, so it takes hours with these rules.

- The cause of the slow check, measured by its author for the entry "`add` at any distance from `sp`" without the 16 rules: 81 of 89 seconds are in the solver, for 152 questions. 141 of them ask about a condition that is already decided for the same constants. They come again because the list asks with more conditions the second time, so the whole question is another one, and [the kept answers](decisions.md#the-search-inside-a-run) (Q268) do not help.
- The correction remembers what is decided for a group of constants. If the group gets smaller, that still holds. By logic, the answer is the one that the solver would give.
- The one difference: today, such a repeated question can run out of time, and then the list has no answer and the rules are refused. That would not happen any more. So in rare cases, rules are accepted that are refused today, although nothing about them is unknown.
- a) (recommended) Yes. A test asks the solver anyway and compares, for the hand-written rules of all public ISAs and for random rules. The review is strict.
- b) No. Then the check stays slow, and only a limit (Q579) protects a run.
- What it brings: with the 16 rules, the whole list takes 12.4 minutes instead of 73 in the run. The two numbers are not measured in the same way, and the version is not tested yet. Most of the questions that are left are new ones. Their answers could perhaps be used for more cases too, if Z3 names the conditions that it needed. Nobody has tried that.

**Q588: should the compiler calculate cheap constants again, instead of keeping them in registers?** [Q122](decisions.md#undefined-values) asked for a small trial first, and it is done. No run waits, but this changes the generated compiler, so it should be decided before the runs whose results count. Measured on 1 January 2027 on the server, in the visible half of the benchmark, which is only partly representative:

| Cycles at `-O2`, bytes at `-Os` | RV32IM | ARM | OpenRISC | Lanai |
|---|---|---|---|---|
| F: LLVM hears which constants and frame addresses it may calculate again, and which are as cheap as a copy | -0.8%, -2.7% | **-2.6%**, -3.8% | -0.1%, -0.2% | -1.2%, -3.9% |
| DA: it hears which it may calculate again, and LLVM's pass `Localizer` puts constants beside their uses | **-1.9%**, -2.7% | 0.0%, -5.2% | **-1.2%**, -1.9% | -1.2%, -4.4% |
| DF: F and `Localizer` | -1.7%, -3.0% | -0.4%, **-6.4%** | -1.0%, -1.5% | **-1.3%**, -4.2% |

Lanai used the hand-written rules, and the others those of stage 4. On the four toy ISAs, the best of the three saves 0.5% to 1.7% of the cycles. No comparison had a wrong result. `mc` passed on RV32IM and ARM with DF, with the hand-written rules, and did not run on the other six ISAs. `Localizer` alone costs 0.9% of the cycles on ARM, because it puts constants that are loaded from memory into loops.

1. **What is built?**
   - a) (recommended) First a second small trial: `Localizer` leaves constants that need a load where they are. If this works, one version can be good on all ISAs, and only one strict review is needed.
   - b) F now. No mean of the cycles got worse with it on any ISA.
   - c) DA now.
   - d) DF now.
2. **Constants and symbols that need two instructions?** Today only the first one can be calculated again, and its result is then sometimes saved on the stack.
   - a) (recommended) The second trial also measures them as one pseudo-instruction until registers are chosen, as LLVM does for RISC-V.
   - b) They stay as they are.
3. **These three cases stay out, as in the trial?** I recommend yes. Each would loosen the condition of Q122, or needs a check of its own: ARM's constants that are loaded from memory, calculations that need another register, and frame addresses where the addition changes flags (OpenRISC and toyflags).

**Q581: does `compile` show cycles in the optimization harness too?** [Q400](decisions.md#details-of-the-optimization-harness) decides it only for the selection harness. But both harnesses have the same tool with the same description (read in the code), and the texts of the optimization harness are approved as they are. This part of the work waits for the answer, and it is needed before the runs whose results count. The run on Lanai keeps the old text in any case.

- The description now: "Shows its size in bytes, how many instructions it runs, the names of the rules that the compiler used for it, and the names of its functions. The size and the instructions include the library functions that the program needs, the names do not."
- The new one: "Shows its size in bytes, **how many cycles it takes,** how many instructions it runs, the names of the rules that the compiler used for it, and the names of its functions. The size, **the cycles** and the instructions include the library functions that the program needs, the names do not."
- The answer gets the field `cycles` beside `instructions`. It is empty if the program was stopped at its limit. The number comes from the same simulator as the measurements of a submission.
- a) (recommended) Both harnesses show cycles, with one tool and one text. Submissions of an optimization are judged by cycles too.
- b) Only the selection harness. Then there are two descriptions and two forms of the answer.

**Q582 to Q587: how do agents see where the time goes?** Two later pieces of [the answers about where the time goes](decisions.md#harnesses-for-the-llm) (Q283, Q428 to Q432) wait for this. Q583 and Q584 block most of the second piece, and Q585 blocks the third. The first piece, marks in the compiler behind a hidden option, has started. Only one function of it needs an answer (Q587). No run waits. The facts come from a planner that read the code. Nothing was tried in a compiler yet.

**Q582: the second number of a `combine` rule.** Q431 gives a rewrite a second number: the cycles of what came from it. A `combine` rule also changes the program, but before instructions are chosen, so its number is harder to get.

- a) (recommended) First, the answer says "not known" for these rules. The third piece adds the number.
- b) The first piece already does it. LLVM's own later rules can blur it then.
- c) Never.

**Q583: when are the shares measured?** All programs and the library must be compiled once more, and running them takes about 1.7 times as long as normally (measured in the review of the part that counts cycles). Measuring one submission took 10 to 19 seconds in the last runs (medians), with most programs stored. For this, nothing is stored, so it takes longer. How long is not measured.

- a) (recommended) In the background after each accepted change, and only while no submission waits. Until then, agents see the old numbers and how many accepted changes are newer. No submission gets slower, and no agent waits.
- b) At the first question after a change. That agent waits.
- c) Once in each round.

**Q584: where do agents see the shares?**

- a) (recommended) In a new tool, with the largest share first, and as a field in `list_rules`.
- b) Only in `list_rules`. It has the order of the rule file, and at most 10,000 characters in each answer.
- c) Only in `overview`. But only the orchestrator has it, and Q283 wants the answers for agents too.

**Q585: with which form of the program is a pattern compared?**

- a) (recommended) With the form just before instructions are chosen. If LLVM or a `combine` rule has replaced the pattern before that, its share is 0%, and the answer says that this can be the reason.
- b) With the form before these changes. It is closer to the C code, but the cycles can hardly be assigned to it.

**Q586: four details.** I recommend yes for all of them.

1. A rule "occurs in a group" if at least one of its instructions ran there.
2. A pattern can have at most 4 levels. This is how deep the compiler looks for a rule. Areas allow only 2.
3. An agent may also ask about patterns outside its own area, because it sees the shares of all rules anyway (Q432).
4. The line for copies, spills and the stack pointer also has the registers that a function saves at its start, copies because an instruction needs the same register twice, and the code of long jumps.

**Q587: what belongs to a rewrite's second number?** Q431 says "the cycles of what came from it". An example is a rewrite of `x * 5` to `x + (x << 2)`, where the program loads `x` from memory. The compiler writes the load while it writes the result of the rewrite (read in the code). How often this happens in programs is not checked. One function of the first piece waits for this, and its author builds the rest meanwhile.

- a) (recommended) Only instructions that do at least one operation of the rewrite's result, and the copies they need. Here these are the shift and the addition. If one instruction does such an operation and the load together, it counts too.
- b) Everything that is written inside, so the load counts too. This is simpler. But a rewrite at the top of a large expression then gets nearly all of its cycles, also those that would be there without it.

**Q591: is a rule worse if it overwrites one of its operands?** No work waits for this now, but it should be decided before the next run on Lanai or ARM. It changes [the order of rules](decisions.md#rules-that-change-less) (Q164 to Q168), which the compiler, the search and the comparison of costs share.

Lanai can do a `select` with `SEL`, which writes a new register, or with a conditional addition, which overwrites one of the two values. Both have the same cost: cycles, additional registers, bytes and flags (printed by the tool). So the search took the one that it found first, the conditional addition, in all 74 rules. With `SEL` instead, Lanai's programs go from 1.35 to 1.30 times Clang's cycles at `-O2`, about 4% faster ([measured](harnesses.md#the-fifth-real-run-lanai) on 1 January 2027, with rules that are not proved). The likely reason is that LLVM must copy the value first if the program still needs it. Only Lanai (111 rules) and ARM (119) have rules that overwrite an operand. On RV32IM and OpenRISC, nothing changes. ARM is not measured, and often has no other instruction.

First part: where does it count?

- a) (recommended) Directly after the cycles, before the additional registers. A copy costs a cycle, and an additional register often costs nothing.
- b) As the last point before the order of the file. This is the smallest change and is enough for `SEL`. But a rule that overwrites an operand still wins against one that needs an additional register.
- c) Not at all. Then somebody has to find each such case.

Second part: what happens with the rules that exist?

- a) (recommended) The search runs again for Lanai and ARM, without an LLM, only for the operations with such rules. Every new rule is proved as always. They become the start of later runs, after a measurement. The finished runs keep their rules and results, and the documents say which order they had.
- b) Only new searches use the new order.

**Q592: should the tool warn about every rule for an operation that becomes a library call?** Nothing waits for this. Lanai has no instruction that multiplies. Without a rule for `mul` of any two registers, LLVM makes a library call of each multiplication before rules are chosen, so a rule for `x * 10` has no effect. For `combine` rules, the tool warns about this ([Q362](rules.md)). For `select` and `rewrite`, it does not. In the first run on Lanai, two areas worked on such rules: 3 of 13 submissions and 21% of the tokens. Two submissions with 58 rules were accepted. The search also adds 111 such rules on Lanai ([Q477](decisions.md)).

- a) (recommended) The same warning for all kinds of rules. It refuses nothing, and a later rule for any registers makes them useful.
- b) Refuse such rules.
- c) Multiplications by a constant reach the rules if one fits. This would make these rules useful. But it changes the generated compiler, and the gain is not measured. If you want this, I would measure it in a small trial first. It can also come after a.

**Q589: does the better check of flags also hold for conditions that are always or never true?** Only the merge of [Q559 c](decisions.md#what-llvm-asks-about-the-processor) waits for this, and no run. Q559 was about loads and stores on Lanai: some of their operators read the carry flag, and the check learns which ones do. Its author found on 1 January 2027, with a test, that the same is true for Lanai's conditional instructions, for example `SEL`: with the conditions `t` (always) and `f` (never), their description reads no flag. Of the eight ISAs, only Lanai has such names. ARM's "always" is not among the names of its conditions.

- a) (recommended) Yes, the same rule for every operand that has names: if the description reads no flag with this name, the instruction needs no earlier one that sets it. Nothing is special for one ISA, and every rule still needs its proof. The prover gives a flag that nothing has set any value, so a rule that depends on it cannot be proved.
- b) Only for the operators of loads and stores. This needs a special case in the check, and refuses a few right rules that are hardly useful.

**New from the first run on Lanai:** two agents wanted rules for loads and stores that add two registers, and the check refused them because of the carry flag. So a and b of the first part both help there, and the run could have found more with the better check.

**A second part: may a test allow exactly one kind of undefined value?** LLVM's description of such a load lists the carry flag for all operators. If nothing has set the flag before, LLVM's own checks should require the mark `undef` for it (read in LLVM's source, not tried). But in the machine code of all test programs, [our test](testing.md) refuses every `undef`, because proved rules rely on the fact that no instruction reads an undefined value. So 24 of Lanai's 60 `mc` tests fail with the better check at the moment. All failures that the author saw are of this kind, but what comes after that point in these tests is not tested yet.

- a) (recommended) The test allows only this: the mark `undef` for a flag, in an instruction whose printed operator reads no flag according to the ISA description. Every other `undef` still fails, also this one in an instruction that adds with carry. So the test also checks that these marks are right, and two deliberate mistakes must show that.
- b) The compiler leaves the flag out of such an instruction. The test stays as it is, but it could not notice if a flag were left out wrongly.
- c) The better check is not merged. Then the exception of Q559 b stays.

**Q590: do the checks of the warning "it is never used" get a time limit for each answer?** Only the merge of this part (Q348 and Q384) waits, and no run. Measured on 1 January 2027 on the busy server, with the rules of stage 4:

| ISA | Warnings today | Wrong today, because the rule is needed | One check |
|---|---|---|---|
| RV32IM | 106 | 14 | 0.6 to 1.2 s |
| OpenRISC | 83 | 11 | 0.3 to 0.7 s |
| Lanai | 89 | 7 | 0.6 to 1.3 s |
| ARM | 189 | 2 | 5.6 to 11.6 s |

The agent waits for these checks. As decided (Q384), only new warnings are checked, usually a few in each answer. But one submission can have 50 rules. If all of them got a new warning on ARM, the agent would wait about 6.5 minutes (calculated, not seen in a run).

- a) No limit, as decided. Every new warning is checked.
- b) (recommended) After 30 seconds in one answer, no further check starts, and the other new warnings come without a check, as today. They can be wrong, but `remove_rule` still checks every removal. The 30 seconds are a guess and a setting.
- c) Do not build it.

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

**Q576: how do the optimizations that have already ended get their files?** These are `first` on RV32IM, OpenRISC and ARM, and `second` on ARM.

- a) (recommended) A new command `vb final-rules RUN/NAME`. It proves all rules again with today's prover, and works also if the compiler or the simulator has changed since then (Q454 refuses this for `--continue`), because it measures nothing. It uses no LLM. After Ctrl-C or an error it refuses.
- b) Only `--continue` with the same versions. Then old runs get no files, unless somebody builds the old version again.

With both, one risk stays: if today's prover refuses an old rule that was proved, the log of the run says so for good. So the coordinator tries it on a copy first.

**Q577: what if a rule of an optimization is contradicted later?** For selection runs, [the line in `ISA.proofs` is replaced at once](decisions.md#stored-proofs) (Q317).

- a) (recommended) The same, in the files of all optimizations of this run that have the rule.
- b) Only in the files of the run and of the optimization that finds it. Then `vb generate` still accepts the rule from the other files.
