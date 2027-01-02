# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q643.

## Q642: what exactly is compared with what in Q637?

[Q637 and Q641](decisions.md#runs-of-the-optimization-harness) decided that only the registers of the inputs and of the result count, when one rule is a replacement for another. They do not say whether an input is compared only with inputs, or also with the result. This matters because some results cannot be the stack pointer although the inputs can. Most of the affected rules seem to write their result more than once, with a conditional instruction.

**Counted** by the author with the rules of stage 4: for how many does an exact copy count as a replacement?

| ISA | Rules | With b | With a |
|---|---|---|---|
| RV32IM | 644 | 644 | 644 |
| OpenRISC | 465 | 465 | 465 |
| Lanai | 755 | 653 | 755 |
| ARM | 3,027 | 2,928 | 3,027 |

For b, the count used the function itself. Option a is not built yet, so its count comes only from the lists of registers.

- **a (recommended): inputs with inputs, and the result with the result.** Each input of the replacement must be able to be in every register that any input of the other rule can be in, and its result in every register of the other result. The program around a rule never puts the result where only an input can be. Every rule is still proved.
- **b: all with all,** as before. Nothing wrong gets accepted, but on ARM and Lanai about 100 rules each can then hardly be removed, even if an exact copy is there.

**What waits:** nothing stops. Option b is being built now, and a is a small change afterwards. It should be decided before `vb better-rules` is used on Lanai and ARM.
