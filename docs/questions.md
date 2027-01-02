# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q673.

## Q672: should our compilers use LLVM's scheduler before register allocation?

It changes the order of instructions before LLVM chooses registers. You wanted [to decide with numbers from all four real ISAs](decisions.md#runs-of-the-optimization-harness) (Q659). [They are here](slowest-places.md#llvms-scheduler-on-all-four-real-isas): 0.4% fewer cycles at `-O2` on RV32IM and OpenRISC, 0.2% fewer on ARM, and 0.1% more on Lanai. Single programs lose up to 7% on ARM and 8% on Lanai.

Our simulator never waits for a loaded value, so it can't show the scheduler's main gain on real processors.

- **a)** It stays off. The question comes back when a cost table says how long an instruction waits for a loaded value.
- **b)** On for all ISAs, after the planned runs. It needs a strict review of what the prover assumes about LLVM, all tests again and new starting numbers.
- **c)** On only for ISAs where a measurement shows a gain. The same work as b, a setting for each ISA, and a measurement for each new one.

**Recommendation: a.** The gain is small for so much work.

**What waits:** nothing. Until you decide, it stays off.
