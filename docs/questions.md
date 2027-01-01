# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q622.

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

**Source:** the author's measurements with the rules of stage 4. I have read in both versions of the code that they differ in this way. That this is the only reason for the different numbers is not shown yet: a run on ARM that changes only this is on the server.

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
