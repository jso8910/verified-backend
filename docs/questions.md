# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q250: how many entries does one agent get in the practice run?

**Waits for it:** the start of the practice run, from about 11:50 on 30 December.

The table of groups is decided, and the highest number of entries in one group is a setting that Claude proposes after measuring. Your numbers for the practice run did not name it. The 54 required entries of `toymin` give these groups: loads and stores 30, arithmetic 10, frames and copies 8, constants and addresses 3, comparisons and branches 3. Source: `vb work-list` for `toymin` without rules, and the table in [decisions](decisions.md#details-of-the-selection-harness).

**Options:** (a) at most 10. Loads and stores then go to three agents, and there are seven agents in the first round, four at once. (b) At most 30. No group is split, and one agent has most of the budget. (c) At most 5, so twelve agents. More of them need the same rules, such as a constant in a register.

**Recommendation:** a, only for this run. Its log then shows whether 10 is a good number. The time limit for a proof is the normal 60 seconds.

### Q251: can a value between two instructions be in a register that never changes?

**Waits for it:** `constant-registers`, which is part of the joint version, from about 12:15 on 30 December.

Q210 says that the prover tries registers such as RISC-V's `x0` "for each operand that is only read". A rule has two kinds of these: operands of the pattern (`$a` in `(add $a $b)`), and values that one instruction of the rule passes to the next (`$t`). The prover tries `x0` only for the first kind. The random tester also does it for the second kind in one special case, so it called a rule wrong that the prover had proved. That would stop a run. No wrong rule is proved by this, and no instruction of today's ISAs is affected. Source: the reviewer tried it with a changed `add`.

**Options:** (a) Only operands of the pattern, and the random tester is corrected. The author and the reviewer both read LLVM's source and found no way in which the compiler puts a value between two instructions into such a register. (b) Both kinds, and the prover is corrected. This is stricter, and would refuse a few right rules on an ISA with such odd instructions.

**Recommendation:** a, because the prover should describe what the compiler does. docs/trust.md names what this depends on in LLVM.

### Q252: three details of `run`

**Waits for it:** the end of B12, from about 13:00 on 30 December. The rest of it is being built.

`run` shows an agent what a few instructions do with given values. What is decided about it (Q208) shows only values such as `$a`.

1. **How does an agent give the other values?** (a) Everything with a name goes into `values`, written as in a rule: `$a`, `#c`, `@s`, and registers and flags by their ABI name, such as `sp`. The address of the first instruction is asked for only if an instruction depends on it. Memory is a second, optional argument with bytes in the order of their addresses, such as `"0x100": "78 56 34 12"`. (b) The same, but memory as 32-bit words in the byte order of the ISA. That is shorter, but awkward for bytes and halfwords.
2. **Can an agent choose the registers?** (a) Not now. Different names are in different registers. The answer cannot show what happens if the compiler puts two names in one register, and the tool's description says so. A proof covers that case, because it is about all registers. (b) An optional argument for it, with more text for every agent.
3. **What does `run` refuse,** besides more than 50 instructions? (a) What can't be run: wrong operands, one register that needs two values, two operands that must differ, and a jump before the end. It runs what a rule may not do, such as writing `sp`, and shows it. (b) Everything that a rule may not do.

**Recommendation:** a for all three. Nothing is accepted because of an answer of `run`, so 3 (a) lets nothing wrong through.

### Q249: how large may one rule be?

**Waits for it:** nothing now. It is needed before the first full run with an LLM.

A submission may have 64 KiB in one single rule. The time limit of a proof only counts from the first question to the solver on. The work before that has no limit: a rule with 800 instructions took 19 seconds, and one with 1,800 more than 60, with a limit of 5 seconds. So one agent can keep a processor busy for a long time. The name of a rule can have about 60,000 characters. Source: measured by the author of the attacks on `toymin`. The largest hand-written rule has 10 instructions, and the longest name 48 characters.

**Options:** (a) at most 50 instructions in one rule, and at most 100 characters in its name, checked when a rule file is read. (b) The time limit also covers the work before the solver, and names stay as they are. (c) Both.

**Recommendation:** a. It is simple, and gives an agent a clear error. The numbers are a guess, far above every hand-written rule.

The next one is Q253.
