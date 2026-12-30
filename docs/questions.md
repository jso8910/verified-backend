# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q239: which parts of the answer to `/usage` does the runner accept?

**Waits for it:** the practice run with Haiku, from about 12:00 on 30 December.

The runner asks Claude Code's `/usage` before a run, and does not start if paid credits are on, or if it cannot read the answer (Q204). It refuses every line that it does not know. The real answer has more than the four lines about limits: a section "What's contributing to your usage?", with lines such as "Last 24h · 10355 requests · 33 sessions" and "82% Start fresh when you switch tasks". So no run could start now. Source: `claude -p "/usage"`, version 2.1.358, run on 30 December by the author and by the coordinator.

**Options:** (a) Accept exactly the forms of lines that this section has now, and only after its heading. Every other line still stops the start, and so do the words "credit", "overage" and "extra usage" anywhere. A new version of Claude Code may then stop a start until we look at it. (b) Ignore everything after the heading, except for those words. A new line about paid usage could be missed there. (c) Leave it, and no run can start.

**Recommendation:** a.

### Q235: may proofs about an unseen ISA be stored in a file?

**Waits for it:** nothing until somebody writes rules for such an ISA. **Only the designer's own message in the coordinator's chat counts for this one.**

Now `vb prove` only prints its answers for an unseen ISA, and stores nothing.

**Options:** (a) keep it so until a run needs more. (b) A file in the protected folder that begins with the warning. This changes the format of the file.

**Recommendation:** a.

### Q237: what happens to "this rule writes the stack pointer" if the repeated proof runs out of time?

**Waits for it:** the merge of the stored proofs, which is part of the joint version of phase A, from about noon on 30 December. **This asks Q234 again,** because what I wrote there was incomplete. I wrote that nothing wrong can happen with (a).

A stored proof also says whether the rule never writes the stack pointer. If two proofs of the same rule disagree about this, the file keeps the "no", so that the contradiction is not lost. The review found a way to lose it (tried on a rule of ARM, with a "no" that the reviewer had written into the file by hand):

1. The file says "no".
2. The proof is repeated and runs out of time. As decided in Q234, the "no" is forgotten.
3. The next proof says "yes". The file now says "yes", and nobody hears that there was a contradiction.

A plain `vb prove` right after the contradiction also passes without a message.

**Options:** (a) As decided in Q234, and the documentation says what can get lost. (b) Keep the whole old answer. Then an answer that somebody wrote by hand stays too. (c) Forget the proof, but keep the "no", as a new form in the file: "unknown, and it writes the stack pointer". `vb prove` fails as long as the "no" is there.

**Recommendation:** c. The "no" then stays until the rule, the prover, the specification or Z3 changes, as decided in Q214. It changes the form of the file, which is not in use yet.

### Q238: is a contradiction stored at once if `vb prove` stops before its end?

**Waits for it:** the same as Q237.

If a repeated proof finds that a "proved" rule is wrong, `vb prove` says so, and stores "wrong" at its end (Q214). If the solver gives an answer that must not happen, `vb prove` stops and stores nothing (Q213). If both happen in one run, or somebody stops the run, the file still says "proved", and the next run accepts it. Source: the reviewer tried it by stopping the program, with a "proved" written by hand.

**Options:** (a) As now, and the documentation says so. (b) Store "wrong" at once, then go on with the other rules. (c) Store after each rule.

**Recommendation:** b. It is a small change, and it only does something in this rare case.

### Q240: does a run also stop if the evaluator cannot check the solver's example?

**Waits for it:** nothing. Now the agent gets an error, and the run goes on.

A run stops if the solver calls a rule wrong and the evaluator finds nothing wrong for the solver's example (Q206). There are two similar cases: the evaluator cannot run the example at all, or the solver's example has no value for something. Nothing wrong is accepted then, because the rule is refused. Source: the reviewer read this in the code (`crates/prover/src/question.rs`), and nobody has seen such a case.

**Options:** (a) The run goes on, and the log and the report name the rule as a mistake in our tool. (b) The run stops, like in Q206.

**Recommendation:** a. Such a case says that something is missing in our tool, not that the solver and the evaluator contradict each other.

The next one is Q241.
