# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q662.

**Nothing waits for an answer now.**

## Q659: should our compilers let LLVM change the order of instructions before it chooses registers?

LLVM can do this with its scheduler before register allocation. It is off in our compilers today. Without it, some loops need additional copies. [The comparison with Clang](slowest-places.md#the-five-largest-single-reasons) found that this is the second largest single reason why our RV32IM code is slower.

Measured on RV32IM with the final rules of Opus 1, without an LLM: with the scheduler on, all 75 programs together need 650,177 of 159,880,458 cycles less at `-O2` (0.4%), and the mean against Clang goes from 1.02 to 1.01. One loop gets 13,120 cycles slower. Not measured: the size at `-Os`, and the other ISAs. We have no description of how long instructions take, so LLVM uses its defaults there.

The decision (docs/decisions.md) that LLVM's scheduler stays off is only about the one after register allocation. That one would stay off.

- **a)** First measure on all four real ISAs, at `-O2` and `-Os`, without an LLM. Then you decide with the numbers.
- **b)** Turn it on for all ISAs, if all correctness tests pass.
- **c)** Leave it off until there is a description of how long instructions take.

**Recommendation: a.** The option exists in LLVM, so this costs little work. It changes the order of instructions in nearly every program, so b needs the strict review and all tests of the compiler anyway. The six runs of the comparison stay as they are.

## Q660: do we try more patterns for a branch?

[Your idea](decisions.md#runs-of-the-optimization-harness) was that a branch for a `select` could jump over the calculation of one side. The plan found that LLVM already does this. Once our compiler writes a `select` as a branch, LLVM moves a calculation that only one side needs behind the branch: for one side, for the other, or for both. An agent tried this on RV32IM with small examples, and read the machine code without running it. So no new kind of pattern is needed.

Little is left to win on RV32IM: at most 0.12% of the cycles of 77 visible programs, with the final rules of Opus 1. The other ISAs were not counted. But two things are missing:

- **A: two `select`s with the same condition get two branches,** where one is enough. About 0.2% of the cycles on RV32IM are spent on such branches. This is a rough count that also includes `if`s.
- **B: the cost of a branch does not know that it skips a side.** So if a rule can write the `select`, as on ARM, both sides are always calculated, even if one is expensive.

The options:

- **a)** One trial without an LLM on all four real ISAs: with A, with B, and with both. It is never merged, and you decide with the numbers.
- **b)** Build only A.
- **c)** Nothing more, because LLVM does most of it.

**Recommendation: a** (the planner's too), after the last resort, the removal of bad rules and the runs of Q645 and Q648. Nothing else waits for it.

## Q661: may this trial count the cost of a branch in another way?

Q652 says that a branch costs a taken branch and a copy. B needs another cost: the mean of both ways, where a side only counts on the way that needs it.

- **a)** Yes, but only in the trial. Everything else keeps Q652 until you have seen the numbers.
- **b)** No. Then the trial only has A.

**Recommendation: a** (the planner's too). Only asked if Q660 is a.
