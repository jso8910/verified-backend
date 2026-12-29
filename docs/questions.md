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

## Later

### Q30. Two inputs that must differ

[Step 1](next-steps.md#1-operands-that-must-differ) keeps a result apart from an input, as ARM's multiplications need. An instruction could also forbid the same register in two operands that it only reads. LLVM cannot keep these apart by itself, because both may be the same value. No ISA that we know has such an instruction.

- **a. Refuse a rule that uses one, with a clear error (recommended)**, until an ISA needs more.
- **b. The generator copies one of the two into a register of its own.** More code that no ISA tests today.

Blocks nothing. The pull request for step 1 does a, until there is an answer.
