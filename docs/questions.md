# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

**What waits:** nothing yet. Both belong to `after-practice-c`, the changes after the practice run (since 31 December 2026, 13:16). Its author builds the recommended options, and it is merged only after the answers.

## Q528: may answers to agents leave out the numbers of programs that did not change?

[Decided](decisions.md#runs-of-the-optimization-harness) is: "Results always show every program", not only the mean. In the practice run, the agent that wrote the final report read 204 kB of answers from `overview`. About 80% of each measurement is the list of the 75 programs, and in 349 of 750 lines, all four numbers were the same as before (counted by the author in the log of the run).

- **a (recommended):** a program whose four numbers did not change appears only with its name, under its group. All others, and all that fail, keep their numbers. In a simulation without the groups, the same calls had 156 kB. Agents no longer see how many cycles an unchanged program takes. The log keeps everything, and reports for people do not change.
- **b:** nothing changes, and agents read all numbers.
- **c:** an unchanged program keeps its numbers, but only once instead of twice. Nothing is lost, and it saves less (not measured).

This holds for `overview` and for `work_list` with the number of a submission.

## Q529: does the orchestrator hear a question again if another rule joins it?

Since Q523, rules of one idea with the same outermost operation are one question. An agent can submit another such rule while the question is still open.

- **a (recommended):** there is no new message. `overview` shows the question with all its rules, and the answer holds for all of them. So a yes can include a rule that the orchestrator has not seen. That is so today too: its yes holds for all later versions with the same operation, as long as the note stays the same (Q424).
- **b:** the question comes again with all its rules. Then the orchestrator can see each rule before it answers, but each new submission repeats the whole question, and no limit stops that.

Neither changes what counts as proved, or the measurements that a rule needs.

The next question is Q530.
