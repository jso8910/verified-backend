# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q182. How does the simulator get faster?

**What waits:** the faster simulator. It has to be finished before the benchmark of the harness (B6). Part A would make our tests faster from the day it is merged, so an answer in the night to 30 December helps.

All numbers are measured by the agent on its trial branch `sim-trial`, except where it says "estimated". Host instructions are what this computer executes. They hardly depend on how busy it is.

- **One simulated instruction costs 3,000 to 3,600 host instructions today.** The best trial needs 390 to 550, about 7 times fewer.
- **Two large costs come before the first instruction.** Each call of a single function costs 8.6 million, because 1 MiB of stack is filled with random bytes again. And each ARM program costs 1,100 million, because the machine is checked twice. That is as much as 360,000 simulated instructions.
- **How much the tests gain:** the simulator needs about 60% of the time of GCC's tests on OpenRISC, 85% on ARM, and over 95% of TACLeBench on ARM (estimated). It hardly matters for GCC's tests on RV32IM.
- **The seven programs that take turns only on three ISAs** would need 6 to 15 minutes for all eight ISAs together, instead of 1.3 to 2.6 hours (estimated, up to a factor of 2). They return only after a new measurement, as [decided](decisions.md#order-of-the-work-and-long-tests).

**1. What is built?**
- **a. Part A, then part B (recommended).** Part A keeps the first state for all calls, and checks the machine once: about 50 lines. Part B translates each instruction into a flat list of steps with 64-bit numbers, and decodes each address once: about 500 lines, and 200 for tests.
- **b. Only part A.**
- **c. Nothing.**

**2. Which tests compare the fast version with the slow one after every instruction?** The decision says "in the tests". But a comparison is as slow as the slow version, so with all programs nothing gets faster.
- **a. `cargo test` and a part of `mc` (recommended).** `cargo test` compares random single instructions, single operations and one program, on all eight ISAs. `mc` compares our own C programs, and runs the others only with the fast version. In the trial, both versions agreed on 890 programs with 236 million instructions. But programs alone missed 6 of 12 deliberate mistakes. Single instructions and operations found all of these.
- **b. All programs in `mc`.**
- **c. Only `cargo test`.**

**3. May isa-spec change for this?**
- **a. Yes, about 10 lines (recommended).** They make the prepared effects, undefined cases and costs readable from outside.
- **b. No.** Then `crates/sim` gets a copy of about 80 lines. It would be more independent, but it can drift away from isa-spec, and we want no near-copies.

**4. What does the fast version do in an unusual case,** such as a fault, an undefined case, or a store to a device?
- **a. The slow version runs this instruction (recommended).** The fast one has changed nothing at that point. So all errors still come from the slow version.
- **b. The fast version has its own errors.**

**5. What about code in memory that a program can write to?** All code of our linker script is read-only.
- **a. It is read again at every step (recommended):** slow, but right.
- **b. It is refused with an error.**

### Q183. How are builds and end-to-end tests of the unseen ISA protected?

**What waits:** the rest of B10, which has to be finished before anybody writes the specification of the unseen ISA. Nothing waits for it tonight. **Only a message of the designer in the coordinator's chat answers this one,** because it is about the unseen ISA.

[Decided](decisions.md#the-warning): commands and tests print only "passed" or "not passed" for it, and every file about it starts with the warning. The first part of B10 is written on the branch `unseen-protection`, and not reviewed yet. It does this for the commands that only read. `vb generate` and `scripts/e2e.sh` refuse the unseen ISA completely for now, because they write files, and some of them cannot start with a warning, such as compiled programs.

**1. Where do these files and logs go?**
- **a. In one folder of their own, `target/unseen-isa` (recommended).** It has a file with the warning at its top. Every text file in it also starts with the warning, such as generated C++, and logs of failed tests. Programs that cannot have one are only in this folder. Normal searches leave it out, like `docs/unseen-isa`. The LLVM build gets such a folder too. The terminal shows only "passed" or "not passed".
- **b. The same, but no log is kept at all.** Then nobody can read details by accident. But whoever analyses a failure later has to repeat the test.

**2. What is the option called that shows details?**
- **a. `--show-unseen-details` (recommended),** as it is written now. It says what it does.
- **b. `--unseen-details`.**

The next one is Q184.
