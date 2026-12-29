# What a proof depends on

**State:** describes the prover in `crates/prover`. Update this page in the same change as anything it lists.

A rule with a proof is only as correct as what the proof builds on. This page lists all of it: what is claimed, what must be right for the claim to hold, how well each part is checked, and what no proof covers. [The prover](prover.md) explains how a proof works.

## The claim

> For every choice of registers that LLVM can make, all values in them, all memory, and all constants and addresses to which the rule applies: if the behavior of the pattern is defined, the instructions do exactly what the pattern does, and change nothing else that LLVM may rely on. If only the result of the pattern is undefined, they may give any result, but still do nothing else.

This holds **if** everything in the next three sections is right. It is a claim about one rule, never about the whole backend or a compiled program. For a `rewrite` rule, it is about the operations of the replacement instead of instructions, and there are no registers yet.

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
| ARM7TDMI | **No permanent check.** A [trial with QEMU](questions.md#q71-comparing-the-isa-specifications-with-an-independent-source) found no mistake, but did not cover jumps. | Simulator and QEMU, but only the instructions that programs contain |
| Lanai | A second description, written from the manual inside the tests. Both could share a misunderstanding, because no emulator exists. | Simulator only, which uses the same specification |
| Toy ISAs | They are defined by their specification, so it cannot be wrong | Simulator |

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
| Z3 | That "no counterexample exists" is true. Z3 gives no proof that another program checks. |
| Rust's compiler, its libraries and the computer | |

The random tester and the evaluator of `isa-spec` are not on this list. A mistake there can make a correct rule count as wrong, but never makes a rule count as proved.

**How it is checked:** rules that are wrong on purpose, automatically changed rules, and random inputs that must never contradict a proof. A second agent also tried to break it with rules of its own. [How to test](prover.md#how-to-test) has the details, and the parts that random inputs and the solver share.

**What deliberate mistakes in our code show.** [cargo-mutants](decisions.md#deliberate-mistakes-in-our-own-code) changes the prover's code and looks for a test that fails. That measures the tests. It does not prove the prover:

- It tries only small changes to code that exists. It cannot find a case that nobody thought of.
- A mistake that the code and the tests share stays invisible.
- It says nothing about sections 1 and 3.

So even after a run without a missed mistake, the prover is well tested, and not certain to be right.

## 3. What a proof assumes about the compiler

The prover assumes these facts. Generated C++, LLVM or the linker must make them true, and they are only tested:

- A register that never changes, such as RISC-V's `x0`, has the value that the ABI states.
- LLVM gives each operand a register of its class, and different registers where the rule or the ISA asks for it.
- A rule is used only if its pattern matches, its condition holds and its numbers fit. C++ decides this with its own copy of the calculation.
- C++ also uses rules for swapped operands of operations that commute, for swapped and opposite comparisons, and for an address without an offset. A test proves once for all ISAs that these are equal. That C++ uses them correctly is only tested.
- If the ISA needs aligned accesses, the legalizer splits all others before a rule applies.
- The tables in the compiler describe the same rule that was proved, and the assembler writes the instructions that the tables name.
- Whatever LLVM or generated C++ inserts between the instructions of a rule changes nothing that is in use. Proofs of single rules do not show that rules work together. [The prover's page](prover.md#what-the-compiler-relies-on-besides-the-proofs) lists every place that inserts code. Nothing proves that this list is complete.
- Instructions of a rule that pass a value in flags or in a fixed register stay together.
- The instruction in a delay slot of a rule has no effect on the rule. The pass that fills these slots must keep this true.
- Instructions and the labels of branches are at aligned addresses.
- A symbol that does not fit its relocation is an error in the linker.
- A word that the compiler places near the code is in reach, aligned, and holds its value.
- A program never does what LLVM's documentation calls undefined.

**The world of a proof is simple.** It has one processor core, and memory that only the program changes. There are no interrupts, no other threads, no memory protection and no code that changes itself. Time, energy and what an attacker could learn from them play no role.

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
- An automatic change of the hand-written rules gave 371 that were still proved, before the last fixes of the prover. An LLM looked at each one and found it harmless. No person has checked this list.
- The specifications, the prover, the tests and the reviews were mostly written by LLMs, often the same model. The same misunderstanding could be in all of them. Checks against programs by other people count more for this reason.

## What may be said

| Correct | Not correct |
|---|---|
| "Each rule is proved, relative to our ISA specification, our definition of LLVM's operations, and Z3" | "The compiler is verified" |
| "All tests ran without a wrong result" | "The compiler makes no mistakes" |
| "The tests catch N of M deliberate mistakes in the prover" | "The prover is proved correct" |
