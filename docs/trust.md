# What a proof depends on

**State:** describes the prover in `crates/prover`. Update this page in the same change as anything it lists.

A rule with a proof is only as correct as what the proof builds on. This page lists all of it: what is claimed, what must be right for the claim to hold, how well each part is checked, and what no proof covers. [The prover](prover.md) explains how a proof works.

## The claim

> For every choice of registers that LLVM can make, all values in them, all memory, and all constants and addresses to which the rule applies: if the behavior of the pattern is defined, the instructions do exactly what the pattern does, and change nothing else that LLVM may rely on. If only the result of the pattern is undefined, they may give any result, but still do nothing else.

This holds **if** everything in the next three sections is right. It is a claim about one rule, never about the whole backend or a compiled program. For a `rewrite` or `combine` rule, it is about the operations of the replacement instead of instructions, and there are no registers yet.

## 1. The inputs

They say what "correct" means. If one is wrong, the prover can prove a wrong rule, and no test of the prover can notice it.

| Input | If it is wrong | How it is checked today | What is missing |
|---|---|---|---|
| **What each instruction does**, in `isa-spec` | The rule is right for a processor that does not exist | See [below](#how-well-each-isa-is-checked) | An independent check of each instruction on Lanai |
| **When an instruction is undefined**, and what the manuals leave open | A rule relies on something that a real processor does differently | Read from the manuals, with [decisions](decisions.md#what-the-manuals-leave-open) where they are unclear | No emulator can confirm this. It shows only what one implementation does. |
| **Encodings and assembly syntax** | The right rule becomes the wrong instruction | Compared with LLVM's assembler, for OpenRISC with GNU's | |
| **The ABI**: register roles, relocations, registers that never change | A rule uses a register that is not free, or a symbol gets a wrong address | Compared with Clang and LLD for RV32IM and ARM, partly for Lanai | An independent check for OpenRISC |
| **What LLVM's operations mean**, in `crates/rules/src/operation.rs` and `tree.rs`, with undefined results | The rule implements another operation than the one that LLVM asks for | Special operations are compared with LLVM's own code for them, except [seven that have none](work-list.md#the-catalogue). The basic ones follow LLVM's documentation and are tested by running compiled functions. | LLVM has no formal definition of them. Ours is a reading of its documentation. |
| **The rule file** | Nothing: it is what gets proved. | | |

### How well each ISA is checked

| ISA | Effects of single instructions | Whole programs |
|---|---|---|
| RV32IM | QEMU, all 47 instructions, no difference. Also a second description, written from the manual inside the tests. | Simulator and QEMU |
| OpenRISC | QEMU, 1,387 cases, every instruction. Two flags differ, and there the manual counts. | Simulator and QEMU |
| ARM7TDMI | QEMU, 889 of 915 forms, with all jumps, no difference. But for 100 of them, only the address of the jump was compared. The other 26 are listed below. | Simulator and QEMU |
| Lanai | A second description, written from the manual inside the tests. Both could share a misunderstanding. **No test compares single instructions with an independent program.** [That was done once](#lanai-forms-that-are-not-checked-independently). | Simulator, which uses the same specification. It also runs [programs from Google's backend](testing.md#lanai-programs-from-another-backend), which does not use it. They contain 89 of the 243 forms. |
| Toy ISAs | They are defined by their specification, so it cannot be wrong | Simulator |

The [comparison with QEMU](https://github.com/jso8910/isa-spec/blob/main/docs/evaluator.md#comparison-with-qemu) runs each form up to 200 times with random values. Its page also lists what it cannot show.

**ARM forms that are not checked independently.** These 13 forms, each also with a condition, so 26 in all, return from an exception. They write the PC and copy the saved status register (SPSR). ARM's manual calls them unpredictable in user mode (DDI 0100I, A2.5), and QEMU 11.2 refuses them there as illegal instructions:

- `SUBS_I_PC`, `SUBS_IR_PC`, `SUBS_R_PC`, `SUBS_RRX_PC`, `SUBS_RSI_PC`
- `MOVS_I_PC`, `MOVS_IR_PC`, `MOVS_R_PC`, `RRXS_PC`
- `LSLS_I_PC`, `LSRS_I_PC`, `ASRS_I_PC`, `RORS_I_PC`

**No rule can use them.** The specification marks them with an effect that it does not describe, so the rule check refuses them with this reason. The compiler does not use them outside of rules either. For 100 other forms that copy the SPSR, only the address of the jump was compared with QEMU, and not the flags. They have the same mark. A test tries a rule with each of the 126 forms, and each must be refused with this reason.

#### Lanai forms that are not checked independently

The programs from Google's backend never run these 154 of the 243 forms. On 29 December 2026, a model that did not write the specification compared them with the manual again (Gemini, through `agy`). It got only the manual and the definitions, without their comments, and **found no new mistake.**

- Five mistakes were hidden in its copy as a test. It found all five, and named the right forms.
- Three more differences are choices that are documented: unaligned addresses are not masked, because the ISA has strict alignment, and two kinds of loads and stores that update their base are forbidden, because the manual leaves open which value counts.
- It is still a reader and not a test, and it did not see the shared code that evaluates the definitions.

**The other 89 are not all checked in full.** A form that ran is only checked as far as the program uses its results. For example, a wrong carry flag of `SHS_RI` or `SHAS_RI` is not noticed.

| Kind | Number | Forms |
|---|---|---|
| Calculations | 31 | `ADDC_RI_LO` `ADDC_RI_HI` `ADDCS_RI_LO` `ADDCS_RI_HI` `SUB_RI_HI` `SUBB_RI_LO` `SUBB_RI_HI` `SUBBS_RI_LO` `SUBBS_RI_HI` `ANDS_RI_LO` `ORS_RI_LO` `ORS_RI_HI` `XORS_RI_HI` `ADDS_R_COND` `ADDC_R` `ADDC_R_COND` `ADDCS_R` `ADDCS_R_COND` `SUBS_R_COND` `SUBB_R` `SUBB_R_COND` `SUBBS_R` `SUBBS_R_COND` `ANDS_R_COND` `ORS_R_COND` `XORS_R_COND` `SHS_R` `SHS_R_COND` `SHA_R_COND` `SHAS_R` `SHAS_R_COND` |
| Calculations that jump | 17 | `ADDS_R_PC` `ADDC_R_PC` `ADDCS_R_PC` `SUB_R_PC` `SUBS_R_PC` `SUBB_R_PC` `SUBBS_R_PC` `AND_R_PC` `ANDS_R_PC` `OR_R_PC` `ORS_R_PC` `XOR_R_PC` `XORS_R_PC` `SH_R_PC` `SHS_R_PC` `SHA_R_PC` `SHAS_R_PC` |
| Branches | 3 | `BF` `BVC` `BVS` |
| Loads and stores with a constant in the address | 11 | `LD_RM_PRE` `LDH_SPLS_POST` `LDH_SPLS_PRE` `ULDH_SPLS_PRE` `LDB_SPLS_POST` `LDB_SPLS_PRE` `ULDB_SPLS_PRE` `STH_SPLS_PRE` `STB_SPLS_PRE` `LD_SLS` `ST_SLS` |
| Loads and stores with two registers in the address | 28 | `LD_RRM_ZERO` `LD_RRM_POST` `LD_RRM_PRE` `ULD_RRM_ZERO` `ULD_RRM` `ULD_RRM_POST` `ULD_RRM_PRE` `ST_RRM_ZERO` `ST_RRM_POST` `ST_RRM_PRE` `LDH_RRM_ZERO` `LDH_RRM_POST` `LDH_RRM_PRE` `ULDH_RRM_ZERO` `ULDH_RRM_POST` `ULDH_RRM_PRE` `LDB_RRM_ZERO` `LDB_RRM_POST` `LDB_RRM_PRE` `ULDB_RRM_ZERO` `ULDB_RRM_POST` `ULDB_RRM_PRE` `STH_RRM_ZERO` `STH_RRM_POST` `STH_RRM_PRE` `STB_RRM_ZERO` `STB_RRM_POST` `STB_RRM_PRE` |
| The same, with a shift | 12 | `LD_RRM_SH_ZERO` `LD_RRM_SH` `LD_RRM_SH_POST` `LD_RRM_SH_PRE` `ULD_RRM_SH_ZERO` `ULD_RRM_SH` `ULD_RRM_SH_POST` `ULD_RRM_SH_PRE` `ST_RRM_SH_ZERO` `ST_RRM_SH` `ST_RRM_SH_POST` `ST_RRM_SH_PRE` |
| Loads that jump | 52 | `LD_RM_ZERO_PC` `LD_RM_POST_PC` `LD_RM_PRE_PC` `LDH_SPLS_ZERO_PC` `LDH_SPLS_PC` `LDH_SPLS_POST_PC` `LDH_SPLS_PRE_PC` `ULDH_SPLS_ZERO_PC` `ULDH_SPLS_PC` `ULDH_SPLS_POST_PC` `ULDH_SPLS_PRE_PC` `LDB_SPLS_ZERO_PC` `LDB_SPLS_PC` `LDB_SPLS_POST_PC` `LDB_SPLS_PRE_PC` `ULDB_SPLS_ZERO_PC` `ULDB_SPLS_PC` `ULDB_SPLS_POST_PC` `ULDB_SPLS_PRE_PC` `LD_RRM_SH_ZERO_PC` `LD_RRM_SH_PC` `LD_RRM_SH_POST_PC` `LD_RRM_SH_PRE_PC` `ULD_RRM_SH_ZERO_PC` `ULD_RRM_SH_PC` `ULD_RRM_SH_POST_PC` `ULD_RRM_SH_PRE_PC` `LD_RRM_ZERO_PC` `LD_RRM_PC` `LD_RRM_POST_PC` `LD_RRM_PRE_PC` `ULD_RRM_ZERO_PC` `ULD_RRM_PC` `ULD_RRM_POST_PC` `ULD_RRM_PRE_PC` `LDH_RRM_ZERO_PC` `LDH_RRM_PC` `LDH_RRM_POST_PC` `LDH_RRM_PRE_PC` `ULDH_RRM_ZERO_PC` `ULDH_RRM_PC` `ULDH_RRM_POST_PC` `ULDH_RRM_PRE_PC` `LDB_RRM_ZERO_PC` `LDB_RRM_PC` `LDB_RRM_POST_PC` `LDB_RRM_PRE_PC` `ULDB_RRM_ZERO_PC` `ULDB_RRM_PC` `ULDB_RRM_POST_PC` `ULDB_RRM_PRE_PC` `LD_SLS_PC` |

**A comparison that was done once.** No test can repeat it, so it does not make the list above shorter. On 29 December 2026, [TrueBit's interpreter](attribution.md) ran 30,990 random cases for 178 forms, and refused each case of 43 of them. 2,267 results differed. By the manual, the interpreter was wrong in all of them but two groups:

- `subb`, where the manual contradicts itself. [The designer decided](decisions.md#independent-checks-of-the-isa-specifications) for our version.
- A load that updates its base and loads its index, which the manual leaves open. The specification now forbids it.

The other 65 forms, almost all jumps, had no case. Two kinds of cases were left out:

- Loads into `r0` and `r1`. Our specification reads no memory there, so the test cannot know which address must exist.
- `subb` as the address of a load or store, because the interpreter is wrong there.

The safety check of Claude Code blocked a second run, so the interpreter was given up and removed.

## 2. The prover

If one of these parts has a mistake, a wrong rule can count as proved.

| Part | What it must get right |
|---|---|
| Reading and checking rules, `parse.rs` and `check.rs` | The rule that is proved is the one that is compiled |
| Expressions of both sides, `tree.rs`, `number.rs`, `fits.rs` | Constants, conditions, accesses, and when each side is undefined |
| Which registers LLVM can choose, `registers.rs` | A choice that is left out here is never proved |
| The target model, with the code for sequences, products and relocations, `crates/model` | It joins the effects of several instructions, says what each one changes, and notices an access to memory that a specification leaves out |
| The question to the solver, `crates/prover` | That the claims together mean what "The claim" above says |
| The translation to Z3, in `isa-spec` | |
| [The translation to whole numbers](prover.md#whole-numbers), `crates/prover/src/whole.rs` | Exactly the same value as with bits, also when a result wraps around. It is right because [SMT-LIB](https://smt-lib.org/theories-FixedSizeBitVectors.shtml) defines these operations on bits by whole numbers: a sum, for example, is the sum of both numbers modulo 2^32. Only subtraction is defined [in the logic QF_BV](https://smt-lib.org/logics-all.shtml) instead, as `a + (-b)`. An operation that it does not know must be refused, also if it seems not to matter. |
| [The second question, with whole numbers](prover.md#bits-first-then-whole-numbers), `crates/prover/src/method.rs` and `model::sequence` | That it is the question which bits left open, with the same assumptions and definitions. A rule can be proved by it alone. Then its proof trusts the row above and Z3's calculation with whole numbers, which is another part of Z3 than the one for bits. For the questions that bits answered, it still trusts the translation in `isa-spec`. The answer says "with whole numbers" for each such rule. |
| [The fact about division](prover.md#the-fact-about-division), `crates/prover/src/division.rs` | That it is true. It is proved in the tests for all 32-bit numbers, and `vb prove` does not repeat that. So it holds for a version of the code whose tests pass. The proof for signed numbers also trusts the translation to Z3 in `isa-spec`, and the test helper `without_division`, which puts unknown values in place of the unsigned quotient and remainder. |
| [Intermediate steps](harnesses.md#intermediate-steps) (decided, not built) | That the steps together prove exactly the claim of the rule |
| [The file with stored proofs](prover.md#stored-proofs) | That nobody wrote "proved" into it by hand. Only a repetition of all proofs finds that. |
| The rules of a run, `crates/harness/src/proved.rs` | That only a proved rule is added, and with exactly the text that was proved. The log does not count as a proof: a run that continues or ends proves its rules again. So nobody has to trust the log, or the other parts of the [harness](harnesses.md#the-state-of-a-run). |
| Z3 | That "no counterexample exists" is true. Z3 gives no proof that another program checks. |
| Rust's compiler, its libraries and the computer | |

The random tester and the evaluator of `isa-spec` are not on this list. A mistake there can make a correct rule count as wrong, but never makes a rule count as proved.

**How it is checked:** rules that are wrong on purpose, automatically changed rules, random inputs that must never contradict a proof, and [every choice of registers](register-choices.md#every-choice-of-registers) for short rules of a tiny ISA. A second agent also tried to break it with rules of its own. [How to test](prover.md#how-to-test) has the details, and the parts that random inputs and the solver share. The translation to whole numbers gets the same expressions as the evaluator, with all small numbers and with random and extreme large ones. For each operation, a wrong claim must be refused.

**What deliberate mistakes in our code show.** [cargo-mutants](decisions.md#deliberate-mistakes-in-our-own-code) changes the prover's code and looks for a test that fails. That measures the tests. It does not prove the prover:

- It tries only small changes to code that exists. It cannot find a case that nobody thought of.
- A mistake that the code and the tests share stays invisible.
- It says nothing about sections 1 and 3.

So even after a run without a missed mistake, the prover is well tested, and not certain to be right.

## 3. What a proof assumes about the compiler

The prover assumes these facts. Generated C++, LLVM or the linker must make them true, and they are only tested:

- A register that never changes, such as RISC-V's `x0`, has the value that the ABI states.
- LLVM gives each operand a register of its class that holds the right value, and different registers where the rule or the ISA asks for it. A register that the rule names itself stays that one.
- A rule is used only if its pattern matches, its condition holds and its numbers fit. C++ decides this with its own copy of the calculation.
- C++ also uses rules for swapped operands of operations that commute, for swapped and opposite comparisons, and for an address without an offset. A test proves once for all ISAs that these are equal. That C++ uses them correctly is only tested.
- If the ISA needs aligned accesses, the legalizer splits all others before a rule applies.
- The tables in the compiler describe the same rule that was proved, and the assembler writes the instructions that the tables name.
- Whatever LLVM or generated C++ inserts between the instructions of a rule changes nothing that is in use. [The next section](#why-proved-rules-also-work-together) is about this.
- Instructions of a rule that pass a value in flags or in a fixed register stay together.
- The instruction in a delay slot of a rule has no effect on the rule. The pass that fills these slots must keep this true.
- Instructions and the labels of branches are at aligned addresses.
- A symbol that does not fit its relocation is an error in the linker.
- A word that the compiler places near the code is in reach, aligned, and holds its value.
- A program never does what LLVM's documentation calls undefined.

**The world of a proof is simple.** It has one processor core, and memory that only the program changes. There are no interrupts, except that the stack pointer must be safe [between two instructions of a rule](prover.md#the-stack-pointer-between-two-instructions). There are no other threads, no memory protection and no code that changes itself. Time, energy and what an attacker could learn from them play no role.

**The check of the stack pointer** assumes more:

- The first and the last value of a rule are less than 2 GB apart. [Why](decisions.md#the-stack-pointer-inside-a-rule).
- Both are aligned to the number of the ABI. The compiler keeps this in every function. The simulator [checks it after every instruction](simulator.md#the-stack-pointer) in the tests. Hand-written assembly must keep the stack pointer aligned too, also between two instructions.
- On an ISA whose calls push the return address, such as Lanai, each of the two can also be the pushed bytes below an aligned address. Only then, a step between them may be like that too, but [never two different ones after another](prover.md#the-stack-pointer-between-two-instructions).
- There, the compiler asks only for a distance that fits the start: from an unaligned value to an aligned one, or back. The proof does not check this. A rule whose first and last value are both unaligned is allowed, because its distance is wrong and not one of its steps. The code for stack frames ensures the right distance. This is tested and not proved: the simulator refuses a change from one unaligned value to another, but accepts one between an aligned and an unaligned value from every instruction, also where it is wrong.

### Rules of a trial

[A compiler for trials](generator.md#a-compiler-for-trials) loads its rules from a library. No proof depends on it, and the final compiler cannot load anything. But results of trials decide which rules a run keeps.

- **The library is code that runs with the rights of the user.** Its fingerprint finds mistakes, such as a library for another ISA or an old build. It does not stop an attack: the system loads the file before the compiler can read the fingerprint, and anybody can copy one.
- **So only files that the tool has just written itself may be loaded.** In Rust, only the function that compiles a library can make a `trial::Library`. The harness must take the path from there, never from an agent, and keep the file where agents cannot write.
- That a trial gives the same assembly as the final compiler is tested, not proved.
- **Known gap: the compiler for trials can have a register class that the final one does not have.** It keeps the classes of all rules that it was built with, also if the rules of a trial do not need them. This could change which registers LLVM chooses, and so the measured cycles. Nobody has seen that yet, and `scripts/compare-trial.sh` cannot show it, because both compilers have the same classes in all its sets. `vb trial-rules` accepts this and [warns](generator.md#a-compiler-for-trials). The final measurements use the final compiler.

### Why proved rules also work together

Each proof is about one rule alone. Why is a whole function right then?

**The argument.** A proof covers every state before the rule in which the behavior of the pattern is defined: all values in registers and flags, and all memory. A correct program never reaches another state. The proof shows that the rule gives the right result, and that nothing else changes that LLVM may rely on. So the state after one rule is always a state that the proof of the next one covers. Step by step, the instructions do what LLVM's operations do. This holds for any number of rules in any order, and no proof about pairs of rules is needed.

**It also needs that every use of one value in a rule sees the same number.** The compiler must guarantee this, also where LLVM does not:

- *Undefined values:* LLVM lets each use read something else, and has [a bug](https://github.com/llvm/llvm-project/issues/60429) because of that. So [selection replaces them by 0](instruction-selection.md#undefined-values). That no later pass of LLVM makes new ones is only tested, and read in its code.
- *Undefined operations,* such as a shift by 40: two rules can calculate different numbers for the same one. So a value that the replacement of a `rewrite` uses more than once, or once if the pattern has a `select`, [is calculated once](instruction-selection.md#one-value-one-calculation).
- *LLVM's own steps:* LLVM may calculate an undefined operation again for each of its uses. This is right as long as everything that is calculated from it counts as undefined too, except in a `select` that does not choose it, in a PHI, and after `freeze`. So LLVM must put a `freeze` before it turns a `select` into `and` and `or`, and may move a `freeze` only over operations that cannot make an undefined value.

**The pass that applies `combine` rules must guarantee the same.** Here a register is not enough, because rules of LLVM still run on the result, and two uses of an undefined value may differ for LLVM. So the pass [puts LLVM's operation `G_FREEZE`](instruction-selection.md#combine-rules) on each value that is not constant and that the replacement uses more than once, or once if the pattern has a `select` ([decision](decisions.md#one-value-one-calculation)). No proof covers this. It is trusted and tested.

**And a limit must hold for undefined operands too.** LLVM can access an element of a vector early whose index is undefined, such as `v[x << n]` for n = 40, and then not use it. It keeps the address inside the vector with `index & 3`, for example. A proof promises less: if an operand is undefined, a proved rule may give any number, also a large one. So [the index gets a `freeze`](instruction-selection.md#indexes-of-vectors).

**Nobody has read all of LLVM's code for this,** so other places could rely on more than our proofs promise:

- *Read:* the files for combining and legalizing in LLVM 23.1.7 have about 28,000 lines. We only searched them for `select`, `freeze`, shifts by a variable amount and calculated addresses, and read what we found. Nobody read the passes that change LLVM's IR before that with `-O2`.
- *Tested:* the merge of #36 records 21,600 calls of random functions on RV32IM, with a set of 57 rules that gives odd numbers for undefined operations. It records no wrong result. The functions had no vectors, division, floating point, fixed point, saturating shifts, or unusual widths such as 24 and 48 bits, except stores of 24 bits. The [progress log](progress.md#6-problems) records the earlier vector-index check and a separate set of calls to functions with other operations.

**It needs one thing:** each rule must run as it was proved. Four causes can break that:

| Cause | What prevents it | What is only trusted | Would [the check](decisions.md#the-check-at-the-end-of-each-compilation) notice? |
|---|---|---|---|
| **a. Something is inserted, moved or replaced in the middle of a rule** | If instructions pass flags or fixed registers, they stay one instruction until all of LLVM's passes that change registers are done. After that, only a few passes run. Other rules are proved for this case: each instruction gets new registers, and only the values stay. | LLVM, and [the list of places](prover.md#what-the-compiler-relies-on-besides-the-proofs) where our C++ inserts code | Yes, for rules that stay together. No for others. |
| **b. The registers are not what the proof assumed** | LLVM gets the classes and restrictions of each operand. Where our backend adds code after that, and where it reverses a branch, `Rules.cpp` checks the registers itself. Nothing checks them again when a rule is expanded. | LLVM's register allocation | Yes, for rules that stay together, also for two values in one register. No for others. |
| **c. LLVM is told the wrong side effects** | They come from the ISA specification, through the target model. The proof shows that no instruction writes another register than those in the model. | The Rust code that writes them down for LLVM, that says [which instructions LLVM may repeat](instruction-selection.md#constants-that-are-calculated-again), and that [marks the registers that nobody reads](instruction-selection.md#applying-rules). These marks come from the model and from no proof. The placeholders for stack accesses and for moving SP in `Target.td` are written by hand. | Yes, for flags and registers after registers are allocated, because the check does not use what LLVM was told. No before that. |
| **d. A mistake in the C++ code that applies the rules** | Tests, and [random mixes of rules](testing.md#random-mixes-of-rules) | `Rules.cpp`: matching, conditions, and calculated numbers. [The search for the cheapest way](instruction-selection.md#applying-rules) only chooses between rules that match, and each one is matched again when it is written. So a mistake there makes slower code, or stops the compiler | Only if it leads to a wrong register. A rule used in the wrong place, or with a wrong constant, looks fine to it. |

**For rules that do not stay together, we trust LLVM's register allocation.** Between their instructions, LLVM can put others, also from other rules. Their values are in virtual registers, and LLVM tracks each one until it has a real register. They cannot pass flags or fixed registers from one instruction to the next: `check.rs` refuses a rule that reads a register without a known value, and `Sequence::passes_value` turns every rule that does pass one into a single instruction. Both rely on the model for which instructions read a flag, and with which operators ([`reads_no_flag`](rules.md)). If the model does not say that an instruction reads a flag, the prover [gives the flag an unknown value there](prover.md#which-registers-a-proof-is-about), so a rule that depends on it has no proof. For other registers that an instruction reads without an operand, such as the return address, we trust the model. LLVM also keeps the order of loads and stores that could touch the same memory. It knows from the ISA specification which instructions access memory. Which memory it is comes from its own description of the access, and `Rules.cpp` passes that on. No rule can take a load into a calculation: the compiler uses rules for loads and stores only for the access itself.

**LLVM can also run an instruction where the program would not,** for example before a loop that never runs. Then the behavior of the pattern may be undefined, and the proof says nothing. This concerns only divisions and addresses that are not aligned. If just the *result* of the pattern is undefined, as for a shift by 32, the proof still shows that nothing else changes. This is about undefined results that the rule itself makes, and not about inputs that are undefined already. Of a `select`, only the condition and the chosen value must be defined. Two things make undefined behavior harmless there. If the manual leaves a case of an instruction undefined, LLVM is told that the instruction has side effects, and leaves it in its place. All other instructions only write registers that LLVM knows about, whatever the values are, and nobody uses their result. LLVM itself decides when it may move a load. Tests in `crates/emit` check that LLVM gets these marks.

## 4. What no proof covers

A compiled program can be wrong although every rule is proved. These parts are tested only:

- Clang and LLVM's optimizations, and its register allocator
- the legalizer, which rewrites operations before any rule applies
- calls, returns, stack frames, long jumps, delay slots, and words near the code
- the assembler, the linker and the library functions, such as division or floating point
- TableGen, which turns our `.td` files into the compiler's tables of instructions, registers and calling conventions
- the C++ compiler that builds LLVM
- a real processor, which can have errors of its own. No program has run on real hardware.

## 5. Known gaps today

- **What the prover assumes about registers has only two independent checks,** and both follow [the same page](register-choices.md). Until 30 December 2026, it could prove a wrong rule in five ways: four because it counted a value as in a register where it need not be, and one because a condition for the stack pointer was missing. Reviews and a new test found them, and all are corrected. [One test](register-choices.md#every-choice-of-registers) tries every choice of registers, but only for short rules of a tiny ISA. It finds each of the old mistakes, and no wrong proof in the prover of 30 December 2026. [The random tester](register-choices.md#the-random-tester) tries some choices for every rule, and can miss a mistake that needs two rare things at once.
- **The compiler has three mistakes if a rewrite names a register that never changes,** such as RISC-V's `x0`. If the next rule overwrites this operand, an `assert` of LLVM fails, and in a build without assertions, the behavior is undefined. In a pseudo-instruction, LLVM's verifier reports an error. A `select` that no rule covers puts the register into a `PHI`. The first two were found on 30 December 2026 with [small programs](register-choices.md#registers-that-never-change), and the third by reading. No hand-written rewrite names such a register.
- [The check of the stack pointer](prover.md#the-stack-pointer-between-two-instructions) is only about steps inside one rule. It compares signed distances, which is exact if the first and the last value are less than 2 GB apart, and it assumes that both are aligned. That the code for stack frames never exposes data in use is not proved.
- LLVM's combining and legalizing could rely on more than a proof promises for undefined operands. [Only a search](#3-what-a-proof-assumes-about-the-compiler) looked for such places.
- Generated targets still accept rules without a proof, with an option for tests.
- Each [stored proof](prover.md#stored-proofs) has a hash of what it depends on, and runs again if that changes. A list there says what no hash covers.
- Random inputs test the prover least where a mistake is most likely: at narrow conditions, and next to undefined results. They now also try the numbers in a rule and those next to them. If few inputs count for a proved rule, [the solver finds more](prover.md#comparing-random-inputs-with-the-solver) in the tests. They also do this for a rule that passed only near its own numbers. But two kinds of mistakes are still found only by the solver: those for a single number that is far from every number in the rule, and those of a rule whose condition holds near a number of the rule and also far from it, if the mistake is only far from it. An example is `if c & 0xffff == 0x1234` with a mistake for every other constant than `0x1234`. That is so for 6 of 32 [rules that are wrong on purpose](../crates/rules/tests/narrow) for such cases.
- An automatic change of the hand-written rules of 29 December 2026 gave 480 that were still proved. An LLM looked at each one and found it harmless. No person has checked this list. Since then, rules were added and the prover was corrected, and only the changes for toymin, toyflags and toyshort were all tried again.
- The specifications, the prover, the tests and the reviews were mostly written by LLMs, often the same model. The same misunderstanding could be in all of them. Checks against programs by other people count more for this reason.

## What may be said

| Correct | Not correct |
|---|---|
| "Each rule is proved, relative to our ISA specification, our definition of LLVM's operations, and Z3" | "The compiler is verified" |
| "All tests ran without a wrong result" | "The compiler makes no mistakes" |
| "The tests catch N of M deliberate mistakes in the prover" | "The prover is proved correct" |
