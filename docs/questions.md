# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## For phase C, the optimization harness

### Q29. Benchmarks for a kind of application

If more programs are added, the user of the tool could choose which ones count, depending on what the backend is for, such as signal processing or interpreters. How?

- **a. Named profiles (recommended).** A file lists the programs, and each one has one or more kinds. A run names a profile, such as `general` or `signal-processing`, which gives each kind a weight in the geometric mean. `general` is the default and uses everything. All test programs must still pass in every profile, so a profile changes only what is optimized.
- **b. The user lists single programs.** More freedom, but runs are harder to compare, and it is easy to choose too few.

Recommended for both:

- Each profile keeps a hidden half. A group that is hidden in one profile is hidden in all, so that no run can learn from it.
- The final report also shows the result for `general`, so that everybody sees what the special profile costs other programs.
- The list of programs is such a file from the start, in phase B. The profiles come when there are enough programs for them.

Blocks nothing now. The profiles need an answer before they are built.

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
