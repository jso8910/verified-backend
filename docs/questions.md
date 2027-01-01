# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q627.

**Q621: may LLVM also move floating-point constants that are loaded from memory to their uses?** This is about Q610, calculating constants again. You chose the variant DFk, in which `Localizer` moves constants to their uses, "except those that are loaded from memory". But the trial only made this exception for whole numbers and addresses, not for floating-point constants. Nobody noticed this before you decided. So the numbers that you saw include moved floating-point constants, and the text that you approved says that they stay. Of the real ISAs, this matters only on ARM, because the others do not load constants.

| ARM, change against today's compiler | Cycles at `-O2` | Bytes at `-Os` |
|---|---|---|
| a) all programs | -3.5% | -4.5% |
| b) all programs | -3.7% | -4.9% |
| a) only floating point | -3.7% | -1.4% |
| b) only floating point | -4.8% | -3.6% |

- a) No constant that is loaded moves, as the text of Q610 says. This is what is built now.
- b) Floating-point constants always move, as in the trial. A load can then end up inside a loop.

**Recommended:** b. It is better in both numbers, and it is what the approved numbers were measured with. It is a small change.

**Source:** the author's measurements with the rules of stage 4. I have read in both versions of the code that they differ in this way. A measurement on ARM that changes only this gives exactly the numbers of b, so it is the whole difference.

**Waits:** the strict review and the merge of this change. Everything else about it goes on, and the nine runs do not wait.

**Q619 and Q620: two points from the strict review of [#172](https://github.com/jso8910/verified-backend/pull/172)** (three gaps about rules that were called proved and later wrong, Q604 to Q606). Nothing waits for them: #172 can be merged without the answers. None of the nine runs is affected, because they do not use `--from`, and so far nobody has found a contradiction in one of them.

**Q619: does a start with `--from RUN/OTHER` also refuse if another optimization has called an accepted rule of `OTHER` wrong?** Such a start takes the rules that `OTHER` had accepted when it stopped. The start checks contradictions about rules of `RUN` (Q483), and `--continue` checks also those about accepted rules (Q605), but this start does not. The reviewer tested it: the start works, and the end refuses to write the rules. So the whole budget could be used up for nothing. No file says "proved" by mistake.

- a) Yes, before any agent works, with the same check as `--continue`.
- b) No. It is only documented.

**Recommended:** a. It is a small change with an existing check, and it only refuses what would be refused at the end.

**Q620: does `vb prove` also ignore the names of values when it compares an old answer with a new one?** By Q606, names do not count "everywhere where contradictions are compared". `vb prove` still counts the name of the rule and those of its values, because the file with old proofs (`ISA.proofs`) has only a hash of each old rule, not its text (from the reports of the author and the reviewer, who read the code). So if somebody renames a value and the prover then gives another answer than before, `vb prove` does not say that the answers contradict each other. The new answer counts in any case, so no wrong rule is used. Only the hint about a mistake in one version of the prover is missing.

- a) It stays so, and the documents name this exception.
- b) The file also gets a hash of the rule without names. All stored proofs are then written again once.

**Recommended:** a. Rules in files are rarely renamed without another change, and in the runs, where agents choose the names, #172 already compares without them.

**Q622: after how many steps does the search for circles give up, and what do agents see then?** A new set of rules is refused if its rewrites can lead back to each other without an end. This search has the limit of all searches, 1,000,000 steps for each call (Q367). On Lanai, one submission of three rewrites for `mul` ran into it: no answer after 172 minutes. Since Q579, a check ends after 10 minutes, so such a submission now ends with "no answer". If the search gives up, this counts as "no circle" today, and nobody hears of it.

A missed circle never makes a wrong program. The compiler does not count a way that goes in circles, and it has its own limit of steps. So at worst, compiling takes longer, code is slower, or a program ends with a clear error.

What was measured: no call in our real rule sets needs more than 1,250 steps, and none of these sets has a circle.

| Limit | 20 Lanai runs with a circle | 86 random sets with a circle | The Lanai submission |
|---|---|---|---|
| 1,000 | 5 missed | 5 missed | 39 s |
| 3,000 | none missed | 2 missed | about 2 minutes (calculated) |
| 10,000 | none missed | none missed | 6.5 minutes |
| 1,000,000, as now | not measured | not measured | no answer after 172 minutes |

- a) 3,000 steps. If a call gives up, the answer has a warning with the name of the rewrite: nobody knows whether it ends.
- b) 10,000 steps, with the same warning.
- c) The limit stays, with the same warning.
- d) As a or b, but the submission is refused instead of a warning. This is stricter, and can also refuse good rules.

**Recommended:** a. Because of the warning, a missed circle is not silent any more, and a check with such rules keeps time for its other parts. The author of the measurement recommends b, because it missed none.

**What is not known:** most sets were only searched up to 10,000 steps, so there can be circles that need more. The times are rough, because other programs ran too. On ARM, a lower limit does not help: there, few steps have very slow questions to the solver (428 s with at most 361 steps in a call).

**Source:** the report of the measurement of 1 January 2027, with the rules of all eight ISAs and of the runs until now. What a missed circle does is from the code and [the decisions about costs](decisions.md#choosing-by-the-cost-of-whole-expressions).

**Waits:** only this change. The nine runs use the version that they started with.

**Q623 to Q625: how a finished run takes the better rules of a new search.** You decided that they become a later part of the run, and that only old rules are replaced for which a better one was found (Q607, Q608). This is being built now, as a command of its own. Three cases are not decided. They are about what counts as proved, so I don't choose.

**Q623: what happens with an old rule that today's prover refuses, if the new search finds nothing better?** On Lanai, this is `value_sli.2`: it cannot hold every address, which the prover only notices since Q420. By Q608, it stays. But then the command cannot prove all rules again, so it can never work for `stage4-lanai`.

- a) The command gets the option `--search-again value_sli.2`, as [the start of an optimization has it](decisions.md#starting-and-continuing-an-optimization), with the same conditions (Q569, Q570). This rule is then replaced too, and its old "proved" does not count any more in this run.
- b) The command refuses for Lanai.

**Recommended:** a. You have already decided the same for this rule and optimizations.

**Q624: what happens if today's prover calls one of the new rules wrong, although the new search had proved it?** In both options, no rule is written. The same holds, without any contradiction, if a proof only takes too long.

- a) Only that. The run can be used as before.
- b) The log of the run also gets the contradiction, and nobody can start from this run any more, as you decided for the new rule of `--search-again` (Q572).

**Recommended:** b, the stricter one. Such a case means that one version of the prover is wrong, so somebody should look at it first.

**Q625: does a contradiction about a replaced old rule still stop the run?** The older optimizations of the run still use the old rules, for example the first one on Lanai.

- a) Yes, as now, for all replaced rules except the one of Q623.
- b) No, as for a rule that an agent has replaced during a run.

**Recommended:** a, the stricter one.

**Source:** the author's reading of the logs and the code. I have checked that the log of Lanai's first optimization names `value_sli.2` as searched again, and what Q569 to Q572 say. Whether ARM has such a rule is not checked.

**Waits:** the last part of this change. It starts with the strict options where they exist (Q623 b, Q625 a), and with Q624 a. The nine runs do not wait.

**Q626: may a rule change a flag that a function must restore?** [docs/rules.md](rules.md) says no, for registers and flags. But the rule check allows it for flags (`check_steps` in `crates/rules/src/check.rs`). **No rule and no run so far is affected:** RV32IM has no flags, and on ARM, OpenRISC, Lanai and all toy ISAs, every flag may change in a call. It would only matter for a new ISA with such a flag.

- a) No: the check refuses it, as the document says. This is one line and a test.
- b) Yes: the document changes. But first somebody has to show that the generated compiler saves such a flag at the start of a function and restores it at the end.

**Recommended:** a, the stricter one. It costs nothing on today's ISAs.

**Source:** an agent that writes tests found it. I have read the check, the document, the ABIs of the four real ISAs in `isa-spec`, and where the toy ISAs set this. Whether LLVM could save a flag is not checked.

**Waits:** nothing.
