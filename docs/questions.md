# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q659.

**The most urgent are Q651 to Q653.** Since 1 January 2027, 21:09, the change of the compiler that lets a branch win waits for them. Q654 to Q656 come next, for [removing bad rules before a run](decisions.md#runs-of-the-optimization-harness), then Q657 and Q658. No run waits.

## Q651: which last resorts may win against a rule, and what stays of Q374?

[Q337](decisions.md#choosing-by-the-cost-of-whole-expressions) now lets the last resorts of a `select` or a comparison win by cost: a branch with a copy, or the opposite condition. The code treats three more in the same way: a branch with the opposite condition, a copy by adding 0, and a result that only a copy can put into its register. And Q374 still says that a last resort only counts if rules cannot write the operation at all. That contradicts Q337. Its aim was that the cost does not depend on where the search starts.

- **a)** All five are compared by cost. Of Q374, only the aim stays. An additional search, which only finds out whether rules can write the operation, then goes away.
- **b)** Only those of a `select` or a comparison. The additional search stays for the other three.

**Recommendation: a** (the planner's too). One way for all is simpler. That the cost then does not depend on the start is an argument from the code, not a proof, so an existing test for this must pass without a change.

## Q652: what does a branch with a copy cost?

A branch takes longer if it is taken, and then the copy may not be needed. Nobody knows at compile time which way a program takes. Cycles by hand from the cost tables, with all values in registers:

| | Rule of stage 4 | a) | b) | c) |
|---|---|---|---|---|
| RV32IM | 5 or 6 | 4 | 3 | 2.5 |
| ARM | 2 | 5 | 4 | 3.5 |
| OpenRISC | 2 | 3 | 3 | 2.5 |
| Lanai | 2 | 3 | 3 | 2.5 |

- **a)** As decided until now: a taken branch and a copy.
- **b)** The slower of the two ways.
- **c)** The mean of both ways.

For these rules, all three choose the same: the branch on RV32IM, and the rule elsewhere. They only differ for rules with 3 or 4 cycles.

**Recommendation: a** (the planner's too), because it changes no decision. b and c assume that one of the copies falls away, which nobody has measured. The comparison before and after the change can show c as well, without deciding for it.

## Q653: what does the work list say if the last resort is cheaper than the rule?

Today an entry counts as open if its best way is a branch with a copy. With the change, `eq_select` on RV32IM would be open although it has a rule, so an agent would look for something that is not missing.

- **a)** The entry is covered if rules alone can write it. If they cannot, it stays open, as now.
- **b)** It is open.
- **c)** It is covered even without any rule.

**Recommendation: a** (the planner's too). And if a rule and the last resort cost exactly the same, the rule wins, as today.

## Q654: how does the tool measure the removals before a run?

[Q644](decisions.md#runs-of-the-optimization-harness) says that the tool tries one operation after the other, removes the one with the largest gain, and measures the others again. One measurement takes about 16 seconds, and RV32IM has 51 optional operations. So one round takes about 14 minutes. With 5 removals, it is about 80 minutes before the first agent starts.

- **a)** One measurement at a time.
- **b)** After the first round, only the operations that had a gain, and one complete round at the end. This is shorter, but the result can differ.
- **c)** As a, but two measurements at the same time. The result is the same. It needs more memory, and 8 of the 16 threads of this computer, before any agent works. How much faster it is, and the memory, are not measured.

**Recommendation: c** (the planner's too), and a if the memory is not enough.

"The largest gain" needs an order too, because there are two means: cycles at `-O2` first, then bytes at `-Os`, then the order of the work list. That is the recommendation, and the other way would be the product of both.

## Q655: when does this happen?

- **a)** For every new optimization run, but an option can leave it out, for example to compare with the six runs. Not for a run that starts from the rules of another optimization (`--from`).
- **b)** Always, also with `--from`.

**Recommendation: a** (the planner's too). With it, all runs of [Q645](decisions.md#runs-of-the-optimization-harness) can start from one result, and the tool removes the rules only once.

## Q656: what happens with removals that are not simple?

1. **Another operation needs the removed one.** **a)** The operation stays, and the log says why. **b)** The tool tries to remove both together.
2. **A program gives a wrong result without the rules.** That would be a mistake of the tool, not of the rules. **a)** The rules stay, the log and the report name it, and the pass goes on. **b)** The start ends with an error.

**Recommendation: 1a and 2a** (the planner's too). In case 2, I tell you at once.

## Q657: what happens with unfinished measurements of "where the time goes"?

[The measurement](decisions.md#harnesses-for-the-llm) of each rule's share of the cycles is built, but switched off. It stops whenever a submission has to be measured, and then all its work is lost. How long it takes is not measured. First we measure that, without an LLM.

- **a)** Leave it. If submissions come often, agents may never see numbers.
- **b)** Keep the finished programs in memory, and go on there, as long as the accepted rules are the same. If they change, the measurement stops and starts again.

**Recommendation: b** (the planner's too). It keeps its 4 threads if our measurement shows that no proof beside it runs out of time. Otherwise it gets 2.

## Q658: what do the three runs with "where the time goes" need?

1. Agents cannot ask about their own patterns yet, and rules of the kind `rewrite` have no number. **a)** [Q645](decisions.md#runs-of-the-optimization-harness) starts without both, and the result says so. **b)** It waits for them.
2. [Q646](decisions.md#harnesses-for-the-llm) shows an agent which rules made programs slower. This needs up to two more measurements. **a)** The agent waits for the complete answer. **b)** It gets the normal answer first, and the table later.

**Recommendation: 1a and 2a** (the planner's too). On RV32IM, only 6 of the 650 rules at the start are a `rewrite`.
