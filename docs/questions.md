# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q87. Short versions of GCC's tests and TACLeBench

You decided that [before a merge](decisions.md#order-of-the-work-and-long-tests) each test takes at most 30 minutes in total. The complete versions take about 78 minutes for GCC's tests and 72 for TACLeBench, on all eight ISAs together. The agent that builds them estimated all times here from the measured time of each program. For ARM the estimate is 15 to 27% too low, and toymixed is a guess, because it was still running.

| | GCC's tests | TACLeBench | What does not run |
|---|---|---|---|
| **a.** All programs at `-O2` on every ISA. At `-O0`, `-O1` and `-Os`, each program runs on one of the eight ISAs, by a fixed rule. | 25 minutes | 23 minutes | About 66% of the runs |
| **b.** Like a, but the largest programs also take turns at `-O2`: 12 of GCC's, and 8 of TACLeBench. | 18 minutes | 10 minutes | A little more |

Every program still runs at every level at least once. A mistake that shows only at one level and on one ISA would mostly be found by the complete version, which runs in the background, and once at the end of phase A.

- **Recommended: a for GCC's tests, and b for TACLeBench,** because its large programs get even slower with a higher step limit. A test prints what it leaves out.
- **`scripts/e2e.sh ISA mc` runs the short versions, and a new stage `mc-all` the complete ones** (recommended). The other way round, the short one would need a new name, and everybody would have to remember it.

Blocks the short versions, not the merge of `more-programs`.
