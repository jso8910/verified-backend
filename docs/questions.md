# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

These three are about [facts and the proof helper](decisions.md#facts-and-the-proof-helper). They block only units B9 and B11, and the part of B4 that lists facts.

### Q105. What happens in the optimization harness when the helper has proved a rule?

You decided that the rule is then "checked against the current rules again and then added". In the selection harness, that fits. In the optimization harness, an earlier decision says that a submission changes nothing until an agent accepts it, after it was measured. Both cannot hold there.

- **a. The submission counts as proved, and then goes the normal way (recommended).** The tool measures it, and its author gets the result and accepts it or not. If the author is gone, the agent that now has the area gets the submission with its note, as decided for rules that waited because of their cost.
- **b. The tool accepts it by itself** if the measurement passes the server's rules. Nobody then compares it with other versions of the same idea.

### Q106. Who gets the facts if an area changes hands?

You decided this for an entry, which only the selection harness has. In the optimization harness, agents take over areas, and later rounds get single ideas.

- **a. Facts follow the notes (recommended).** An agent that takes over an area in the same round gets its facts. An agent of a later round gets only the facts that belong to an idea that it is handed. Facts from the helper stay hidden in both cases.
- **b. Nobody gets them.** New agents then prove the same facts again.

### Q107. Which tool lists the facts that an agent may see?

- **a. `work_list` (recommended).** Both harnesses have it, and for an entry it already shows earlier attempts and counterexamples. It gets one more option that lists the facts with their conditions, statements and descriptions. No ninth tool is needed.
- **b. A tool of its own.** Easier to find for an agent, but every tool costs tokens in every call.

The next one is Q108.
