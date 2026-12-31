# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## The breakdown of a run with a contradiction: Q368

**Waits:** nothing. [#107](https://github.com/jso8910/verified-backend/pull/107) leaves the breakdown as it is until then.

**Q368: Does `vb breakdown` still print something for a run that ended because the prover contradicted itself?** [Q356](decisions.md#stored-proofs) says that the evaluation of a run refuses such a log. The scripts that compare results of runs do not exist yet, and will refuse it. But `vb breakdown` exists. Today it prints everything, and says that the run stopped for good because of a mistake in the tool (read in the code).
- **(a, recommended)** It still prints everything, with "The result of this run does not count" at the top, and ends with an error code. The numbers help to find the mistake, and show what the run cost.
- **(b)** It prints only an error with the line of the contradiction in the log.

## The tool `compile`: Q369 and Q370

**Waits:** nothing yet. The merge of [#101](https://github.com/jso8910/verified-backend/pull/101) goes on with today's behaviour. Needed before the first full run with an LLM. The reviewer found both cases. What is decided is in [the details of the selection harness](decisions.md#details-of-the-selection-harness) (Q266, Q314).

**Q369: A compiled program reaches the limit of 20 million instructions. What happens?** Then its output is not compared, so nobody knows whether the program is only slow, or never ends because of a mistake in the tool (read in the code). Today, the agent hears that the program was stopped, but the log does not mark it. Not checked: whether a program of `tests/c` can need that many with correct rules.
- **(a, recommended)** The answer stays, and the log and the breakdown mark it, so that somebody looks at it after the run.
- **(b)** The run stops, as for a wrong result.
- **(c)** Nothing changes.

**Q370: A build of LLVM failed, and somebody continues the run later with the same rules. Does the tool try this build again?** Q314 says that after a failure, it is only tried again with other rules. Today, the tool forgets the failure when the program ends, and tries again.
- **(a, recommended)** Yes, once each time that somebody continues the run. The reason may be gone, such as a full disk. This is an exception to Q314. If the build fails again, it costs at most two hours of the computer's time, and the agents go on in the meantime.
- **(b)** No. The tool remembers the failure on the disk. Then only another rule set starts a new build.

The next one is Q371.
