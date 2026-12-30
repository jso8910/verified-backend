# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q178. What happens with calls of `setjmp`?

**What waits:** the merge of #38 with the clear errors, from about 23:00 on 29 December 2026.

**Today, some of these programs are silently wrong, also on main.** A review found it on 29 December. If a function calls `setjmp` of a C library, a value that is still needed after `longjmp` can share its place on the stack with another one, and is then destroyed. In the reviewer's program for RV32IM, only 9 of 24 values are right at `-O1` and `-O2`, and all 24 at `-O0`. LLVM's own compiler for RISC-V gives all 24 at every level.

**The cause is checked in LLVM's source:** passes such as `StackSlotColoring` leave such functions alone, but only if a mark is set (`setExposesReturnsTwice`). SelectionDAG sets it, and GlobalISel, which we use, does not. LLVM corrected this on its main branch on 24 November 2026, with one line ([#240861](https://github.com/llvm/llvm-project/pull/240861)). Our version does not have it, and neither have 23.1.8, 23.1.9 and the branch `release/23.x`.

Clang already refuses `__builtin_setjmp` and `__builtin_longjmp`. This question is only about ordinary calls.

- **a. Set the mark, as LLVM does now, in our own code (recommended).** It is one line in the class that we have around LLVM's `IRTranslator`, and `llvm/fixed.patch` does not change. The tests get programs with `setjmp` that keep many values, at every level. One similar mistake is still open in LLVM ([#235647](https://github.com/llvm/llvm-project/issues/235647)): a pass can merge two places on the stack that belong to different branches after `setjmp`. We list it in [what is not supported](unsupported.md), and check whether our compilers have it too.
- **b. A clear error for every call of a function that returns twice.** This is certain to be right. But programs that use `setjmp`, such as interpreters and some error handling, do not compile then.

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

The next one is Q179.
