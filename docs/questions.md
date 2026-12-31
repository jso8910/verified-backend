# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Q547: what may be accepted if no visible program notices it?

**What waits:** the first real run, from about 17:15 on 31 December. The answers in its prompts depend on it.

[Decided](decisions.md#runs-of-the-optimization-harness) are the main rules: a new rule must be proved and cheaper by its costs, equal cost is not enough, and for a `select` rule some constants are enough. These cases are not covered clearly:

1. **A new rule whose costs the tool does not know:** every `rewrite` rule, and a `select` rule if the solver had no answer. If the search for costs reached its limit, there is often an estimate: see [Q552](#q552-may-an-estimated-cost-decide-that-a-rule-is-accepted).
   - **a) (recommended) Refused,** and the answer says why. Nothing shows that it is cheaper. It is also refused today.
   - **b) Accepted.**
2. **A new `select` rule for something that the other rules cannot write at all.** So there is no cost to compare with.
   - **a) (recommended) Accepted,** because it covers something new.
   - **b) Refused.**
3. **Which costs count for `select` rules,** new and removed ones?
   - **a) (recommended) The four numbers that the compiler compares, in its order:** cycles, additional registers, bytes, changed flags. So the answer fits what the compiler does.
   - **b) Only cycles and bytes,** as for `combine` rules.
4. **A new `select` rule that replaces an old one at equal cost.**
   - **a) (recommended) Refused:** it is compared with the accepted rules including the old one.
   - **b) Compared without the old one.** Then it would count as something new.
5. **Several new rules in one submission, and one of them saves nothing.**
   - **a) (recommended) Refused,** and the answer names this rule. The others can be submitted again without it.
   - **b) Accepted** if at least one rule is cheaper.

**Not measured:** how often each case happens. No run has used this yet.

## Q548: when does a submission wait because of an accepted `combine` rule?

**What waits:** the first real run, from about 17:30 on 31 December.

1. **Q512 says that a submission waits if it makes the cost of an accepted `combine` rule unknown. What if that cost is unknown without the submission too?** This can happen if the solver is slow.
   - **a) (recommended) It does not wait.** It did not cause this.
   - **b) It waits.** Then one such rule stops every later submission that changes `select` or `rewrite` rules.
2. **What if a `combine` rule has an operation that no selection rule covers alone?** `vb generate` refuses the rule if the operation is in the replacement. If it is in the pattern, it warns that the rule has no effect. The harness does not check this yet, so a run could end with rules that `vb generate` refuses.
   - **a) (recommended) The submission waits,** and the answer names the operation. This also holds if a submission removes the last rule for an operation that an accepted `combine` rule needs. If the missing rule arrives later, the tool looks again.
   - **b) It is refused.** Then the tool does not look again.
   - **c) As a, but only for the replacement.** A rule without any effect could be accepted.

## Q549: when does a `combine` rule need a rule outside of the area?

**What waits:** the first real run, from about 17:30 on 31 December.

[Decided](decisions.md#areas-of-the-optimization-harness): an agent may add a rule outside of its area if a rule inside is not worthwhile without it, and is with it.

1. **What if the tool does not know whether the rule inside is worthwhile without the other one?**
   - **a) (recommended) Then the need is not shown,** and the other rule is not allowed because of it. If it fits no list, the orchestrator is asked, as always. If the rules cannot write one side at all without it, the need is shown.
   - **b) It is allowed.**
2. **Which kinds of rules can need another one?**
   - **a) (recommended) Only `combine` rules,** because only their costs show a need.
   - **b) Also a `rewrite` rule** whose result cannot be written without the other rule. This is useful, but needs a new comparison.
3. **What if the need ends before the submission is accepted?** Another change can make the rule inside worthwhile alone.
   - **a) (recommended) `accept` refuses it.** The server checks the need each time ([Q352](decisions.md#areas-of-the-optimization-harness)).
   - **b) What was allowed once stays allowed.**

## Q550: what may Claude do for the first runs while the designer cannot be reached?

**What waits:** the first real run, from 18:00 on 31 December, if a new question comes up then.

- **a) (recommended) This exception, only for the optimization runs that the designer has ordered by then, and only until they are back:**
  1. For a question about what a run accepts, Claude takes the strictest option: the one that refuses or waits.
  2. If a review shows that a sentence in a prompt is false, Claude corrects this sentence, and changes nothing else in the prompts.
  3. Claude writes each case down here with the reason. The designer decides afterwards. If they decide otherwise, the results of the run say so.
  4. It never holds for what counts as proved, total budgets, the hidden half, the unseen ISA or the limits of the computers. If such a question comes up, the run waits.
- **b) No exception.** The run waits for each answer.

## Q551: who gets an idea that became worthwhile after its round, if there are no areas?

**What waits:** nothing yet. The first runs have areas. It is needed before [the experiment](harnesses.md#experiment-areas-or-a-message-board) with the settings "board" alone and "neither".

- **a) (recommended) The first agent that works, by name.** It is built this way for now.
- **b) The next new agent, at its start.**

## Q552: may an estimated cost decide that a rule is accepted?

**What waits:** the first real run, from about 18:00 on 31 December.

This is only about a new rule that no visible program notices. If the search for the cost of the other rules reaches its limit, the answer is often an estimate that can be too high, and nothing marks it. Then a new rule can look cheaper than it is. The rule is still proved, so it can only be useless, and never wrong. [Q522](decisions.md#costs-before-the-proof) allows such a number to decide whether a rule is worth a proof or gets a warning, but not whether it is accepted.

- **a) (recommended) Mark the estimate, and refuse the new rule** as one with an unknown cost (Q547, part 1, option a). A removal is refused already in this case, because a cost that is too high never speaks for it.
- **b) Let the estimate count.** The documents then say so.

**Checked by the reviewer with a test:** a new rule of the same cost is refused, but accepted if the search reaches its limit. How often this happens was not measured.

## Q553: two rules that do the same, if no visible program notices them

**What waits:** the first real run, from about 18:00 on 31 December.

Both cases are accepted today, which the reviewer showed with tests. Neither gives wrong code: the rule set only gets larger.

1. **Two new `select` rules of the same cost in one submission.** Each one is compared only with the old rules.
   - **a) (recommended) Refused,** and the answer says that one of them is enough. This fits Q547, part 5, option a.
   - **b) Accepted.**
2. **A new `combine` rule that does exactly what an accepted one does,** with another name. The tool cannot compare two `combine` rules yet.
   - **a) (recommended) Accepted for now,** and the documents name this gap. The compiler then uses only one of them.
   - **b) The first run waits** until the tool can compare them.

The next question is Q554.
