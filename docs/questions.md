# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Words near the code in the size of a rule: Q340

**Waits:** nothing. It should be answered before [choosing by cost](decisions.md#choosing-by-the-cost-of-whole-expressions) is merged, so that the order of the rules changes only once.

The number of bytes decides between ways with equally many cycles and additional registers. `Rule::bytes` adds up only the instructions (read in the code of `joint-i`). The word that a rule with `pool(...)` loads, such as `LDR rd=$dst offset=pool(c)` on ARM, isn't counted. The compiler uses one word for equal values within reach. So a use really costs between 0 and 4 bytes, and sometimes a jump around the words.

**Q340: Does such a word count?**
- **(a, recommended)** Yes, 4 bytes for each `pool(...)` of a rule. This is exact for a word that is used once, and too high for a shared one. Otherwise, such a load looks smaller than it is.
- **(b)** No, as today.

Nobody has checked yet whether (a) changes the order of any hand-written rule.

## Rules that fit no area: Q341 and Q342

**Waits:** the merge of [the areas](decisions.md#areas-of-the-optimization-harness) (part C7), probably tomorrow. The rest of the module is being built meanwhile.

You decided that a rule that fits no list belongs to its author until the end of the round, if the orchestrator allowed the idea (Q288). Two cases are open.

**Q341: What happens if another agent wants to replace or remove such a rule during the round?** The table of the decision says that the orchestrator decides about everything that is in no list. The text says that changing rules of another area is refused. Neither names this case.
- **(a, recommended)** The orchestrator decides. "Belongs to its author" then only means that the author need not ask again. Nothing changes without a decision, and the orchestrator can say no.
- **(b)** The server refuses it, as for a rule in another area.

**Q342: The author replaces such a rule by one that also fits no list. Is that allowed without the orchestrator?**
- **(a, recommended)** Only if the outermost operation stays the same, as for all versions of one idea. `ltu` and `gtu` count as the same, as in Q329. Otherwise the orchestrator is asked.
- **(b)** Always. Then an author could turn an allowed rule into any other one that fits no list, and nobody would look at it.

## The size of micro-ecc in the benchmark: Q343

**Waits:** the new programs of pair 4, and so [the draw of the hidden half](decisions.md#more-programs-for-the-benchmark), from now on. The first runs with an LLM don't wait.

You chose micro-ecc (signatures) for the benchmark. A program above 200 million instructions on any ISA is not measured until the simulator is faster (Q271). micro-ecc is above that on our made-up ISAs and on Lanai, mostly because of slow multiplication. All results were right. The largest numbers at `-O2` and `-Os` are on toyshort (measured on commit b94d6669, before the new memory functions):

| Work | Million instructions |
|---|---|
| P-256, one signature | 407 |
| P-256, one verification | 470 |
| P-192, one signature and one verification | 371 |
| P-192, one signature | about 171, calculated and not measured |

**Q343: How does it fit?**
- **(a, recommended)** One signature with P-192. The result is compared with the official example of RFC 6979. P-192 has smaller keys than P-256, which newer devices mostly use (from memory, not checked), but the code does the same kind of work. If the measured number is above 200 million, you are asked again.
- **(b)** One signature with P-256. It gets a place in one of the halves, but isn't measured until the simulator is faster.
- **(c)** Another program instead.

The next one is Q344.
