# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q175. What does the prompt say about a register that is 0 only by convention?

**What waits:** nothing at the moment. The answer is needed before the review of B4, probably on 30 December 2026.

[Decided](decisions.md#what-the-prompt-says): if no register always reads 0, the prompt says so clearly. The example there for OpenRISC names `r0` as 0 "only by convention". The branch says instead: "No register always reads 0, not even `r0`. Software may keep a register at 0 by convention, but rules cannot rely on it." The reason: the tool cannot know which register this is. isa-spec has it only in comments (`crates/isa-or1k/src/abi.rs`, from section 4.4 of the manual), and not as data.

- **a. Keep the general sentence (recommended).** It is true for every ISA without such a register. In the last round of questions, all four models understood that `r0` is not always 0, and all 42 rules that they wrote were proved.
- **b. A new field in the ABI of isa-spec names such a register.** Then the sentence says exactly what the example says, but isa-spec and every ABI need a change.

The next one is Q176.
