# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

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

## A refused rule that another rule needs: Q344

**Waits:** the merge of [the areas](decisions.md#areas-of-the-optimization-harness) ([#104](https://github.com/jso8910/verified-backend/pull/104)), together with the rules after selection (part C2), probably tomorrow.

An agent may add a rule that fits no list without asking, if a rule inside its area needs it (Q330.1). The server checks that without an LLM. Your decisions don't say what happens if the orchestrator has already refused the idea of this added rule.

**Q344: May the agent then still add it?**
- **(a, recommended)** Yes, if a rule inside its area really needs it. Then it's no longer a separate idea, and the server has checked the need. The report counts these cases. This is how it is built now.
- **(b)** No, the refusal holds until the end of the round. Then a good rule inside the area can fail because of an earlier answer about something else.

The next one is Q345.
