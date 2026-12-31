# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

All of these are about [the optimization harness](harnesses.md#optimization-harness), and come from the plans for C6, C8 to C10 and C12. They are sorted by what waits longest. **The first parts of C6 and C8 are being built and need no answer.** The two planners read the code and the documents, and measured nothing. The coordinator checked what the decisions say, but not the numbers that are marked "planner".

## The orchestrator: Q387 to Q390

**Waits:** the second and third part of C8 (the reserve and the orchestrator), and the prompts (C10). They come right after the first part of C8, so probably from the morning of 31 December.

**Q387: What may the orchestrator do itself?** It divides the areas, starts agents, decides whether an idea is in scope, reads all notes, does not pass on experiments, and writes the final report ([decided](harnesses.md#structure-of-the-optimization-harness)). Nothing says whether it may also submit rules, or write to an agent that is already working. Example: it reads in a note that an agent overlooks an instruction. May it tell the agent?
- **(a, recommended)** Neither. It gives an agent a text only once, when it starts it: the description of the area. After that, the agent only gets fixed answers and changed lists. So the orchestrator never decides about a rule of its own, and there is only one kind of text to check for passed-on experiments.
- **(b)** It may also write to working agents. This helps an agent that is stuck, but it is an easy way to pass on ideas, and nothing can prevent that.
- **(c)** It may also submit rules. Then it decides whether its own ideas are in scope, and its conversation gets longer.

**Q388: May a new agent start while a round is still running?** New agents with new areas start when all agents of a round are finished, and an area that is too large is divided (decided, same section). Example: three of four agents are finished soon, and the fourth works on. Do three places stay empty?
- **(a, recommended)** Yes. The orchestrator may start more agents in the same round, for a part of a large area or for a new area. A setting limits their number for each round. Like the first ones, they get no notes of others, except if they take over an area.
- **(b)** Only to divide an area that an agent called too large.
- **(c)** No. All agents of a round start together. This is simplest, and best to compare, but one slow agent holds up all others.

**Q389: What happens if the orchestrator crashes, or its conversation gets too long?** For the other agents, both are decided: after a crash, one new agent takes over, and a long conversation is replaced by a new agent with a short note. The rule about long conversations holds for the orchestrator too. For its crash, nothing is decided.
- **(a, recommended)** The same as for the others. The new orchestrator gets the areas, all notes, the open questions, and the short note if there is one. The other agents go on in the meantime. **If the second one crashes too, or the orchestrator reaches its limit of tokens,** no new agent starts and the working ones finish. Then the run ends with a final report.
- **(b)** The run stops at once and can be continued. Nothing goes wrong unnoticed, but one crash at night stops everything.
- **(c)** As a, but with as many new orchestrators as the budget allows.

**Q390: Who writes the final report, and who may use the part of the budget that is kept for it?** The runner keeps a part back, and starts no round for which the rest is too small (decided).
- **(a, recommended)** Nobody can use this part before the end, also not the orchestrator. A **new** agent writes the report. It gets all notes and reports, the results, and a last note of the orchestrator. The reason is the cost: if Haiku's cache of five minutes has ended, reading a conversation of 90,000 tokens again costs 112,500 weighted tokens (90,000 times 1.25).
- **(b)** The same protection, but the orchestrator writes the report in its own conversation. It knows more than its notes say, but starts with a long conversation.
- **(c)** The tool writes a report from the log only. This changes what is decided about [reports from agents](harnesses.md#reports-from-agents).

## Accepting a change: Q391 to Q394

**Waits:** the fourth part of C6 (`accept`), and everything after it. Two other parts come before it. "Mean" is always the geometric mean of new cycles divided by old ones over the visible benchmark programs, so above 1 is slower.

**Q391: If a change is measured again because other rules changed, what does "still at least as good" compare with?** [The decision](decisions.md#harnesses-for-the-llm) does not say it. Example: an agent saw 0.97 for its change, so 3% faster. Then somebody else's rule is accepted, and on top of that, the change gives 0.98.
- **(a, recommended)** With the result that the agent saw. 0.98 is worse than 0.97, so nothing changes, and the agent sees 0.98 and can accept again. If the cycles are equal, the size must not be worse either. This is closest to the words of the decision, and costs one more call of the agent. If nothing changed again, there is no second measurement.
- **(b)** With the general rules for accepting. 0.98 is still faster than without the change, so it is accepted. This is faster, but the agent may have preferred another version.
- **(c)** Like a, with a tolerance, for example 0.005. Nobody has measured which one would fit.

**Q392: When does "no visible program notice" a change?** A rule that no visible program notices may only be removed or replaced if the other rules cover every case at no higher cost ([Q286](decisions.md#harnesses-for-the-llm)). Example: without a rule, two instructions change places in one visible program, with the same cycles and bytes. Has the program noticed it?
- **(a, recommended)** Only other cycles or bytes of a visible program count, at `-O2` or `-Os`. The example is not noticed, so the check runs. This is stricter than b, because more removals are checked.
- **(b)** Any difference in a compiled program counts. The example is noticed, so the rule can go without the check, although a hidden program may need it.
- **(c)** The check runs for every rule that is removed or replaced. This is safest for the hidden programs, but it forbids giving up a rule for a clear gain, and so it changes Q286.
- With a and b, one gap stays: if a single visible program changes by one cycle, the check does not run.

**Q393: May a change be accepted if the cycles stay equal and the code gets larger?** A mean above 1 is refused, and a change that only makes code smaller is allowed (decided). Nothing says what holds for exactly 1 and larger code. Until the answer, such a change is refused.
- **(a, recommended)** Refused. Nobody gains from it in the visible programs. If a rule is only a step towards another one, both can go in one submission.
- **(b)** Allowed, with a reason that is logged.
- A new rule that no visible program notices is not meant here. Q286 allows it.
- **In both cases,** the mean is compared with 1 exactly, with whole numbers and without a tolerance. Calculated with logarithms, exactly 1 can come out slightly above 1. This only carries out the decision, but it affects what is accepted, so please object if you want it otherwise.

**Q394: May the practice run accept rules before the tool can compare costs?** The practice run does not wait for the costs of whole expressions (decided on 31 December). But Q286 allows a new rule that no visible program notices because it is "proved and cheaper by the costs", and without costs only the first half is known. Example: an agent adds a proved rule for `x * 37` that no visible program uses, and nobody knows if it is cheaper.
- **(a, recommended)** In this run, a new rule needs a visible improvement: fewer cycles, or equal cycles and fewer bytes. Removing or replacing a rule without a visible effect is refused. The log says that costs were not compared.
- **(b)** Every proved rule that makes nothing visible worse is allowed. The results don't count anyway, but the run then tests a way of accepting that real runs don't have.
- **(c)** No practice run before the costs are there.

## The practice run on OpenRISC: Q395 to Q398

**Waits:** the practice run itself, which needs C6, C8, C9, C10 and C12 first, and your own message. Nothing is built differently because of these answers, except one part of the prompt (Q396).

**Q395: How many submissions may an agent have unfinished, and how does it hear a result?** An agent goes on while its change is measured (decided), but neither a number nor the way to hear the result is. The number is a setting of the command.
- **(a, recommended)** At most two for each agent that are being proved or measured. The whole run measures one change at a time, in the order in which they arrive. Each answer of a tool then has a short line such as "submission 12 is measured", and a tool shows the result. This tool can also wait for up to two minutes, as `compile` does. The 2 is a guess, and easy to change.
- **(b)** Only one for each agent. This is simplest, but then the agent can try only one idea while it waits.
- **(c)** No limit. Then one agent can fill the queue for all others.

**Q396: Does the practice run wait for [intermediate steps](harnesses.md#intermediate-steps) in proofs?** Two decisions do not fit together. Steps are "finished before the runs of phase C". But since 31 December, the practice run does not wait for `combine` rules or for choosing by cost, and steps are not named there. The prover knows most kinds of steps, but no tool of the agents takes them yet.
- **(a, recommended)** It does not wait, because its results don't count. The prompt does not offer steps. The runs on RV32IM and ARM wait for them, as decided.
- **(b)** It waits, and then also shows whether agents can use steps.

**Q397: With which rules does the practice run start?** An optimization starts from a complete run of the same ISA (decided). There will be two for OpenRISC.
- **(a, recommended)** From [the first small run](harnesses.md#the-three-small-runs): 44 rules by Haiku without the search, with all 54 required entries. Optional entries are open there, so agents surely find something to improve, and accepting, outdated versions and areas are really tested. Nobody has compiled programs with these rules yet. If the check at the start finds a program that fails, b is left.
- **(b)** From the run of stage 4, as real runs will do. But the search has found most short sequences there, and without `combine` rules perhaps nothing is left that an agent can improve. Then the run would not test accepting.

**Q398: One proposal for all numbers of the practice run.** Decided are OpenRISC, Haiku 5.5, and one round. **Nobody has measured any of these numbers for this harness.** The five agents of the first small run used about 280,000 weighted tokens together, and between 32,000 and 85,000 each (planner).
- **(a, recommended)**

  | | |
  |---|---|
  | Budget | 5,000,000 weighted tokens, at most 0.50 dollars at API prices, as in the runs before |
  | Of it for the final report | 500,000 |
  | Agents at once | 4, and the orchestrator beside them |
  | Agents in the round | at most 8 |
  | Limit for each area, with its replacements | 400,000 |
  | Limit of the orchestrator | 800,000 |
  | "Accept your best submission or leave it" | at 80% of the limit |
  | End | after one round, or at the budget |
  | Settings | areas, no message board, medium effort, two attempts, 60 seconds for each proof |

  All limits together are 4,500,000, so the budget is enough even if everybody uses everything. Before the run, three Haiku 5.5 answer questions about each of the two new prompts. Afterwards, the coordinator reads the whole log, and GCC's complete tests run once, without an LLM. The hidden half is not used.
- **(b)** The same with two agents at once and four in the round. This is cheaper, but it seldom tests outdated versions, or two agents with the same idea.
- **(c)** 10,000,000 and two rounds. This also tests a new round and ideas that are handed over, but changes the decided "one round".

## Smaller ones: Q399 to Q401

**Q399: If a waiting rule becomes worthwhile, is it also measured without being asked?** **Waits:** only the fifth part of C6, which comes after the costs and `combine` rules. The rule is proved then, and the orchestrator and its author hear about it: "it can be measured and accepted" (decided). Example: a new instruction pattern makes 12 waiting ideas good at once.
- **(a, recommended)** It is only proved. The agent asks for the measurement if it wants one. So 12 old ideas don't block the queue.
- **(b)** It is measured too, after everything that agents have submitted. The agent sees the result at once, but the time may be wasted.

**Q400: Does `compile` show cycles too?** **Waits:** nothing. The runs of stage 4 start with the tool as it is. It is needed before the runs whose results count. Since [#121](https://github.com/jso8910/verified-backend/pull/121), the prompt says that the lowest cost in cycles is best. But `compile` shows how many instructions a program executes. So an agent that compares two rules with it can choose the one with fewer instructions and more cycles. The reviewer of the change found this.
- **(a, recommended)** `compile` also shows the cycles. The simulator counts them already.
- **(b)** One sentence in the description of the tool: "It counts instructions, not cycles."
- **(c)** It stays.

**Q401: Are these details fine as proposed?** **Waits:** the second to fourth part of C6 and the third of C8. The two planners propose them, and I agree with all of them. I ask because they reach the prompts or decide about what is accepted, so they are not small details that I may settle.
- **(a, recommended)** All of them:
  1. If a change switches rules off because better ones exist, this belongs to the change: it is measured without them, and the result names them.
  2. If two agents accept at once, the second one waits for the first, and then its versions are checked.
  3. After a restart, unfinished submissions go on in their old order, and all proofs are made again. The orchestrator gets all news again that it has not reacted to.
  4. Submissions are counted for each agent, so that nobody sees from a number how much others submit. The names of notes are unique for each agent.
  5. A submission is accepted by its author, or by the agent that took it over.
  6. A note has at most 10,000 characters, as a report does. This is a setting.
  7. The new tools of the orchestrator are called `start_agent`, `wait_for_news`, `change_areas`, `decide`, `end_round`, `end_run` and `write_report`.
  8. An agent hears about a changed area, and about an answer of the orchestrator, with the answer to its next call.
  9. Every number without a decision is a required option of the command, as for `vb run selection`. An option `--from` starts from the rules of a stopped optimization.
  10. Texts that both harnesses need move to a shared folder. The prompt of the selection harness stays the same, byte for byte.
- **(b)** Some of them differently: please name them.

**For information, no question:** if a proved rule gives a wrong result, `compile` in the selection harness stops the run. A measurement in the optimization harness only refuses the change and reports the wrong result first, because Q290 a was chosen and not c. Both stay as decided.

The next one is Q402.
