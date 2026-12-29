# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q90. The cost of an instruction that the processor does not have

`l.adrp` (OpenRISC) adds a constant to the page of the PC. It is in our specification, so [the table](instruction-costs.md) needs a cost for it, but the OR1200 does not have it: its opcode is not in `rtl/verilog/or1200_defines.v`, and `or1200_ctrl.v` treats every opcode that it does not list as an illegal instruction (revision `83ac6b4`). I looked at both files. The instruction has no assembly form in our specification, so no rule can use it, and its cost changes nothing today.

- **a. 1, like `auipc` on RV32IM and all calculations (recommended).** A comment says that the OR1200 does not have the instruction.
- **b. A table can say that its processor does not have an instruction,** and the simulator then stops with an error if it is counted. This is more honest, but a new part of the form that you approved. It would also raise a question about rotations: the manual gives them a cost of 1, but the core is built without them by default (`OR1200_IMPL_ALU_ROTATE`), and our rules use them.
- **c. Only instructions with an assembly form need a cost.** This makes the check weaker.

Blocks only the merge of the tables in the specifications. Until then, the branch has 1, marked as provisional.
