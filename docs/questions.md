# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q70. The random tester contradicts the prover. May it be corrected?

[Your rule](decisions.md#random-inputs-and-the-prover) is that work on both stops until you have seen a contradiction. This one was found on 29 December 2026, by the review of the branch `random-first`.

- **The rule:** on toyshort, `(sub #a #b)` loads two words that the compiler places near the code, and subtracts them. The solver says proved, and random inputs say wrong.
- **The cause is in the random tester.** It puts each word at a random place, and sometimes both at the same one. Then the second word overwrites the first. `WordPlacement.cpp` never does this, and the solver knows it. The coordinator read the code and agrees with the reviewer.
- **The same with memory of the pattern:** if a word lies where the pattern loads, a correct rule on ARM becomes wrong. The reviewer chose such inputs by hand. 200,000 random ones did not hit it.
- **What is affected:** the tester could call a correct rule wrong. No wrong rule could count as proved, and no hand-written rule has two such words.
- **A second mistake in the tester, found in the same review:** it can say that a rule applied to no input, although it did. An example is a rule with the condition `c == 50`, which few random inputs meet. If the solver then said that this rule can never apply, the comparison would miss the contradiction. No such case is known.

Options:

- **a. Correct the tester (recommended).** It skips an input if a word overlaps another one, or memory that the pattern reads, with other bytes. It says "applied to no input" only if that is true. The examples become permanent tests.
- **b. Change nothing,** and refuse rules with two such words. An LLM could then not use some correct rules.

Blocks the merge of the prover.

### Q71. Comparing the ISA specifications with an independent source

A mistake here is the worst kind, because [the prover cannot notice it](trust.md#1-the-inputs).

| ISA | What exists | Without an independent check of the effect |
|---|---|---|
| ARM | Only programs in QEMU. TAILOR compares ARM with an interpreter, but not here. | All, until the trial below |
| RV32IM | A second description from the manual, written in the same project | All 47 instructions |
| OpenRISC | QEMU, 1,387 cases | `l.nop` with a number other than 0. QEMU contradicts the manual for one flag each of `l.sub` and `l.mulu`. |
| Lanai | A second description, as for RV32IM. No emulator exists. | All |

**A trial for ARM found no mistake.** 17,191 random cases ran in our evaluator and in QEMU, as two different processors. All registers, flags and memory were equal, except in one case of a form that copies the saved status register, which `isa-spec` already marks as not described. It compared 613 of the 614 forms that never write the PC. For the 301 others, it saw only cases without a jump. Instructions that were wrong on purpose were noticed. Running the cases takes QEMU less than a second.

- **a. QEMU for ARM and RV32IM, and another compiler for Lanai (recommended).** ARM and RV32IM get recorded results like OpenRISC, now also with jumps. For Lanai, Google's own backend in Clang compiles test programs, and our simulator runs them. If we misunderstood an instruction, they give wrong results. That is weaker, because it reaches only instructions that Clang uses, and it is not tried yet. Needs no new tool.
- **b. Also the official Sail model for RISC-V.** It is closer to the manual than QEMU, but a new tool, and only for the ISA with the simplest instructions. No official Sail model for the ARM7TDMI turned up. The official RISC-V tests need a machine mode that our simulator lacks, and have fixed values instead of random ones.
- **c. Nothing more.**

Does not block the prover. It could start as soon as an agent is free.

### Q72. Random mixes of rules, and hard conditions

[Proofs of single rules do not show that rules work together](trust.md#3-what-a-proof-assumes-about-the-compiler), so this is the only check of that. Two parts, best in one unit:

1. **A hidden option of the compiler picks at random** among all rules that fit, from a seed. It needs no new LLVM build for each mix. The changed rules that were proved join in one additional build. Hand-written rules compete a lot: on RV32IM, 48 of 65 share their operation with another rule, and on ARM 75 of 90.
2. **Three more hidden options for hard conditions:** leave only a few registers, make every stack frame larger by a given size, and pretend that jumps reach less far. All test programs then meet these conditions, also with part 1.

**What exists:** an option that prefers one given rule, used for rules that change flags. Random functions with more values than registers, one large frame, and long jumps in handwritten machine code. Three C programs, `reg_spill`, `big_frames` and `long_branch`. All of them use the normal choice of rules, and none combines the conditions.

**Cost:** a small change to the C++ templates, and time to run. The number of seeds is proposed after measuring. A few run with the normal tests, and more in the background with your limit of 10 hours.

- **a. Both parts, after the merge of the prover (recommended).** Part of phase A.
- **b. Only part 1.**
- **c. Neither.**

### Q73. Csmith at the end of phase A instead of in phase B?

[Decided](decisions.md#test-programs) is phase B. Nothing is built. GCC's tests are mostly old bugs of other compilers, and Embench and TACLeBench are normal programs. Csmith adds combinations that nobody wrote by hand.

- **a. The end of phase A (recommended).** Q72 can use the same programs. In phase B, a mistake in the compiler would look like a mistake in a rule, and cost tokens. It starts after the known crashes, the clear errors and the large structures are merged, or it finds the same problems again. Phase A takes longer.
- **b. Phase B, as decided.**

Either way, Csmith is built from source at a fixed revision. The number of programs is proposed after measuring.

### Q74. Attacks on the harness before its first full run

**What is planned:** a scripted client with good, wrong and malformed submissions, and [rules for the tool](harnesses.md#rules-for-the-tool). Attacks on purpose are not planned. A first try shows that they are useful: a rule with 200,000 nested operations crashes `vb check-rules`. In the harness, that would stop the server for all agents.

- **a. Yes (recommended).** An agent that did not write the harness writes the attacks. They run in `cargo test` without an LLM. The first full run waits until all of them fail.
  - **Unproved rules:** use the proof of another rule, ISA or version, change a rule while it is being proved, and report a proof that timed out.
  - **Hidden programs:** ask for them by name or path, and look for them in results, error messages, logs and the time of answers.
  - **Budget:** many calls at once, stopping and continuing, a new agent for each call, and one submission that keeps the solver busy.
  - **Broken input:** huge, deeply nested or cut-off, and names that contain instructions for an LLM.
  - **Access:** no key, or that of another run.
- **b. Only what is planned.**

Limits for the size of a submission are a decision of their own. Claude proposes them with the harness.
