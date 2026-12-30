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

### Q241 to Q243: gaps that the first attacks on the harness found

**Wait for them:** the corrections in B7, before the first full run with an LLM. The practice run does not wait. No unproved rule was accepted in these attacks. Source: the author of the attacks, measured on `toymin`. The coordinator checked in `crates/harness/src/run.rs` that only the field `rules` is measured.

Already decided, so no question: the names in `replaces` count for the 64 KiB of a submission too. Until now they do not, and a refused submission with 100,000 invented names made the answer of `work_list` 6.7 MB long for all other agents.

**Q241: how many earlier attempts does `work_list` show for an entry?** Many submissions of a normal size could make the answer too long as well. Claude Code shows at most 500,000 characters of it.

- Options: (a) only the newest attempts that fit into 100,000 characters, and the answer says how many are left out. (b) No limit.
- Recommendation: a. The number is a guess: `work_list` has about 24,000 characters without attempts.

**Q242: do the other texts of a call get a limit?** Names in `work_list`, `remove_rule` and `report_problem`, and arguments that nobody can read, may have up to 4 MiB. They go into the log. Nine such calls made a log of 52 MB.

- Options: (a) all arguments of a call together have at most 128 KiB, checked before anything goes into the log. (b) No limit.
- Recommendation: a. It is twice the size of the largest submission.

**Q243: which characters may a rule file contain?** A comment can hold characters that nobody sees, such as a carriage return. Our reader ignores comments, so only the proved rule counts. But an editor could show the rest of the comment as a line of its own, and a reader would take it for another rule.

- Options: (a) refuse control characters, except line breaks and tabs, and invisible characters of Unicode, in every rule file. (b) Only ASCII. (c) Leave out comments in the final file. (d) Leave it as it is.
- Recommendation: a.

### Q244: may an agent give up any entry with the reason `too_many_values`?

**Waits for it:** nothing. Now it may.

This reason stands for the limit of three new values, which only entries for stack frames have (Q218). For another entry, the report of the run would show a wrong reason. Source: the review of the change.

**Options:** (a) refuse it for other entries, and the answer names `giving_up` instead. (b) Leave it.

**Recommendation:** a.

### Q245: is a rule stored as wrong if the evaluator contradicts the solver?

**Waits for it:** the merge of the stored proofs, like Q237.

If the solver calls a rule wrong, but the evaluator finds nothing wrong for its example, a run stops (Q206). `vb prove` would store "wrong" for this rule, as for any other contradiction (Q214). That is safe, because the rule is then not used. Source: the reviewer read this in `crates/proofs/src/file.rs` of that branch.

**Options:** (a) store "wrong", as for other contradictions. If only the question about the stack pointer has the contradiction, store "writes the stack pointer" and keep the proof. (b) Store nothing, and `vb prove` stops with the error.

**Recommendation:** a. The rule stays refused until our tool is corrected, and correcting it makes the stored answer outdated.

The next one is Q246.
