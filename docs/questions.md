# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Q554: does an estimated cost show that a `combine` rule needs a rule outside of the area?

**What waits:** the first real run, from about 19:00 on 31 December. If there is no answer by then, option a holds, because it is the strictest one ([Q550](decisions.md#small-details-that-the-coordinator-may-settle)).

An agent may add a rule outside of its area if a `combine` rule inside is only worthwhile with it. If the tool does not know this, the need [is not shown](decisions.md#areas-of-the-optimization-harness) (Q549). If the search for costs reaches its limit, the number is only an estimate, which can be too high. Then a need could be shown that does not exist. [Q552](decisions.md#runs-of-the-optimization-harness) refuses estimates only for accepting a rule that no program notices. Every rule is proved and measured in any case.

- **a) (recommended) An estimate counts as not known.** The need is not shown, and the answer says so. If the other rule fits no list, the orchestrator is asked, as always.
- **b) The estimate counts.** The documents then say so.

**Not measured:** how often this happens. The reviewer found it by reading the code.

The next question is Q555.
