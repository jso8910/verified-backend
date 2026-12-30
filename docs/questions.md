# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

**Q176 and Q177 wait for B6,** which chooses the visible programs. Nothing waits for them now. Both are about [the size of the factors of ARM's multiplications](decisions.md#costs-of-instructions): a comparison of two rules uses "the average cost in the visible benchmark programs, rounded". A first measurement used all of Embench, at `-O2` and `-Os`, with our hand-written rules. It gives the average number of cycles that depend on the factor (`m`, from 1 to 4). All 38 programs gave the right results in the simulator and in QEMU. The numbers come from the agent, with a table in `target/factors.tsv` of its worktree.

| | `mul` | `mla` | `umull` | `umlal` | `smull` | `smlal` |
|---|---|---|---|---|---|---|
| Every multiplication counts the same | 1.93 | 1.00 | 3.25 | never runs | 4.00 | never runs |
| Every program counts the same | 2.17 | 1.00 | 3.40 | never runs | 4.00 | never runs |

### Q176. What does "average" mean there?

- **a. First the average inside each group of similar programs, then every group counts the same (recommended).** The geometric mean of the benchmark [works this way too](decisions.md#test-programs), so one program with many multiplications does not decide alone. This is not calculated yet, because the groups do not exist.
- **b. Every program counts the same.**
- **c. Every executed multiplication counts the same.** Then a few programs decide nearly alone.

In this measurement, b and c give the same rounded numbers.

### Q177. What counts for `mla`, `umlal` and `smlal`?

No real program runs them with our rules: `umlal` and `smlal` appear in no rule, and `mla` only in a test rule that multiplies by 1. Rules of an LLM may use them.

- **a. They keep m = 2, as decided "until this is measured" (recommended).** This also holds for `mla`, because its 1.00 says nothing about real programs. If a run has rules that use them, somebody can measure again.
- **b. They get the numbers of `mul`, `umull` and `smull`,** because they multiply the same kind of factors. This is an assumption, and not measured.

The next one is Q178.
