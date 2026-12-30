# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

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
