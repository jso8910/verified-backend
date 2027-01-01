# Target model

**State: built**, in `crates/model`.

## What it does

It answers every question that the generator has about a target. The input is an ISA specification with its table of assembly syntax, and an ABI. The output is a `TargetModel`, or an error that says why the generator cannot handle the ISA.

For each assembly form, the model says:

- which registers it reads and writes, through operands or without naming them, and whether it may keep a register's old value
- which memory it accesses, and how the address is calculated
- how it changes the program counter, where it stores a return address, and how many delay slots it has
- which other form branches in exactly the opposite cases
- which relocations fill its operands. An operand that can only have one value has none.
- which operands must be different registers
- which effects the ISA specification does not describe, and the cases in which the manual does not define the instruction, if they can happen

It also names the instructions with a fixed role: do nothing, jump, call and return. These are called **idioms**.

`vb model ISA` prints all of this.

It also turns a sequence of instructions into expressions. The [prover](prover.md) needs this, and later the search for rules.

## How it works

An ISA specification describes an instruction's effects as expressions over the bits of its encoding. The model needs facts that hold for every encoding of a form.

1. **Check the ISA** (`limits.rs`). Cases in [unsupported ISAs](unsupported.md) are errors. Some checks need the facts of the next step, and run after it.
2. **Resolve each form** (`form.rs`). Fixed fields become constants. The bits of an operand become a virtual register, so that one claim covers all values of the operand.
3. **Derive the facts** (`instruction.rs`). Many follow directly from the expressions. For others, the code makes a claim, such as "this register is always written". Random states refute most wrong claims quickly, and Z3 decides the rest (`context.rs`).
4. **Find opposite branches.** Two forms are opposites if Z3 shows that, for the same operands and state, exactly one of them jumps and everything else is the same.
5. **Search for the idioms** (`idioms.rs`). The code tries forms with simple operand values, and compares the effects with those that the role requires, for all states. Forms that reach furthest come first, then simple ones. A call can take several instructions.

An instruction with an effect that the specification does not describe, or with a case that the manual leaves undefined, never becomes an idiom or half of a pair of opposite branches.

Every query goes to [one function in `isa-spec`](https://github.com/jso8910/isa-spec/blob/main/docs/claims.md). A query that Z3 does not answer within 60 seconds is an error, never a guess. So is a counterexample that the evaluator does not confirm. If the time runs out, the error says so, and names the ISA, the instruction or rule, and the question. `--question-seconds LIMIT` changes this limit for every command of `vb`, also for the questions of the [work list](work-list.md#how-it-is-decided). It is not the limit for proofs.

### Sequences of instructions

`model::sequence` is the only code that says what several instructions do together. It uses the resolved effects of step 2.

```rust
let semantics = Semantics::new(&model);
let mut sequence = semantics.sequence();
let register = semantics.unknown(0, 5);
let before = sequence.register(&constant(3, 5), 32)?;
sequence.push(form, &[register.clone(), constant(3, 5), constant(8, 12)])?;
let after = sequence.register(&register, 32)?;

let not_x0 = not_expr(equal(register, constant(0, 5)));
let is_sum = equal(after, add(before, constant(8, 32)));
let verdict = semantics.prove(&[&sequence], &[not_x0], &is_sum, limit)?;
assert_eq!(verdict, Verdict::Proved);
```

- **Operands** are the raw bits of their fields: constants, unknown values, or other expressions. Two operands can be the same unknown value, or two that may be equal.
- **The state before** is unknown. The state after is given by `register` and `memory`, for any register number and any address, also unknown ones. An unknown number stands only for registers with the width that was asked for. A proof about it says nothing about others, such as flags, so go through the registers one by one to cover all. A width or an address that no register or load has is an error. The [ABI](decisions.md#inputs) says which registers are hard-wired.
- **The compiler can put values into registers** between two instructions, with `place`. This also gives the next instruction a new address. It is no write of an instruction, so the lists do not show it. Two values in one register must be equal, which a proof may use as a fact.
- **The linker can fill operands**, with `push_linked`. It can write bits that the assembler refuses in a number.
- **Every access is listed**: `register_writes`, `memory_writes` and `memory_reads`, each with the condition under which it happens. Stores to the stack are like all others, and a jump is a write to the PC.
- **A load after stores** takes each byte from the last store that covers it, else from the state before. Addresses may overlap in part and wrap around.
- **The PC** is the address of each instruction, plus the offset with which the ISA reads it.
- **Values have names**, so expressions stay small in long sequences. Every value that a sequence gives has a new name, even a constant or a value in common with a copy of the sequence. So a claim can be about several sequences, and shows which ones.

The expressions are right only if these `requirements` hold:

| Requirement | Meaning |
|---|---|
| `Encodable` | The ISA has an instruction with these operands. This includes registers that must differ, such as Rd and Rm of ARM's `mul`. |
| `Continues` | An instruction that is not the last does not write the PC |
| `DistinctWrites` | An instruction does not write one register or byte twice, for which the ISA has no meaning |
| `Placed` | The compiler does not put a value into the PC |
| `Aligned` | Accesses are aligned, if the machine needs that |
| `Accesses` | No access to memory [is lost because of a register's number](#accesses-that-a-specification-leaves-out). If the numbers already say that one is lost, it is an error instead. |
| `Defined` | The ISA's manual says what the instruction does, for its operands and the state before it. Each case that a manual leaves undefined is a requirement of its own, with the reason from the specification, such as "the divisor in rB is 0". It counts also if nothing uses the result. ([Decision](decisions.md#what-the-manuals-leave-open).) |

`Semantics::prove` is the way to prove anything about sequences. It takes the sequences, assumptions, a conclusion and a time limit for everything together. First it shows, under the assumptions, that every sequence meets its requirements, and then the conclusion.

| Answer | Meaning |
|---|---|
| `Proved` | The requirements and the conclusion hold whenever the assumptions do, and the assumptions can hold. Nothing else is a proof. |
| `Broken` | A state in which a sequence breaks a requirement |
| `Refuted` | A state in which the requirements hold and the conclusion is false |
| `Contradiction` | The assumptions contradict each other |
| `Unknown` | What the solver could not decide, a requirement or the conclusion, and why |

An assumption can only be about the state before the sequences and about unknown values. One about a value that an instruction calculates is an error, because such a value means nothing until the requirements are shown. A value of a sequence that is not in the list is an error too, because its requirements would not be shown.

`Proved` is about every state before the sequences that fits the assumptions, and every value of the unknown operands that does. It says nothing about other states, about places that the conclusion does not mention, such as other registers and memory that a sequence changes, or about anything in the list below.

A plain `ReadRegister` in a claim knows nothing of hard-wired registers. Assuming that RISC-V's `x0` is 5 that way is no contradiction, so `Proved` would be about a state that no machine has. Get the state before from an empty sequence instead, which must then be in the list.

Not described:

- delay slots, since a jump writes the PC at once
- a jump to an address where no instruction can be, for example an unaligned one. The PC just gets this address, and there is no requirement about it.
- a sequence that overwrites its own instructions, since they are fixed when the sequence is made
- instructions with [an effect that the ISA does not describe](rules.md#what-the-tool-works-out-itself), or with [accesses of other sizes](unsupported.md#in-sequences-of-instructions). These are errors.

### Values that an instruction leaves unknown

Nothing we have says clearly whether some of Lanai's instructions change the flags when their condition is false. So `isa-spec` describes the value as [known only under a condition](https://github.com/jso8910/isa-spec/blob/main/docs/evaluator.md#unknown-values) ([decision](decisions.md#an-unknown-value-and-a-load-that-is-thrown-away)). This is another case than an [undefined one](#sequences-of-instructions): everything else that the instruction does is known, so a rule can use it, but must be right for every value of the flag.

- **In a sequence**, each execution gives the register a new value of its own, about which nothing is known. It is the same for everything that reads it afterwards. `Sequence::unknown_writes` lists these values, so that a counterexample can show and repeat them.
- **The register counts as written**, whether the value is known or not, because the old one is gone. So LLVM hears that the instruction overwrites it.
- **When effects are compared**, such a value is equal to nothing, not even to itself. So an instruction that can leave one never becomes an idiom because of it.
- **The PC must not become unknown.** The model refuses the ISA, and a sequence refuses the instruction.
- **The type `RegisterValue` keeps the two cases apart.** Code that does not handle the second one does not compile.

`meaning.rs` writes `if COND: z = VALUE, otherwise z is unknown`. If the whole write has a condition too, this is in brackets: `if G: (if COND: z = VALUE, otherwise z is unknown)`.

### Accesses that a specification leaves out

`isa-spec` describes a load as the value of a register write. Registers such as RISC-V's `x0`, or Lanai's `r1` with the value -1, never change. Then there is no write, and `LW rd=zero` then loads nothing in the specification. But RISC-V's manual says that it "must still raise any exceptions and cause any other side effects". A proof would not notice such a load. So `accesses.rs` refuses every access that a register's number switches off, in all sequences and in the check of rules ([decision](decisions.md#details-of-proofs)). An access that depends on a flag, or on the list of registers of ARM's `ldm`, is different. There the manual itself says that nothing is accessed.

Other things can also disappear for some operands. They are harmless, or still count:

| What | Why |
|---|---|
| A write to a register that never changes, also an updated base address | The ISA says that it does nothing, and a register has no other effect. The flags, loads and stores of the instruction still count. |
| A store that a register's number switches off | Refused like a load. No known ISA has one. |
| A load in a guard, an address, or the unused arm of a choice | Searched in the same way as others |
| The alignment of a lost access | The access itself is refused |
| A load in a jump or no-operation that the tool chooses itself | It never chooses such an instruction |
| A case that the manual leaves undefined | It does not depend on the guards of the effects, so it counts even if the result goes nowhere |
| A load whose value is never used or is overwritten | It is in the list of loads |
| The same load in two places of one instruction | The specification needs the value twice, but the instruction loads once |

## What is trusted

- The ISA specification, the syntax table and the ABI
- Z3, and the expressions and evaluator of `isa-spec`
- The Rust code that turns answers into the model. It is tested, not proved.
- The code for sequences. It is tested against the evaluator, not proved.

## How to test

| Test | What it checks |
|---|---|
| `cargo test -p model` | Compares every fact with runs of single instructions, on RV32IM, OpenRISC, Lanai, ARM and small test ISAs. The comparison shares no code with the derivation. Also tests opposite branches, and that unsupported ISAs are refused with the right error. |
| `cargo test -p model --test sequences` | Runs random sequences of one to five instructions on all eight ISAs and three test ISAs, with random states, equal registers and overlapping addresses. The evaluator and the expressions must agree on every read, write and requirement, and on all registers and the memory around every store. Every form that a sequence can have is used. Where the evaluator asks for an [unknown value](#values-that-an-instruction-leaves-unknown), the sequence must have one too, for the same register, and nowhere else. |
| `cargo test -p model --test claims` | Proves claims about random sequences with unknown operands, on the same ISAs. A proved claim must hold in random runs of the instructions, and a run of every counterexample must refute the conclusion or break the requirement that the answer names. Other tests ask for wrong proofs on purpose: registers that must differ but can be the same, a jump over an instruction, assumptions about calculated values, divisions by 0, shifts that are too far, contradictions, too little time, and values of a sequence that is missing from the claim. |
| `scripts/e2e.sh ISA model` | Compares the printed model with the expected one in `crates/cli/expected`. After an intended change, read the difference and add `--update`. |
