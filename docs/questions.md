# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Small changes after the three runs: Q347 to Q349

**Waits:** nothing yet. Needed before [stage 4](next-steps.md#stages), the runs on the four real ISAs. The facts are from the logs of [the three small runs](harnesses.md#the-three-small-runs), and the code was checked.

**Q347: May the prompt say that a rule writes each name only once?** Four of six refusals had this reason. The new line, below the one about `$dst` in `prompts/selection/agent.md`:

> - Each name is written only once, also `$dst`. Use a new name for each value in between, even if you do not need the old one any more.

- **(a, recommended)** Yes.
- **(b)** No. The refusal explains it, and costs one more try.

**Q348: What happens to the wrong warning "it is never used"?** The check looks only at the pattern itself (`why_hidden` in `crates/rules/src/compiler.rs`). So it calls `(load8u $a)` unused, although it is needed when an offset does not fit.
- **(a, recommended)** The tool warns only if the work list stays as good without the rule. This is the check that `remove_rule` already does. It takes some time for each rule with a warning, which must be measured first.
- **(b)** Only the text changes: "it may never be used", and the prompt says that a refused removal is fine.
- **(c)** Nothing changes. The refusal protects the rules.

**Q349: What about Claude Code's limit in dollars?** Six of nine Haiku agents wrote that 0.50 dollars is tight. Each of the nine cost at most 1.7 cents, and nobody gave up an entry because of it.
- **(a, recommended)** Nothing changes now. It did no visible harm, and the prompt already explains it. Look at it again after stage 4.
- **(b)** The limit that Claude Code gets is higher, such as 5 dollars, and only the count of tokens in our tool ends the run. Then the safety net is weaker.

The next one is Q350.
