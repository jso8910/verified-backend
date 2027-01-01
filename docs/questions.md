# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q572.

**Q571: may one half sentence that the designer has not seen stay in an explanation for agents?** Nothing waits for this any more: both ordered runs use it, because [what Claude may do while the designer cannot be reached](decisions.md#small-details-that-the-coordinator-may-settle) (Q550 a, points 2 and 3) covers it. The designer decides afterwards. If they decide otherwise, the results of the runs say so.

- `find_instructions` explains the signs in its answers. The approved text says: "An effect that begins with `if c:` happens only if `c` is not 0. Otherwise, its register keeps its value, or nothing is stored." Now, "unless the effect says what happens otherwise" follows.
- The reason: since [Q409](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away), the old sentence is false on Lanai. If the condition of some instructions is false, their flags are unknown, and the effect says so.
- The coordinator added it while joining the branches. An agent that did not write it checked both texts against the printed effects of all instructions (1 January 2027). On Lanai, the old one is false for 33 effects and the new one true for all 471. On ARM, none of the 2,449 effects says what happens otherwise, so both texts mean the same there. It recommends the new text.
- The prompts themselves are word for word the approved ones.
- a) (recommended) It stays.
- b) Another wording, or only for ISAs that need it. The results of the runs then say which text the agents had.
