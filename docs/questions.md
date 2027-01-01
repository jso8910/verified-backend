# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q573.

**Q571: may one half sentence that the designer has not seen stay in an explanation for agents?** Nothing waits for this any more: both ordered runs use it, because [what Claude may do while the designer cannot be reached](decisions.md#small-details-that-the-coordinator-may-settle) (Q550 a, points 2 and 3) covers it. The designer decides afterwards. If they decide otherwise, the results of the runs say so.

- `find_instructions` explains the signs in its answers. The approved text says: "An effect that begins with `if c:` happens only if `c` is not 0. Otherwise, its register keeps its value, or nothing is stored." Now, "unless the effect says what happens otherwise" follows.
- The reason: since [Q409](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away), the old sentence is false on Lanai. If the condition of some instructions is false, their flags are unknown, and the effect says so.
- The coordinator added it while joining the branches. An agent that did not write it checked both texts against the printed effects of all instructions (1 January 2027). On Lanai, the old one is false for 33 effects and the new one true for all 471. On ARM, none of the 2,449 effects says what happens otherwise, so both texts mean the same there. It recommends the new text.
- The prompts themselves are word for word the approved ones.
- a) (recommended) It stays.
- b) Another wording, or only for ISAs that need it. The results of the runs then say which text the agents had.

**Q572: what happens to the finished run if the prover contradicts itself about the new rule that replaces a refused one?** Nothing waits for this. It is about the start that [searches again for one rule](decisions.md#starting-and-continuing-an-optimization) (Q569), found in its review.

- It can happen in two cases: today's prover refutes the new rule right after the search has proved it (read in the code, not tried), or the log of the run has an old "wrong" about exactly this rule (tried by the reviewer). On Lanai, neither is expected: the log of `stage4-lanai` does not have this rule, and the start on a copy worked.
- a) (recommended) As it is now: the log of the run gets the contradiction, and nobody can start from this run any more. This is the strictest option, and nothing is hidden. But the run never had this rule.
- b) The start only stops with an error, and the run stays usable. Then the contradiction is stored nowhere.
- c) The log of the new optimization gets it, and the run stays usable. This needs a log of an optimization that never started, which does not exist yet.
