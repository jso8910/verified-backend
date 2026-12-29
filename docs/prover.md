# Prover

**State: built for single rules, in `crates/prover`.** `vb prove ISA FILE --seconds LIMIT` decides about every `select` and `rewrite` rule of a file. The limit is for one rule. It has no default yet.

Not built: stored proofs, and with them `vb generate` without `--allow-unproved`, `combine` rules, and the [steps for proofs that time out](decisions.md#proof-timeouts-).

The design is [decided](decisions.md#prover). The parts marked with a question below are provisional.

## What it does

It decides whether a rule may be used. The input is a rule, the ISA specification and the ABI. The answer is a proof, a counterexample, or the reason why there is neither.

For a `select` rule: take any registers that LLVM may choose, any values in them, any memory, and any constants and addresses to which the rule applies. If the pattern has a defined result, then running the instructions

- gives the pattern's value in `$dst`, or stores the same bytes, or branches in exactly the same cases and to the same label,
- changes nothing else, except registers and flags that the generator tells LLVM about,
- reads only memory that the pattern reads, because another address could be invalid or `volatile`, and
- consists of valid instructions, each with operands that fit.

If the instructions are undefined for a state in which the behavior of the pattern is defined, the rule is wrong, also if nothing uses the result ([Q47](questions.md)).

For a `rewrite` rule: whenever the pattern has a defined result, the replacement has one too, and the values are equal. Whenever the behavior of the pattern is defined, so is that of the replacement. It loads and stores exactly the same bytes ([Q49](questions.md)). This needs no ISA, except for whether accesses must be aligned.

## How it works

Both sides of a rule are expressions of `isa-spec`: the instructions have them in the ISA specification, and the operations in `crates/rules/src/operation.rs`. Z3 decides whether they are equal for all inputs.

| Part | What it does |
|---|---|
| `crates/prover` | Turns a rule into claims, and answers into counterexamples |
| `crates/rules/src/tree.rs` | Says what a pattern or replacement calculates, which memory it accesses, and when it is undefined. The random tester uses it too. |
| `crates/rules/src/registers.rs` | Says which registers LLVM can choose. The random tester uses it too. |
| [`model::sequence`](target-model.md#sequences-of-instructions) | Turns instructions into expressions. It shows that they meet their requirements, for example that no division reaches a case that the manual leaves undefined, and never assumes it. |
| [`isa_spec::claim`](https://github.com/jso8910/isa-spec/blob/main/docs/claims.md) | Asks Z3 whether an expression is always true, under assumptions and within a time limit |

### What a proof of a `select` rule shows

1. Every requirement of the instructions holds.
2. The result, the store or the branch is that of the pattern.
3. Every register of the ISA keeps its value, except those that the rule may change. The proof goes through all of them, flags included, by their numbers. The PC afterwards is the address of the next instruction, or the label of a branch.
4. Memory at one unknown address, so at every address, holds what the pattern leaves there.
5. The instructions load and store exactly what the pattern does, each access once and with the same size ([Q49](questions.md)).
6. The pattern has a result for some input. Otherwise the rule can never apply.

If a register operand and an instruction's implicit write can be the same register, the rule is unsupported ([Q50](questions.md)). No hand-written rule has this.

### Which registers a proof is about

Every rule with more than one instruction is proved twice:

- **One register for each value.** This is what a pseudo-instruction gets. The registers are unknown numbers of the classes in `registers.rs`, and differ only where `Registers::conditions` says so. Its reasons are `@earlyclobber`, tied operands and, after register allocation, `keepsApart` in `Rules.cpp`.
- **New registers for each instruction.** Without a pseudo-instruction, LLVM can move a value between two instructions, use an equal value that exists already, or put two equal values into one register. So each instruction gets new unknown registers. The compiler puts the right values there, and nothing else is known. An instruction may do something else if two of its operands are the same register, and not just equal. The rule must be correct for that too.

A value can be in every register that LLVM allocates, and in the stack pointer, the frame pointer and the return address, because generated C++ applies rules to these.

### What a proof assumes

All but the last are added by `Question::assume`, with the reason beside each. The last one comes from `Sequence::place`. There are no others.

| Assumption | Why it holds |
|---|---|
| The rule's condition is true, and its numbers fit the operands | `applies` in `Rules.cpp` uses the rule only then |
| The behavior of the pattern is defined | The program never does what is undefined |
| Registers are in the classes of their operands, and differ as above | LLVM's register allocator |
| An instruction is at an aligned address | The assembler aligns it. Nothing is known about the distance between two instructions of a rule, because LLVM can insert others. |
| The address of a symbol fits its relocation | The linker reports an error otherwise |
| A word near the code is aligned, in reach, and holds the value | `WordPlacement.cpp` |
| If two values are in one register before an instruction, they are equal | One register holds one value. This is used only after all requirements are shown. |

Nothing is assumed about the values in registers. Even the alignment of the stack pointer is not used.

### Undefined results

[How they spread](decisions.md#prover) is defined exactly, and `tree.rs` is the only code for it. If the operand of a division is undefined, the pattern counts as defined whenever some value would make it so, and the replacement only if all values do ([Q51](questions.md)).

### Symbols and jumps

- An operand with a symbol gets the bits that the linker writes there. These can be bits that the assembler would refuse in a number. Lanai's `or` with a high half of 0 is an example.
- If several relocations have the same operator, they must all do the same. Otherwise the rule is unsupported.
- A branch must set the PC to the address of the label exactly if the condition is true. The label is aligned like an instruction. A sequence has no requirement that a jump goes to an aligned address, but only a jump to the label can be proved.

### Products

Z3 can take hours to compare two products. Before it gets a claim, `crates/model/src/products.rs` gives each product, quotient and remainder a name, and the same name to those whose operands it can show to be equal. First the claim is asked for *any* values of these names. If that is proved, it holds for the real ones too. Otherwise it is asked again with their real values. Counterexamples always come from the original claim.

### What needs care

| Subject | Why |
|---|---|
| Shared registers | `$a`, `$b` and `$dst` may be the same register or not. The rule must hold for [every choice that LLVM can make](#which-registers-a-proof-is-about). |
| Constants | They are unknown in the proof, limited by the rule's condition and by what the operands can hold. One proof then covers all of them. |
| Addresses of symbols | Unknown too. The proof uses the relocation's formula, so it also shows that `%hi` and `%lo` fit together. A value out of range is an error in the linker, not a wrong program. |
| Words near the code | The proof may assume that the word holds the value. `WordPlacement.cpp` is trusted to put it there. |
| Delay slots | The proof is about the instructions of the rule alone, as if a no-operation was in the slot. The pass that fills them is trusted. |
| Fixed facts | Registers such as RISC-V's `x0` have a known value, which the ABI states. |
| Loads into registers that never change | The ISA specifications leave out such a load, but a processor may still make it. Rules with one are [refused](target-model.md#accesses-that-a-specification-leaves-out) (provisional, Q53 in the [open questions](questions.md)). |
| Undefined results | Division by zero, shifts by 32 or more, and unaligned accesses. A rule may do anything there, but only if the *pattern* is undefined. If only the result of the pattern is undefined, the rule may give any result, but must not do anything else. [How undefined results spread](decisions.md#prover) is defined exactly. |

### Answers and records

An attempt has one of four answers, and only the first one lets a rule be used:

- **Proved.**
- **Wrong**, with a counterexample: registers, constants, memory, and what each side gave. The tool runs the counterexample in the evaluator first. If both sides agree there, the prover itself has a mistake, and that is an error.
- **Unknown**, because of a timeout. The [steps for timeouts](decisions.md#proof-timeouts-) come next.
- **Unsupported**, with the reason: the rule uses something that the prover cannot describe.

A rule that can never apply, because its condition is never true or no operand can hold its numbers, would be proved without saying anything. It is refused as an error.

**Not built:** The result is stored with a hash of everything that it depends on: the rule, the ISA specification, the ABI, the meanings of operations and the version of the prover. If one of them changes, the proof runs again. `vb generate` accepts only rules with a valid proof that [come from a run](decisions.md#a-run-uses-only-its-own-rules). `--allow-unproved` and `--allow-hand-written` are for tests. Proved rules of a run go in `rules/`, apart from [the hand-written ones](decisions.md#stand-in-rules-). [Where the proofs are](decisions.md#prover) is decided.

## What is trusted

A proof is about one rule, not about the backend. These parts are only tested:

- the ISA specification, the ABI and the meanings of operations
- `Rules.cpp`, which matches rules, and the Rust code that writes its tables. It also uses commuted operands, swapped and opposite comparisons, and offsets of 0, which no rule mentions. A test proves these few facts once for all ISAs.
- frames, calls, branches and all other templates, among them those that place words near the code, fill delay slots and check addresses in the linker
- LLVM itself, Z3 and the prover's own code

## How to test

A prover that accepts a wrong rule is worse than none, so most tests use wrong rules.

| Test | What it checks |
|---|---|
| `cargo test -p rules --test proofs` | At least one wrong rule for each row of [the table above](#what-needs-care), for each way in which an undefined result spreads, and for each kind of thing that a rule may not change. The random tester and the prover must agree about each. Also the facts that `Rules.cpp` uses and no rule mentions. |
| `cargo test -p rules --test rules` | The random tester's own tests. The prover gets the same rules, and must agree. |
| `cargo test -p rules --test changes` | Changes the hand-written rules automatically, in one place each: an instruction left out or replaced, another register, a number off by one, no condition, another operation, swapped operands. A proved one must pass the random tester. For three toy ISAs, the test lists all changes that are still proved. For the others, it takes every 50th change, and all of them with `-- --ignored`. |
| `cargo test -p model --test claims` | [The code for sequences](target-model.md#how-to-test) |
| `vb prove ISA FILE --seconds 60` | The hand-written rules |

On 29 December 2026, 575 of the 578 hand-written rules were proved, none was wrong or unsupported, and 3 stayed unknown after 60 seconds each: `remu`, `rems` and `clmul` on OpenRISC. The first two replace a remainder by a division, a product and a subtraction, and the third is long. On a busy computer, the median time of a proof was 0.3 seconds, and the slowest took 6.4.

| ISA | Proved | Unknown |
|---|---|---|
| ARM7TDMI | 88 | 0 |
| Lanai | 89 | 0 |
| OpenRISC | 110 | 3 |
| RV32IM | 65 | 0 |
| toyflags | 50 | 0 |
| toymin | 46 | 0 |
| toymixed | 71 | 0 |
| toyshort | 56 | 0 |

The same day, all 13955 changed rules of the eight ISAs were tried, with 5 to 20 seconds for each:

| Answer | Changed rules |
|---|---|
| Refused before the proof | 1758 |
| Wrong, and confirmed by the evaluator | 11560 |
| Can never apply | 58 |
| Unsupported | 32 |
| Unknown | 176 |
| Still proved | 371 |

All of the 371 passed the random tester. Claude went through the list and found each one harmless, such as `or` instead of `add` for bits that never overlap. No person has checked this. It shows no hole, but it is no proof that there is none.

Not built:

- For a toy ISA with few and narrow registers, try every input, and compare the answer with the prover's.
