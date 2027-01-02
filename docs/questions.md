# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q670.

Q669 must be answered before the change for last resorts by cost is merged, which the six runs of Q645 need, probably from about 2:00 on 2 January.

## Q669: May the compiler stop if branches for a `select` are too deep inside each other?

If no rule is cheaper, the compiler writes a `select` as a branch with a copy. Since [Q652 and Q653](decisions.md#choosing-by-the-cost-of-whole-expressions), this competes by cost, so the branch itself can need another `select`, which can become a branch again. In a mistake of ours, this could go on forever. The change now stops with an internal error if more than 1,000 are inside each other.

- **An endless loop always reaches this limit** (the strict reviewer checked it by reading).
- **A compilation that would end reaches it only with a strange set of rules.** Each level costs less than the one around it, by at least a branch and a copy. So 1,000 levels need rules whose cheapest way for one branch costs at least 1,000 times as much as a branch and a copy. We know of no such rules. In our tests with rules made for this, at most 11 were inside each other.
- **After the search has reached its own limit of steps, or with the random rules of our tests,** nothing proves that the costs fall. So the error could come there too.
- **It can never give a wrong program.** But nothing forbids such a strange set of rules, so in theory the limit can refuse a correct program. That is why this is a question.

a) **(recommended)** Yes, 1,000, with the internal error. A clear error is better than a compiler that never ends.
b) Yes, with another number. A higher one makes the strange case even less likely, and the error comes a little later.
c) No limit. Then a mistake of ours could make the compiler run forever.
