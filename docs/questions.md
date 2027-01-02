# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q676.

## Q673: does the message "your work ends soon" count the estimate of a summary?

An agent gets this message once, at 80% of its limit. It says: "Your work in this area ends soon, perhaps after only a few more calls. Start no new idea." Since Q667, the runner estimates the tokens of a summary at once, at the full price for reading, and corrects the number when the agent ends. In the finished runs with Sonnet and Opus, all estimates together were 4.3 and 3.1 times as high as the exact numbers.

The reviewer calculated the new count for the 83 agents of the four finished runs with Sonnet and Opus. 26 of them would get the message only because of the estimate, at about 60% of their limit, and would leave about 40% unused. This is a calculation from the logs, not a run.

- **a)** The message ignores the estimates. All limits still count them at once.
- **b)** The message counts them too. These agents stop earlier.
- **c)** A lower estimate, for example with the price for stored text. It changes Q667, and the count can then be too low again.

**Recommendation: a.** It is one small change, and no limit gets weaker.

**What waits:** the Sonnet run of Q648. The six runs with Haiku don't: the two earlier ones had no summaries.

## Q674: may an estimate alone end the final report?

If the count reaches the whole budget, the run stops, and only a larger budget lets it go on (Q201). With Q667, an estimate alone can cause this. Then the final report is missing for good, although budget is left. The reviewer showed this with the fake client. Rules and results are not lost.

With Sonnet this is unlikely: its two runs used 5.7 and 7.8 of 12 million tokens.

- **a)** If only an estimate reached the whole budget, the runner stops the agent and waits for the exact number. If that is below the budget, the report goes on. If not, the run ends as now.
- **b)** As now: the run ends without a report, and you can allow a larger budget.

**Recommendation: a.** The budget stays the same, and the exact number decides.

**What waits:** the Sonnet run of Q648, if you choose a.

**Only for a later run with Opus:** its two reports needed 1.35 and 1.38 million tokens, but the reserve for the report is 1 million. They were only finished because the summaries were counted late. So such a run needs a larger reserve, and I ask when one is planned.

## Q675: does the tool for patterns count places where the added constant would be 0?

It is for the new tool that shows the cycles of a pattern. In our compiler, a rule for `a + constant` also fits a plain value, with the constant 0. This is [decided for addresses](decisions.md#applying-rules-), and the compiler does it at every operand (read in `Rules.cpp` and `compiler.rs`, not measured). So a rule for `(xor (add _ #_) _)` could be used for every `xor`, but adding 0 saves nothing there.

- **a)** The tool counts such places only for the address of a load or a store. `(xor (add _ #_) _)` then finds only places with a real addition.
- **b)** It counts them everywhere, exactly as the compiler does. Then the same pattern shows the cycles of nearly every `xor`.

**Recommendation: a.** An agent wants to know what its idea could save, and b would show far too much.

**What waits:** nothing. The tool is built with a, and changing it later is one small place in the code.

## Q672: should our compilers use LLVM's scheduler before register allocation?

It changes the order of instructions before LLVM chooses registers. You wanted [to decide with numbers from all four real ISAs](decisions.md#runs-of-the-optimization-harness) (Q659). [They are here](slowest-places.md#llvms-scheduler-on-all-four-real-isas): 0.4% fewer cycles at `-O2` on RV32IM and OpenRISC, 0.2% fewer on ARM, and 0.1% more on Lanai. Single programs lose up to 7% on ARM and 8% on Lanai.

Our simulator never waits for a loaded value, so it can't show the scheduler's main gain on real processors.

- **a)** It stays off. The question comes back when a cost table says how long an instruction waits for a loaded value.
- **b)** On for all ISAs, after the planned runs. It needs a strict review of what the prover assumes about LLVM, all tests again and new starting numbers.
- **c)** On only for ISAs where a measurement shows a gain. The same work as b, a setting for each ISA, and a measurement for each new one.

**Recommendation: a.** The gain is small for so much work.

**What waits:** nothing. Until you decide, it stays off.
