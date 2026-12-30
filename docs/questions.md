# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

None is urgent.

### Q267: how does an agent wait for a new build of LLVM?

**Waits for it:** the second piece of `compile`, from about 31 December.

[Decided](decisions.md#details-of-the-selection-harness) (Q266): if a rule needs a new build of LLVM, `compile` answers at once, and the build runs in the background. An agent that has nothing else to do could now call `compile` again and again, and each call costs tokens.

- **a) An argument `wait`:** the call waits for the build, for at most two minutes. The answer then says whether it is ready, still running or has failed.
- b) No argument. The log of the first run shows whether this happens.

**Recommendation:** a. In [an earlier measurement](harnesses.md#time-of-a-trial), such a build took 14 s. The two minutes are my proposal, not measured.

The next one is Q268.
