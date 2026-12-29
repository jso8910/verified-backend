# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q141. How does `-g` stop changing the code?

[`-g` must not change the program](unsupported.md#debug-information). But with only the required rules, one C program (`volatile_structs` at `-O2`) becomes other code with `-g`, on ARM and toyshort. The coordinator repeated it: the other six ISAs give the same code, and so do all eight with the hand-written rules. In the assembly that was compared, only the choice of registers differs, and not what the program does. On toyshort, there are also four instructions more or fewer.

**The cause is in LLVM:** when GlobalISel uses an equal instruction again, it treats it differently if the program has line numbers (`generateCopiesIfRequired` in `CSEMIRBuilder.cpp`). Later, it can then find another one of two equal constants. LLVM's main branch has the same code today, and I found no report of it. The work list found this, because it tests compilers with only the required rules. Main probably has the same mistake.

- **a. Our compiler removes the line numbers too, before instruction selection (recommended).** Today it removes only the descriptions of variables, and keeps the lines for error messages. Then no later pass can be influenced. But errors of the later passes name only the function, and not the line. You only asked for [the operation and the function](decisions.md#c-features-that-are-refused), and without `-g` there are no lines anyway. Errors that are found before keep the line.
- **b. Correct LLVM in `llvm/fixed.patch`.** All lines stay. But this changes the patch, and corrects only this one place.
- **c. Accept it,** and make the test less strict. The program is still right, but `-g` would change it.

Blocks the merge of #29, and so the one of B2.

The next one is Q142.
