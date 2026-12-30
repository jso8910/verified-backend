# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q225: are the proved rules of a run written to a file if its budget is used up?

**Waits for it:** a small part of [#58](https://github.com/jso8910/verified-backend/pull/58), now.

**Source:** the review of #58, shown with a run without an LLM. Until now, such a run proved its rules again and wrote `rules/ISA/RUN` with `INCOMPLETE.txt`. In the new code, they are only in the log, because the run can go on with a larger budget (Q201).

**Options:** (a) only in the log. The files come with a larger budget. (b) Written as before, and replaced if the run goes on. (c) Like (a), but a run whose groups are all done counts as finished, also if its last answer reached the budget.

**Recommendation:** b. The files are useful without a larger budget, and nothing is lost.

### Q226: may a run go on with another effort level?

**Waits for it:** the same change, now.

**Source:** the same review: a run that began with `xhigh` went on with `low`, without an error. The log shows both. Another model or version is refused, so that results can be compared.

**Options:** (a) refuse another effort level too. (b) Allow it.

**Recommendation:** a.

### Q227: does the runner itself end at once on the second Ctrl-C?

**Waits for it:** the same change, now.

**Source:** the same review. Q205 only says that the second Ctrl-C kills the agents. The runner then still waited for a running proof, 61 seconds with a limit of 60. With many rules in one submission, it can be longer.

**Options:** (a) it ends at once, after the tokens are in the log. The proof is lost, and the run can go on later. (b) It waits for the proof, so that its result is not lost.

**Recommendation:** a, because somebody who presses twice wants it to end.

### Q228: does the limit for frames also count values that are in use while a stored register is read?

**Waits for it:** the merge of [#55](https://github.com/jso8910/verified-backend/pull/55), now.

**Source:** the review of #55, with real compilations. [The limit](decisions.md#legalization) is three new values at once. A made-up rule for `store32` reads the stored register in the middle, and still uses three new values. The list calls it complete, but the compiler stopped with an error in 9 of 40 test functions with such stores. LLVM then needs one of the three places for the stored register itself. No hand-written rule has this. It is an error at compile time, never a wrong program.

**Options:** (a) for a store, also count the values in use from before the last read of the stored register until after it, plus one. By reading, nothing changes for rules that read it last. Not built or tried yet. (b) A fourth place in every stack frame that needs them. (c) Leave it, and say so in the documentation.

**Recommendation:** a. It costs nothing in the compiled programs, and an agent sees the reason in the list.

### Q229: how many seeds do the random mixes of rules use?

**Waits for it:** the joint test at the end of phase A, probably this afternoon.

**Source:** measured by the author on a busy computer. With 5 seeds, each of which compiles 36 programs, OpenRISC took 74 seconds, toyshort and ARM 123 each. The other five ISAs were never run.

**Options:** (a) 5 seeds in the short version, so about 10 to 20 minutes for all eight ISAs, estimated from these three. 100 in the long version, about 3 to 6 hours in the background. (b) Other numbers.

**Recommendation:** a. The short version may take [30 minutes](decisions.md#order-of-the-work-and-long-tests), so there is some room.

The next one is Q230.
