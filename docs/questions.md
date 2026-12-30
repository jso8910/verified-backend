# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q274: small details of the run with only the search

**Waits for it:** the merge of `vb run search`, from tonight. The writer chose these details, and [the decision](decisions.md#the-search-inside-a-run) does not cover them. Checked in the code and documentation of the branch `search-in-run` (commit 5c327310).

1. **Options.** `vb run search ISA RUN [--continue] [--seconds LIMIT]`. `--continue` goes on after a stop. `LIMIT` is the solver's time for one rule, in the search and in the proofs after it. Without it, 60 seconds.
   - **a (recommended):** so. The 60 seconds are only for now: after measuring, you decide the limit anyway.
   - **b:** `--seconds` must always be given, as for `vb prove`.
2. **The report** is printed, and is also in `report.txt` beside the log of the run.
   - **a (recommended):** so.
   - **b:** only printed.
3. **A found rule is proved a second time before the run takes it.** If this takes longer than the limit, the rule is left out and named. When a run continues, a proof gets a second and third try with twice and four times the limit.
   - **a (recommended):** only one try here. The decision says that a rule that is not proved in time is left out. In the measurements with toymin, the slowest proof took 21 seconds.
   - **b:** also twice and four times the limit. Fewer rules get lost on a busy computer, but a run can take longer.
4. **If the second proof says that a found rule is wrong,** two answers contradict each other, so the solver or our code has a mistake.
   - **a (recommended):** the run ends for good, as when a run continues. Nobody uses its rules before the cause is found.
   - **b:** only this rule is left out and named, and the run goes on.

The next one is Q275.
