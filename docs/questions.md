# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Accepting a change that another agent measured: Q493 and Q494

Decided is that after a take-over, [the first `accept` is refused once and shows the numbers](decisions.md#details-of-the-optimization-harness), because only the old agent saw the result (Q479). The agent that builds this read the code on 31 December and found two cases that the decision does not name. The rules are proved and measured in every case. **Waits:** nothing. The branch has (b) in Q493 and (a) in Q494, which is what the decisions say word for word.

**Q493: Is the first `accept` also refused if the new agent has already seen the numbers?** It can see them with `work_list` before it calls `accept`. The log knows which result reached which agent.

- **(a, recommended)** No. It has seen what the refusal would show, so this only saves a call.
- **(b)** Yes, always once.

**Q494: Does the same hold for an idea of an earlier round?** A new agent [gets the left-over ideas](decisions.md#more-details-of-the-optimization-harness) for its area (Q467). Today it can accept one without having seen its numbers.

- **(a)** It stays so.
- **(b, recommended by the coordinator)** Its first `accept` is refused once and shows the numbers, as after a take-over. The reason is the same: only an agent that has stopped saw the result. The agent that builds this recommends (a) for now, only because the decision does not name this case.

The next one is Q495.
