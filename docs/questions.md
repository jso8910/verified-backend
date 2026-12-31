# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Attacks between agents: `attack-answers`

Q509 and Q510 block the merge of `attack-answers` ([#137](https://github.com/jso8910/verified-backend/pull/137)), since 31 December 2026, 11:03. The practice run waits for this merge. Both come from its review.

### Q509: may a yes to replacing a rule be used for a rule of another operation?

Decided (Q434): a yes to replacing does not allow removing. The reviewer showed with a test: an agent gets a yes for a better version of a rule for `xor`. Then it replaces this rule by one for `add`, with the same note. Nobody is asked, and no rule for `xor` is left. The other checks of `accept` still hold (required entries, cycles, size), so the rules stay correct.

- **a (recommended by the reviewer and Claude): a new rule with another outermost operation counts as removing the old one,** so the orchestrator is asked. Q342 already uses this border for authors.
- **b: the yes holds only for the new rule that the question showed.** This also catches a narrower pattern, such as `xor $a 0` for `xor $a $b`, but asks again for each new version.
- **c: leave it,** and look at it in the practice run.

### Q510: does an earlier yes survive a later no?

Decided (Q424): a yes holds only for the text of the note that the orchestrator saw. Example: yes to text 1, then no to text 2 of the same idea, then the agent writes text 1 again. The branch allows the rule now, and a test expects this. No decision says it.

- **a (recommended): the last answer counts.** After a no, an earlier yes for this idea holds no longer. The orchestrator may know more by then, and the agent can still appeal once.
- **b: the yes stays,** because it was for exactly this text.

## `combine` rules in the optimization harness and in the compiler

Q511 to Q515 come from the writers of `combine-harness` and `combine-costs`. They wait with these parts only, and build the rest. The practice run does not wait for them. The facts come from the decisions named here. How often each case happens is not measured.

### Q511: with which call does an agent ask for the measurement of a rule that became worthwhile?

Decided (Q399): such a rule is only proved, and the agent asks for the measurement if it wants one.

- **a (recommended): with `accept NUMBER`.** It starts the measurement and waits up to two minutes (as in Q435). Then it is refused once and shows the numbers, because the agent has not seen any (as in Q479).
- **b: with a new argument `measure` of `work_list`.**
- **c: the agent submits the rules again.**

### Q512: what if a submission makes the cost of an accepted `combine` rule unknown?

This happens if the search for the cost reaches its limit with the new rules.

- **a (recommended): the submission waits,** and the answer names the accepted rule. So nothing is switched off without a known reason, and no rule with an unknown cost stays.
- **b: the accepted rule stays on.**
- **c: the accepted rule is switched off.**

### Q513: what happens to an accepted rule that was switched off, if it becomes worthwhile again?

Decided: a rule that costs too much is kept, and agents hear which rules became good again.

- **a (recommended): the tool tells its author, or else the agent of its area, and the orchestrator,** with the text of the rule. Someone submits it again, and it is proved and measured like any other.
- **b: the tool makes a waiting submission of it by itself,** and proves it when it becomes worthwhile. This is closer to other waiting rules, but it is a submission that nobody made.

### Q514: when does a new `select` rule wait because of its cost?

Decided ("Costs before the proof"): a rule waits if its right side is not cheaper for any constants, and also if it is cheaper for only some of them. The text does not say whether this holds for `select` rules too. They differ from `combine` rules: the compiler takes a `select` rule only where it is the cheapest, so one that is worse for some constants does no harm.

- **a (recommended): it waits only if it costs more for all of its constants.** At equal cost, it goes on. If no visible program notices it, it is refused as not better (Q286).
- **b: the same as for `combine` rules:** it waits as soon as it is not cheaper for some constants.

### Q515: what if the expression before a `combine` step has no cost, but the one after it has one?

"No cost" means that no selection rule can write it, that the cost has more than 32 bits, or that the search reached its limit. Decided (Q363): the compiler makes no step to an expression without a known cost. It does not say what happens if the expression before the step has none.

- **a (recommended): the compiler makes no step, and in the harness the rule waits.** The answer says which side has no cost. A missing selection rule stays visible.
- **b: the step counts as cheaper, if no rule can write the old expression.** Then some programs compile only because of a `combine` rule.

The next one is Q516.
