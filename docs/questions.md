# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q85. Lanai's subtraction with carry

Lanai's manual describes `subb` in two ways that differ by one:

- Section RI: "`subb(a,b) == a + ~b + `C''", where the quotation marks only fit if they enclose `C`. Our specification does this.
- The assembler section: "RDEST <- SRC1 - SRC2 + C", which is one more.

[TrueBit's interpreter](https://github.com/TrueBitProject/lanai) has a third version, with the inverted `C`, and gives no source for it. I read both places in the manual.

**Only the version of section RI makes sense for its purpose,** a subtraction of 64 bits in two steps: `sub.f` sets `C` if there is no borrow (section RI: "a + ~b + 1"), and `subb` must then subtract one more exactly if `C` is 0. The other two give wrong results there.

**No program checks this.** LLVM's Lanai backend has patterns for `subb` (`LanaiInstrInfo.td`), but the programs from it never run one. When I compiled a 64-bit subtraction with it, it used `sub.f`, `sult` and three `sub` instead.

No hand-written rule uses `subb`. The search or an LLM could use it for 64-bit subtractions, and nothing else would notice a mistake.

- **a. Keep the version of section RI (recommended).** It is an exact formula, and the only one that fits the purpose. [What a proof depends on](trust.md#how-well-each-isa-is-checked) says that no program checks it.
- **b. Refuse `subb` in rules,** because the manual contradicts itself. 64-bit subtractions then need a comparison instead, which is slower.

Blocks nothing.
