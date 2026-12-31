# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## What counts as proved: Q506 and Q507

Both block the merge of `prover-answers` (#134), since 31 December 2026. They come from its review. The review found no wrong rule that counts as proved.

### Q506: does Q420 also hold for a load or store that contains the address of a symbol?

Decided (Q420): a rule for the address of a symbol must work for every 32-bit address, so Lanai's `SLI` is refused. The decision names only `SLI`. Lanai also has `LD_SLS`, which loads directly from an address of 21 bits inside the instruction. A symbol at a higher address does not fit, and then the linker reports an error.

The branch refuses this rule too. It is the only known one that changes: it is in a test, and the reviewer proved all 120 rules with symbols or branches in our rule sets again.

- **a (recommended): yes, the same for every instruction that contains the address of a symbol.** The reason is the same: the program would only link if its data is at a low address.
- **b: no, only for rules that calculate an address.** Then loads from symbols can be one instruction on Lanai, but large programs may not link.

### Q507: when does the search for an example stop?

Decided (Q414 and Q496): if the solver runs out of time at the question whether the assumptions of a rule are possible, the tool searches for an example itself. The author chose the limit: 4,000 changes of one input. It decides whether some rules count as proved, so it is your decision. It can never make a wrong rule count as proved, because the solver has already shown the rest.

Measured by the reviewer on 31 December 2026 with a slow build, on 218 questions for Lanai and ARM7TDMI: every search for a possible list found an example, after at most 11 changes. A search without success took up to 53 s with 4,000 changes, and this time is outside the solver's limit.

- **a (recommended): 200 changes.** This is 18 times as much as was ever needed. A search without success would end after about 3 s in the slow build, which is calculated and not measured.
- **b: 4,000.** It may help for a rule that is harder than all of ours, but no such rule is known.

The next one is Q508.
