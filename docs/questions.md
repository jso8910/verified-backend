# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q570.

**Q569: how does the run on Lanai start without the rule of stage 4 that is refused now?** [The run on Lanai](progress.md#the-second-run-on-arm-and-the-first-on-lanai) waits for the answer. ARM does not. Asked on 31 December 2026, at night.

An optimization takes its first rules from the log of its run and proves them again. One rule of `stage4-lanai`, `value_sli.2`, puts the address of a symbol in a register with one `SLI`. The prover refuses it since Q420, because `SLI` cannot hold every address. So the start would stop and report a serious mistake of the prover (read in the code, `unproved` in `crates/harness/src/proved.rs`, not tried). A search without an LLM has found a replacement with two additions, and it is proved. But it is not in the log of the run, and [a run uses only its own rules](decisions.md#a-run-uses-only-its-own-rules).

- a) **The start searches again for the pattern of this one rule, without an LLM (recommended).** A new option names the rule. It only works if the prover of the run was another version and today's prover calls the rule wrong. The start writes the old rule, the reason and the new rule into the log of the optimization, and proves the new rule like every other one. Its origin is `search:stage4-lanai/first`. The files of stage 4 stay as they are. The result says that one rule was replaced. This is a small change with a strict review.
- b) Start without the rule, and let the agents find a new one. Until then, no program with a global variable can be compiled, so the harness can hardly measure anything.
- c) Repeat stage 4 on Lanai, with an LLM and a budget of its own. The first time cost about 10 cents. All its other rules could change too.
- d) No run on Lanai for now.
