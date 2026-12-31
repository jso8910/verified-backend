# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Q545: should our part of the program `quicksort` print all 1,000 vectors?

**What waits:** nothing. It is best decided before the first real optimization run, because cycles and size of this program can change slightly.

**[Q543](decisions.md#compared-with-other-compilers) said something wrong:** that `tests/tacle-bench/quicksort_result.c` prints x, y and z of each vector, and that a correction leaves the output as it is. In fact, the variable `i` in the macro `PRINT_ALL` hides the `i` of the loop around it. So the file prints the same three values 1,000 times: x of vector 0, y of vector 1 and z of vector 2. The program sorts all 1,000 vectors, but a mistake in most of them would go unnoticed.

As decided in Q543, the correction that is being built no longer reads past the end of an array, and prints exactly the same as before.

- **a) (recommended) Print all 1,000 vectors,** as the file was meant to. The sorting is then really checked. The output changes, but it is stored nowhere: the tests get the expected one from this computer each time. A few lines.
- **b) Leave it at the three values.**

**Checked by the author of the change,** by running it with Clang at `-O0`, `-O1` and `-O2`: the last 1,000 lines are all the same now, and all different with a. No other file of ours uses `PRINT_ALL` with a variable `i`.

## Q546: ideas that waited because of their cost, at the end of a round

**What waits:** nothing. Both parts are being built as recommended, in a way that is easy to change. The answer is needed before the first real optimization run.

A submission waits if its rule is not worthwhile yet. If another change makes it worthwhile, it is proved, and its author can accept it. It is [decided](decisions.md#harnesses-for-the-llm) that the agent that has the area later gets it if its author is gone by then.

1. **What if it became worthwhile while its author still worked, but the author did nothing with it before the round ended?** The decision says "after its author is gone", so it does not cover this.
   - **a) (recommended) The next agent of the area gets it too.** Measured ideas that an author left are handed over already (Q467), and this one can have become worthwhile seconds before the end.
   - **b) No.** It is only in the overview and in the report.
2. **Which of these ideas are left out?** [Q467](decisions.md#more-details-of-the-optimization-harness) leaves out those with a wrong result, and those of which another version was accepted. It names only measured ideas and those that waited for the orchestrator.
   - **a) (recommended) The same two here.**
   - **b) None.**

The next question is Q547.
