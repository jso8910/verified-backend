# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## The first run before the draw: Q307

**Waits:** the start of the first full run with an LLM, if the ten new programs are not merged by then.

**Q307: What does "the list of benchmark programs is fixed" mean while [the ten new programs](decisions.md#more-programs-for-the-benchmark) are still being added?** The first full run [may start before the draw](decisions.md#test-programs) if the list is fixed. The draw waits until these programs are merged and measured. A program joins only if it runs on all eight ISAs, so one of them could still turn out not to work.

- **(a, recommended)** The names and groups of the ten programs are fixed before the run, and adding and measuring them may go on during it. If one does not work on all ISAs, you decide what happens, without knowing any result of the run on benchmark programs. vb-advisor reads your decision this way too.
- **(b)** All ten programs are merged and measured before the run starts. Then only the draw itself can be missing, and the run probably starts later.

The next one is Q308.
