# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## A refused rule that another rule needs: Q344

**Waits:** the merge of [the areas](decisions.md#areas-of-the-optimization-harness) ([#104](https://github.com/jso8910/verified-backend/pull/104)), together with the rules after selection (part C2), probably tomorrow.

An agent may add a rule that fits no list without asking, if a rule inside its area needs it (Q330.1). The server checks that without an LLM. Your decisions don't say what happens if the orchestrator has already refused the idea of this added rule.

**Q344: May the agent then still add it?**
- **(a, recommended)** Yes, if a rule inside its area really needs it. Then it's no longer a separate idea, and the server has checked the need. The report counts these cases. This is how it is built now.
- **(b)** No, the refusal holds until the end of the round. Then a good rule inside the area can fail because of an earlier answer about something else.

## The 10 minutes for the proofs of one pattern: Q345 and Q346

**Waits:** the change that builds the 10 minutes (Q311, Q320), from tomorrow, and so the run with only the search on ARM. It is written with both recommendations for now. The small runs don't wait.

You decided that all proofs of one pattern together get 10 minutes, and that no new one starts afterwards. Two details are missing.

**Q345: What happens to the other candidates of the pattern when the time is over?** Each candidate is first tried with random inputs, without the solver, for at most about one second (`RANDOM_LIMIT` in `crates/prover/src/lib.rs`).
- **(a, recommended)** Random inputs still sort out the wrong ones, and only the rest is listed as undecided. The list then has fewer rules that are certainly wrong, and fewer optional entries get an agent only because of them.
- **(b)** All are listed as undecided at once. This is faster, but many of them can be wrong.

**Q346: Which times of the solver count?** For a candidate, it answers two questions: is the rule right, and may its result be in the stack pointer? Before that, the search asks it other questions, which look for a fitting constant for a whole group of instructions (`crates/search/src/constant.rs`). Each of these has a limit of its own.
- **(a, recommended)** Both questions about a candidate count. Those that look for constants don't, because they prove no rule.
- **(b)** All three kinds count. Then looking for constants can use up the time before the first proof.
- **(c)** Only the question whether the rule is right.

The next one is Q347.
