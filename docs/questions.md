# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q563.

**Q561: How do agents see all rules of a long group on ARM?** Only the ordered run on ARM waits for this, and it comes after OpenRISC. `list_rules` now shows at most 30,000 characters, and a narrower pattern shows the rest. But nothing is narrower than `(mul _ #_)`. On RV32IM, this group grew from 6,700 to 25,800 characters during the run. On ARM it starts with 16,300, so with the same growth it would reach about 35,000. Then no agent can see its newest rules, which are cut first (numbers and estimate by the reviewer).

- a) The newest rules come first if the list is cut.
- b) The tool gets an argument for the next part of the list, and the note names it.
- c) A larger limit if the agent gave a pattern.

Recommendation: b. It always works, and the other two only move the limit.

Q559 and Q560 are about [the answers that the generator gives LLVM about the processor](decisions.md#what-llvm-asks-about-the-processor). **Only the merge of this part waits for them,** and the steps of LLVM that are built after it. The ordered runs do not wait.

With all answers and LLVM's pass LoopTermFold, compared with today (rules of stage 4, means over the groups of the visible half, measured by the writer on `469d98bb`, and the coordinator has compared the numbers with the files of results):

| | Cycles `-O2` | Bytes `-Os` | Cycles `-Os` | Bytes `-O2` |
|---|---|---|---|---|
| RV32IM | -1.0% | -0.3% | -1.5% | -0.5% |
| OpenRISC | -1.0% | +0.4% | -1.5% | -0.2% |
| ARM | -0.4% | -0.1% | -0.6% | -0.2% |
| Lanai | +0.2% | +0.1% | +0.1% | +0.1% |

**Q559: Does a load count that adds two registers, if the rule check does not let a rule use it?** On Lanai, LLVM chooses such addresses, and then each needs one more instruction. The writer tried a rule for one of these loads, and the check refused it: some operators of this instruction read the carry flag, and the check does not see that addition does not. [Q556](decisions.md#what-llvm-asks-about-the-processor) says that the answers come from the ISA description, and accepted this risk before anybody knew the numbers.

- a) Yes, as now. Lanai gets 0.2% slower than today.
- b) No: an instruction whose description reads a flag for any of its operators does not count. This still comes from the ISA description, and not from the rules. Of the eight ISAs, only Lanai's answer changes. Lanai then needs 0.3% fewer cycles than today at `-O2` and 0.8% fewer at `-Os`, with 0.3% more bytes at `-Os` and 0.4% fewer at `-O2`.
- c) Teach the rule check that the operator decides whether a flag is read, so that rules can use these loads. This changes what the check accepts, is larger, and is not measured.

Recommendation: b now, and c later as its own strict piece. After c, b is not needed any more.

**Q560: Does "fewer instructions first" stay for all ISAs (Q555), although two things are slightly worse?** You wanted to hear this before the merge. With Q559 a, Lanai needs 0.1% more cycles than with LLVM's default order (registers first). With Q559 b, nobody has compared the two orders yet. Programs for OpenRISC have 0.4% more bytes at `-Os` than today (with LLVM's order, they would have less than 0.1% more). On RV32IM, OpenRISC and ARM, this order saves 0.5%, 0.6% and 0.1% of the cycles at `-O2`.

- a) Yes, for all ISAs.
- b) Yes at `-O2`, and LLVM's own order at `-Os`, where size matters more. Not measured, and RV32IM would lose 1.0% of its cycles and 0.2% of its bytes at `-Os`.

Recommendation: a.

**Q562: Lanai's unknown flags (Q409) are more work than expected. Build them now, and which flags become unknown?** Nothing waits for this, except a run on Lanai whose results count. [Q409](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away) calls it a small change in `isa-spec`. But it needs the effect "this register or flag gets an unknown value", which was decided on 29 December and does not exist yet. The writer estimates about 300 lines in `isa-spec` and 350 here, with tests. The same effect would also allow rules to use some other instructions again, such as ARM's `muls`.

It concerns nine instructions, such as `and.f.eq`. None of the present rules for Lanai uses one of them, neither those of stage 4 nor the hand-written ones. So no proof should change.

1. When?
   - a) Now, in the task that is running. It can be merged only after the ordered runs.
   - b) Later, as a task of its own before the next run on Lanai.
2. Which flags are unknown after a false condition?
   - a) Only those that the instruction would write. `and`, `or` and `xor` between registers never change the carry flag, so it stays known there. Both readings of LLVM's description agree on this.
   - b) All four flags. This is stricter than both readings.

`select` has a condition too and can set flags, but it always writes its result, and the flags come from this result. So the writer and the coordinator read Q409 as not being about `select`. Please say if you meant it too.

Recommendation: 1a and 2a. The work is decided and needed anyway, and the writer has already read everything for it.
