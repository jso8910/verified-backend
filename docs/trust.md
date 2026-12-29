# What a proof depends on

**State:** describes the prover on the branch `prover`, which is reviewed but not merged. Update this page in the same change as anything it lists.

A rule with a proof is only as correct as what the proof builds on. This page lists all of it: what is claimed, what must be right for the claim to hold, how well each part is checked, and what no proof covers. [The prover](prover.md) explains how a proof works.

## The claim

> For every choice of registers that LLVM can make, all values in them, all memory, and all constants and addresses to which the rule applies: if the behavior of the pattern is defined, the instructions do exactly what the pattern does, and change nothing else that LLVM may rely on.

This holds **if** everything in the next three sections is right. It is a claim about one rule, never about the whole backend or a compiled program.

## 1. The inputs

They say what "correct" means. If one is wrong, the prover can prove a wrong rule, and no test of the prover can notice it.

| Input | If it is wrong | How it is checked today | What is missing |
|---|---|---|---|
| **What each instruction does**, in `isa-spec` | The rule is right for a processor that does not exist | See [below](#how-well-each-isa-is-checked) | An independent check of each instruction on ARM and Lanai |
| **When an instruction is undefined**, and what the manuals leave open | A rule relies on something that a real processor does differently | Read from the manuals, with [decisions](decisions.md#what-the-manuals-leave-open) where they are unclear | No emulator can confirm this. It shows only what one implementation does. |
| **Encodings and assembly syntax** | The right rule becomes the wrong instruction | Compared with LLVM's assembler, for OpenRISC with GNU's | |
| **The ABI**: register roles, relocations, registers that never change | A rule uses a register that is not free, or a symbol gets a wrong address | Compared with Clang and LLD for RV32IM and ARM, partly for Lanai | An independent check for OpenRISC |
| **What LLVM's operations mean**, in `crates/rules/src/operation.rs` and `tree.rs`, with undefined results | The rule implements another operation than the one that LLVM asks for | Special operations are compared with LLVM's own code for them, except [seven that have none](work-list.md#the-catalogue). The basic ones follow LLVM's documentation and are tested by running compiled functions. | LLVM has no formal definition of them. Ours is a reading of its documentation. |
| **The rule file** | Nothing: it is what gets proved. | | |

### How well each ISA is checked

| ISA | Effects of single instructions | Whole programs |
|---|---|---|
| RV32IM | A second description, written from the manual inside the tests | Simulator and QEMU |
| OpenRISC | QEMU, 1,387 cases, every instruction. Two flags differ, and there the manual counts. | Simulator and QEMU |
| ARM7TDMI | **No permanent check.** A [trial with QEMU](decisions.md#independent-checks-of-the-isa-specifications) found no mistake, but did not cover jumps. | Simulator and QEMU, but only the instructions that programs contain |
| Lanai | A second description, written from the manual inside the tests. Both could share a misunderstanding. **No independent check of single instructions exists.** [A comparison with an interpreter by other people](decisions.md#independent-checks-of-the-isa-specifications) is decided and not built. | Simulator only, which uses the same specification |
| Toy ISAs | They are defined by their specification, so it cannot be wrong | Simulator |

**ARM forms that are not checked independently.** These 13 forms, each also with a condition, so 26 in all, return from an exception. They write the PC and copy the saved status register (SPSR). ARM's manual calls them unpredictable in user mode (DDI 0100I, A2.5), and QEMU 11.2 refuses them there as illegal instructions:

- `SUBS_I_PC`, `SUBS_IR_PC`, `SUBS_R_PC`, `SUBS_RRX_PC`, `SUBS_RSI_PC`
- `MOVS_I_PC`, `MOVS_IR_PC`, `MOVS_R_PC`, `RRXS_PC`
- `LSLS_I_PC`, `LSRS_I_PC`, `ASRS_I_PC`, `RORS_I_PC`

**No rule can use them.** The specification marks them with an effect that it does not describe, so the rule check refuses them with this reason. On 29 December 2026, a rule with each of these forms was tried, and each was refused. The compiler does not use them outside of rules either. For 100 other forms that copy the SPSR, only the address of the jump was compared with QEMU, and not the flags. They have the same mark, and rules with them were tried and refused too.

## 2. The prover

If one of these parts has a mistake, a wrong rule can count as proved.

| Part | What it must get right |
|---|---|
| Reading and checking rules, `parse.rs` and `check.rs` | The rule that is proved is the one that is compiled |
| Expressions of both sides, `tree.rs`, `number.rs`, `fits.rs` | Constants, conditions, accesses, and when each side is undefined |
| Which registers LLVM can choose, `registers.rs` | A choice that is left out here is never proved |
| The target model, with the code for sequences, products and relocations, `crates/model` | It joins the effects of several instructions, and says what each one changes |
| The question to the solver, `crates/prover` | That the claims together mean what "The claim" above says |
| The translation to Z3, in `isa-spec` | |
| The translation to whole numbers, in `crates/prover` (decided, not built) | Exactly the same value as with 32 bits, also when a result wraps around. It is right because [SMT-LIB](https://smt-lib.org/theories-FixedSizeBitVectors.shtml) defines these operations on bits by whole numbers. |
| [Intermediate steps](harnesses.md#intermediate-steps) (decided, not built) | That the steps together prove exactly the claim of the rule |
| Z3 | That "no counterexample exists" is true. Z3 gives no proof that another program checks. |
| Rust's compiler, its libraries and the computer | |

**How it is checked:** rules that are wrong on purpose, automatically changed rules, and random inputs that must never contradict a proof. A second agent also tried to break it with rules of its own. [How to test](prover.md#how-to-test) has the details, and the parts that random inputs and the solver share.

**What deliberate mistakes in our code show.** [cargo-mutants](decisions.md#deliberate-mistakes-in-our-own-code) changes the prover's code and looks for a test that fails. That measures the tests. It does not prove the prover:

- It tries only small changes to code that exists. It cannot find a case that nobody thought of.
- A mistake that the code and the tests share stays invisible.
- It says nothing about sections 1 and 3.

So even after a run without a missed mistake, the prover is well tested, and not certain to be right.

**Known gap: undefined values.** A proof assumes that a value of the pattern is the same in every instruction of the rule. LLVM's `undef` can differ at each use, so a proved rule that uses such a value twice can give a wrong program. `freeze` is wrong for the same reason. Six cases are known, and all start as the operation `G_IMPLICIT_DEF`. No C program with a wrong result is known, but nobody has searched for one. LLVM has [the same bug](https://github.com/llvm/llvm-project/issues/60429). [The fix](decisions.md#undefined-values) is decided and not built.

## 3. What a proof assumes about the compiler

The prover assumes these facts. Generated C++, LLVM or the linker must make them true, and they are only tested:

- LLVM gives each operand a register of its class, and different registers where the rule or the ISA asks for it.
- A rule is used only if its pattern matches, its condition holds and its numbers fit. C++ decides this with its own copy of the calculation.
- The tables in the compiler describe the same rule that was proved, and the assembler writes the instructions that the tables name.
- Whatever LLVM or generated C++ inserts between the instructions of a rule changes nothing that is in use. [The next section](#why-proved-rules-also-work-together) is about this.
- Instructions and the labels of branches are at aligned addresses.
- A symbol that does not fit its relocation is an error in the linker.
- A word that the compiler places near the code is in reach, aligned, and holds its value.
- A program never does what LLVM's documentation calls undefined.

**The world of a proof is simple.** It has one processor core, and memory that only the program changes. There are no interrupts, no other threads, no memory protection and no code that changes itself. Time, energy and what an attacker could learn from them play no role.

### Why proved rules also work together

Each proof is about one rule alone. Why is a whole function right then?

**The argument.** A proof covers every state before the rule: all values in registers and flags, and all memory. It shows that the rule gives the right result, and that nothing else changes that LLVM may rely on. So the state after one rule is always a state that the proof of the next one covers. Step by step, the instructions do what LLVM's operations do. This holds for any number of rules in any order, and no proof about pairs of rules is needed.

**It needs one thing:** each rule must run as it was proved. Four causes can break that:

| Cause | What prevents it | What is only trusted | Would [the check](decisions.md#the-check-at-the-end-of-each-compilation) notice? |
|---|---|---|---|
| **a. Something is inserted, moved or replaced in the middle of a rule** | If instructions pass flags or fixed registers, they stay one instruction until all of LLVM's passes that change registers are done. After that, only a few passes run. Other rules are proved for this case: each instruction gets new registers, and only the values stay. | LLVM, and [the list of places](prover.md) where our C++ inserts code | Yes, for rules that stay together. No for others. |
| **b. The registers are not what the proof assumed** | LLVM gets the classes and restrictions of each operand. `Rules.cpp` checks again after registers are allocated. | LLVM's register allocation | Yes, for rules that stay together, also for two values in one register. No for others. |
| **c. LLVM is told the wrong side effects** | They come from the ISA specification, through the same code that the prover uses. Nobody writes them by hand. | The Rust code that writes them down for LLVM | Yes, for flags and registers after registers are allocated, because the check does not use what LLVM was told. No before that. |
| **d. A mistake in the C++ code that applies the rules** | Tests, and the random mixes that are planned | `Rules.cpp`: matching, conditions, and calculated numbers | Only if it leads to a wrong register. A rule used in the wrong place, or with a wrong constant, looks fine to it. |

**For rules that do not stay together, we trust LLVM's register allocation.** Between their instructions, LLVM can put others, also from other rules. Their values are in virtual registers, and LLVM tracks each one until it has a real register. They cannot pass flags or fixed registers from one instruction to the next: `check.rs` refuses a rule that reads a register without a known value, and `Sequence::passes_value` turns every rule that does pass one into a single instruction. LLVM also keeps the order of loads and stores that could touch the same memory. It knows from the ISA specification which instructions access memory.

## 4. What no proof covers

A compiled program can be wrong although every rule is proved. These parts are tested only:

- Clang and LLVM's optimizations, and its register allocator
- the legalizer, which rewrites operations before any rule applies
- calls, returns, stack frames, long jumps, delay slots, and words near the code
- the assembler, the linker and the library functions, such as division or floating point
- the C++ compiler that builds LLVM
- a real processor, which can have errors of its own. No program has run on real hardware.

## 5. Known gaps today

- A rule whose result the compiler puts in the stack pointer can move it to a wrong address for a moment. [An exact check](decisions.md#the-stack-pointer-inside-a-rule) is decided and not built.
- Generated targets still accept rules without a proof, with an option for tests.
- Proofs are not stored yet. Later, each has a hash of what it depends on, and runs again if that changes.
- Random inputs test the prover least where a mistake is most likely: at narrow conditions, and next to undefined results. [Better inputs](decisions.md#random-inputs-for-narrow-conditions) are decided and not built.
- 371 automatically changed rules were still proved. An LLM looked at each one and found it harmless. No person has checked this list.
- The specifications, the prover, the tests and the reviews were mostly written by LLMs, often the same model. The same misunderstanding could be in all of them. Checks against programs by other people count more for this reason.

## What may be said

| Correct | Not correct |
|---|---|
| "Each rule is proved, relative to our ISA specification, our definition of LLVM's operations, and Z3" | "The compiler is verified" |
| "All tests ran without a wrong result" | "The compiler makes no mistakes" |
| "The tests catch N of M deliberate mistakes in the prover" | "The prover is proved correct" |
