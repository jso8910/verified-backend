# Prover

**State: built for single rules, in `crates/prover`.** `vb prove ISA FILE --seconds LIMIT` decides about every rule of a file, and [stores the answers](#stored-proofs). The limit is for the solver and one rule. If [bits](#bits-first-then-whole-numbers) use it up for a `rewrite` or `combine` rule, whole numbers get it again, so such a rule can take twice the limit. It has no default yet.

`vb generate` puts proved [`combine` rules](rules.md#combine-rules) into the compiler too. In a real compilation, it applies one only where the function gets cheaper.

Not built: the [steps for proofs that time out](decisions.md#proof-timeouts-) after whole numbers. Of the [proofs in steps](#helper-facts-of-an-agent) that an agent writes, all kinds are built, but no `then` below a case.

The design is [decided](decisions.md#prover), also in its [details](decisions.md#details-of-proofs).

## What it does

It decides whether a rule may be used. The input is a rule, the ISA specification and the ABI. The answer is a proof, a counterexample, or the reason why there is neither.

For a `select` rule: take any registers that LLVM may choose, any values in them, any memory, and any constants and addresses to which the rule applies. If the pattern has a defined result, then running the instructions

- gives the pattern's value in `$dst`, or stores the same bytes, or branches in exactly the same cases and to the same label,
- changes nothing else, except registers and flags that the generator tells LLVM about,
- reads only memory that the pattern reads, because another address could be invalid or `volatile`, and
- consists of valid instructions, each with operands that fit.

If the instructions are undefined for a state in which the behavior of the pattern is defined, the rule is wrong, also if nothing uses the result ([decision](decisions.md#what-the-manuals-leave-open)).

For a `rewrite` rule: whenever the pattern has a defined result, the replacement has one too, and the values are equal. Whenever the behavior of the pattern is defined, so is that of the replacement. It loads and stores exactly the same bytes. This needs no ISA, except for whether accesses must be aligned.

For a `combine` rule, the claim and its proof are the same as for a `rewrite` with the same text. It says nothing about whether the replacement is better, and it holds for a program only if [the compiler does its part](trust.md#why-proved-rules-also-work-together).

## How it works

Both sides of a rule are expressions of `isa-spec`: the instructions have them in the ISA specification, and the operations in `crates/rules/src/operation.rs`. Z3 decides whether they are equal for all inputs.

| Part | What it does |
|---|---|
| `crates/prover` | Turns a rule into claims, and answers into counterexamples |
| `crates/prover/src/division.rs` | [The fact about division](#the-fact-about-division), and its proof |
| `crates/prover/src/steps.rs` | [Helper facts of an agent](#helper-facts-of-an-agent): their proofs, and what a use of one says |
| `crates/rules/src/steps.rs` | Reads proofs in steps |
| `crates/prover/src/whole.rs` | Asks Z3 the same kind of question [with whole numbers](#whole-numbers) |
| `crates/prover/src/method.rs` | [When it gets bits and when whole numbers](#bits-first-then-whole-numbers), and how long each may take |
| `crates/rules/src/tree.rs` | Says what a pattern or replacement calculates, which memory it accesses, and when it is undefined. The random tester uses it too. |
| `crates/rules/src/registers.rs` | Says which registers LLVM can choose. The random tester does not use it: it follows [`choices.rs`](register-choices.md). |
| `crates/rules/src/stack_pointer.rs` | Says which steps of the stack pointer are [safe](#the-stack-pointer-between-two-instructions). The random tester uses it too. |
| [`model::sequence`](target-model.md#sequences-of-instructions) | Turns instructions into expressions. It shows that they meet their requirements, for example that no division reaches a case that the manual leaves undefined, and never assumes it. |
| [`isa_spec::claim`](https://github.com/jso8910/isa-spec/blob/main/docs/claims.md) | Asks Z3 whether an expression is always true, under assumptions and within a time limit |

### Random inputs come first

`vb prove` first runs a rule on up to 1000 random inputs, and on 1000 more if it has [numbers of its own](rules.md#random-inputs), for at most one second together. It uses the [random tester](rules.md) with a fixed seed, so a rule always gets the same inputs. If they show that the rule is wrong, the answer is that example, and the solver does not run. This finds most mistakes in milliseconds.

Random inputs never make a rule count as proved. In all other cases the solver decides, also if the rule applied to none or [nearly none](rules.md#random-inputs) of the inputs, or the second was over. `vb prove` then prints the reason below the answer, with how many inputs passed and were skipped. It also says if the rule [passed only near its own numbers](rules.md#random-inputs), or if there was no time to finish a test. These are only notices: a proof counts without any random input. If both [contradict each other](#comparing-random-inputs-with-the-solver), the answer is an error that names both sides. If both fail, it has both messages.

On a busy computer, the second can be over before all 1000 inputs. Then the same wrong rule can be "wrong" in one run, and "unknown" in another in which the solver has too little time as well. This can never turn an answer into "proved". In the tests that [compare both](#comparing-random-inputs-with-the-solver), only the number of inputs counts, and not the time.

`decide` in `crates/prover` does this. `prove` is the solver alone.

### What a proof of a `select` rule shows

1. Every requirement of the instructions holds.
2. The result, the store or the branch is that of the pattern.
3. Every register of the ISA keeps its value, except those that the rule may change. The proof goes through all of them, flags included, by their numbers. The PC afterwards is the address of the next instruction, or the label of a branch.
4. Memory at one unknown address, so at every address, holds what the pattern leaves there.
5. The instructions load and store exactly what the pattern does, each access once and with the same size. This is a [known limit](#known-limits).
6. The pattern has a result for some input. Otherwise the rule can never apply.

If an instruction writes a register without an operand for it, and LLVM can have another value there, the rule is unsupported. This is a [known limit](#known-limits) too. It is allowed if that register is the result of the rule. Then LLVM keeps the other results of the instruction out of it. If the rule itself names the register as another result, as in `rd=r5`, the rule is wrong, because the register is written twice.

### The stack pointer between two instructions

An interrupt can come after every instruction, and uses the memory below the stack pointer. So the values between the first and the last one matter too, and no comparison of the state before and after shows them. After each instruction, and after each copy that the compiler inserts before one, two things must hold:

- **The stack pointer is between its first and its last value.** This compares signed distances from the first value, which is exact if the two are less than 2 GB apart.
- **It is aligned to the one number that the ABI has for this.** For ARM, that is stricter than its ABI, which allows 4 bytes inside a function. The check assumes that the first and the last value are aligned.

On an ISA whose calls push the return address, such as Lanai, every function starts and ends with a stack pointer that is the pushed bytes below an aligned address. There, the first and the last value may be like that, too:

- Between two aligned values, every step must be aligned, on all ISAs.
- If one of the two is not aligned, a step may also be the pushed bytes below an aligned address. But no step may go from one such address to another one, as in the [simulator](simulator.md#the-stack-pointer).
- If both are not aligned, the whole distance is wrong, not a step. Some constants do this in every rule that adds a constant to the stack pointer, also in one with a single step. The compiler never asks for such a distance, and the simulator checks that. Here, the prover allows a step from one such address to another.

So a rule with several steps can only pass on Lanai if its condition limits the constant to multiples of 8, because it cannot know which of the two values is aligned. None of the hand-written rules for Lanai moves the stack pointer in several steps.

There are two questions about a rule, and the random tester and the solver answer both:

1. **Is it correct?** A rule that names `sp` as its result must also meet the two points above. Otherwise it is wrong.
2. **May its result `$dst` be in the stack pointer?** If not, the rule stays, but the compiler never puts the result there. The answer is [stored with the proof](#stored-proofs). `vb generate` writes it into the table of rules (`MovesSP`), which `applyRules` checks wherever it chooses a rule for the stack pointer. A rule with a pseudo-instruction also gets it in its register classes. For the others, LLVM could still put a result there when it removes a copy to the stack pointer. It does that only for a value with one definition (`canJoinPhys`), and then the stack pointer changes in one step. A value in between is never joined with the stack pointer this way: `RuleSelector::newRegister` gives it the class `GPR`, which has no stack pointer, so LLVM's coalescer refuses. `selectCopy` limits a value that is copied there to the same class. If the solver has no answer in time, or the prover cannot describe the rule, the compiler never puts the result there. The two are [kept apart](#stored-proofs), also in [a run of the harness](harnesses.md#the-state-of-a-run).

The second question is only asked about rules that write the stack pointer more than once if their result is there. With one write, it never has another value than its first and its last one. `rules::stack_pointer` counts the writes, and has the only definition of the two points. Of the hand-written rules, 13 on ARM and 12 on toymixed must never move the stack pointer. One of the 13, `add_too_high_first`, exists only to test this. A test has the list.

### Which registers a proof is about

Every `select` rule is proved twice:

- **One register for each value.** This is what a pseudo-instruction gets. The registers are unknown numbers of the classes in `registers.rs`, and differ only where `Registers::conditions` says so. Its reasons are `@earlyclobber`, tied operands and, after register allocation, `keepsApart` in `Rules.cpp`.
- **New registers for each instruction.** Without a pseudo-instruction, LLVM can move a value between two instructions, use an equal value that exists already, or put two equal values into one register. So each instruction gets new unknown registers. The compiler puts the right values there, and nothing else is known. An instruction may do something else if two of its operands are the same register, and not just equal. The rule must be correct for that too.
- **An operand that is only read has a register of its own there,** also if the instruction reads the same value twice, as in `ra=$a rb=$a`. LLVM's `MachineCopyPropagation` could replace each operand by itself, and then the two are in two registers. It does so only if a target sets `AllowRegisterRenaming`. Ours do not, and `mc` tests that. The proof does not depend on it: the two can be in one register or in two ([decision](decisions.md#an-instruction-that-reads-the-same-value-twice)). A register that the rule names itself, such as `sp`, stays that one, because the pass replaces only operands with the mark `renamable`. The register allocator can give this mark only to operands that were virtual registers, and generated C++ never sets it.

Both proofs are needed for a rule with a single instruction, too. Only the second one has two registers for one value, or an operand in a fixed register that the instruction overwrites. Only the first one shows that `Registers::conditions` names every pair of registers that must differ, and the generator gives the same pairs to LLVM.

The table of overlaps in `Rules.cpp` has the same pairs. They must include every register whose value from before the rule an instruction still reads, also one that the pattern does not name, such as `sp` in `rd=$a -> $dst rm=sp`. Until 30 December 2026 that one was missing, so a rule could pass both proofs and still be wrong: the first proof had `$dst` in `sp`, the second had two other operands in one register, and neither had both.

**What is in the registers directly before an instruction.** A proof may take two values as equal if both are in the same register then. So it may count only values that the generated code really has there:

| Operand | Without a pseudo-instruction | Inside a pseudo-instruction |
|---|---|---|
| `ra=$a` | `$a` is in the register of this operand | `$a` is in its one register |
| `ra=r5` | `r5` holds the value that the rule means | The same |
| `ra=$a rb=$a` | `$a` is in the register of each operand. These can be one or two | `$a` is in its one register |
| `rd=$a -> $x` | `$a` is in the register of `$x`, because LLVM copies it there before. Where it came from can hold something else already | `$a` is in the register of `$x`, copied directly before if that is another one |
| `rd=$a -> r5` | `$a` is in `r5`, no longer the old value | The same |
| `rd=r5 -> $x` | The old value of `r5` is in the register of `$x`. After the copy, `r5` is free, and another operand can be there | The old value is in the register of `$x`. No other value of the pattern is in `r5`, unless it is equal, because all of them are in their registers when the rule starts |
| None, but the instruction reads `r5` by itself, or may leave it as it is | `r5` holds the value that the rule means | The same |
| None, and the instruction does not read the flag `f` | `f` has a new unknown value, also if an earlier instruction of the rule wrote it | `f` holds what the last instruction wrote there |
| None, but the instruction reads `f`, or may leave it as it is | `f` holds what the last instruction of the rule wrote there. If none did, it has a new unknown value | The same, but if none did, `f` has the unknown value from before the rule |
| None, and only another instruction of the rule reads `r5` | Nothing is known about `r5`. LLVM can move that instruction, or copy its value earlier, and use `r5` for something else | `r5` holds the value that the rule means |

**What the instruction reads comes from the target model** ([`Step::implicit`](rules.md#what-the-tool-works-out-itself)), and LLVM gets the same answer. If the model is wrong about a flag, LLVM can change the flag before an instruction that needs it. So the prover forgets each flag that the instruction does not read according to the model ([decision](decisions.md#what-llvm-asks-about-the-processor)). If the instruction reads it after all, the rule must be right for every value of it.

- The value is new for each instruction. Otherwise two instructions that read the flag would seem to get the same value.
- A later instruction that does read the flag according to the model gets the value of the last write again. So a flag can pass over an instruction that does not read it, and a right model makes no correct rule unprovable.
- Every rule needs both proofs, so this holds for rules that become a pseudo-instruction too. The prover does not ask which ones do, because that answer comes from the same list.
- If a counterexample shows a mistake only because of such a flag, the error says so, and names the instruction and the flag. Then the target model has a mistake.
- This is only about flags. Another register that an instruction reads without an operand for it, such as the return address, is not forgotten. If the model does not say that the instruction reads it, the instruction gets what the last instruction of the rule wrote there, or otherwise the unknown value from before the rule. So the prover does not notice the mistake if the rule is right with exactly this value, for example because an earlier instruction of the rule wrote it.

Two results of one instruction are never in the same register, also if it writes one of them by itself.

`Run::run` in `select.rs` places exactly these. To leave out a value is safe: it only adds cases that a rule must be correct for. To count one too many is not: it hides cases, and wrong rules were proved because of that until 29 December 2026.

A value can be in every register that LLVM allocates, and in the stack pointer, the frame pointer and the return address, because generated C++ applies rules to these.

**An operand of the pattern can also be in a register that never changes,** such as RISC-V's `x0`, if all instructions that use it can name that register ([decision](decisions.md#details-of-proofs)). Its value is then the number of this register. [Register choices](register-choices.md#registers-that-never-change) says how the compiler gets there. A result or an operand that is overwritten is never there. If the counterexample of a wrong rule has an operand in such a register, the prover asks once more without them. If the rule is right then, the error says that it is wrong only because of this register, and names it.

### What a proof assumes

`Question::assume` adds most of them, with the reason beside each. The one about registers that never change and the last one are in `crates/model/src/sequence.rs`. A proof is about one rule alone. [The next section](#what-the-compiler-relies-on-besides-the-proofs) says what must hold when the compiler puts rules together.

| Assumption | Why it holds |
|---|---|
| The rule's condition is true, and its numbers fit the operands | `applies` in `Rules.cpp` uses the rule only then |
| The behavior of the pattern is defined | The program never does what is undefined |
| Registers are in the classes of their operands, and differ as above | LLVM's register allocator |
| An operand is in a register that never changes only if it has the same value | The compiler puts the register there in place of this value |
| A register that never changes, such as RISC-V's `x0`, has the value that the ABI states | The ABI and the ISA specification say so. Each read of it gives this value, before and after the rule. |
| An instruction is at an aligned address | The assembler aligns it. Nothing is known about the distance between two instructions of a rule, because LLVM can insert others. |
| The label of a branch is aligned like an instruction | An instruction follows it, or the end of the function |
| The label of a branch fits its relocation | The linker reports an error otherwise. For the address of a symbol, [this is proved first](#symbols-and-jumps) |
| A word near the code is aligned, in reach, and holds the value | `WordPlacement.cpp` |
| If two values are in one register before an instruction, they are equal | One register holds one value. [The table above](#which-registers-a-proof-is-about) says which values are there. This is used only after all requirements are shown. For LLVM's undefined values, this holds because [selection replaces them by 0](instruction-selection.md#undefined-values). |

Nothing is assumed about the values in registers. Even the alignment of the stack pointer is not used.

### What the compiler relies on besides the proofs

Two rules that are each proved can still give a wrong program together. For example, ARM's `select` rule compares, and then multiplies if the numbers were equal. The compiler may have to copy a register between these two instructions. A copy with `adds` is correct alone, but it destroys the flags of the comparison. So such code [must change nothing that is in use](decisions.md#details-of-proofs).

These facts about LLVM's order of passes matter here:

1. If an instruction of a rule reads a flag or a fixed register that an earlier one wrote, the rule is one pseudo-instruction at first. `Sequence::passes_value` in `crates/rules/src/sequence.rs` is the only place that decides this. A rule can read flags in no other way, because `check.rs` refuses it. So for all other rules, LLVM may put copies, spills and other instructions in between. They change flags at most, and the prover gives [every instruction new registers](#which-registers-a-proof-is-about).
2. Until the pass "Post-RA pseudo instruction expansion", no flag is in use between two instructions. Register allocation and "Prologue/Epilogue Insertion" run before it. The latter checks this in every function, in `processFunctionBeforeFrameFinalized`.
3. After it, flags can be in use between any two instructions, also at the end of a block, because "Branch Probability Basic Block Placement" can split blocks. "Branch relaxation" comes later, then our pass that expands conditional branches, and then the one for delay slots.

Every place where generated C++ inserts code after registers are allocated:

| Place | In the templates | When | What must not change there | What guarantees it |
|---|---|---|---|---|
| Spills and reloads, `P_FRAME_*` | `FrameLowering.cpp: storeRegToStackSlot`, `FrameLowering.cpp: loadRegFromStackSlot` | Before the expansion | Registers in use | The prover refuses a rule that changes a register without an operand for it, if LLVM can have a value there. No flags are in use. The scavenger, or `useOnly`, gives free registers for values in between. |
| Stack addresses, in `eliminateFrameIndex` | `FrameLowering.cpp: eliminateFrameIndex` | Before the expansion | The same | The same |
| Saving a register for LLVM's scavenger, in `eliminateFrameIndex` | `FrameLowering.cpp: accessWithoutRegister` | Before the expansion | The same, and no other register may be needed | `useOnly` gives it no register, so only a rule that needs none is used. If none fits, the compiler reports an error. |
| Moving SP, saving registers and the frame pointer, in the prologue, epilogue and around calls | `FrameLowering.cpp: adjustStack`, `FrameLowering.cpp: accessSlot` | Before the expansion | The same | The same. While SP changes, only free registers are used, because the scavenger's slots are not in place. |
| LLVM's register copies, `copyPhysReg` | `FrameLowering.cpp: copyRegister` | During the expansion, between two of LLVM's instructions, never inside a rule | Registers in use | The prover, as above. Only rules that are no pseudo-instruction are used, because nothing would expand them. |
| Copies inside a rule, in `RuleSelector::insert`, if an instruction changes a register whose old value must stay | `Rules.cpp: insert`, `Rules.cpp: expand` | During the expansion, and when conditional branches expand | Everything besides the result, except before the first instruction, where no flag is in use | Only rules are used whose instructions write nothing but the result. `Rule::Changes` lists the rest. It comes from the writes that the target model derives, not from a list by hand. The generator [refuses](rules.md#what-the-tool-works-out-itself) a rule set without such a copy. |
| Long jumps, in `insertIndirectBranch`, and the two registers that they save and restore | `Branches.cpp: insertIndirectBranch` | After the expansion | Everything in use | Only rules are used that change nothing in use, by LLVM's liveness at the end of the block. If LLVM does not track it, everything counts as in use. Reserved registers always do, and are never borrowed. For LLVM, a flag is never reserved, even if the ABI says so. If no rule is left, the compiler stops with an error. |
| Jumps around words near the code | `WordPlacement.cpp: insertWordsBetween`, `WordPlacement.cpp: addWord`, `WordPlacement.cpp: measure` | After the expansion | Everything | The model takes a jump only if it does nothing but set the PC |
| Branches and jumps to a block | `Branches.cpp: insertBranch` | Before and after the expansion | Everything | LLVM only calls it at the end of a block. A jump is checked like those around words, and a conditional branch is the pseudo-instruction of a rule. |
| Delay slots | `DelaySlotFiller.cpp: fill` | At the end | What the moved instruction and the jump use | The pass compares their registers, flags and memory. A no-operation is only taken if it has no effect. |
| Calls, returns, jumps and no-operations | `AsmPrinter.cpp: emitInstruction` | While printing | Everything but what the instruction says | The model compares the exact effects |

These run before registers are allocated, or insert nothing. The values are then still virtual registers, and LLVM keeps them apart:

| Place | In the templates |
|---|---|
| Arguments, results and calls | `CallLowering.cpp: assignValueToAddress`, `CallLowering.cpp: assignValueToReg`, `CallLowering.cpp: getStackAddress`, `CallLowering.cpp: lowerCall`, `CallLowering.cpp: lowerReturn`, `CallLowering.cpp: saveVariadicRegisters` |
| LLVM's operations, written with others | `LegalizerInfo.cpp: Parts`, `LegalizerInfo.cpp: callCanonicalize`, `LegalizerInfo.cpp: callWithSecondResult`, `LegalizerInfo.cpp: legalizeBitcast`, `LegalizerInfo.cpp: legalizeIntrinsic`, `LegalizerInfo.cpp: legalizeJumpTable`, `LegalizerInfo.cpp: legalizeVAStart`, `LegalizerInfo.cpp: legalizeVariableIndex`, `LegalizerInfo.cpp: lowerSignedHighProduct`, `LegalizerInfo.cpp: separateCast`, `LegalizerInfo.cpp: splitLoad`, `LegalizerInfo.cpp: splitStore`, `LegalizerInfo.cpp: splitVector`, `LegalizerInfo.cpp: writeToStack` |
| The replacement of a `combine` rule: LLVM's operations before the one that it replaces. Any `G_FREEZE` in it is [trusted](trust.md#3-what-a-proof-assumes-about-the-compiler). | `Combines.cpp: applyCombineRule`, `Combines.cpp: build`, `Combines.cpp: calculate`, `Combines.cpp: freeze`, `Combines.cpp: load`, `Combines.cpp: store` |
| Choosing rules | `InstructionSelector.cpp: becomes`, `InstructionSelector.cpp: select`, `InstructionSelector.cpp: selectAccess`, `InstructionSelector.cpp: selectBranch`, `InstructionSelector.cpp: selectCopy`, `Rules.cpp: tryBranch`, `Rules.cpp: write`, `Rules.cpp: writeByBranch`, `TargetLowering.cpp: expandSelect` |
| The return of a function that has [an error](instruction-selection.md#errors), which is never written to a file | `Unsupported.cpp: runOnMachineFunction` |
| Only asking whether a rule fits, or what the best ones cost | `FrameLowering.cpp: mayNeedScavenger`, `FrameLowering.cpp: outerSize`, `StepCosts.cpp: priceNow`, `StepCosts.cpp: update`, `TargetLowering.cpp: shouldLocalize` |
| Only reading an expression, for an error or for [the marks](harnesses.md#where-the-time-goes) | `Combines.cpp: describeExpression`, `Roots.cpp: start` |

Large constants are no place of their own. They are part of a rule, and words near the code are data.

We made these lists by looking at the templates, and by printing LLVM's passes with `-debug-pass=Structure`. A test, `crates/emit/tests/insertions.rs`, searches the templates for the functions that insert, copy or move instructions. It fails if a place is not listed, or if a listed one is gone. It knows these functions by name, so it can miss a new one. It does not check the reasons, and does not look at LLVM's own passes. Look again when LLVM or a template changes.

### Undefined results

[How they spread](decisions.md#prover) is defined in `tree.rs`. If either operand of a division or remainder is undefined, the pattern treats only its result as undefined. This includes `x / 0` when `x` is undefined. The replacement must have defined behavior for every possible value of an undefined operand ([decision](decisions.md#details-of-proofs)). This can refuse a correct rule.

### Values that an instruction leaves unknown

Lanai's `sub.f.eq`, for example, leaves the flags with [values that nobody knows](target-model.md#values-that-an-instruction-leaves-unknown) if its condition is false. The proof is about every such value, so a rule that reads one of these flags afterwards is proved only if it is right for all of them. Bits and whole numbers both see a value without a definition. A counterexample says which value it was, such as `instruction 3 gives sr_z the unknown value 0x1`, and the evaluator gets the same one when it repeats the example.

These are not the values that an agent names with [`unknown`](#unknown-values-and-cases).

### Whether the assumptions are possible

Assumptions that contradict each other would prove everything. So the solver gets two questions about each part of a claim: whether the assumptions imply it, and whether any state makes all of them true. At the end, the prover asks once more for a state, in which the pattern also has a result.

- **The second question is asked only once for each list of assumptions** in one claim, because the answer does not depend on the part (Q495). `PossibleList` in `crates/model/src/sequence.rs` is such a list, together with all definitions that it needs. Another list or another definition needs an answer of its own. Lists with uses, cases or [products](#products) of any value are never remembered. A rule can have hundreds of parts: Lanai's `bitreverse` with 31 instructions has over 400, and got no answer in 60 seconds before this. Now it is proved in 42 seconds (31 December 2026, unoptimized build).
- **If the solver runs out of time at the second question, an example can answer it** (Q414). `crates/model/src/inputs.rs` looks for one: it starts with arbitrary values and changes one input at a time, so that fewer assumptions are false. Then the evaluator calculates the assumptions themselves, and all must be true. The same holds for the last question, where the pattern must have a result too (Q496).
- **The first question always needs the solver.** An example says nothing about it.
- **If no example is found, the answer stays "unknown".** The search ends after 200 changes ([decided](decisions.md#details-of-proofs), Q507), not after some time, so that a rule always gets the same answer. For all rules of `tests/unproved-rules` for ARM7TDMI, Lanai, RV32IM and toyshort, it finds an example, usually in a few milliseconds (31 December 2026).

### Symbols and jumps

- An operand with a symbol gets the bits that the linker writes there. These can be bits that the assembler would refuse in a number. Lanai's `or` with a high half of 0 is an example.
- The program chooses the symbols, so [a rule for the address of a symbol has to work for every 32-bit address](decisions.md#details-of-proofs) (Q420). This also holds for loads and stores whose instruction contains the address, such as Lanai's `LD_SLS` (Q506). Before anything else, the solver shows for each such operand that the linker accepts every address. The only assumption is that the instruction is at an aligned address. Otherwise the rule is wrong, and the answer names the symbol, the instruction and an address that does not fit. Lanai's `SLI` is an example: it only reaches the lowest 2 MB. The label of a branch or a jump only has to fit where the program uses it.
- If several relocations have the same operator, they must all do the same. Otherwise the rule is unsupported.
- A branch must set the PC to the address of the label exactly if the condition is true. The label is aligned like an instruction. A sequence has no requirement that a jump goes to an aligned address, but only a jump to the label can be proved.

### Products

Z3 can take hours to compare two products. Before it gets a claim, `crates/model/src/products.rs` gives each product, quotient and remainder a name, and the same name to those whose operands it can show to be equal. First the claim is asked for *any* values of these names. If that is proved, it holds for the real ones too. Otherwise it is asked again with their real values. Counterexamples always come from the original claim. The parts of a claim often compare the same operands, so an answer about two of them counts for all parts with the same assumptions.

### The fact about division

With names for products, quotients and remainders, the solver no longer knows how they are related. With their real values, it does not find out in time that `a = (a / b) * b + a % b`. So the prover [tells it](decisions.md#a-fact-about-division). `remu` and `rems` of OpenRISC need this: they replace a remainder by a division, a product and a subtraction.

- For each division and remainder in a pattern or replacement, the question gets the fact for exactly its operands and its kind, signed or unsigned. The fact says nothing if the divisor is 0.
- The fact uses the same names as the rest of the claim. So it helps only if the claim divides the same numbers, and multiplies the quotient by the same divisor.
- It is only used while products can have any value. With their real values, it says nothing new.

**A question contains the fact exactly if** the pattern or the replacement of the rule has `divu`, `divs`, `remu` or `rems`, *and* the claim in question contains a product, quotient or remainder, *and* it is asked for any values of these. In such a claim, whether two operands are equal is asked with the names that products got so far. A rule without these four operations gets the same questions as without the fact.

**It is proved for all 32-bit numbers,** by tests that run with `cargo test`, for the same expressions that the prover uses. The formula is only in `division.rs`:

1. **Unsigned,** with [whole numbers](#whole-numbers).
2. **Signed,** with bits, from the unsigned fact. The question contains the definitions of signed division in `isa-spec`, with unknown values for the unsigned quotient and remainder. All that is known about these is the unsigned fact. There is one question for each of the four combinations of signs.

Our code took this long on 29 December 2026, on a computer with other work. The first question of a process takes longer than the next ones:

| Question | First | Later |
|---|---|---|
| Unsigned | 0.14 s | 0.01 s |
| Signed, each of the four cases | 0.01 to 0.07 s | 0.005 s |
| Signed, all four cases in one question | 12 s | 9 to 10 s |

**It makes some answers about wrong rules slower.** Six changed rules with a signed division went from "wrong" to "unknown" when the prover got the fact, with a limit of 5 seconds. Each was asked again three times, with and without the fact. Without it, all are found wrong in 0.3 to 1.2 seconds. With it, that takes 2 to 6.6 seconds, so three of the six are sometimes or always unknown after 5 seconds. With a limit of 60 seconds, all six are found wrong every time. The time goes into the comparisons of operands, which can now contain products, each with a limit of 2 seconds.

### Helper facts of an agent

An agent can prove a rule in [steps](harnesses.md#intermediate-steps). Built are `fact`, `if`, `use`, `with`, [`unknown` and `case`](#unknown-values-and-cases), and [`then`](#steps-in-between). `prover::solve_in_steps` proves a rule with them, and `prover::decide_in_steps` also tries random inputs and asks about the stack pointer. [`submit_rule`](harnesses.md#steps-in-a-submission) takes them, and [stored proofs](#proofs-with-steps) have them.

```
proof remu                       ; (remu $a $b) -> (sub $a (mul (divu $a $b) $b))
  fact division $x $y
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y) (remu $x $y)))
    with whole-numbers
  use division $a $b
```

- **Indentation** says what belongs together. A fact has its `if` and `use` lines first, then one statement, then at most one `with`.
- **A condition or statement** is true if its value is not 0. Every expression has a value: where an operation is undefined, it is the one that the evaluator calculates.
- **A fact names only its variables,** which have 32 bits, and numbers.
- **A use of the rule** can name the operands of the pattern and every value that an instruction writes, such as `$t` and `$dst`. That is the value right after the instruction. Memory and flags are refused.
- **`use divide-unsigned X Y` and `use divide-signed X Y`** give the [built-in fact](#the-fact-about-division) for any 32-bit values, also inside a fact and with an unknown value. They count only for a divisor that is not 0. No fact of an agent can have these names. `rules::steps::BUILT_IN` has the names and texts, and `division.rs` the formula. A test proves that they are the same.

**What is proved.** Each fact is proved by itself, for all values of its variables, in the order of the text. The solver gets its conditions and the facts that it uses, and nothing about the rule. Then the claim is made from the rule alone, as without steps. For each use, the solver also gets "if the conditions hold for these values, the statement holds".

**All facts together have a time limit too** (Q465): three times the limit of one question, by default (`StepSettings::fact_limits`). When it is over, the fact that is being proved has no proof, and the answer names it.

**Why this never proves too much:**

- What a use says is true in every state. So it does not matter what the values are, or whether they mean something. A forgotten condition makes a use useless, and not wrong.
- A fact can only use facts that are proved already. The reader refuses others, and the prover looks only among the proved ones. So there are no circles.
- After a fact without a proof, for example because of the time, nothing is asked about the rule. The answer is "unknown" and names the fact, with an example if the fact is wrong. It is never "wrong", because the rule may be right.
- A counterexample to the rule comes from the claim without the uses.
- True statements do not contradict each other. As for every rule, the prover also asks for an input to which the rule applies and for which its pattern has a result, here without the uses. The evaluator then checks that everything the uses say is true for this input. If not, [the prover has a mistake](#comparing-random-inputs-with-the-solver).
- A fact whose conditions are never all true would prove nothing. If the solver notices, the answer is "unknown" and says so.

**When the solver gets the uses.** First, each question is asked without them. If it is open, it is asked again with the uses, and products can have any value in the assumptions too. Whether two products have equal operands is then asked with these assumptions as well. Only if that fails, the real products count, as without steps. If an assumption contains a product, the uses come first, because comparing the operands takes long then. A question about the requirements of instructions gets only uses about values from before the rule. Whole numbers get the uses as assumptions. They leave out a use with an operation that they do not know, and an open answer names that operation. With fewer assumptions, only less can be proved.

**Two examples** are tests: `remu` without the built-in fact, and the upper half of a product on OpenRISC, which 16 instructions calculate from four products of 16 bits. Both were proved with each of 10 seeds for Z3's random numbers (30 December 2026, on a computer with other work, at most 60 seconds for each part):

| Part | Method | Seconds |
|---|---|---|
| `remu`, fact and rule together | both | 0.04 to 0.09 |
| `mulhu`: `small`, `upper`, `low` | whole numbers, `low` with bits | 0.00 to 0.07 each |
| `mulhu`: `join` | whole numbers | 0.3 to 6.1 |
| `mulhu`: the rule itself | bits | 7.0 to 9.3 |

### Unknown values and cases

These steps only say *how* the solver shows the claim of a rule. The claim itself still comes from the rule alone.

```
proof rems                       ; (rems $a $b) -> (sub $a (mul (divs $a $b) $b))
  fact division $x $y
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y) (remu $x $y)))
    with whole-numbers
  case (and (ges $a 0) (ges $b 0))
    unknown $q (divu $a $b)
    unknown $r (remu $a $b)
    use division $a $b
  case (and (ges $a 0) (lts $b 0))
    unknown $q (divu $a (sub 0 $b))
    unknown $r (remu $a (sub 0 $b))
    use division $a (sub 0 $b)
  case (and (lts $a 0) (ges $b 0))
    unknown $q (divu (sub 0 $a) $b)
    unknown $r (remu (sub 0 $a) $b)
    use division (sub 0 $a) $b
  case else
    unknown $q (divu (sub 0 $a) (sub 0 $b))
    unknown $r (remu (sub 0 $a) (sub 0 $b))
    use division (sub 0 $a) (sub 0 $b)
```

- **`unknown $q EXPRESSION`** gives a value a name. The steps after it can use `$q`. The name must be new.
- **`case CONDITION`** holds where its value is not 0. `case else` comes last and stands for everything that no other case has. There are at least two cases.
- **Steps above the first case** count for every case, and those below a case only for it. Facts are always above.

**What is refused or does not count** ([Q276](harnesses.md#intermediate-steps), 30 December 2026):

- a case inside a case
- a fact, or a step for all cases, below the first `case`
- `unknown` or `case` inside a `fact`
- With an unknown value, the [built-in fact](#the-fact-about-division) is left out.
- A plain number is never replaced by an unknown value.
- If the condition of a case is about the result of an instruction, no case helps to show the requirements of instructions.

**What an unknown value does.** `crates/model/src/unknown.rs` goes through the whole question: the claim, its assumptions, the uses, and every value in them. Each part with 32 bits that has this value gets a new name, about which nothing is known. "Has this value" means that it is written the same, or that the solver shows it under the assumptions of this question. Within an arm of a choice, the condition of the arm counts too. So only the uses say something about the value, and the rule's own assumptions about it.

**Why this never proves too much.** The solver shows the question for every value of the new name, so also for the real one. With that, each replaced part has its old value in every state in which the assumptions are true. So the question says the same there as before.

**What cases do.** First, the solver must show that at least one case holds wherever the assumptions of the claim are true. Only then does it show the claim for each case, with the condition as one more assumption. An impossible case has nothing to show, and is allowed because the others cover everything. If there is a gap, the rule is not proved, even if nobody needs the cases. The answer is "unknown", with an example of what no case has. The same holds if it is not decided in time whether the cases cover everything.

If no condition is about the result of an instruction, the solver shows this without the instructions, so that the cases also count for their requirements. Steps above the cases that name such a result are left out of this question, and count for the rule itself.

**When the solver gets them.** Like the uses: after the question itself has no answer, or before it if an assumption contains a product. For each case, products can have any value first. If that fails, they get their real values, except for the unknown ones. Then whole numbers get the same questions.

- A step about a value that an instruction calculates does not count for the requirements of instructions, because the value means nothing before these hold. If the condition of one case is about such a value, no case counts there.
- **Steps count within the time limit.** Preparing their questions takes most of the time if there are many: each part of the claim is compared with each unknown value. When the time is over, no more parts are compared, so fewer are replaced. That can only lose a proof. The question whether the cases cover everything gets at most half of the limit, so that the solver can still find out that the rule is wrong. What it does not use goes to the rule. No measurement speaks for exactly half ([decided](decisions.md#proof-timeouts-) on 30 December 2026, Q302).
- **The answer is never "wrong" because of such a question.** Its example can be impossible for the real values. A counterexample always comes from the claim without unknown values and cases.
- As for every rule, an input must exist to which the rule applies. This is asked without steps. The evaluator then checks that one of the cases holds for it.

**Four examples** are tests. Each was proved with each of 10 seeds for Z3's random numbers (30 December 2026, on a computer with other work, at most 60 seconds for each part). Bits proved every rule itself.

| Rule | Steps | Seconds, without the facts |
|---|---|---|
| `remu`, from a quotient | the fact about division, two unknown values | 0.02 to 0.06 |
| `rems`, from a signed quotient | the same in the four cases above | 0.32 to 1.11 |
| `remu` with `DIVU`, `MUL` and `SUB` on RISC-V | the same as for `remu` | 0.62 to 1.23 |
| `mulhu` with 16 instructions on OpenRISC | the [four facts](#helper-facts-of-an-agent), five unknown values | 12.4 to 24.1 |

**How well the limit is kept** (30 December 2026, once each, on a computer with other work): 5 rules, up to 200 unknown values and 300 cases, and limits of 0.2, 1 and 5 seconds. No answer came later than 0.52 seconds after the limit of one method. With 5 seconds, all wrong rules were found.

The unknown values make `mulhu` slower than the facts alone. For `remu` on RISC-V, one use of the fact is enough too (0.53 to 0.73 seconds). `rems` needs the unknown values: with the same four uses alone, in cases or not, it was not proved in 20 seconds for each method.

### Steps in between

A rule says that the pattern and what replaces it calculate the same. If that is hard to show at once, an agent can name values in between:

```
proof r                          ; (remu $a $b) -> (sub $a (mul (divu $a $b) $b)), written with xor
  then (sub $a (mul (divu $a $b) $b))
    with whole-numbers
```

The first step goes from the pattern to this value, the second from there to what replaces the pattern. Bits do not find the law about division in the first step, and whole numbers do not know the `xor` in the second. So neither method proves this rule alone.

- **`then EXPRESSION`** stands for what the pattern calculates: its result, the value that it stores, or the condition of its branch. A condition is true if the value is not 0. Several `then` go in this order, from the pattern to what replaces it.
- **It can name** what every other step can, also `$dst` and values between two instructions.
- **`with` below it** is for the step that ends at this value. The last step has no line of its own, and gets [the methods of the rule](#bits-first-then-whole-numbers).
- **Steps count for every case** if there are cases. They stand above the first one.

The designer [decided four points of it](decisions.md#steps-of-a-proof-in-a-submission): the order (Q445), cases (Q446), `with` (Q447), and [the time](#when-a-step-in-between-has-no-proof) (Q448).

**What is refused,** with the line: `then` below a case (not built), `then` in a fact, a rule that stores 8 or 16 bits, and everything that a [use](#helper-facts-of-an-agent) cannot name either. Steps for a rule with another name are refused too.

#### Why the steps prove exactly the claim of the rule

Let X be what the pattern calculates, D the condition under which it has a result, and S(X) the part of the claim about X. For a `rewrite` or `combine` rule, S(X) is "if D, then X is what the replacement calculates". For a `select` rule, it is "if D, then `$dst` or the stored bytes are X afterwards". For a branch, D is always true, and S(X) says that both sides branch under the same condition.

1. With the values B1 to Bn, the solver shows "if D, then X = B1", "if D, then B1 = B2" and so on, and at last S(Bn).
2. Take any state that the claim is about. If D is true there, X and Bn are the same number, so S(Bn) says the same as S(X). If D is false, S(X) is true by itself.
3. So S(X) holds in every state, whatever the values are. The tool writes D, X and S itself, from the rule. The agent only gives the values.

- **Everything else stays whole:** that the replacement has a result and [no undefined behavior](#undefined-results), the requirements of instructions, their accesses, other registers, flags, memory, the stack pointer, the next instruction and valid numbers. No step says anything about them.
- **All steps have the assumptions of the claim, and no more.** In particular, no step is an assumption of another one.
- **Both proofs of a `select` rule** ([one register for each value, and new ones for each instruction](#which-registers-a-proof-is-about)) get the steps, each with its own values. Both must succeed. The question about [the stack pointer](#the-stack-pointer-between-two-instructions) is not about what the pattern calculates, so it gets none.
- **Facts, unknown values and cases** help each step in the same way as the claim, for the same reasons. If the cases have a gap, the steps are not asked.
- **That an input exists** is asked without steps, as for every rule.

#### When a step in between has no proof

- **The answer is "unknown" and names the step,** such as "the step from the pattern to `(mul $a 3)` is wrong, for example for $a = 0x1". This example is about the step. It says nothing about the rule, so it never makes the answer "wrong".
- **Then the tool asks about S(X) itself,** only to find out whether the rule is wrong. An example is replayed on the rule, as always. If there is none, the answer stays "unknown", even if this question has a proof.
- **The steps and the check of the cases get at most half of the time limit,** and come first. The rest is for the other parts, and for S(X) if a step failed. How many right rules need more than half is not measured.
- **The two proofs of a `select` rule share one limit.** The whole time of the first proof, also for its other parts, counts against the half for the steps of the second one. So the steps of the second proof can get much less than half. The answer still says that half of the limit was reached.
- **The requirements of instructions are shown twice,** before the steps and before the other parts.

**For a `select` rule, `with whole-numbers` below `then` does not help.** Whole numbers cannot read registers that LLVM chooses, and the answer says so. A [fact](#helper-facts-of-an-agent) that is proved with whole numbers helps: a test proves `remu` with `DIVU`, `MUL` and `SUB` on RISC-V that way, with a step in between.

### Whole numbers

Z3 sees a product of bits as a huge circuit, but knows the laws of arithmetic for whole numbers, which it calls `Int`. `whole::check` gets the same claims as `isa_spec::claim`, and gives the same answers.

- **It is exact.** A value of 32 bits is a number from 0 to 2^32 - 1. Results wrap around, so a sum becomes `(x + y) mod 2^32`. Nothing assumes that there is no overflow. The same holds for other widths.
- **It knows** `+`, `-`, `*`, unsigned division and remainder, NOT, choices (`Select`), constants, registers, `=`, and signed and unsigned `<`. A division by 0 gives what `isa-spec` says: all ones, and the dividend as the remainder. Signed divisions consist of these operations, so it knows them too.
- **Shifts by a constant** are a product or a quotient with a power of two. If the constant is the width or more, nothing is left except the sign of an arithmetic shift.
- **It can cut out any bits of a value,** and extend a value with zeros or with its sign.
- **AND with a mask of the lowest bits,** such as `0xff`, is the remainder of a division by a power of two. Every other AND is refused, unless the values have one bit.
- **For values of one bit, it knows AND, OR and exclusive or,** because conditions use them.
- **A constant** is every value that Z3 simplifies to a number, so it can be calculated or have a name.
- **It refuses every other operation** and names it, also if the operation does not matter for the claim. Examples are shifts by an unknown number, rotations, `Concat`, `ReadMemory`, and exclusive or with more than one bit.
- The evaluator replays every counterexample.

### Bits first, then whole numbers

The solver gets every question with bits first. If their time is over for a `rewrite` or `combine` rule, it gets the open question [with whole numbers](#whole-numbers), and they have the same time again. So every rule that bits can prove stays proved.

**A `select` rule gets no whole numbers by itself** ([decision](decisions.md#proof-timeouts-)). Whoever calls the prover can still choose them.

- **A proof of a rule has several questions.** Only those that bits left open go to whole numbers. Each method has one limit for all questions of a rule together. If whole numbers get several questions with steps, preparing the next one counts too.
- It is the original claim, without [names for products](#products) and without [the fact about division](#the-fact-about-division).
- If the translation does not know an operation of the claim, the rule stays unknown, and the answer names the operation. An example is the exclusive or of two values.
- **An open claim** has the same meaning in both attempts. It is about the same registers, conditions and undefined values as with bits. A test lets bits run again in place of whole numbers, and gets the same answers. On 30 December 2026, the same was tried once on all 636 hand-written rules, for both questions and with 20 seconds: 656 of 673 answers were the same. The other 17 are multiplications and divisions, which stay unknown without names for products.
- A caller of `solve_with` or `decide` can choose one method, also for a `select` rule. Then only that one is used, for [both questions about a rule](#the-stack-pointer-between-two-instructions). `vb prove` never does this.
- The evaluator replays an example from whole numbers like every other one.
- If it finds nothing wrong for the solver's own example, in the claim or in the rule, that is [a contradiction](#comparing-random-inputs-with-the-solver).

**An agent never sees the method or a time** ([decided](decisions.md#details-of-the-selection-harness)). Only [the log of a run](harnesses.md#the-state-of-a-run) has the method and both times. So `Unknown` has two texts: `reason` for people, with the limit and the operation that whole numbers do not know, and `for_agents`, which only says that the time was not enough or that the solver gave up.

`vb prove` shows which method worked, and how long each took:

```text
add (0.02 s): proved with bits in 0.01 s
quotient_again (2.05 s): proved with whole numbers in 0.03 s, after 2.01 s with bits
```

The second one replaces `(divu $a $b)` by `(divu (sub $a (remu $a $b)) $b)`.

**If somebody chooses whole numbers for a `select` rule, they cannot prove it, only find examples of wrong ones:**

- If LLVM chooses a register, its number is unknown. Whole numbers refuse to read such a register.
- With only fixed registers, they can prove the value of the result. But the claim that the rest of memory stays the same comes after it, and they refuse `ReadMemory`.

**Asked alone, whole numbers prove 20 of the 636 hand-written rules** (30 December 2026, 20 seconds for each). All are `rewrite` rules, and bits prove all of them too, so no rule needs whole numbers so far. Before the translation learned shifts, masks, choices, signs and NOT, there were 3. Times in seconds, once each:

| Rules | Whole numbers | Bits |
|---|---|---|
| `remu`, `gtu` (2 ISAs): proved before too | 0.01 to 0.10 | 0.01 to 0.02 |
| `sext8` and `sext16` (7 ISAs) | 0.02 to 0.18 | 0.01 to 0.09 |
| `gts` (2 ISAs), `ctlznz` | 0.04 to 0.07 | 0.01 to 0.04 |

Whole numbers refuse 615 of the others, and find no mistake. `rems` is not refused, but has no answer in 20 seconds. The most common reasons are a register that LLVM chooses (509), `Xor` with more than one bit (33), `Concat` (32) and `RotateRight` (22).

**An open case:** that the upper half of a 32-bit product follows from four products of 16 bits. As one claim, it takes between 1 second and more than 20, depending on Z3's random numbers. `a_product_in_halves_is_not_solved_yet` in `whole.rs` has it, and only shows that it is never refuted and that a wrong version is.

### What needs care

| Subject | Why |
|---|---|
| Shared registers | `$a`, `$b` and `$dst` may be the same register or not. The rule must hold for [every choice that LLVM can make](#which-registers-a-proof-is-about). |
| Constants | They are unknown in the proof, limited by the rule's condition and by what the operands can hold. One proof then covers all of them. |
| Addresses of symbols | Unknown too. The proof uses the relocation's formula, so it also shows that `%hi` and `%lo` fit together. A value out of range is an error in the linker, not a wrong program. |
| Words near the code | The proof may assume that the word holds the value. `WordPlacement.cpp` is trusted to put it there. |
| Delay slots | The proof is about the instructions of the rule alone, as if a no-operation was in the slot. The pass that fills them is trusted. |
| Fixed facts | Registers such as RISC-V's `x0` have a known value, which the ABI states. |
| Loads into registers that never change | The ISA specifications leave out such a load, but a processor may still make it. Rules with one are [refused](target-model.md#accesses-that-a-specification-leaves-out) ([decision](decisions.md#details-of-proofs)). |
| Undefined results | Division by zero, shifts by 32 or more, and unaligned accesses. A rule may do anything there, but only if the *pattern* is undefined. If only the result of the pattern is undefined, the rule may give any result, but must not do anything else. [How undefined results spread](decisions.md#prover) is defined exactly. |
| Flags that an instruction leaves unknown | The rule must be right for [every value](#values-that-an-instruction-leaves-unknown), and for a new one each time that the instruction runs |

### Answers and records

An attempt has one of four answers, and only the first one lets a rule be used:

- **Proved.**
- **Wrong**, with a counterexample: registers, constants, memory, what each side gave, and whether the rule fails [as separate instructions or as one pseudo-instruction](#which-registers-a-proof-is-about). It comes from random inputs or from the solver. The tool runs one from the solver in the evaluator first. If both sides agree there, the prover itself has a mistake, and that is an error.
- **Unknown**, because of a timeout. For a `rewrite` or `combine` rule, [whole numbers](#bits-first-then-whole-numbers) were tried too. The other [steps for timeouts](decisions.md#proof-timeouts-) are not built.
  Whether a proof ends in time can depend on what else the program does. As soon as the whole process uses 300 MB, Z3 skips a part of its preparation for questions about bits (`MEMLIMIT` in its `qfbv_tactic.cpp`). One rule of a test takes 19 milliseconds alone, and got no answer in 60 seconds beside a thread that held memory. This never makes a wrong rule look proved. [It stays like this for now](decisions.md#proof-timeouts-).
- **Unsupported**, with the reason: the rule uses something that the prover cannot describe.

A rule that can never apply, because its condition is never true or no operand can hold its numbers, would be proved without saying anything. It is refused as an error.

### Known limits

The prover refuses these rules although they can be correct:

- **A proof can depend on what else runs in the same process.** From 300 MB of memory for the whole process, Z3 skips a part of its preparation for bits (`MEMLIMIT` in its `qfbv_tactic.cpp`). One correct rule with two quotients took 19 ms alone, and had no answer after 60 seconds while another thread held more memory in Z3 (30 December 2026). So a question that is hard for bits can be proved in one run and be "unknown" in the next. It never makes a wrong rule count as proved.
- **A rule cannot split a memory access,** or join two. It must make exactly the accesses of its pattern, each once and with the same size. Two loads of a byte instead of one load of 16 bits would be wrong for `volatile`, and a rule cannot tell whether an access is `volatile`. An ISA without an instruction for some size needs the legalizer to split the access before rules apply.
- **An instruction that needs two values in one register is unsupported.** The rule check refuses it first, and [names the way out](rules.md#what-the-tool-works-out-itself). The prover has a check of its own, because it would otherwise take both values as equal.
- **An instruction that also writes a fixed register which LLVM uses for values is unsupported,** unless the rule names that register with `-> register`. An example is `mul` of x86, which always writes the upper half of the product to `edx`. `Rules.cpp` does not check whether such a register is in use. It affects no hand-written rule. When an ISA needs such an instruction, `Rules.cpp` has to learn this check first.

The first and the third are [decided](decisions.md#details-of-proofs), and the second [on its own](decisions.md#an-instruction-that-overwrites-a-fixed-register-and-reads-it).

Some correct rules stay unknown without [steps of an agent](#helper-facts-of-an-agent), because the first question, in which [products](#products) can have any value, is not asked if an assumption contains one. The fact about division does not help them, and neither do whole numbers:

- a `select` rule in which one instruction passes a quotient or product to the next, such as `DIVU`, `MUL` and `SUB` for `remu`. The proof with [new registers for each instruction](#which-registers-a-proof-is-about) then assumes something about the register with the quotient. No hand-written rule does this: they rewrite the operation first. With the fact about division as a helper fact, and one use of it, this example is proved on RISC-V.
- a signed division of a signed quotient, as in `(rems (divs $a $b) $c)`. That the program never does what is undefined is then an assumption about the first quotient.

### Stored proofs

**Built in `crates/proofs`.** The files of the hand-written rules are beside their rule files. [Decided](decisions.md#stored-proofs): a text file beside the rules, such as `or1k.proofs` beside `or1k.rules`, with hashes of [everything that a proof depends on](#what-an-answer-depends-on). Only the tool writes it. [The decision](decisions.md#stored-proofs) has an example. A line has the name of the rule, its hash, the answer, for a proof whether bits, whole numbers or [steps](#proofs-with-steps) worked and the answer about the stack pointer if somebody has to ask, and where the rule comes from.

- **`vb prove` writes it.** A rule is proved again only if it, or something in the first line, has changed, or if it had no complete answer. `--again` repeats all proofs.
- **If two answers contradict each other,** the prover has a mistake, or somebody has changed the file by hand. Then [`wrong` wins over `proved`](decisions.md#stored-proofs), whichever is newer, and `vb generate` refuses the rule. `not-sp` wins over `sp` in the same way. But then the rule is still proved, so `vb generate` accepts it, and the compiler never puts its result in the stack pointer. `unknown`, `unsupported` and any other `error` are only missing answers, and a later proof replaces them.
  - **The line gets the word `contradicted`** before the origin, as in `proved bits not-sp contradicted hand-written`. It stays until the rule or something in the first line changes. **For a rule of a run, it stays until the rule changes,** and so does the answer beside it ([decided](decisions.md#stored-proofs), Q356). The origin in the line shows that the rule is from a run. As long as the word is there, every `vb prove` fails and names the rule, also if it asks nothing again.
  - **One run can [contradict itself](#comparing-random-inputs-with-the-solver),** which `prover::is_contradiction` recognizes. That is stored in the same way, as `wrong`. If only the question about the stack pointer has it, `not-sp` is stored, and the proof stays.
  - **It is stored at once,** before `vb prove` prints it and goes on. All other lines stay as they were until the end. So it is still there if the run is killed, or stops because of another rule. If the first line is out of date, or there is no file, everything is stored at the end: no old answer counts then, and the next run asks about every rule again.
  - **`not-sp` stays without a proof:** if a repetition has no answer, the line says `unknown not-sp`, `unsupported not-sp` or `error not-sp`, and the rule is refused. If it is proved again, it is `not-sp`, never `sp`.
  - **A run of an LLM harness** can find a contradiction about a rule that it has written already. `store_contradictions` then changes only the line of this rule, whatever its name and the names of its values are there, [at once and in the same way](harnesses.md#the-state-of-a-run).
  - **`vb prove` itself still counts names.** If the name of a rule or of one of its values has changed since the file was written, it is a new rule for `vb prove`, and the old answer does not count, also if it was `wrong`. The reason is that a line has only the name of the rule and a hash of its text, with all names. The old text is not stored, so nobody can see that only names differ. In the logs of runs, [these names do not count](harnesses.md#starting-an-optimization) (Q606).
  - **A rule that is taken out and comes back** is a new one: a `vb prove` in between drops its line, and the contradiction with it. The same holds for a first line that changes and changes back, for example with a debug build after a release build.
  - `vb prove` prints the new answer, with its example if it is wrong, and the word that was stored. The file has no examples. `scripts/prove-all.sh` keeps the output of all its runs in `target/prove`, so both answers are there.
- **Everything is written at once,** into a new file that then replaces the old one. If the program is killed, the whole old file or the whole new one is there. Only one `vb prove` can work on a rule file at a time, and a second one stops with an error.
- **`vb prove` never saves over a file that somebody replaced** ([decided](decisions.md#stored-proofs), Q382). A run replaces its whole folder, and its new files can have a contradiction that the old ones did not have. So before each save, also of a contradiction, `Saver::save` checks that the rule file is still the one that is locked: the same file on the disk, and not only the same text. It also checks that the file with the proofs still has the text that `vb prove` read or saved last (Q482), because Git and rsync replace only files that differ. Otherwise it saves nothing, and `vb prove` ends with an error that says to call it again. An editor that saves a rule file as a new one has the same effect. A change inside of the same file has not, because each proof has the hash of its rule. **A gap stays open:** files that are replaced in the very short time between this check and the end of the save still lose their proofs.
- **The times are only printed,** with the method that worked, the median, the slowest ten and the total of all rules that ran.
- **`vb generate` compares the hashes,** and never asks the prover. It refuses a file that is not exactly as the tool writes it, and every rule without a valid proof or [not from a run](decisions.md#a-run-uses-only-its-own-rules). The error names the rules and the reason. `--allow-unproved` and `--allow-hand-written` are for tests, and the generated code then names these rules. Each allows one thing, so a hand-written rule without a proof needs both.
- **`bits` or `whole-numbers` comes from the prover.** It is `whole-numbers` if they answered at least one question about the rule. The line has one word for this. If the rule was proved in one way and "may be in the stack pointer" in the other, [`vb prove` stops with an error that names the rule, and stores nothing](decisions.md#stored-proofs) but contradictions and forgotten proofs: if a rule was asked again before, and there was no proof this time, its old proof does not stay (Q474). If there was one, but the question about the stack pointer had no answer in time, `sp` becomes `sp-unknown` there, and the rest of the line stays (Q498). This only covers a run that stops by itself: if `vb prove` is killed, or cannot save, an old proof of a rule that was asked again can stay. This has never happened: only `select` rules get the second question, and [whole numbers cannot prove those yet](#bits-first-then-whole-numbers).
- **A file has rules of [one run at most](decisions.md#a-run-uses-only-its-own-rules).** Otherwise `vb prove`, `vb generate` and `ProofFile::save` refuse it with every option, and name the runs. Rules that the search and an LLM of the same run found may be together. So may rules of several [optimizations](harnesses.md#the-final-rules-of-an-optimization) of this run, whose origins are `llm:RUN/NAME` or `search:RUN/NAME`.
- **"No" and "no answer" about the stack pointer are different.** `not-sp` is proved. `sp-unknown` means that the time ran out. The compiler puts the result there in neither case, but only the second one can change with more time or an easier proof. `rules::stack_pointer::StackPointer` has both, and [the work list](work-list.md) says at an open entry if a rule matches that only lacks this answer.
- **`scripts/prove-all.sh` makes the files of all hand-written rules,** and then runs the test that compares them. It proves only what has no valid proof, or everything with `--again`. If a `vb prove` stops before it has stored all answers, the script fails, because the old file would still pass the test.
- **A rule without a proof fails the test,** except those in the list `NOT_PROVED` of `crates/cli/tests/proofs.rs`, which is [`clmul` of OpenRISC](#results) alone. The test also fails if a rule of this list gets proved, or has another answer than `unknown`.
- **`cargo test` compares the hashes of all rules,** and repeats four proofs of each ISA. If only the first line of a file is out of date, it says so and passes. `cargo test -p cli --test proofs -- --ignored` then fails. It is for the check before a merge.
- **The tests of generated compilers ask the prover for what the file does not have.** During development, the files are usually out of date, and the compiler would then put fewer results in the stack pointer. So `scripts/e2e.sh ISA mc` writes its targets with `cargo run -p cli --example test-targets`, which asks for each missing answer about the stack pointer, and fails without one. The tests read the rules in the same way: `RuleSource::for_tests`. Without any proofs, this takes 14 seconds for all eight ISAs together, nearly all of it for ten comparisons of ARM.
- **`vb prove` stores nothing for an ISA that is [kept back](decisions.md#the-isa-that-nobody-used).** It only prints its answers. Where such a file may be, and how it gets the warning, is not decided.
- **A run writes the same file** beside its rules, [with the answers that let them in](harnesses.md#the-file-with-the-proofs) and without asking again.
- **Proved rules of a run** go in `rules/`, apart from [the hand-written ones](decisions.md#stand-in-rules-).

#### Proofs with steps

A rule that was proved with [the steps of an agent](harnesses.md#intermediate-steps) has the word `steps` instead of `bits` or `whole-numbers`. Its steps are in the lines below. The hash is shortened here:

```text
remu 9e44… proved steps llm:2026-12-30-1
  fact division $x $y
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y) (remu $x $y)))
    with whole-numbers
  use division $a $b
```

- **Always one notation,** which `Proof::text` in `crates/rules/src/text.rs` writes: no comments, plain numbers, and the names of registers from the machine, such as `r1` instead of `sp`.
- **Every fact says how it is proved.** If the agent chose nothing, that is the method that worked, and a repetition uses only this one. `steps` also stands for the answer about the stack pointer, which gets the same steps.
- **The hash of the line covers the rule and all of its steps.** Each rule has all facts that it uses, so it can be repeated alone.
- **`vb generate` also reads the steps.** It refuses them if they are not for this rule, have an unknown word or another notation, or if a fact does not say how it is proved. It does not prove them. If somebody writes a wrong fact and its hash by hand, only a repetition finds it.
- **`vb prove` repeats the proof with the same steps.** If there is no proof this time, the line says so, as for every rule, and `vb generate` refuses the rule. The steps stay below the line, and the next `vb prove` tries them again (Q444).
- **If the rule has changed, `vb prove` tries its old steps on it** (Q443). The old answer never counts. The claim comes from the new rule alone, so old steps can help and never prove too much. If they do not fit any more, the answer is `error` with the reason, and they stay in the file.
- **If the rule file has no rule with the old name any more,** `vb prove` prints the steps, and the new file does not have them. They do not go to a rule with another name.
- **A person cannot give steps to `vb prove`** (Q442).
- **Only the selection harness writes such proofs,** with `proofs::Steps::new`, for the rules that `submit_rule` proved with steps.
- **`then` without `with` stays without it,** because the prover does not say which method worked. A repetition tries the same ones in the same order (Q466).
- **An older version of the tool refuses the file,** because it does not know the word `steps`.

#### What an answer depends on

If something is missing in this list, an old proof would count for a new question. So it comes from reading the code, starting at `prover::decide`. "First line" means the first line of the file, whose hashes all rules share.

| What | Where it is in the code | Covered by |
|---|---|---|
| The rule: kind, name, pattern, fixed result, condition, instructions or replacement | `rules::Rule`, as it was read | The hash of the rule. It is made from the rule in memory that was proved, written as text again, so comments and spaces do not count. The text begins with the kind, so the proof of a `rewrite` never counts for a `combine` with the same operations, or the other way round. |
| Its [steps](#proofs-with-steps) and facts, with the method of each fact | `proofs::Steps` | The hash of the rule, as a second part. Without steps, there is none, and the hash is that of the rule alone. |
| `Rule::moves_sp`, which changes the registers that a result can have | `Registers::new` | Always `None` before a proof. Nothing is stored for a rule in which it is set. |
| The instructions: encodings, effects, undefined cases, syntax, byte order, alignment, delay slots | `Machine`, from the crate of the ISA | `isa`, twice: the source code of the crate, and the `Machine` that the proof used |
| Registers, constants such as `x0`, stack alignment, relocations | `Abi`, from the crate of the ISA | `abi`: the `Abi` that the proof used. Its source code is in `isa`. |
| Which ABI belongs to an ISA | `targets` in `crates/cli/src/lib.rs`, in no crate of an ISA | `abi`, because it is made from the value and not from the source code |
| What the tool derives from both, such as implicit writes | `crates/model` | `prover` |
| What operations mean, which registers LLVM can choose, also for a value that an instruction changes, conditions, the steps of the stack pointer, the check of rules, random inputs with their seed and number | `crates/rules` | `prover` |
| The claims, and how an answer is made: [with bits, then with whole numbers](#bits-first-then-whole-numbers), and [the fact about division](#the-fact-about-division) | `crates/prover` | `prover` |
| Whether bits, whole numbers or steps proved the rule | `Times::method`, `proofs::Way` | Its line. `vb prove` chooses no method. |
| [Whether the result may be in the stack pointer](#the-stack-pointer-between-two-instructions) | `prover::stack_pointer` | Its line. The question is about the same rule, so the same hashes cover it. |
| How an answer becomes a line of the file | `crates/proofs` | `prover` |
| What expressions mean, their translation for Z3, the evaluator, the options of Z3 | `isa-spec`, which all ISAs share | `prover` |
| The form of an ABI | `isa-abi`, which all ISAs share | `prover` |
| Libraries of these crates, such as `z3`, `rand` and `rhai` | `Cargo.lock` | `prover`: name, version, source and features of each. If a folder replaces one, its content. |
| Whether the tool checks for overflow while it calculates | The profile of Cargo | `prover`: whether debug assertions are on |
| Z3 | The library of the system, chosen when the tool starts, and not in `Cargo.lock` | `z3`: the version that this library reports |

These can change without making a proof invalid, for these reasons:

| What | Why |
|---|---|
| `--seconds`, `--question-seconds`, the second for random inputs, and the speed of the computer | They only decide whether there is an answer. More time never turns "proved" into something else. If a question about the target has no answer, the tool stops with an error, and never continues with less knowledge. |
| Other rules, and their order | A proof is about one rule alone |
| Another ISA | It has a crate of its own. All toy ISAs share one, so a change of one of them counts for all. |
| Tests of the crates above in `tests/` | No proof runs them |
| Which rules become pseudo-instructions, and which registers are marked as dead | No proof asks. The generator uses both. The code is in `crates/rules`, so a change of it makes proofs invalid anyway. |
| `crates/emit` and the C++ templates | They are the reason why the [assumptions](#what-a-proof-assumes) hold, and are [trusted](trust.md). A change there needs a look at the assumptions, not a new proof. |

These are covered by no hash, and trusted:

- **The Rust compiler, its standard library and the C++ library of the system.**
- **Two different builds of Z3 with the same version number,** and the header `z3.h` that `z3-sys` was built with, if it is not from the library that the tool loads.
- **The edition in `Cargo.toml`** at the top of both repositories, and `overflow-checks`, if a profile there, a configuration file, `RUSTFLAGS` or `CARGO_PROFILE_DEV_OVERFLOW_CHECKS` sets it.
- **Some ways to replace a crate through Cargo's configuration.** With `paths`, a folder replaces a crate, and `Cargo.lock` stays the same. The hash covers the folder, but the build script of `crates/proofs` must notice the change. It watches each configuration file that exists when it runs, so `.cargo/config.toml` is in the repository for this reason alone. Until something else makes it run, it does not notice a new configuration file in another folder, another `CARGO_HOME`, `cargo --config`, a file that a configuration file names with `include`, or a configuration file that is replaced by one with an older time.
- **Source files with an older time.** Cargo compares only times. If somebody replaces a source file of the prover by an older one, for example with `mv` or `cp -p`, the hash can be that of the new text while the old program still runs. `git checkout` sets new times. Nobody notices a changed file in `~/.cargo/registry/src` either.
- **The words in the file.** If somebody writes "proved" beside the right hash, [only a repetition of the proofs finds it](decisions.md#stored-proofs).

## What is trusted

A proof is about one rule, not about the backend. [What a proof depends on](trust.md) lists everything that must be right for it to hold, how well each part is checked, and what no proof covers.

## How to test

A prover that accepts a wrong rule is worse than none, so most tests use wrong rules.

Whoever reviews the prover looks at conditions and undefined results first ([decision](decisions.md#random-inputs-for-narrow-conditions)). A mistake is most likely there.

| Test | What it checks |
|---|---|
| `cargo test -p rules --test proofs` | At least one wrong rule for each row of [the table above](#what-needs-care), for each way in which an undefined result spreads, and for each kind of thing that a rule may not change. The random tester and the prover must agree about each. Also the facts that `Rules.cpp` uses and no rule mentions. |
| `cargo test -p rules --test unknown_flags` | For each of Lanai's nine forms that can leave flags [unknown](#values-that-an-instruction-leaves-unknown): a rule that reads such a flag is wrong for the tester and for the prover, whichever value it expects, and both examples show the value. Two executions give two values. Rules that do not read them are proved, and so are those that read the carry flag that `and`, `or` and `xor` keep. |
| `cargo test -p rules --test choices` | [Every choice of registers](register-choices.md#every-choice-of-registers) for short rules of a tiny ISA. What the prover calls proved must be right for all of them. |
| `cargo test -p prover` | [The fact about division](#the-fact-about-division) is proved, and the same proofs find an example for each of nine wrong ones. [Whole numbers](#whole-numbers) give the value of the evaluator for every operation: all pairs of values up to 6 bits, and random and extreme ones with 32, 64, 127 and 128. This includes every shift distance, every range of bits, and every mask up to 6 bits, of which exactly those of the lowest bits are known. AND, OR and exclusive or get all values of one bit. 4000 random expressions with operations inside others and up to 128 bits have the value of the evaluator. 1000 random claims with up to 4 bits get the answer that trying all states gives. Claims that are only true without wrapping around, such as `a < a + 1`, have an example. For each operation, a claim is proved exactly up to the last number for which it holds, for example `a < a + 2^31` for every `a` below 2^31, and `a / b <= a` for every `b` but 0. With one number more, there is an example. Every other operation is refused, also inside a known one. Whole numbers never prove which [value](#values-that-an-instruction-leaves-unknown) Lanai leaves in a flag. If a claim is too hard for both, bits and whole numbers each get their own limit. Facts that fit their own limits have no proof when the time for all facts is over. |
| `cargo test -p rules --test proofs remainders` | Rules like `remu` and `rems` are proved, and 46 wrong ones are not: another operand, another division, the other sign, a remainder with the sign of the divisor, a sum instead of a difference, and a divisor that can be 0. 8 of them are wrong for a single number, and there "unknown" is right too. |
| `cargo test -p rules --test proofs whole_numbers` | A rule that bits cannot prove in time is proved with whole numbers. A chosen method is the only one. Whole numbers find an example for each of three wrong rules, two of which are only wrong if a product wraps around. Four rules, with numbers and with the result of a comparison, are proved, and a wrong version of each is not. |
| `cargo test -p rules --test steps` | [Helper facts](#helper-facts-of-an-agent): the two examples. A wrong version of the second is found wrong with the same steps, and without one of its uses it is not proved. A use without one of its conditions, a fact that uses itself or a later one, and a fact that is wrong, out of time or never applies prove nothing. Neither does a rule with steps for which no input is found. A use about values of instructions hides no wrong, missing or extra write and no undefined result. For the rules of this test, which bits alone prove, uses that say nothing about them change no answer. If whole numbers do not know an operation of a use, they leave it out and still prove the rule. [Unknown values and cases](#unknown-values-and-cases): the four examples, and wrong versions of them. A value is replaced only where it is equal, also in arms and cases. Cases with a gap, or that are all impossible, prove nothing. A name counts only below its line and in its case. Without a use, the answer is "unknown" and not "wrong". 100 unknown values with 100 cases keep the time limit, and a wrong rule is still found wrong, also if nobody knows in time whether the cases cover everything. [Steps in between](#steps-in-between): a rule that needs one, for `rewrite` and `select`. Nothing is proved if any step is wrong, or true only where the result is undefined. A wrong rule stays wrong with right, wrong and slow steps, also if only another part of it is wrong. `decide_in_steps` asks the solver both questions about a rule, with the steps. |
| `cargo test -p prover steps` | What a use says is true for all pairs of 8 extreme values. A value with another width is refused, also in between. If a wrong fact counted as proved, the evaluator would notice. |
| `cargo test -p rules --lib steps` | The reader names the line of each mistake, and refuses circles, other words, memory and numbers with more than 32 bits |
| `cargo test -p rules --test reviewed` | About 180 rules from a review, most of them wrong for few inputs, each with the right answer. The review was done by another agent (Claude), which also compared 50,997 random rules with a runner of its own. For the `select` rules whose result has the name `$dst`, `then $dst` changes no answer, for both questions. |
| `cargo test -p rules --test narrow` | Rules that are wrong only for a narrow condition, or only next to something undefined: one number too many in a condition, a shift by 32, a field that ends at bit 33, the smallest negative number, a division by 0 or one that overflows, and the value of a `select` that is not chosen. One has a condition that is 2, and not 1. Each is listed with the right answer, and with whether random inputs find the mistake. Also the search for [inputs from the solver](#comparing-random-inputs-with-the-solver). |
| `cargo test -p rules --test hand_written` | Compares the random tester with the solver for the hand-written rules of three toy ISAs, and prints how many inputs each rule skipped. With `-- --ignored`, those of the other five. |
| `cargo test -p rules --test rules` | The random tester's own tests. The prover gets the same rules, and must agree. |
| `cargo test -p rules --test changes` | Changes the hand-written rules automatically, in one place each: an instruction left out or replaced, another register, a number off by one, no condition, another operation, swapped operands. [Both the random tester and the solver](#comparing-random-inputs-with-the-solver) decide about each. For three toy ISAs, the test lists all changes that are still proved. For the others, it takes every 50th change, and all of them with `-- --ignored`. |
| `cargo test -p cli --test generate` | A rule set in which every copy changes flags is refused if a rule needs a copy between its instructions |
| `scripts/e2e.sh ISA mc`, tests `selection` and `stack_frames` | The compiler prefers a rule that changes flags, `copy_with_flags` and `carry_copy_with_flags` on ARM or `symbol_with_flags` on toyshort. The first two must not break a program, and the last must appear in a long jump only while no flag is in use. For each of these rules, a small function shows that the compiler really uses it. For `carry_copy_with_flags` this is the only one: the random functions never use it, because it is a pseudo-instruction and only allowed before the expansion. For copies after that, the tests show that it is refused. Long jumps also keep the frame pointer. Only on OpenRISC could one borrow it, because there it is the first register that LLVM allocates. A jump borrows the first two, and on the other ISAs with long jumps these are never reserved. An instruction that reads flags too early is an error. |
| `cargo test -p model --test claims` | [The code for sequences](target-model.md#how-to-test) |
| `cargo test -p source-hash`, `cargo test -p proofs` | [Stored proofs](#stored-proofs): each part of a hash changes one at a time. A file is cut off after every character, and each character is replaced. A program is killed again and again while it writes. No other answer than a proof is stored as one. A proof with steps is saved, read and repeated, and does not count if its steps are changed, incomplete or for another rule. If a repetition has no answer, no old proof stays, and all steps do. A changed rule tries its old steps. A run ends if it cannot save a contradiction. One that a run finds gives the same line as `vb prove`. Cargo watches every crate that a hash covers. |
| `cargo test -p rules --test combine` | [`combine` rules](rules.md#how-to-test): right and wrong ones, and the same answers as for a `rewrite`. Whole numbers prove one that bits leave open. |
| `cargo test -p cli --test combine` | A stored proof counts only for its kind of rule |
| `cargo test -p cli --test proofs` | The stored proofs of the hand-written rules, as above |
| `cargo test -p cli --test generate` | The way from `vb prove` to the generated code, also with a proof that somebody wrote by hand. `vb prove` fails without its summary if it cannot save, and replaces no file that it cannot read, or that somebody has replaced since it began |
| `vb prove ISA FILE --seconds 60` | The hand-written rules |

### Comparing random inputs with the solver

In these tests, the random tester and the solver always both run, and `both` in `crates/rules/tests/common` compares them. The most important one is `changes`: it gets the hand-written rules with one small change each, most of them wrong. A test fails if

- random inputs show that a rule is wrong, and the solver calls it proved,
- a rule applied to some random input, and the solver says that it can never apply, or
- the tester cannot run a rule that the solver calls proved.

If a rule applied to none or nearly none of the inputs, that is an answer of its own, and agrees with everything else that the solver says.

**Every proved rule is listed with how many random inputs counted.** An input [counts](rules.md#random-inputs) if the rule applied and the result was defined. The list says how often each of the two was missing. Fewer than 100 say next to nothing about the prover. The same is true if the rule passed only [near its own numbers](rules.md#random-inputs), however many inputs counted there. So for such a rule:

1. The solver finds up to 10 inputs to which the rule applies and for which the result is defined. Each has another operand than all before.
2. It finds up to 10 more at each edge of what the rule applies to: the rule applies to a constant `c`, but not to `c + 1`, or not to `c - 1`. Both the condition and what the operands can hold count.
3. The evaluator runs each input. If it says that the rule does not apply, that the result is not defined, or that the rule is wrong, then that is a contradiction too.

For a rule with instructions, it does this for both ways in which [LLVM chooses registers](#which-registers-a-proof-is-about), and for both questions if the result may be in the stack pointer. If the solver shows that there are no more inputs, or gives no answer in time, the list says so. This is only for tests: `vb prove` never does it. `find_inputs` in `crates/prover` asks the solver.

The same holds outside of these tests if the solver calls a rule wrong and the evaluator finds nothing wrong for the solver's own example. The answer is then an error with the example, which `is_contradiction` recognizes, and [a run stops](harnesses.md#the-state-of-a-run).

**Then stop all other work and tell the designer.** Either the prover or the tester has a mistake. Find out which one, but [change neither before the designer answers](decisions.md#random-inputs-and-the-prover).

`changes` prints how often each pair of answers came, also "never applied" and "nearly all skipped". If the solver was too slow, its answer is "unknown", which never counts as agreement and has a line of its own.

A fixed selection runs with the normal tests. Four rules of `tests/unproved-rules` are left out: they are odd on purpose to test the compiler, and many of their changes are right too. Run all changes whenever the prover, the solver or the model of the instructions changes, one ISA at a time:

`VB_BACKGROUND=1 scripts/heavy.sh cargo test -p rules --test changes ISA::all_changed_rules -- --ignored --nocapture`

This run writes a line with both answers for each changed rule, and with the inputs that counted if they were few, to `target/changed-rules/ISA.txt`, as soon as it has them. If it was stopped, the same command continues there. The file belongs to one commit, one seed and the same limits, and is refused for any other. So everything must be committed first. After a contradiction, no new rule starts, and the run also does not continue later. Nothing new starts after a crash of the test either, but then it can continue. While a run has the file open, no second one can start.

**This cannot find mistakes in what both sides share.** Both would be wrong in the same way:

| Shared part | Where |
|---|---|
| What each instruction does, and when it is undefined | The ISA specifications in `isa-spec` |
| Registers, relocations and conventions of the ABI | `isa-abi`, and the ABI in each ISA specification |
| Which registers an instruction names and writes, its size, delay slots and operands | The [target model](target-model.md) |
| How a rule file is read, and which rules are refused | `parse.rs`, `check.rs` |
| What operations mean | `operation.rs` |
| When a pattern or replacement is undefined, and what it accesses | `tree.rs` |
| Where a word near the code can be | `pool_address` in `check.rs` |
| What a rule may change besides its result | The implicit writes in the target model |

These parts exist twice, so the comparison tests them:

| Part | Random tester | Solver |
|---|---|---|
| Calculating an expression | The evaluator of `isa-spec` | The translation to Z3, and Z3 |
| Conditions and numbers in a rule | `Number::evaluate` | `Unknowns` in `number.rs` |
| Which numbers an operand can hold | `select.rs` | `fits.rs` |
| Bits of an instruction and its operands | Encodes and decodes it | `crates/model/src/form.rs` |
| What the linker writes | `Relocation::apply` in `isa-abi` | `crates/model/src/relocation.rs` |
| Several instructions after each other | Runs them | `crates/model/src/sequence.rs` |
| Which registers LLVM can choose | [`choices.rs`](register-choices.md) | `registers.rs` |

Some mistakes only the solver can see. The tester's stack pointer is always aligned. It also rarely finds a mistake for a few inputs among billions, unless they are next to a number of the rule. The rules marked `(only the solver)` in `crates/rules/tests/narrow` are examples.

**What is in the registers before an instruction** is in both, too. The random tester also runs the counterexamples of the solver, so `execute` in `test.rs` has the same [table](#which-registers-a-proof-is-about) as `Run::run` in `select.rs`. For its own inputs, it [chooses the registers by itself](register-choices.md#the-random-tester). So it can notice if the prover assumes too much there. It tries only some choices. [Another test](register-choices.md#every-choice-of-registers) tries all of them, for short rules of a tiny ISA.

The evaluator also confirms each counterexample of the solver. So if the evaluator is wrong, a wrong counterexample can look right. This never makes a rule count as proved.

### Results

On 30 December 2026, 638 of the 639 hand-written rules were proved, none was wrong or unsupported, and one stayed unknown after 60 seconds: `clmul` on OpenRISC, which is long. Without [the fact about division](#the-fact-about-division), `remu` and `rems` of OpenRISC stay unknown too. The median time of a proof was 0.6 seconds, and the slowest took 12, on a computer with much other work. That every rule is proved twice, and each operand has a register of its own, costs about 10% more processor time than before for the rules that are proved. In an earlier version with 581 rules and a limit of 5 seconds, two more stayed unknown, both on ARM. Which ones depends on how busy the computer is: `add_inverted` and `branch_ne_constant` in one run, and `add_inverted` and `branch_les_constant` in another.

| ISA | Proved | Unknown |
|---|---|---|
| ARM7TDMI | 98 | 0 |
| Lanai | 94 | 0 |
| OpenRISC | 117 | 1 |
| RV32IM | 74 | 0 |
| toyflags | 55 | 0 |
| toymin | 51 | 0 |
| toymixed | 76 | 0 |
| toyshort | 70 | 0 |

On 29 December 2026, 14402 changed rules of the eight ISAs were tried, with 5 seconds for the solver and each rule. This was before each operand got a register of its own. The results for toyflags, toymin and toyshort are also from before the prover had [the fact about division](#the-fact-about-division). The random inputs and the solver never disagreed:

| Answer | Changed rules |
|---|---|
| Refused before the proof | 1826 |
| Wrong, and confirmed by the evaluator | 11878 |
| Can never apply | 4 |
| Unsupported | 32 |
| Unknown | 179 |
| Still proved | 483 |

The random tester found no mistake in the 483 either. Claude went through the list and found each one harmless, such as `or` instead of `add` for bits that never overlap, or swapped operands of an addition. No person has checked this. It shows no hole, but it is no proof that there is none. `cargo test` tries all changes for toymin, toyflags and toyshort, and has the list of those that may stay proved.

On 30 December 2026, all hand-written rules of the eight ISAs, by then 636, were compared again on the corrected prover, with [the numbers of each rule as inputs](rules.md#random-inputs), without a contradiction: 633 were proved, and the same 3 stayed unknown. At least 1000 random inputs counted for each of them, and later that day, none passed only near its own numbers. So the solver had to find inputs only for rules that were written for this test. On 29 December, before the prover was corrected, every changed rule that random inputs had shown to be wrong was found again with these inputs.

Not built:

- For a toy ISA with few and narrow registers, try every input, and compare the answer with the prover's.
