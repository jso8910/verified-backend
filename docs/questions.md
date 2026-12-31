# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Q542: do the measured programs keep a frame pointer?

**What waits:** the first real optimization run, and the final tables of [the comparison with other compilers](decisions.md#compared-with-other-compilers). No merge waits. The first table for RV32IM comes both ways.

A frame pointer is a second register that points to the stack frame of a function. Most functions do not need one. Clang leaves it out at `-O2` and `-Os` only for processors in a list of its own. RISC-V is in this list, but our targets are not. So all our programs have kept one in every function, and all our benchmark numbers contain it. For example, `a / b * 13` has 5 more instructions with it on RV32IM, and there is one register less for other values.

- **a) (recommended) All measured programs are compiled with `-fomit-frame-pointer`,** on all ISAs, in the comparison (for both compilers) and in `vb run optimization`. Then the numbers show the rules, and not a default of Clang. Before that, the programs of `tests/c` and the visible programs run once this way on each ISA, because they have only run with a frame pointer until now. New numbers cannot be compared with old ones. The documentation says that users need the option too.
- **b) Only the comparison gets the option.** Then the agents of a run measure with code that is slower than necessary.
- **c) Nothing changes,** and the report names the difference. LLVM's own backend for RISC-V then has an advantage that has nothing to do with our rules.

**Checked on 31 December:** `clang -###` gives `-mframe-pointer=all` for `vbrv32im`, for ARM and for Lanai, and `none` for `riscv32`. The list is in Clang's `CommonArgs.cpp` (`useFramePointerForTargetByDefault`). No crate or script passes the option when it compiles programs. **Not checked:** how much it costs over all visible programs (this is being measured), and what GCC does for OpenRISC.

## Q543: may our own part of the benchmark program `quicksort` be corrected?

**What waits:** only the row of `quicksort` in the comparison with GCC on OpenRISC. If you choose a, it is best done before the first real optimization run, because numbers from before and after can differ slightly.

`tests/tacle-bench/quicksort_result.c` is ours. It prints what the program has sorted, so that mistakes are noticed. It reads all 681 strings through the first one, which has only 20 characters. C does not define what happens then. GCC uses this at `-O2`, and its program fails. Our own compiler gives the right result today, but it would also be allowed to do something else.

- **a) (recommended) Correct the file.** It reads the whole array through a pointer to all of it, and prints the three numbers of each vector one by one. The output stays the same. The cycles and the size of this program can change slightly.
- **b) Leave it.** Then `quicksort` is missing in the table for OpenRISC.

**Checked:** the file, by reading. **Checked by the author of the comparison:** GCC's loop in `main` has no end at `-O2`, and no other file of our benchmark programs has the same pattern.

The next question is Q544.
