# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q559.

## What LLVM asks about the processor

**Q558. Which constants can a comparison use directly, on an ISA whose branches only compare two registers?** This is `isLegalICmpImmediate`, one of [the answers of the generator](decisions.md#what-llvm-asks-about-the-processor), for RV32IM and toymixed. On ARM, OpenRISC and Lanai, an instruction compares with a constant, so both options are the same there. The merge waits for the answer. It comes after the first real runs.

- a) Every constant for which one more instruction is enough, on RV32IM from -2048 to 2048. **Recommended.** Measured on RV32IM with a trial written by hand, it is better in all four means, for example 1.122 instead of 1.124 for the cycles at `-O2` (LLVM's backend is 1). LLVM's RISC-V backend also allows its 12-bit constants.
- b) Only what the branch itself can compare with, on RV32IM only 0.
