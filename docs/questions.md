# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The four open questions are about the optimization harness. **They wait for the answer:** parts of its rest, which the first run on RV32IM needs. No merge waits today, and the other parts continue.

A submission is one change that an agent proposes. The visible programs are those of the benchmark that the harness measures.

## Q534: may a submission switch off a rule that still helps for some constants, if no visible program notices?

An accepted `combine` rule is switched off if a new rule makes it useless. It must then be cheaper for all constants that its condition allows. For example, an accepted rule replaces multiplications by 4 and by 5. A new selection rule makes a multiplication by 4 cheap, so the accepted rule is no longer cheaper for 4, and is switched off. Programs that multiply by 5 get slower.

- **a) (recommended) Refuse the submission,** if no visible program notices it. You already decided that a rule may only be removed unnoticed if the rules that are left cover every case at no higher cost, because otherwise only hidden programs could get worse. This treats switching off in the same way. The answer names the rule and the constants, so the agent can submit it again with a narrower condition in the same submission.
- **b) Accept it.** The tool switched the rule off, and not the agent.

If a visible program notices the submission, the measurement decides, with both options.

**Checked:** "Accepting a change that no visible program notices" in [decisions](decisions.md) names removing and replacing, and not switching off.

## Q535: what if a submission removes an accepted `combine` or `rewrite` rule, and no visible program notices?

You decided that this is allowed only if the rules that are left cover every case at no higher cost. For selection rules, the tool can check that. For `combine` and `rewrite` rules, it cannot.

- **a) (recommended) Refuse it for now,** and say that the tool cannot compare this. That is how it works today for all removed rules. Such a rule then stays, although it may be useless.
- **b) Build the comparison first.** Nobody has estimated the work.

An agent can still remove such a rule if a visible program notices and the measurement allows it.

**Checked in the code:** `compare_selection` in `crates/rules/src/compiler/worthwhile.rs` compares a rule with the other ways to write its pattern. Nothing there does the same for a removed `combine` or `rewrite` rule.

## Q536: may a new selection rule that is cheaper for only some constants be accepted, if no visible program notices?

You decided that adding is allowed if the rule is cheaper by the costs, and that a selection rule of equal cost is refused. A rule can also be cheaper for some constants, and dearer for others.

- **a) (recommended) Accept it.** The compiler takes a selection rule only where it is the cheapest, so the rule never makes another constant dearer.
- **b) Refuse it,** until its condition allows only the constants for which it is cheaper. The rules are then clearer, but the agent needs another call for the same compiled programs.

**Checked:** Q514 lets such a rule go on to the proof. It does not say what happens if no program notices.

## Q537: what if the rules at the start of a run already undo rules of LLVM?

Every submission whose compiler reaches the limit of combining steps is refused. If the rules at the start reach it already, every submission is refused until one of them removes the cause.

- **a) (recommended) The run does not start,** and the error names the rules and the program. The start then stops for this as it does for a program that fails.
- **b) It starts with a warning.** The first agents then have to find and remove the cause, which costs tokens.

**Not checked:** whether any of our rules do this today. No run has started with `combine` rules yet.

The next question is Q538.
