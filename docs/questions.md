# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q571.

**Q570: what happens if an agent on Lanai tries the replaced rule again?** Only [the run on Lanai](progress.md#the-second-run-on-arm-and-the-first-on-lanai) waits for the answer, since 1 January 2027. ARM does not.

The start of this run [replaces `value_sli.2`](decisions.md#starting-and-continuing-an-optimization), the address of a symbol with one `SLI` (Q569). But the log of stage 4 still says that this rule is proved. An agent can easily have the same idea. Then today's prover says "wrong", and the harness takes that for [a contradiction of the prover](decisions.md#stored-proofs) (Q317, Q355): the run ends for good, and no optimization can start from `stage4-lanai` any more (read in the code by the agent that builds Q569, and partly checked by the coordinator; not tried). In truth it is no contradiction: since Q420, a proof has to show more than before.

- a) **For exactly this rule, the old "proved" does not count (recommended).** This only holds for the replaced rule, and only for answers of a prover with another version than the one that refused it. It holds in this optimization, if it is continued, and if a later start reads its log. The agent hears "wrong" with the reason, as for any other rule. A "proved" of today's prover, all other rules and the question about the stack pointer stay as they are. A small change with a strict review.
- b) Change nothing. The first agent that tries the rule ends the run.
- c) The harness refuses this rule for agents before it asks the prover, and says why. Then nothing about contradictions changes. But it is a special case that nothing else has.

If there is no answer when everything else for Lanai is ready, Claude builds c, because [Q550 a](decisions.md#small-details-that-the-coordinator-may-settle) says to take the strictest option meanwhile.
