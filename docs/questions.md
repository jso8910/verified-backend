# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q642.

## Q640: does Q637 also hold for `vb better-rules`?

[Q637 a](decisions.md#runs-of-the-optimization-harness) decided that a rule with several instructions can count as a replacement, and that only the registers of the inputs and of the result count. The question named the three places that use this comparison today: new rules, removed rules and the warning that a rule is never used. The new command `vb better-rules` ([#179](https://github.com/jso8910/verified-backend/pull/179), not merged) is a fourth one. It puts better rules of a new search into a finished run, and it uses the same function.

**Checked** (by its reviewer, with a test on the server): today the command leaves out a better rule with an intermediate value if the old rule can take the stack pointer, and then says that the search found nothing better.

- **a (recommended): yes, the same comparison everywhere.** Every rule is still proved, and the work list is still checked for missing or worse entries.
- **b: no.** The command keeps the stricter comparison, and lists the better rules that it left out.

**What waits:** the merge of this command, and with it the allowed searches on Lanai and ARM (Q591).

## Q641: a correction to Q637, because one reason in it was wrong

**My mistake:** Q637 said that the tool compares separately whether a rule can be used when no register is free. That is not true. Its author found this before building anything, and the coordinator checked it in the code (`usable_instead`, `latest` and `why_hidden` of `crates/rules/src/compiler.rs` and `worthwhile.rs`). Nothing of Q637 is built.

**Why it matters:** in a few places, the compiler has no free register, for example while it moves the stack pointer. There it skips a rule that needs one and takes the next. With Q637 as decided, the tool could call this next rule useless, because a cheaper one exists that needs a register. No wrong program could come from this, because every rule is proved. The work list also checks separately that the compiler can still copy, move the stack pointer and reach the stack frame without a free register. Whether it covers every such place is not checked. Slower code there could go unnoticed.

- **a (recommended): Q637 with one more condition.** A rule counts as a replacement only if it also needs no more additional registers than the other one. The tool already counts these. An intermediate value that can be in the register of the result needs none. So an exact copy counts, and so should the replacements in the two refused submissions of Sonnet 1: both removed rules need no additional register. This is read in the log and the code, not tested yet.
- **b: Q637 exactly as it was decided.** Only the work list then protects the places without a free register.
- **c: nothing changes.** Then the tool still refuses such replacements.

**What waits:** the small change for Q637, and with it Q640. If you choose a, it holds for `vb better-rules` too if Q640 is a.
