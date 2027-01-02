# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q650.

**The most urgent is Q649:** [#179](https://github.com/jso8910/verified-backend/pull/179) waits for it since 1 January 2027, 19:37. No run waits.

## Q649: may a rule for the stack pointer be replaced by one that needs a free register there?

[Q641](decisions.md#harnesses-for-the-llm) says that a rule only counts as a replacement if it needs no more additional registers. The strict review of #179 found a case where the tool counts wrongly. Both rules add a large constant in two steps:

- `move_sp` changes the stack pointer directly, twice, and needs no other register.
- `far` first writes an intermediate value into a register, and then the result. Usually the intermediate value can share the register of the result, so the tool counts 0 additional registers. But if the result goes to the stack pointer, it cannot, and `far` needs one free register.

So the tool lets an agent remove `move_sp`, because `far` seems to do the same. The reviewer showed this with a test on RV32. Programs stay correct and still compile. But where no register is free, the stack pointer then moves in many small steps, which is slow. That last part is from reading the code, not measured.

- **a)** If the result of a rule can be the stack pointer, the tool also compares how many registers both rules need there. Exact copies still count as a replacement, and so do rules with equally many intermediate values. But this narrows [Q637](decisions.md#harnesses-for-the-llm) a little: a rule with an intermediate value no longer replaces one without, if that one can write the stack pointer.
- **b)** The same, but only for rules that always write the stack pointer, like `move_sp`.
- **c)** Leave it, and document it as a known limit.

**Recommendation: a** (the reviewer's too). It can only refuse more removals and give fewer warnings. Some new rules that bring nothing may then get through more easily. Before the merge, we count for the rules of stage 4 what changes.

Q644 to Q648 come from the runs that [compare three models](harnesses.md#three-models-compared-on-rv32im). The designer agreed on 1 January 2027 that they are written down. Nothing of them is built or started. Nothing waits for an answer today. All numbers about runs are from the logs of Haiku 1, Sonnet 1, Opus 1 and Haiku 2.

## Q643: when is a `rewrite` "never used"?

The work list warns that a rule is never used, and says "there is always a better way without it". For a `rewrite`, this is wrong if the tool finds no other way at all: it treats "no way found" like "a better way" (`why_hidden` in `crates/rules/src/compiler.rs`). In the rules of stage 4, this happens for 6 rules on RV32IM and 3 on OpenRISC. [#179](https://github.com/jso8910/verified-backend/pull/179) leaves 2 and 3, and all of those are wrong too.

No agent of the four runs got one of these warnings. `remove_rule` also checks each removal again, so a wrong warning cannot make a list incomplete. It can only waste an agent's time.

- **a)** Leave it.
- **b)** Compare a `rewrite` with all rules, also with those that cannot be used everywhere. Then a rule that only sometimes helps can cause a wrong warning.
- **c)** No warning if the tool finds no other way. A wrong warning is still possible if only a more expensive way is left.

**Recommendation: c.** The author of #179 recommends it too. It is not built or tested. Nothing waits for it.

## Q644: may the tool remove bad rules of stage 4 by itself?

A proof shows that a rule is correct, and not that it makes programs faster. Removing `eq_select`, `ltu_select` and `lts_select` gave 3.8% fewer cycles at `-O2` in Sonnet 1 and in Opus 1. Both runs of Haiku kept them. The tool could find such rules without an LLM, before the agents start: it removes the rules of one operation, measures the visible half, and puts them back if that is not better.

One measurement took about 17 seconds. For the 51 optional operations of RV32IM, that is about 14 minutes (an estimate; other ISAs are not measured). Required operations stay out, because they need a rule.

- **a)** The tool only measures, and shows the results to the orchestrator. Agents decide.
- **b)** The tool removes the rules of an optional operation by itself, if the means of cycles at `-O2` and bytes at `-Os` both get better and no program fails. It starts with the largest gain, and measures the others again after each removal. The log and the report name each removed rule, and agents may submit it again.
- **c)** Like b, and then also single rules. All 650 would take about 3 hours.

**Recommendation: b.** It makes weak and strong models start from the same, better rules. What it does not find: a bad rule beside a good one of the same operation. Later runs are then not directly comparable with the six of this comparison.

## Q645: how do we test whether "where the time goes" helps?

[Where the time goes](decisions.md#harnesses-for-the-llm) is decided (Q283), and the counting is built. Nobody has measured whether agents find better rules with it. The two runs of Haiku, with the same settings, differ by 0.4 percentage points in cycles at `-O2`, so a small effect needs several runs.

- **a)** No comparison. Switch it on for all later runs.
- **b)** Three runs with and three without, with Haiku 5.5 on RV32IM, from the same rules. At most $1.20 each, so $7.20 together. The two finished runs cost $0.27 and $0.35.
- **c)** The same with Sonnet 5.6, two and two. At most $24 each, so $96 together. Sonnet 1 cost $11.35.

**Recommendation: b,** from the start rules of Q644 if that is built. What helps Haiku may not help Opus, so the result holds only for Haiku. The runs need your own message in the coordinator's chat, as always.

## Q646: what may an answer say if a submission makes programs slower?

Today the agent sees which groups and programs got slower, and by how much, but not why. [Q283](decisions.md#harnesses-for-the-llm) says that agents see no code of the benchmark. In Haiku 1, an agent guessed a reason and went on, without looking further.

- **a)** Nothing more.
- **b)** Which rules are used more or less than before, over the whole visible half: the change in their share of the cycles, for the ten rules with the largest change. No code, and no program is named beside a rule.
- **c)** The same for each program that got slower. This says more, but also tells agents what single programs of the benchmark contain, so rules may fit only these programs.

**Recommendation: b.** It uses the counting of Q283, and comes after it.

## Q647: may the orchestrator end a run early?

Today it ends a run "after the last round, or earlier if another round would probably help little" (`prompts/optimization/orchestrator.md`). Changes of the cycles at `-O2` in each round, calculated from the accepted submissions:

| Run | Round 1 | Later rounds together | Budget left at the end | Ended early |
|---|---|---|---|---|
| Haiku 1 | -1.67% | -0.04% | 78% | yes, after 2 of 3 |
| Sonnet 1 | -5.47% | -0.33% | 53% | yes, after 2 of 3 |
| Opus 1 | -5.15% | -2.1% | 3% | no |
| Haiku 2 | -2.04% | -0.03% | 71% | no |

So an early end is not the main reason why budget is left: Haiku 2 ran all three rounds, and the last two brought almost nothing.

- **a)** Leave it as it is.
- **b)** The tool refuses `end_run` while a round and enough budget for it are left. This would cost more, with little gain in two of these four runs.
- **c)** The tool refuses `end_run` once, if more than half of the budget and a round are left. The refusal names the areas that ended at their token limit and the ideas in their notes. If the orchestrator then asks again, the run ends.

**Recommendation: c.** In Haiku 1, the area with the largest gain had stopped at its token limit, with its next ideas written down, and nobody continued them.

## Q648: Haiku and Opus again from better rules?

The question behind it: is a cheap model enough if the tool removes the bad rules first (Q644)? More than half of the gain of Sonnet 1 and Opus 1 came from removals. The new rules alone gave 1.6% and 3.0%.

- **a)** No more runs for this.
- **b)** Two runs of Haiku and one of Opus on RV32IM, with the limits of the comparison: at most $2.40 and $48.
- **c)** Two runs each: at most $2.40 and $96.

**Recommendation: b,** after Q644 is built, and if possible with the runs of Q645, so that Haiku's runs count for both. One run of Opus shows only roughly how large the difference is. **Your answer here starts nothing:** each run needs your own message in the coordinator's chat, with its budget.
