# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q569.

**Q568: four cases in the comparison of a run with its log that [Q567](decisions.md#a-run-uses-only-its-own-rules) does not name.** `vb breakdown` compares the rule files of a run with its log. Only the merge of this check ([#152](https://github.com/jso8910/verified-backend/pull/152)) waits for the answer, since 31 December 2026, 23:01. It is needed before a run whose results count. The facts are from the review of #152, which tried cases 1 to 3 with the built tool, and from the report of its author.

1. **The same rules, in another order.** The order of the file decides between two rules that are equal in everything else ([the whole order](decisions.md#rules-that-change-less)). So another order can be another compiler. With the rules of OpenRISC's stage 4 in another order, the check noticed nothing, although the generated compiler was different.
   - a) Another order is an error, like a changed rule (recommended). All 7 selection and search runs of stage 4 still match.
   - b) The order is not compared.
2. **An optimization run.** It writes no rule files yet, so nothing can be compared. At the moment, the output does not say so. Q567 already decides that it must say so, and that the result does not count as final. Open is only the exit code.
   - a) No error code (recommended). Otherwise every evaluation of an optimization ends with an error, although nobody made a mistake.
   - b) An error code, as for a finished selection run whose files are missing.
3. **There are files, but the log has no line about writing them,** and the run has not finished. A run always logs this line before it writes. So the log is incomplete, or the files are from somewhere else.
   - a) Say so at the top, and end with an error code (recommended).
   - b) Say that the run has written no files yet, without an error code, as the code does now. That is not true in this case.
4. **The run has not finished, and the log says that it wrote files, but they are missing.**
   - a) The same as for a finished run: say at the top that the origins were not checked, and end with an error code (recommended, and what the code does now).
   - b) Only say it, without an error code.
