# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q184. What if the question about the stack pointer has no answer when a run continues?

**Waits:** the join of the state of a run (B2, #41) with the stack pointer check, and so the first small test with a real LLM. From about the morning of 30 December 2026.

The solver is asked whether a rule may move the stack pointer, with a limit of 60 seconds. If it proves that the rule may, the rule can cover an entry of the work list that needs this. When a run continues, [its rules are proved again](decisions.md#details-of-the-selection-harness), and this question is asked again too. On a busy computer, it can have no answer this time. Then [the rule counts as "may not"](decisions.md#stored-proofs), and the entry that was covered would be open again. (Source: the code of B2 and of the stack pointer check, read by the author of B2. It was not seen in a run.)

Once proofs are stored, their file has the answer, and nothing is asked again. So this is about the time until then:

- **a) Like a proof without an answer (recommended).** The tool asks again, one rule at a time, with a limit up to four times as long. If that fails too, the run does not continue, the error names the rule, and nothing changes. This is the rule that you already chose for proofs, and needs nothing new in the log.
- **b) The log of the run keeps the answer,** and it is not asked again. The run always continues, but trusts a line in its log for this answer, unlike for proofs.
- **c) The entry becomes open.** The run always continues, but finished work can be lost, and depends on how busy the computer is.

The next one is Q185.
