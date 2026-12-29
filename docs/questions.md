# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q112. Does the work list show a copy that only one rule needs?

Some rules pass a value in a fixed register, and the compiler may then have to insert a copy. If the ISA has no rule for a copy that changes nothing else, `vb check-rules` and `vb generate` refuse the rule set, with the reason. The work list does not show this today, so it can look complete for a rule set that `vb generate` refuses. You decided that what copies need becomes required entries. But this copy is only needed if a certain rule exists, and not by programs in general.

I checked in the code that `vb` can call this check for the work list too (`crates/cli/src/main.rs`). The rest comes from the agent that builds the list.

- **a. No entry, but `vb work-list` runs the same check and shows the reason at the end, also with `--json` (recommended).** Then the list never looks complete if `vb generate` would refuse the rules, and no code moves.
- **b. A required entry that exists only if a rule needs it.** An agent of the harness could then be given this entry. But about 300 lines have to move from `crates/emit` to `crates/rules`, in a file that the stack pointer changes right now.
- **c. Nothing changes,** and docs/work-list.md says that the other two commands check it.

Blocks only this detail of #29.

### Q113. May a row in a table of costs name a single form of an instruction?

You decided that a row names one or more instructions, and that all their assembly forms get its cost. The approved numbers need an exception: an ARM calculation costs 2 with a shift by a register, and 1 otherwise. In our specification, both are forms of the same instruction. Lanai's stores with a shift in the address need this too. The branch has it already: a row for `INSTRUCTION/FORM` counts before the row of its instruction. The reviewer noticed that this goes beyond the decision, and found all 1,276 costs right.

- **a. Yes (recommended).** The check that no form is left out stays the same.
- **b. No.** The cost must then come from the fields of the instruction, which is harder to read, and may not be possible for every form.

Blocks the merge of [isa-spec #20](https://github.com/jso8910/isa-spec/pull/20).

The next one is Q114.
