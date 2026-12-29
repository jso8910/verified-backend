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

## Stack pointer and stored proofs

These two are next in the longest chain of phase A. Q98 to Q101 block [the check of the stack pointer](decisions.md#the-stack-pointer-inside-a-rule), which starts right after the merge of the prover. Q102 to Q104 block the stored proofs after it.

### Q98. What "between its first and its last value" and "aligned" mean exactly

**Between.** The prover tries every stack pointer and every constant, also ones where the addition goes past the end of the 32 bits.

- **a. Compare signed distances from the first value (recommended).** The distance of every step must lie between 0 and the distance of the last value. This is exact if both values are less than 2 GB apart, which docs/trust.md names as an assumption.
- **b. Compare the addresses as unsigned numbers.** Correct rules with two steps are then refused because of cases that no program has.

**Aligned.** ARM's ABI asks for 4 bytes at all times and 8 at calls (AAPCS32, "Universal stack constraints" and "Stack constraints at a public interface"). RISC-V asks for 16 bytes throughout a function. Our specification has one number for each ABI: 8 for ARM.

- **a. Every step keeps this one number (recommended).** The proof assumes that the first and the last value have it, because the pattern decides the last one. For ARM this is stricter than the ABI, and needs no new data. With this assumption, 10 of ARM's 22 rules are allowed: comparisons, which write 0 and then perhaps 1. As 1 is never an aligned address, only the 0 counts, which is a single step. The compiler never uses these rules for the stack pointer.
- **b. A second number in the specification, for the time between calls.** Allows more rules on ARM.

### Q99. How `vb generate` learns which rules may write the stack pointer, before proofs are stored

The decision says that it gets this from the prover. Until the stored proofs are built:

- **a. It asks the prover itself (recommended),** but only about rules with more than one step that can write the result. These are 22 of the hand-written rules on ARM, 12 on toymixed, and none on the other six ISAs (counted on 29 December 2026). Such a proof took about 1 second on ARM, so generating its compiler takes roughly 22 seconds longer. Without an answer in time, `vb generate` stops with an error, so that the generated code never depends on the speed of the computer. Later, the stored answer replaces this.
- **b. Build the stored proofs first.** This delays the stack pointer.
- **c. Never allow such rules for the stack pointer.** Safe, but not the exact check that you decided.

### Q100. Does the random tester check the stack pointer too?

- **a. Yes (recommended).** `vb check-rules` and `vb prove` then answer two things: is the rule correct, and may its result be in the stack pointer? If they disagree about either, that is a contradiction, and the work stops.
- **b. No, only the prover.** Only its own tests and the programs with interrupts could then find a mistake in this part.

### Q101. When the simulated interrupt comes, and what it overwrites

You decided on random moments with a fixed seed. They can miss the one instruction between two steps of a stack frame that is made only once.

- **a. Also after every instruction that changes the stack pointer (recommended),** and at random after about every 100 instructions. It overwrites 256 bytes below the stack pointer, or below the area that the ABI protects. The simulator stops if the stack pointer leaves the stack. All C programs run only this way, and one that fails runs again without interrupts, to show the cause. So this adds almost no time. The numbers 100 and 256 are guesses, and the cost is measured.
- **b. The same, but every program runs both with and without interrupts.** Takes twice as long.
- **c. Only random moments.**

### Q102. The file with the stored proofs

- **a. A text file beside the rules, with one line for each rule, and more only for a proof in steps (recommended),** and what all of them share at the top:

  ```text
  prover 3f9a…  isa 77c1…  abi 0b2e…  z3 5.3
  add      a81c…  proved         0.6s  hand-written
  add_late 51d0…  proved not-sp  0.9s  hand-written
  remu     9e44…  unknown        60s   hand-written
  ```

  The line also says whether bits or whole numbers worked. A proof with [intermediate steps](harnesses.md#intermediate-steps) has them in indented lines below its rule, so that it can be repeated. A changed rule changes only its own lines. If something at the top changes, all proofs of the file run again. Comments and spaces in a rule do not count, but every change in the prover's source code does.
- **b. The same content as JSON.** Easier for other programs, but harder to read in a diff.

The hashes need a new library, `sha2`, for SHA-256.

### Q103. What makes a stored proof invalid

You decided that the hash covers everything that the proof depends on. Two details are open.

**The ISA specification:**

- **a. The crate of this ISA, and the crates that all ISAs share (recommended).** Nothing can be forgotten, because Rust does not compile a crate that uses another one without naming it. Otherwise, adding MicroBlaze would make the proofs of all finished runs invalid.
- **b. All of `isa-spec`.** The agent recommends this, because it is simpler. All 581 hand-written rules take about 13 minutes to prove again.
- **c. Only the instructions that a rule uses.** Repeats the least, but if one dependency is forgotten, an old proof counts wrongly.

**The solver.** We use the Z3 that is installed on the computer, now 5.3.3. An update of the system can change it.

- **a. The version counts (recommended).** After an update, all proofs run again.
- **b. It is only written down,** with a warning if it differs.
- **c. We build a fixed version of Z3 ourselves.** The same everywhere, but a new part of the build. This can still come later.

### Q104. When a test repeats all proofs, and what if somebody edits the file

You decided that a test repeats all proofs, and that proofs before a merge take at most 30 minutes.

- **a. Before a merge that changes the prover, rules, the specification or Z3, and at the end of each phase (recommended).** `cargo test` compares all hashes every time, and repeats a small fixed selection. If somebody writes "proved" into the file by hand, only this repetition finds it, and docs/trust.md says so.
- **b. The same, and the file is also signed with a secret key.** The key must be on every computer that proves rules, so this helps little.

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
