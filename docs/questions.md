# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q90. The cost of an instruction that the processor does not have

`l.adrp` (OpenRISC) adds a constant to the page of the PC. It is in our specification, so [the table](instruction-costs.md) needs a cost for it, but the OR1200 does not have it: its opcode is not in `rtl/verilog/or1200_defines.v`, and `or1200_ctrl.v` treats every opcode that it does not list as an illegal instruction (revision `83ac6b4`). I looked at both files. The instruction has no assembly form in our specification, so no rule can use it, and its cost changes nothing today.

- **a. 1, like `auipc` on RV32IM and all calculations (recommended).** A comment says that the OR1200 does not have the instruction.
- **b. A table can say that its processor does not have an instruction,** and the simulator then stops with an error if it is counted. This is more honest, but a new part of the form that you approved. It would also raise a question about rotations: the manual gives them a cost of 1, but the core is built without them by default (`OR1200_IMPL_ALU_ROTATE`), and our rules use them.
- **c. Only instructions with an assembly form need a cost.** This makes the check weaker.

Blocks only the merge of the tables in the specifications. Until then, the branch has 1, marked as provisional.

## Phase B

[The plan](progress.md#plan-for-phase-b) needs an approval, and these answers. Q91 decides when it can start. The others can wait until the unit that they name.

### Q91. May parts of phase B start before phase A is done?

The last pieces of phase A form one chain, so some of the three writers will have nothing to do in the last hours.

- **a. Yes, but only with a place that no work of phase A needs (recommended).** The state of a run (B2), the server (B4) and the runner (B5) need little from the last pieces. The end of phase A stays the same, with all tests on all ISAs and its summary.
- **b. No.** Phase B starts after the summary of phase A.

### Q92. May the final compiler read rules from a file?

For trials, `llc` [reads the rules from a file](harnesses.md#time-of-a-trial). Nothing in the compiler can check that such rules are proved. Blocks B1.

- **a. Only in a separate trial build (recommended).** `vb generate` leaves the code out unless it gets an option for trials, so the final compiler can use only the rules that are built in. A test already has to compare the output of both.
- **b. Always, as a hidden option.** Less work, but anybody can then load unproved rules into the finished compiler.

### Q93. Which entries go to one agent together?

The design says that entries which depend on each other go to the same agent, such as all loads. It does not say who decides that. Blocks B5.

- **a. A fixed table in the tool, the same for all ISAs (recommended),** with the kinds that [the evaluation](next-steps.md#what-to-evaluate) uses: constants and addresses, loads and stores, comparisons and branches, frames and copies, arithmetic, and the rest. A group has the limits of its entries together.
- **b. One agent for each entry.** Simple, and every entry is measured alone. But agents then solve the same thing several times, such as how to make a large address.

### Q94. Which rules may an agent of the selection harness change?

`remove_rule` removes a rule that an LLM added, and `submit_rule` can replace one. The design does not say whether this includes the rules of other agents. Blocks B2.

- **a. Only the rules for its own entries, and nothing may get worse (recommended).** The server refuses every change that opens or breaks an entry that was covered. An agent that thinks that the rule of another one is bad can report it.
- **b. Every rule that an LLM added.** Agents could then undo each other's work.

### Q95. How do Haiku's conversations stay under 100,000 tokens?

Longer prompts cost five times more with Haiku 5.5. `claude --help` of version 2.1.358 says that `--autocompact` needs at least 100,000 tokens, so this setting may act too late. When exactly it acts is not tested. Blocks B5.

- **a. The runner ends the agent at 90,000 tokens, and a new one continues with the same entry (recommended).** The new agent sees all earlier attempts and counterexamples, because they are on the server. The tokens count towards the same limit. The same rule holds for all models, with a number for each: 90,000 for Haiku, and the 150,000 that you decided for the others, where Claude Code's own compaction does it.
- **b. Accept some calls above the limit,** and count their real price.
- **c. A limit of tokens for each entry that is so low that no conversation gets that long.** This may stop agents that are close to a solution.

### Q96. Who checks the specification of MicroBlaze?

I may only learn whether its tests pass, so that I cannot fit the tool to it. But every specification of a real ISA had mistakes or open cases that only a review or a comparison found. Blocks the work on MicroBlaze.

- **a. A reviewer who tells me nothing but "passed" or "not passed" (recommended).** The author and the reviewer talk directly to each other. All instructions are compared with QEMU, as for ARM: `qemu-microblaze` 11.2.0 is installed here. If the manual leaves something open, the author writes a question for you, and I pass it on. I would see such a question, but the tool still does not change because of it.
- **b. No review, only the comparison with QEMU.**

### Q97. Does the version of Claude Code stay the same during an experiment?

Claude Code updates itself, and a new version can change how agents behave. The decision only says that the log has the version. Blocks nothing before the first full run.

- **a. One version for all runs that are compared with each other (recommended).** The runner starts a fixed version, and refuses to continue an experiment with another one.
- **b. Always the newest,** with the version in the log.
