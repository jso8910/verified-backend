# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q75. The design of the check at the end of each compilation

You want this [in principle](decisions.md#rules-together). Here is the design. Nothing is built.

**When it runs:** as the last pass, after delay slots are filled. Only printing comes later. The window that it watches is small: LLVM's passes that change registers are already done when a rule is expanded. After that come the placement of blocks, words near the code, long jumps, conditional branches and delay slots.

**What it needs:** when `Rules.cpp` writes the instructions of a rule after register allocation, it marks each one with the rule, a number for this use of it, and its position. The table of the rule says which instruction passes which value to which.

**What it checks:**

1. **Values inside a rule.** For each value that an instruction reads, it finds the last instruction that wrote this register or flag, on every path. It must be the one that the rule names. If the value comes from before the rule, nothing may have written it since the rule began. This also finds two values in one register that must be apart.
2. **Code that our backend adds late,** such as copies, stack frames and long jumps. It works out itself which registers and flags are still needed, from the end of the function backwards. An added instruction may change only its result and what nobody needs.
3. **All instructions of a rule are there, in their order,** and nothing between them stores to memory.

It takes what each instruction reads and writes from tables that come from the ISA specification, and not from LLVM's descriptions.

**What it cannot see:**

- a rule that was used in the wrong place or with a wrong constant
- a mistake in the ISA specification or in the table of a rule, because it uses both
- rules that do not stay together, and everything before registers are allocated
- whether two addresses are the same
- mistakes while printing, and in the assembler and linker

**Cost to build:** one unit with a careful review, because a false alarm would stop correct programs. For comparison, the pass that fills delay slots has 145 lines of C++, and `Rules.cpp` has 851. I expect something between them. One point needs a trial first: the marks must survive when LLVM copies or moves an instruction. If they do not, I ask again.

**Slower compiling: probably 1 to 2% of `llc`'s time.** This is an estimate. Passes that go through every instruction once needed about that much on 31 C programs for ARM and RV32IM: printing 0.6 and 1.1%, long jumps 0.4 and 1.5%.

**If a mark is lost,** the check cannot say anything about this rule. I recommend an internal error then too, so that the safety net cannot get holes that nobody sees.

Options:

- **a. Always on (recommended),** if it costs at most 2% of `llc`'s time. If it is more, you decide again with the numbers. Only this protects users, because our tests cannot contain their programs.
- **b. Always on in the tests, and an option for users.** No cost for users, but a mistake then gives a wrong program without a word.
- **c. Only in the tests.**

Blocks only the check itself. It would be built after the prover is merged, as part of phase A.
