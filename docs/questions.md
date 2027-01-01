# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q572.

**Q571: may one half sentence that the designer has not seen stay in an explanation for agents?** The second run on ARM waits for this, since 1 January 2027, 1:36. Everything else that [its order](progress.md#the-second-run-on-arm-and-the-first-on-lanai) asks for holds. The run on Lanai needs the answer too.

- `find_instructions` explains the signs in its answers. The approved text says: "An effect that begins with `if c:` happens only if `c` is not 0. Otherwise, its register keeps its value, or nothing is stored." Now, "unless the effect says what happens otherwise" follows.
- The reason: since [Q409](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away), the old sentence is false for nine of Lanai's operations. If their condition is false, the flags are unknown, and the effect says so. On ARM, no effect says that, so the addition changes nothing there.
- The coordinator added it while joining the branches. The order allows small changes of wording from the review, and this is none. The prompts themselves are word for word the approved ones (compared with the printed ones).
- a) (recommended) It may stay for both runs, and ARM starts at once.
- b) Only ISAs that need it get the half sentence, so ARM has exactly the approved text. This needs a new version with a review and all tests. For Lanai, the question stays the same.

Without an answer, neither run starts with a text that was not approved. If there is no answer when the change for Lanai (Q569, Q570) is ready, b is built together with it, so that at least ARM can start.
