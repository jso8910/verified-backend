# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Two smaller questions: Q382 and Q383

**Q382: What if a `vb prove` works on the files of a run while the run replaces them?** **Waits:** nothing tonight. It is needed before the runs whose results count in the end. Reviewing [#107](https://github.com/jso8910/verified-backend/pull/107) showed the gap, and a test confirms it: the run finds that two answers about a rule contradict each other, and marks the file with the proofs. Then `vb prove` saves its older proofs, and the mark is gone. The log of the run keeps the contradiction. This only happens if somebody proves the files of a run that is not finished.
- **(a)** The run takes the lock of the file too. While a `vb prove` works, the run writes nothing and shows an error, and can try again.
- **(b, recommended)** `vb prove` checks before each save that the rule file is still the one that it has locked. Otherwise it saves nothing and fails. So a run never fails because of somebody's `vb prove`. A very short time between the check and the save stays open.
- **(c)** It stays, and the documentation names it as a known gap.

**Q383: Does somebody check what an agent could have seen in the test file for unseen ISAs?** **Waits:** nothing. This question needs the designer's own message to the coordinator. The writer of `compile` opened parts of `crates/cli/tests/unseen.rs` and edited it, and does not remember whether they said anything about the unseen test ISA itself (newest row in [the log of exceptions](decisions.md#log-of-exceptions)). The file is outside the protected folders. The writer knows of no change to the tool because of it.
- **(a, recommended)** The designer looks at the file and tells the coordinator only whether it has details of the ISA, but not which ones.
- **(b)** An agent that does nothing else reads the file and answers only yes or no.
- **(c)** Nobody checks, and the log says "not known".

## The warning about rules that are never used: Q384

**Q384: How often is this warning checked, now that the time is known?** **Waits:** nothing tonight. The first runs of stage 4 use the warning of today. Q348 a says that the warning "it is never used" only comes if the work list stays as good without the rule, and that the time is measured first. An agent measured it on 31 December, on this computer while other work ran: one check takes about 0.7 seconds on toymin, 0.4 on OpenRISC, and 5 on ARM, at most 9. The hand-written rules have 6, 15 and 19 such warnings, so checking all of them takes about 4, 6 and 110 seconds. RV32IM and Lanai were not measured. A warning that is wrong today does little harm: `remove_rule` makes the same check, and refuses if an entry needs the rule. But an agent can waste calls on it.
- **(a)** After each change, all warnings are checked. They are always right, but an answer on ARM can take up to two minutes longer.
- **(b, recommended)** Only the warnings that are new in an answer are checked. On ARM that takes 5 to 9 seconds for each, and there are usually few. `work_list` shows the remembered result, which another change can make outdated. That does little harm, because `remove_rule` always checks again.
- **(c)** All are checked, but for at most 5 seconds in one answer. A warning that was not checked is left out. On ARM, agents then often don't hear about a rule that is really not needed.
- **(d)** The warning stays as it is today.

## The search for the cheapest instructions: Q385 and Q386

**#112 waits for both.** Its corrections are built with the recommended answers, and are not merged before you answer. The next parts of the cost search follow after that. The runs of stage 4 don't need them. Another answer is one small change. The measurements come from the agent that corrects #112, and I have not repeated them.

**Q385: What counts as one step for the limit of 1,000,000 steps?** Q367 a decided the number, but not what a step is. The limit stops the search in the tool when rewrites make expressions grow without end. The entry then stays undecided, and never gets a wrong cost.
- **(a, recommended)** Each operation that the search looks at, and each rule that fits there and is tried. With rules made to grow, each search ended after at most 10 seconds, and all of them together needed at most 0.88 GB of memory. The limit is reached earlier than with b, so an entry can stay undecided more often. No measurement says yet whether that happens with real rules.
- **(b)** Only each operation. The same kind of test then ran into the memory limit of 4 GB. Its data was also stored less compactly at that time, so not all of the difference comes from the way of counting.

**Q386: What does a `select` or a comparison cost if rewrites only turn it into another one and back?** Example: one rewrite turns `a < b` into `(a < b) ? 1 : 0`, another one turns that back, and no rule writes either of them. Q374 a says that the last resort counts, which is a branch and a copy, but not whose. No real rules with such a circle are known, but nobody has searched for them yet.
- **(a, recommended)** Each operation takes its own last resort. The result does not depend on where the search starts, and the compiler needs nothing new.
- **(b)** The cheapest last resort in the circle counts for all of them. This can be cheaper. But then a rewrite can lead to a last resort, and the compiler must do exactly the same.

The next one is Q387.
