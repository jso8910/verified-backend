# Which registers the compiler may choose

**State: the description is complete. Two checks of the prover follow it, and are being built.**

## What it does

A rule names values, and LLVM chooses a register for each. An instruction can do something else for one certain register, or if two operands are the same register. So a rule is right only if it is right for every choice that LLVM may make.

This page says which choices these are. **It was written from the code of LLVM and from what the generated compiler gives to LLVM, and not from [the prover](prover.md)** ([decision](decisions.md#random-inputs-and-the-prover)). Two checks follow it, so that a mistake in the prover about registers does not repeat itself in them.

## How it works

The source of each fact is a function of LLVM, at the revision in `llvm/revision`, or a file of the generated compiler.

### Two ways to insert a rule

| | Separate instructions | One pseudo-instruction |
|---|---|---|
| Which rules | All others | Branches, and rules where an instruction reads a fixed register or flags that an earlier one wrote (`needs_pseudo` in `crates/emit/src/rules.rs`) |
| Order of the instructions | Any that keeps the meaning. Other instructions can come between them. | As in the rule |
| Registers | New ones for each instruction | One for each value, for the whole rule |

After register allocation, for copies and stack frames, only rules of separate instructions are used. There each value has one register too, which is one of the choices for separate instructions.

A rule may change from one way to the other when the generator changes. So a rule should be right for both. If it is wrong only for separate instructions although it becomes a pseudo-instruction, programs are not wrong today.

### Separate instructions

LLVM sees what each instruction reads and writes, also without an operand. It promises one thing: every operand that is read holds the right value, and no value is lost that is still needed. It promises nothing about which registers these are. So:

1. **Order.** An instruction can move before another one if neither reads or writes what the other writes (the schedulers, MachineSink, MachineLICM, MachineCSE). Then a fixed register can have its last use earlier than in the rule.
2. **Every instruction has registers of its own.** Between two instructions, LLVM can copy a value, or store and load it (live range splitting, spilling).
3. **A register that is read** can be any of the operand's class that holds the value at that moment. That is
   - a register that holds nothing else that is still needed, or
   - one that holds an equal value already. This can be the register of another operand, a fixed register such as `sp` that is still in use, or the register of a result that replaces an equal value. LLVM removes copies and calculates equal things once (`RegisterCoalescer`, `MachineCopyPropagation::forwardUses`, `MachineCSE`, and "Replace other (un-tied) uses" in `TwoAddressInstructionPass`).

   So two operands with different names can be one register if their values are equal, and must be different ones otherwise.
4. **The same name twice in one instruction** is one register when LLVM allocates registers. Afterwards, `MachineCopyPropagation::forwardUses` looks at each operand by itself, and can replace the register of only one of them by another one with the same value:
   - One operand is read and written, and the other is only read. It never replaces the first.
   - The operands have different classes. It replaces only an operand whose class has the new register (`isForwardableRegClassCopy`). LLVM 23.1.7 does this: on AArch64, `$q1 = COPY $q20` and `MULv8i16_indexed $q1, $q1, 0` become `MULv8i16_indexed $q20, $q1, 0` with `llc -run-pass=machine-cp`.
   - Only one of them is `renamable`. No way is known for this to happen: the register allocator marks all operands with values alike, and what our C++ inserts later is not marked at all.

   An implicit operand is never replaced either, and `hasImplicitOverlap` keeps an operand in the register of an implicit one. So it makes no difference between two operands that are only read. An implicit operand itself is a fixed register, and a value beside it can be there or in another register, as in point 3.
5. **A register that is written** can be any of the operand's class, except
   - one that another result of the instruction uses, also a result without an operand,
   - a fixed register whose value is needed after the instruction,
   - one that the ISA wants to be different. LLVM knows this as `@earlyclobber`.

   It can be the register of an operand that is read, whatever value that has, because the instruction reads first.
6. **An operand that is read and written,** `$a -> $b`. Directly before the instruction, `TwoAddressInstructionPass` copies `$a` to the register of `$b`. So:
   - `$a` itself stays where it was.
   - The register of `$b` must be free before the instruction reads. It cannot be that of another operand, unless that has an equal value. It cannot be a fixed register that the instruction still reads.
   - If the register of `$b` is a fixed one, its old value is lost before the instruction reads. An operand that names this register reads `$a`. The rule check refuses such rules.
   - If `$a` is a fixed register, the copy is its last use there, if nothing reads it later. Then the instruction can already have another operand in this register.
7. **A fixed register of the rule** holds its value from the start of the rule, or from the instruction that writes it, until the last instruction that reads it. If it is the result, it holds it until the end. Outside of these times, LLVM can use it for anything, if it can allocate it at all. It cannot allocate the stack pointer, so that always holds its own value. The register that a rule names, but does not change, can be in use after the rule or not.

What LLVM never does: write a value to a register that is still needed, even if the new value is equal to the old one.

### One pseudo-instruction

LLVM sees one instruction with all operands of the pattern, and one result for each value that is written. The generator tells it which results must not share a register with an operand. After register allocation, the instructions are expanded in their order, with one register for each value.

- Two operands of the pattern can share a register only if their values are equal. Values between the instructions never move to another register.
- A choice is possible if each instruction finds each value that it reads in its register. That the generator tells LLVM all that is needed for this is not part of this page.
- An operand that is read and written gets its copy directly before the instruction, as above.

### Which registers there are

- **A value between instructions:** every register that LLVM allocates and that all operands with this value can name.
- **An operand of the pattern:** also the stack pointer, the frame pointer and the return address, if the program's value is there.
- **The result `$dst`:** also these, if the program wants it there. The generator can forbid the stack pointer for a rule.

## What is trusted

That this page is right about LLVM. It comes from reading, and no test compares it with LLVM. LLVM may do less than the page says: "an equal value" means here that two numbers are equal, but LLVM must know that they always are. For most pairs of values some program exists where it knows, because an operand of the pattern can be the same calculation as a value inside the rule.

## How to test

The checks that follow this page are described here when they are built.
