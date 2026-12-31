# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q557.

## What LLVM asks about the processor

[The generator will answer LLVM's questions about the processor](decisions.md#what-llvm-asks-about-the-processor). One agent works on it since 31 December 2026, 17:25. Both answers are needed when its first version is measured, probably that evening. Nothing in the first real runs waits for them.

**Q555. When LLVM can write a loop in several ways, what counts first?** This is `isLSRCostLess`. The ISA description does not have the answer, because it is a choice. Checked in the source of LLVM that we use: the default counts registers first and ignores the number of instructions. LLVM's RISC-V backend counts instructions first, then registers.

- a) Instructions first and then registers, for all ISAs, as RISC-V does. **Recommended,** because each instruction in a loop costs time in every round. We measure both orders on all four real ISAs, with the same programs. If a is slower than b on average on any of them, you hear about it before the merge.
- b) LLVM's default, for all ISAs.
- c) For each ISA, the order that is faster in the measurement. This could fit the choice to our programs, and a new ISA would need a measurement first.

**Q556. Do the answers come from the ISA description, or from the rules that a compiler has?** An example is a load that adds two registers, which an ISA has, but no rule uses yet.

- a) From the ISA description and the ABI. **Recommended:** the answers are the same for every set of rules, so measurements of two sets compare only the rules. A trial compiler reads its rules from a file, so its built-in answers could not follow them. The disadvantage is that LLVM can choose an address for which a rule is missing. The program is still right, but needs one more instruction.
- b) From the rules. The answers always fit the compiler, but each accepted rule can change the loops of all programs, and trial compilers need a way to load the answers with the rules.
