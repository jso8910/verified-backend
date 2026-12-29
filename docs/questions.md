# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q88. Three costs that the approved tables leave out

[The tables](instruction-costs.md) have no number for these instructions. I looked at each source myself.

| Instructions | Recommended cost | Why |
|---|---|---|
| `fence`, `fence.tso` (RV32IM) | 1 | Ibex's manual only names `fence.i`. Its code says "FENCE is treated as a NOP since all memory operations are already strictly ordered" (`rtl/ibex_decoder.sv`, line 651, revision `35c95d7`). |
| `l.nop` (OpenRISC) | 1 | "Others: 1" in the same table of the OR1200 as all other numbers |
| Loads that write the PC (Lanai), such as the normal return from a function | 2 | They fit two rows of the table: "Loads" with 2, and "Jumps and branches" with 1. They do both, so the higher one counts. LLVM gives its return instruction no timing. |

- **a. As in the table (recommended).**
- **b. Other numbers.**

Blocks the tables of RV32IM, OpenRISC and Lanai in the specifications.

### Q89. How a specification gives costs, and ARM's average factors

**The form.** The agent proposes one table for each ISA, in a file of its own beside the definitions. A row names one or more instructions, and all their assembly forms get its cost:

- a number of cycles, which may depend on fields of the instruction, such as the number of registers of `ldm`
- optionally, more cycles that depend on the values in registers, for ARM's multiplications, with a typical number for comparisons
- optionally, the cost if the condition is false or a branch is not taken

The tool refuses a table that leaves out an instruction, or names one that does not exist.

- **a. This form (recommended).** It looks like the approved tables, so the two are easy to compare.
- **b. The cost at each definition of an instruction.** Shorter, but costs belong to one processor, and the definitions to all processors of the ISA.
- **c. One row for each assembly form.** That is 915 rows for ARM.

**The averages.** You decided that a comparison of two sides of a rule uses the average cost of ARM's multiplications in the visible benchmark programs. Two details are open:

- **How many averages?** One for each of `mul`, `mla`, `umull`, `umlal`, `smull` and `smlal` (recommended), because they can be used with very different factors, and leading ones do not count for `umull` and `umlal`. Or one for all.
- **Where are they kept?** As numbers in ARM's table, with the date and the programs (recommended). They change only if somebody measures again, so the costs of rules stay the same during a run, and runs can be compared. Or each run measures them itself.

The form blocks this work now. The averages only matter after the work list is merged.
