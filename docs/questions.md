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

### Q275: a refusal when the sentence of Q272 is not exactly true

**Waits for it:** the merge of #70, from tonight. #70 changes what agents are told, so the first full run waits for it too.

If a submission also has a rule for none of the agent's entries, [the decision](decisions.md) is: "`sub` is for none of your entries. The submission is refused for the same reasons without it." In two cases, the second sentence is not true. The writer of #70 read this in the code (`try_change` in crates/harness/src/run.rs, commit a34d4816), and I have not checked it myself:

- The rule causes one of the problems itself, such as an endless loop, and another problem stays without it.
- Its name is also taken, and something else is wrong too. Without the rule, the problem with the name is gone.

What should the refusal say there?

- **a (recommended):** only the first sentence, "`sub` is for none of your entries", beside all other problems. This says only what is certain, as Q272 wants, and needs no new text.
- **b:** also a new sentence: "Without it, the submission is still refused, for the other reasons."
- **c:** the sentence of Q272, although it is slightly wrong there.

### Q276: details of proofs with unknown values and cases

**Waits for it:** the merge of the second piece of [the proof steps](harnesses.md#intermediate-steps). No run waits for it. The writer chose these details. A reviewer checked each in the code (branch `proof-unknown`, commit 9645dd29) and found none that can prove a wrong rule. The review itself still goes on.

1. **Four restrictions.** Each only refuses something, and the answer names the reason:
   - no case inside a case
   - `fact`, and steps that are for all cases, stand above the first `case`
   - no `unknown` and no `case` inside a `fact`
   - An instruction can have a requirement, such as "the divisor is not 0", which must be shown before its result means anything. If the condition of a case is about the result of an instruction, no case helps to show requirements.
   - **a (recommended):** keep them, until an agent in a run really needs more.
   - **b:** build cases inside cases now too.
2. **With an unknown value, the built-in fact about division is not used by itself.** The question without steps still has it, and an agent can name it with `use` (Q260, not built yet).
   - **a (recommended):** so. [The form](harnesses.md#intermediate-steps) says that only the agent's facts are known about an unknown value.
   - **b:** always add it. It is true, but it can make the solver slower.
3. **A plain number is never replaced by an unknown value.** The form says that a part is replaced "wherever the solver shows that it is equal", so this differs from its text.
   - **a (recommended):** numbers stay. The solver then knows more, and only true things, so it can prove more and nothing wrong. A number can also be the number of a register, which must not be replaced.
   - **b:** replace numbers too, as the text says.

### Q277: details of choosing the hidden half

**Waits for it:** the script that chooses the hidden half of the benchmark, and so the first full run. The merge of #74 does not wait. Nothing has been chosen, and no seed exists. The numbers come from the measured lengths and the list of groups in #74 (commit d1ae79f4), and I calculated them again myself.

1. **What is the length of a group?** [Q271](decisions.md) only says "sorted by length". It matters: of the pairs that a and b give, only 3 are the same.
   - **a (recommended):** for each program, the geometric mean of its executed instructions over all ISAs and both levels. Then the geometric mean of the group's programs that count. The benchmark's own mean combines programs in a group in the same way.
   - **b:** the same, but with the smallest number of each program instead of its mean.
2. **Two groups have no neighbour,** because 25 integer groups and 7 floating-point groups are left. The 4 groups that have only slow programs are paired with each other, as decided.
   - **a (recommended):** the longest group of each kind is left over, and these two form a pair. Both halves then have 18 groups, and each has 3 to 5 of the 8 floating-point groups.
   - **b:** chance decides for each of the two separately. The halves can then have 17 and 19 groups.
3. **The measured lengths go into git,** in `tests/benchmark.txt`: the smallest, largest and mean number of instructions of each program. Everybody can then see which groups form a pair, but not which one is hidden.
   - **a (recommended):** yes. The script needs them, and anybody can check the limits. The method is public anyway.
   - **b:** the script reads them from a file outside of git.
4. **The block against opening the secret file by accident.** The blocks for the unseen ISA work only inside the repository, and this file is outside.
   - **a (recommended):** the folder `~/.local/share/verified-backend-hidden-half/`. The file's first line is a warning. It has no permissions at all, so `cat`, `grep` and an agent's Read fail until somebody runs `chmod` on purpose. Also a line in AGENTS.md. You could also forbid Read for this folder in your settings of Claude Code: no agent changes these, and nobody has tested such a rule here.
   - **b:** only the warning and the line in AGENTS.md.
   - Limit of a: it stops accidents, but not somebody who wants to read the file, because all agents use your account.

The next one is Q278.
