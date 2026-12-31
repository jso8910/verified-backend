# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Q544: does the tool `compile` also leave out the frame pointer?

**What waits:** the small change for [Q542](decisions.md#compared-with-other-compilers), which the first real optimization run needs. It is being built now, and everything else in it goes on.

Agents of both harnesses can compile a small program of `tests/c` with `compile`, and read its instructions. This tool does not measure anything, so Q542 does not cover it. Without a change, agents see instructions for a frame pointer in every function, which the measured programs no longer have.

- **a) (recommended) Yes, in both harnesses.** Agents see the same kind of code that is measured. It changes what the agents of the selection harness see, too, but no prompt. One line of code.
- **b) Only in the optimization harness.** This needs a setting that says which harness asks.
- **c) No.**

**Checked by the author of the change,** by reading: `compile` has its own call of the compiler (`Trials::program` in `crates/harness/src/compiler.rs`), and both harnesses use it.

## Q545: should our part of the program `quicksort` print all 1,000 vectors?

**What waits:** nothing. It is best decided before the first real optimization run, because cycles and size of this program can change slightly.

**[Q543](decisions.md#compared-with-other-compilers) said something wrong:** that `tests/tacle-bench/quicksort_result.c` prints x, y and z of each vector, and that a correction leaves the output as it is. In fact, the variable `i` in the macro `PRINT_ALL` hides the `i` of the loop around it. So the file prints the same three values 1,000 times: x of vector 0, y of vector 1 and z of vector 2. The program sorts all 1,000 vectors, but a mistake in most of them would go unnoticed.

As decided in Q543, the correction that is being built no longer reads past the end of an array, and prints exactly the same as before.

- **a) (recommended) Print all 1,000 vectors,** as the file was meant to. The sorting is then really checked. The output changes, but it is stored nowhere: the tests get the expected one from this computer each time. A few lines.
- **b) Leave it at the three values.**

**Checked by the author of the change,** by running it with Clang at `-O0`, `-O1` and `-O2`: the last 1,000 lines are all the same now, and all different with a. No other file of ours uses `PRINT_ALL` with a variable `i`.

The next question is Q546.
