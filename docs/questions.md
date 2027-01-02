# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q660.

**Nothing waits for an answer now.**

## Q659: should our compilers let LLVM change the order of instructions before it chooses registers?

LLVM can do this with its scheduler before register allocation. It is off in our compilers today. Without it, some loops need additional copies. [The comparison with Clang](slowest-places.md#the-five-largest-single-reasons) found that this is the second largest single reason why our RV32IM code is slower.

Measured on RV32IM with the final rules of Opus 1, without an LLM: with the scheduler on, all 75 programs together need 650,177 of 159,880,458 cycles less at `-O2` (0.4%), and the mean against Clang goes from 1.02 to 1.01. One loop gets 13,120 cycles slower. Not measured: the size at `-Os`, and the other ISAs. We have no description of how long instructions take, so LLVM uses its defaults there.

The decision (docs/decisions.md) that LLVM's scheduler stays off is only about the one after register allocation. That one would stay off.

- **a)** First measure on all four real ISAs, at `-O2` and `-Os`, without an LLM. Then you decide with the numbers.
- **b)** Turn it on for all ISAs, if all correctness tests pass.
- **c)** Leave it off until there is a description of how long instructions take.

**Recommendation: a.** The option exists in LLVM, so this costs little work. It changes the order of instructions in nearly every program, so b needs the strict review and all tests of the compiler anyway. The six runs of the comparison stay as they are.
