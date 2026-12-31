# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

Q534 to Q537 are about the optimization harness, and [the others](#q538-to-q540-comparing-with-other-compilers) about comparing with other compilers. **What waits for Q534 to Q537:** parts of the rest of the harness, which the first run on RV32IM needs. No merge waits today, and the other parts continue.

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

## Q538 to Q540: comparing with other compilers

**What waits:** the script that makes [the comparison](decisions.md#compared-with-other-compilers). No run and no merge waits.

**Checked on 31 December:** the 43 programs of `tests/c` with our C library, at four optimization levels, so 172 per ISA. Clang and GCC compiled them, and they ran in our simulator. This many gave the right output: 168 on RV32IM, 165 on ARM, 148 on Lanai and 152 on OpenRISC. No program of the benchmark was compiled.

### Q538: may ARM's stack pointer be a multiple of only 4 in Clang's programs?

Our simulator checks after every instruction that it is a multiple of 8. Clang keeps that only where functions call each other, so only 41 of the 172 programs pass with this check.

- **a) (recommended) Check 4 instead of 8, only for programs of the mature compiler.** The check for our own compiler stays as strict as it is.
- **b) Check 8 only at calls, for all programs.** This would weaken the check of our own compiler.
- **c) No comparison on ARM.**

**Source:** ARM's procedure call standard (AAPCS32, "Universal stack constraints") asks for 4 at all times, and for 8 at public interfaces.

### Q539: with which options does GCC compile for OpenRISC?

Without options, GCC avoids some instructions that our specification has: conditional moves, rotations, sign and zero extensions, and comparisons and shifts with a constant. Our hand-written rules use most of them, for example `CMOV` and `SLLI`.

- **a) (recommended) With all six options that allow them:** `-mcmov -mror -mrori -msext -msfimm -mshftimm`. Both compilers may then use the same instructions.
- **b) Without them.** GCC then looks worse than it is.
- **c) Both,** with two results in the report.

### Q540: what happens to programs that do not run in all four versions?

Some will fail with the mature compiler. For example, Google's backend for Lanai compiles our `memmove` in a way that our simulator says is wrong, Clang for ARM sometimes uses `mrs` and `msr`, which our specification lacks, and GCC refuses some of Clang's extensions to C.

- **a) (recommended) Leave them out of all four versions in this comparison.** The report names each one with the reason, and says how many are left. If our own compiler fails on a program, that is reported first, as a mistake.
- **b) Change our library or our specification until they run.** This is more work, and only for the comparison.

The next question is Q541.
