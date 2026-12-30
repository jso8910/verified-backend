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

### Q179. May a rule use an instruction that only reads two operands that must differ, if both are fixed registers?

**What waits:** nothing.

[Decided](decisions.md#rule-files-): a rule is refused if its instruction needs two different registers for operands that it only reads, "because both may be the same value and LLVM cannot keep them apart". The code refuses it only if at least one of the two is a register that the compiler chooses (`check_distinct` in `crates/rules/src/check.rs`). With two different fixed registers, such as `r3` and `r4`, it accepts the rule. The work list says that no rule can use the instruction at all. Codex found this difference on 29 December 2026.

- **a. Accept it, as the code does (recommended).** The reason of the decision does not hold there: two different fixed registers are always different. The work list then says "only with two fixed registers" instead of "no rule can use it".
- **b. Refuse it too.** This is the decision word for word, and the work list stays as it is.

The next one is Q180.
