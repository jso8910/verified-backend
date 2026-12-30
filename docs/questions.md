# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

None is urgent.

### Q272: four details of the changes from the practice run, and the words "nothing fits"

**Waits for it:** the merge of [#70](https://github.com/jso8910/verified-backend/pull/70), which is needed before the next run with an LLM, from about 31 December. The run with only the search does not wait for it. The corrections that need no answer are made in the meantime.

The facts are from the code of #70. A reviewer ran the example of point 1.

1. **What does a refusal say about rules that are for no entry of the agent?** You decided that it names all problems at once. An agent on `toymin` replaces `xor` by a rewrite that needs `sub`, `or` and `and`, and forgets `and`. The answer says that `xor` is no longer covered, which is right. It also says about both `sub` and `or`: "the rest of the submission does not need it. Leave it out". That is wrong, because the rewrite needs them.
   - a) If the submission also has another problem, the answer says nothing about such rules. They are named only when nothing else is wrong.
   - **b) It says only what is certain:** "`sub` is for none of your entries. The submission is refused for the same reasons without it", and "Leave it out" only when nothing else is wrong.
   - **Recommendation:** b. It names all problems, and no longer gives wrong advice.
2. **Does `check` also say when all entries of the agent are covered?** You decided "each answer says so". Today, `submit_rule`, `remove_rule` and `work_list` say it, and `check` does not.
   - **a) These three are enough.** `check` changes nothing, so it can never be the moment when the last entry is covered.
   - b) `check` says it too.
   - **Recommendation:** a.
3. **May a run be continued with another value of `--only-required`?** The author chose no: such a run is refused, as for another model or effort level.
   - **a) No.** One run then has one setting from start to end, and runs can be compared.
   - b) Yes, and the log shows the change.
   - **Recommendation:** a.
4. **What if `--only-required` and `--entries` are given together?** `--entries` names the entries of a run one by one. The author chose an error.
   - **a) An error.** Otherwise it would not be clear whether a named optional entry is given out.
   - b) Only the required ones of the named entries are given out.
   - **Recommendation:** a.
5. **What does "nothing fits" mean, now that the search also tries pairs?** This one blocks the merge of the search, so the run with only the search. You decided that it "only means that no single instruction does the same", and that the text says so, so that an agent still tries sequences. Later you decided that the search tries sequences of one and two instructions.
   - **a) The text says what was really tried:** no sequence of one or two instructions, of those that the search compared, does the same. A longer one, or one with other constants, can still exist.
   - b) The old text stays, and pairs are mentioned separately.
   - **Recommendation:** a. The purpose is the same: an agent knows that it is worth trying more.

### Q273: what counts as floating point? A correction of Q271

**Waits for it:** the merge of [the benchmark list](https://github.com/jso8910/verified-backend/pull/74), so `compile`, the hidden half and the first full run, from about 31 December. The run with only the search does not wait for it.

You decided in Q271 that a group is mostly floating point if more than half of its instructions are in the functions of the floating-point library. **My question left out an important fact:** the numbers in it also counted integer functions that this library calls, such as `__mulsi3`, which multiplies on ISAs without an instruction for it. I calculated both from the measurements:

| Group | With these functions | Without them |
|---|---|---|
| Degrees and radians | 99% | 36% |
| `pm` | 96% | 45% |
| `audiobeam` | 93% | 41% |
| `st` | 91% | 49% |
| Signal filters | 69% | 33% |
| Linear equations | 64% | 23% |
| Mathematics library | 64% | 27% |
| `fft` | 54% | 26% |

All other groups are at 12% or below. The number of a group is the average of its programs, so that a long program does not decide alone. This matters for one group: if its instructions are added up instead, linear equations has only 6%, because one large program in it uses only integers.

- **a) As the list has it:** these functions count when the floating-point library calls them, and a group's number is the average of its programs. Eight groups are floating point.
- b) Only the library's own functions count, still with the limit of one half. Then no group is floating point.
- c) The instructions of a group are added up. Then linear equations counts as integer, and seven groups are floating point.
- **Recommendation:** a. A program that calculates with floating-point numbers needs these functions for that and for nothing else.

The next one is Q274.
