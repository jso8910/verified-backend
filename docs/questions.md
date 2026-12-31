# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Rules that an agent checked but did not submit: Q500

Decided (Q416.1): an agent that replaces another one gets the texts of the rules that were proved with `check`, but not submitted. Two things are open. This blocks the merge of the branch `runner-answers`, since 31 December 2026. The practice run on OpenRISC does not need it, because the change is for the selection harness.

**1. How long may this list be?** The new agent gets it in its first message, together with the note of the agent before. The code has no limit for this note, only the instruction "at most 200 words". `work_list` shows at most 100,000 characters of earlier submissions (all from the code).

- **a (recommended):** a setting of its own, 10,000 characters. The newest rules come first, and the text says how many are missing. The number is a guess, not measured. Reports and questions of agents have the same limit.
- **b:** the setting of `work_list`, 100,000 characters. That is no new number, but the first message can become very long, and every later call pays for it again.
- **c:** no limit.

**2. What does a third agent for the same entries get?**

- **a (recommended):** the rules of all agents before it. Otherwise, the rules of the first one are lost if the second one stops before it submits them.
- **b:** only the rules of the agent directly before it.

## How many proofs a harness makes at once: Q501

Decided (Q440): a harness limits how many proofs it makes at once when it starts. This is a setting, and 16 without it. Two things are open. This blocks the merge of the same branch, since 31 December 2026.

**1. Does the limit also hold at the end of a run?** There, the harness proves all rules again in the same way, with one proof for each processor (from the code, `Rules::prove_again`). So it needs as much memory as at the start: 1.1 GB for 16 at once, and 3.4 GB for 64 ([measured](harnesses.md#the-runner)).

- **a (recommended):** yes, the same limit.
- **b:** no, only at the start, as the decision says.

**2. How does somebody set it?**

- **a (recommended):** with an option `--proofs-at-once N` of `vb run search`, `vb run selection` and `vb run optimization`. 0 is refused.
- **b:** only in the code for now. Then changing it needs a new build.

The next one is Q502.
