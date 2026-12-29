# Target model

**State: built**, in `crates/model`.

## What it does

It answers every question that the generator has about a target. The input is an ISA specification with its table of assembly syntax, and an ABI. The output is a `TargetModel`, or an error that says why the generator cannot handle the ISA.

For each assembly form, the model says:

- which registers it reads and writes, through operands or without naming them, and whether it may keep a register's old value
- which memory it accesses, and how the address is calculated
- how it changes the program counter, where it stores a return address, and how many delay slots it has
- which other form branches in exactly the opposite cases
- which relocations fill its operands
- which operands must be different registers
- which effects the ISA specification does not describe, and when the manual does not define the instruction

It also names the instructions with a fixed role: do nothing, jump, call and return. These are called **idioms**.

`vb model ISA` prints all of this.

## How it works

An ISA specification describes an instruction's effects as expressions over the bits of its encoding. The model needs facts that hold for every encoding of a form.

1. **Check the ISA** (`limits.rs`). Cases in [unsupported ISAs](unsupported.md) are errors. Some checks need the facts of the next step, and run after it.
2. **Resolve each form** (`form.rs`). Fixed fields become constants. The bits of an operand become a virtual register, so that one claim covers all values of the operand.
3. **Derive the facts** (`instruction.rs`). Many follow directly from the expressions. For others, the code makes a claim, such as "this register is always written". Random states refute most wrong claims quickly, and Z3 decides the rest (`context.rs`).
4. **Find opposite branches.** Two forms are opposites if Z3 shows that, for the same operands and state, exactly one of them jumps and everything else is the same.
5. **Search for the idioms** (`idioms.rs`). The code tries forms with simple operand values, and compares the effects with those that the role requires, for all states. Forms that reach furthest come first, then simple ones. A call can take several instructions.

An instruction with an effect that the specification does not describe, or with a case that the manual leaves undefined, never becomes an idiom or half of a pair of opposite branches.

A query that Z3 does not answer within five seconds is an error, never a guess.

## What is trusted

- The ISA specification, the syntax table and the ABI
- Z3, and the expressions and evaluator of `isa-spec`
- The Rust code that turns answers into the model. It is tested, not proved.

## How to test

| Test | What it checks |
|---|---|
| `cargo test -p model` | Compares every fact with runs of single instructions, on RV32IM, OpenRISC, Lanai, ARM and small test ISAs. The comparison shares no code with the derivation. Also tests opposite branches, and that unsupported ISAs are refused with the right error. |
| `scripts/e2e.sh ISA model` | Compares the printed model with the expected one in `crates/cli/expected`. After an intended change, read the difference and add `--update`. |
