# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

**What waits:** a small part of the texts and answers for the first real optimization, since 31 December 2026, 13:02. The rest of that work goes on.

## Q523: How do questions count for the limit of 5?

An agent may have at most 5 open questions to the orchestrator (Q425). This number was a proposal, and the practice run should show whether it fits. Each rule that fits no list counts as one question.

In the practice run, one agent sent 11 rules for branches together, and later 6 more while 5 questions were open. Both submissions were refused (source: the log of the run). But the orchestrator decides once for all rules of an idea with the same outermost operation, so one answer would have been enough for each. For 5 rules that were allowed, it answered one question, and its other four answers got an error, because everything was answered already.

- **a (recommended):** rules of one idea with the same outermost operation are one question. They count once for the limit, and the orchestrator sees them together. The limit stays 5. What needs an answer does not change, and neither does who gives it.
- **b:** they still count one by one, but the limit becomes 20.
- **c:** nothing changes. Agents must split such submissions.

## Q524: What does the orchestrator hear while it waits?

`wait_for_news` tells the orchestrator about questions, finished agents and accepted changes. It does not mention reports of agents, or submissions that were refused or not accepted. Both are only in `overview`. In the practice run, an agent asked in a report which programs count. The orchestrator did not look, and never reacted.

- **a (recommended):** a new report gives one short line as news: who reported a problem, and that `overview` shows it. Refused submissions stay only in `overview`, because each piece of news costs a call of the orchestrator.
- **b:** also one line for each submission that was refused, or measured and not accepted.
- **c:** nothing changes.

## Q525: Does the comparison for `combine` rules know that LLVM uses equal operations again?

Before each step of a `combine` rule, the compiler compares what the code costs with and without it. A review found mistakes in this comparison, which are being corrected. One difference between its plan and the real code is left. If a new operation or constant is equal to one that exists in the same block, LLVM uses the old one again (source: `CSEInfo.cpp` and `CSEMIRBuilder.cpp` of our LLVM). The comparison counts it as new and at its full price. The code is right in every case, only its speed can differ. [The document of the pass](instruction-selection.md) will name this difference, but there is no decision about it yet.

**What waits:** the end of `combine-costs`, which the first real optimization needs, since 31 December 2026, 13:04. The other corrections go on.

- **a (recommended):** the comparison also finds what LLVM will use again. Then it compares the real costs. The author estimates about 60 lines.
- **b:** the difference stays, and is documented. Then some useful steps are missed. A step could also make the code slower, but nobody has seen an example.
- **c:** the compiler always makes new operations. Then the plan is also exact, but the code can have duplicates until a later pass removes them. Nobody has checked how many stay.

## Q526: May long chains no longer make the code slower?

You accepted that the comparison looks at most 4 operations above the replaced one (Q518 a), and that a step can therefore make the code slower in two cases: in a long chain, and in the condition of a `select`. With the corrections, the compiler knows for the whole function which values are really needed in a register. So it no longer has to assume this for the values 4 operations above. According to the author, the first case then goes away. This is reasoning, and not tested yet.

**What waits:** nothing. The author builds a until you answer.

- **a:** exactly as decided in Q518, with both cases.
- **b (recommended):** the assumption goes. The comparison still looks at the prices of at most 4 operations, and only the case with the `select` stays. It needs a few lines less. If a test shows that the first case is still there, you hear it.

## Q527: With which other rules is the cost of a new `select` rule compared?

A new `select` rule waits only if it costs more for all of its constants (Q514 a). The code on the branch compares it with all other rules. But some rules cannot be used everywhere: for example not while the flags are still needed, or only before the registers are chosen. So a dearer rule can be needed, because the cheaper one is not allowed there. The review shows this with two invented copies on `toyshort`: one takes 2 cycles and changes the flags, the other takes 3 and does not. The second one would wait, although the work list does not call it unneeded. In our eight hand-written files, the rules that are dearer for all constants look like deliberate test rules (the reviewer read the comments of some, not of all). So this should be rare.

**What waits:** the corrections of `combine-harness`, which the first real optimization needs, since 31 December 2026, 13:05. The other corrections go on.

- **a (recommended):** only with rules that can be used wherever the new one can. The warning "this rule is never used" already works this way.
- **b:** with all other rules, as now. Then such a rule waits, and the text says that the others cannot be used everywhere.

Both only decide which rules wait. A rule is still used only after its proof and its measurement.

The next question is Q528.
