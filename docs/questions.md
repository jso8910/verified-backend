# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Later

### Q30. Two inputs that must differ

[Step 1](next-steps.md#1-operands-that-must-differ) keeps a result apart from an input, as ARM's multiplications need. An instruction could also forbid the same register in two operands that it only reads. LLVM cannot keep these apart by itself, because both may be the same value. No ISA that we know has such an instruction.

- **a. Refuse a rule that uses one, with a clear error (recommended)**, until an ISA needs more.
- **b. The generator copies one of the two into a register of its own.** More code that no ISA tests today.

Blocks nothing. The pull request for step 1 does a, until there is an answer.
