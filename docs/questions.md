# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## For phase A

### Q32. Details of unit 1

The review of [registers that must differ](next-steps.md#1-operands-that-must-differ) found three choices that no decision covers. Recommended: keep all three.

1. **In `isa-spec`, the list of encodings of an instruction form can contain words that are not instructions**, because a bit pattern cannot say "these two registers differ". Whoever uses the list must also check the pairs that must differ. The alternative is to list every allowed combination, which gives hundreds of patterns for each multiplication.
2. **After registers are allocated, `Rules.cpp` skips a rule whose registers would be equal, and tries the next one.** If no rule is left, that is an error. The alternative is to stop at the first one.
3. **Two branches count as opposites only if the same pairs must differ in both.** Otherwise reversing a branch could make an instruction that does not exist.

Blocks merging unit 1.

### Q35. Undefined results inside a rewrite

[Decided](prover.md#what-needs-care): where the pattern is undefined, a rule may do anything, but only there. So rewriting `ctlz` as `ctlznz` is wrong, because `ctlznz` is undefined for 0 and `ctlz` is not. The random tester accepts it today, and unit 4 fixes that. Open is what happens if the undefined part does not reach the result, as in this useful rule for `ctlz`:

`select(a == 0, 32, ctlznz a)`

- **a. Refuse if anything in the replacement is undefined.** Simple, but it refuses this rule.
- **b. Ignore an undefined result in the value that `select` does not choose (recommended).** LLVM does the same. It needs a distinction that LLVM also makes:
  - **Only the result is undefined:** `ctlznz` of 0, or a shift by 32 or more. This can be ignored. In return, a rule that selects such an operation may give any result there, but must not do anything else, such as trap or write to memory, because the instruction may run although nobody uses its result.
  - **The behavior is undefined:** division by zero, or an unaligned access. The instruction may trap, and `select` computes both values. So this is always refused, also in the value that is not chosen.

Blocks unit 4, the prover.

### Q34. Fixed-point operations

LLVM has multiplications and divisions of fixed-point numbers with one 32-bit result, such as `G_SMULFIX`. By the decision on [the catalogue](decisions.md#legalization), they would belong to it. But LLVM's documentation leaves the direction of rounding open, so they have no single meaning.

- **a. Leave them out, with the reason in the documentation (recommended).** Plain C never makes them.
- **b. Choose one direction.** Then we refuse correct rules that round the other way.
- **c. Accept both directions in a proof.** Correct, but the prover needs operations with several allowed results.

Blocks merging unit 3, which does a.

### Q36. Names of the new operations in rule files

Unit 3 chose names such as `mins`, `minu`, `avgflooru`, `ctlznz`, `cmps` and `bfxu`. They are LLVM's names, with `s` or `u` at the end like the existing operations. [The pull request](https://github.com/jso8910/verified-backend/pull/27) has the full table in `docs/rules.md`. Recommended: keep them. Changing them later means changing every rule file.

Blocks merging unit 3.

### Q33. How to make the deliberate mistakes

[A command puts mistakes into our own code](decisions.md#deliberate-mistakes-in-our-own-code), and the tests must catch them. Open is how.

- **a. [cargo-mutants](https://github.com/sourcefrog/cargo-mutants), only for the files that decide whether a rule is correct (recommended).** It makes many small changes by itself, such as another operator or a function that returns a fixed value, so it also finds places that nobody thought of. Those files are the solver function in `isa-spec`, the code for sequences and registers, the rule check, the random tester and the prover. It needs no change to our code. It builds and tests once for each mistake, so it runs at the end of each phase and not in `cargo test`. Changes that make no real difference have to be sorted out by hand, with a reason for each.
- **b. Our own list of mistakes.** Faster and exact, and it can contain subtle ones, such as a forgotten case. But it only finds what someone thought of, and breaks when the code changes.
- **c. Both.**

With a, reviewers still try subtle mistakes by hand, as they do now, and each one that the tests miss becomes a test.

Blocks only this command, which would come at the end of phase A.

## Later

### Q30. Two inputs that must differ

[Step 1](next-steps.md#1-operands-that-must-differ) keeps a result apart from an input, as ARM's multiplications need. An instruction could also forbid the same register in two operands that it only reads. LLVM cannot keep these apart by itself, because both may be the same value. No ISA that we know has such an instruction.

- **a. Refuse a rule that uses one, with a clear error (recommended)**, until an ISA needs more.
- **b. The generator copies one of the two into a register of its own.** More code that no ISA tests today.

Blocks nothing. The pull request for step 1 does a, until there is an answer.
