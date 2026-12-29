# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## For the first runs, step 5

### Q18. Models and repetitions

Put off by the designer on 29 December 2026: "let's worry about those experiments later". Which models write the rules in full runs, how often is each run repeated, and how are tokens weighted?

- Recommended: Sonnet 5.6 for every ISA, three times each, and Opus 5.6 three times on RV32IM to compare.
- Recommended weights, in proportion to prices: input 1, writing to the cache 1.25, reading from it 0.1, output 5. The current prices are checked first.

Blocks only step 5. Asked again with the proposal of the runs.

## For phase C, the optimization harness

### Q25. The costs of instructions, as numbers

[The designer defines them](decisions.md#combining-), and the ISA specification stores them. They are still missing for every ISA. Until they exist, every instruction costs 1.

Recommended: Claude prepares one table for each ISA, with a proposed number for each kind of instruction and the place in a manual that it comes from. The designer changes and approves it. ARM's proposal would come from the ARM7TDMI manual, which lists cycles. RV32IM has no single processor, so its proposal would follow a small one with published timings.

- **a. Before phase B's search (recommended).** The search adds the cheapest rule, so it can use the numbers too.
- **b. Before phase C**, which cannot start without them.
