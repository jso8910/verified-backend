# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Q302: How much of a proof's time limit may the check of its cases use?

**Waits from now:** the merge of the correction for unknown values and cases in proofs, and after it the writer of the rules for `combine`.

An agent can split a proof into cases with [steps](harnesses.md#intermediate-steps), for example `x < 0` and `x >= 0`. The prover must then check that no case is missing. This check and the rule itself share one time limit.

- **(a, recommended) The check gets at most half of the limit.** What it does not use goes to the rule. If it needs more than half, the rule counts as "unknown", also a correct one.
- **(b) The check may use the whole limit.** Then nothing may be left for the rule, and a wrong rule can be reported as "unknown" instead of "wrong", without the example that shows the mistake.
- **(c) The check gets a limit of its own** beside the rule's. Then one rule can take longer than `--seconds` says.

With none of them, a wrong rule counts as proved. The author of the correction chose (a) without asking, so it is in the branch, but not on main. The number is not measured. The author says that checking 51 cases took 8 ms in one trace, and knows no correct rule that needs half of the limit. Claude did not check these two statements.

## Q303: Should the log of a run say which entries the search covered?

**Waits:** the breakdown of a run ([#83](https://github.com/jso8910/verified-backend/pull/83)), which is in review. No run waits for it.

Before the agents start, a run searches for rules without an LLM. The log has the rules that were found, but not which entries of the work list they cover. So the breakdown says "not known" for each entry until an agent changes it. After a run with only the search, it says so for all entries. This comes from the report of the breakdown's author.

- **(a, recommended) The harness writes the state of each entry to the log** when it takes the rules of the search. The breakdown then only reads the log, as for everything else.
- **(b) The breakdown calculates the states from the rules.** This can start the solver again, so the breakdown can take long, and could differ from what the run saw.
- **(c) It stays "not known".**

The next one is Q304.
