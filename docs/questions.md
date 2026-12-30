# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

Q270 is the most urgent: the first run waits for its points 1 and 2.

### Q270: six details of the search inside a run

**Waits for it:** points 1 and 2 block the run with only the search, from today. Points 3 to 5 block the first full run, from about 31 December. The planner of this task found all numbers here in the logs of the measurements of 30 December.

[Decided](harnesses.md#the-search-runs-first): before any agent starts, the tool searches for rules itself and proves them. The agents get what is left.

1. **Which of the found rules does the run take?** On six ISAs, the search found 337 to 769 proved rules for one operation. About half of them on four of these ISAs, and a third on OpenRISC, are for a single constant, such as `if c == 0`.
   - **a) All rules for one operation.** Larger patterns are only counted in the report. A rule that is not proved in time, or that the check of `vb generate` refuses, is left out and named, and the run goes on.
   - b) Also the larger patterns, about 2,080 on ARM. They belong to no entry of the work list.
   - c) Only as many as cover the entries. Then most rules for single constants are missing, which can make code faster.
   - **Recommendation:** a, unless the first measurement shows that a run with so many rules is too slow. Then I ask again.
2. **Which command starts it, and what does its end mean?**
   - **a) `vb run search ISA RUN`.** It ends the run for good and writes its rules and a report. A later run with agents searches again itself, as decided.
   - b) An option of the run with agents, `vb run selection ... --only-search`. Agents could then continue the same run.
   - **Recommendation:** a.
3. **What is "a related instruction" for an optional entry?** [Decided](decisions.md#details-of-the-selection-harness): agents get an optional entry only if the search finds one. If the search proves a rule for all cases, the entry is covered, and nobody needs to work on it.
   - **a) An open entry gets an agent** if an instruction does the same only for certain numbers, if the solver did not decide about one in time, or if a found rule was left out.
   - b) Also if only a larger pattern was found for it.
   - **Recommendation:** a.
4. **What does the short time limit for each entry count?** Today there is one for each proof (60 s), and one of 30 minutes for the pairs of each kind of pattern. But nothing limits all proofs for one pattern together: 30 of them that stayed undecided took about 32 minutes on ARM.
   - **a) One limit for all proofs of one pattern,** as a setting. What it stops is listed as undecided. I propose the number after measuring.
   - b) No new limit.
   - **Recommendation:** a.
5. **`search_sequence`, the tool with which an agent searches by itself:** what does it take and answer, and does the first full run wait for it?
   - **a) It takes a pattern** as in a rule, and optionally instructions with `?` for unknown operands. It answers with at most five proved rules, and names what was not decided. Only `submit_rule` adds a rule. **The first full run does not wait for it:** the search at the start has tried the same sequences for every entry already, and the prompt says that this tool is not built yet.
   - b) The same, but the first full run waits for it.
   - **Recommendation:** a.
6. **If a run continues with another version of the tool or of Z3, it searches again** (decided). May this second search add rules?
   - **a) Yes, but only for entries that are still open.** It never removes a rule.
   - b) No.
   - **Recommendation:** a.

### Q268: may a run keep the solver's answers about the work list?

**Waits for it:** nothing. It should be answered before the first full run, because a run calculates the list after each submission.

The [work list](work-list.md) asks the solver whether the rules cover each entry. A faster version is being reviewed ([#72](https://github.com/jso8910/verified-backend/pull/72)): the list of ARM took 18 to 21 s and takes 6 s now, nearly all of it for 62 questions to the solver (measured by its author). Most questions are the same after the next submission.

- **a) The run keeps the answers** while the program runs. The key is the whole question, so an answer is only used for exactly the same question. An answer that came too late is not kept. The author estimates less than a second for the list of ARM, plus the time for new questions.
- b) Only the entries that a submission touches are checked. That needs a rule for which entries these are, and a mistake in it would hide a gap.
- c) It stays as it is.

**Recommendation:** a.

### Q269: may `vb work-list` read the stored proofs?

**Waits for it:** nothing.

Before `vb work-list` shows the list, it asks the solver for each rule whether its result may be in the stack pointer. That took 14 to 26 s on ARM in each call (measured by the author of #72). The [stored proofs](prover.md#stored-proofs) have this answer already.

- **a) It reads them,** if they are valid, like `vb generate`. It asks the solver only about the others.
- b) It stays as it is.

**Recommendation:** a.


The next one is Q271.
