# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### The stack pointer on Lanai

[Decided](decisions.md#the-stack-pointer-inside-a-rule): the compiler keeps the stack pointer aligned in every function, and the designer decides if a step in between breaks this. On Lanai, every call does. The caller pushes the return address, which has 4 bytes, and the alignment is 8 (isa-lanai's `abi.rs`, from Google's backend). So the stack pointer is 4 bytes below an aligned address from the push until the called function has made its frame, and again at the end until the return. Google's own backend does the same (`st %rca, [--%sp]` in LLVM's test `machine-verifier-regression.ll`). RV32IM, ARM and OpenRISC keep the return address in a register and do not have this.

These three questions block the merge of the stack pointer check.

#### Q158. What may the simulator accept if calls push the return address?

- **a. Aligned, or exactly the pushed bytes below an aligned address, and never a change from one such unaligned value to another (recommended).** This still finds a frame of a wrong size, and a large frame that is made in two parts with a wrong step between them.
- **b. Both kinds of values everywhere.** Simpler, but it misses frames of a wrong size on Lanai.
- **c. Not checking Lanai.**

#### Q159. What does the proof assume about the first and the last value?

Today, the proof promises something only if both are aligned. When a function on Lanai makes or removes its frame, one of them is not. So the proof says nothing about these moves, if a rule makes them in several steps. This is a gap in the check as it was planned. Wrong code from it was not seen: in the six functions that the agent compiled, every move is one instruction.

- **a. The first value, the last value and every step may be aligned, or the pushed bytes below that (recommended).** Every step still lies between the first and the last value. Nothing changes on the other ISAs.
- **b. If calls push, only rules that write the stack pointer once may move it.** Stricter and simpler, but another ISA may need such a rule later.

#### Q160. Does a function without a frame align the stack pointer too?

It stores nothing on the stack and calls nothing. On Lanai, the pushed return address leaves the stack pointer 4 bytes below an aligned address there. "In every function" would mean moving it by 4 and back, so two more instructions in each such function. The agent read this in LLVM's `PrologEpilogInserter.cpp`, and has not measured it. The other ISAs are not affected.

- **a. Leave it as the call made it (recommended).** An interrupt sees the same value there as directly after every call, which cannot be avoided anyway.
- **b. Align it, as decided.** Two more instructions in the smallest functions.

The next one is Q161.
