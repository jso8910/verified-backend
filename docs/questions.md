# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q621.

**Q619 and Q620: two points from the strict review of [#172](https://github.com/jso8910/verified-backend/pull/172)** (three gaps about rules that were called proved and later wrong, Q604 to Q606). Nothing waits for them: #172 can be merged without the answers. None of the nine runs is affected, because they do not use `--from`, and so far nobody has found a contradiction in one of them.

**Q619: does a start with `--from RUN/OTHER` also refuse if another optimization has called an accepted rule of `OTHER` wrong?** Such a start takes the rules that `OTHER` had accepted when it stopped. The start checks contradictions about rules of `RUN` (Q483), and `--continue` checks also those about accepted rules (Q605), but this start does not. The reviewer tested it: the start works, and the end refuses to write the rules. So the whole budget could be used up for nothing. No file says "proved" by mistake.

- a) Yes, before any agent works, with the same check as `--continue`.
- b) No. It is only documented.

**Recommended:** a. It is a small change with an existing check, and it only refuses what would be refused at the end.

**Q620: does `vb prove` also ignore the names of values when it compares an old answer with a new one?** By Q606, names do not count "everywhere where contradictions are compared". `vb prove` still counts the name of the rule and those of its values, because the file with old proofs (`ISA.proofs`) has only a hash of each old rule, not its text (from the reports of the author and the reviewer, who read the code). So if somebody renames a value and the prover then gives another answer than before, `vb prove` does not say that the answers contradict each other. The new answer counts in any case, so no wrong rule is used. Only the hint about a mistake in one version of the prover is missing.

- a) It stays so, and the documents name this exception.
- b) The file also gets a hash of the rule without names. All stored proofs are then written again once.

**Recommended:** a. Rules in files are rarely renamed without another change, and in the runs, where agents choose the names, #172 already compares without them.
