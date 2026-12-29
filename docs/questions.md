# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## For phase A

### Q31. How a sequence of instructions becomes expressions

Unit 2 built the code that turns the instructions of a rule into expressions for the prover. It made three choices to confirm. Recommended: keep all three.

1. **A value that is used several times gets a name**, and the solver receives the list of names with their definitions. This keeps large expressions fast. The alternative is to let expressions in `isa-spec` share their parts directly, which is a large change there.
2. **An instruction with effects that the ISA does not describe is refused.** [Rules](rules.md#what-the-tool-works-out-itself) already say so. Ignoring such effects would make proofs wrong.
3. **Only the last instruction may jump.** Rules already say this too. So a rule cannot jump over some of its own instructions. That could be useful on an ISA without conditional instructions, for example for a minimum, and would need more work in the prover. It can be added later.

Blocks merging unit 2, and then the prover.

## For the first runs, step 5

### Q18. Models and repetitions

Put off by the designer on 29 December 2026: "let's worry about those experiments later". Which models write the rules in full runs, how often is each run repeated, and how are tokens weighted?

- Recommended: Sonnet 5.6 for every ISA, three times each, and Opus 5.6 three times on RV32IM to compare.
- Recommended weights, in proportion to prices: input 1, writing to the cache 1.25, reading from it 0.1, output 5. The current prices are checked first.

Blocks only step 5. Asked again with the proposal of the runs.

## Later

### Q30. Two inputs that must differ

[Step 1](next-steps.md#1-operands-that-must-differ) keeps a result apart from an input, as ARM's multiplications need. An instruction could also forbid the same register in two operands that it only reads. LLVM cannot keep these apart by itself, because both may be the same value. No ISA that we know has such an instruction.

- **a. Refuse a rule that uses one, with a clear error (recommended)**, until an ISA needs more.
- **b. The generator copies one of the two into a register of its own.** More code that no ISA tests today.

Blocks nothing. The pull request for step 1 does a, until there is an answer.
