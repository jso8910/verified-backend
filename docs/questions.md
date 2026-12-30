# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

**Q164 to Q168 belong together.** If several rules cover the same part of a program, [the compiler will prefer the cheaper one](decisions.md#costs-of-instructions). These questions are about the exact order. With our hand-written rules, no answer changes anything: the agent calculated the old and the new order for every rule on all eight ISAs, and they are the same. So this matters only for the rules of the LLM.

**What waits:** the new order of the rules (point 9, second part), from about 21:30 on 29 December 2026. The search and `find-operations` do not wait for it.

### Q164. Does the cost come before or after "a `select` comes before a `rewrite`"?

[Decided](decisions.md#applying-rules-): among rules that cover the same, a `select` comes before a `rewrite`. Nothing says where the cost stands.

- **a. After it (recommended).** A `select` still wins against every `rewrite`, and the cost decides only among rules of the same kind. The cost of a `rewrite` is not known yet, because it depends on the rules for its result.
- **b. Before it.** This has to wait until the tool can calculate the cost of whole expressions.

With a, this question comes again when that cost exists.

### Q165. At the same cost: first the size, or first what a rule changes?

Two decisions of 29 December contradict each other here. [Costs before the proof](decisions.md#costs-before-the-proof) says that the compiler compares the cost first and then the size, also between selection rules. [Rules that change less](decisions.md#rules-that-change-less) says that at the same cost it prefers the rule that changes less.

Example: an addition with 2 bytes that also writes the flags, and one with 4 bytes that does not. Both take 1 cycle.

- **a. Cost, then changes, then size (recommended).** The compiler takes the 4 bytes. Code can get larger, but the flags stay free. So LLVM can move other instructions there, and a comparison before it stays usable.
- **b. Cost, then size, then changes.** The compiler takes the 2 bytes.

Between the two sides of a `combine` rule, nothing changes: there, the size comes directly after the cost.

### Q166. What counts as a changed register?

The number of changed flags is compared first in both cases.

- **a. Fixed registers, and registers for values between the instructions, such as `$t` (recommended).** Each of them takes a register that the program could use otherwise.
- **b. Only fixed registers.** This is what `Rule::changes` counts today. Two rules that differ only in the number of temporary registers would then count as equal.

### Q167. Does a delay slot count in the cost of a rule with a jump?

[The tables](instruction-costs.md) say that a no-operation in a delay slot is an instruction of its own. When the rules are ordered, nobody knows yet whether the slot gets a useful instruction. This matters only between rules with a different number of jumps.

- **a. No (recommended).** The size of a rule does not count it today either.
- **b. Yes, as a no-operation.** That is too expensive for each slot that is filled. How often this happens was not measured.

### Q168. Which size counts for a factor that is a constant of the program?

[Decided](decisions.md#costs-of-instructions): if the factor of an ARM multiplication is a constant in the rule, its real size counts. But the order of the rules is fixed when the compiler is generated. The value of `#c` is only known when a program is compiled.

- **a. The real size only for numbers that the rule itself has, and the average for `#c` (recommended).**
- **b. The real size also for `#c`.** Then the compiler has to calculate and compare costs for each program. That is a larger change, and makes compiling slower.

The next one is Q169.
