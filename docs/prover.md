# Prover

**State: not built, except for its base.** It is [step 2](next-steps.md). These parts exist, and nothing uses them for rules yet:

- [`isa_spec::claim`](https://github.com/jso8910/isa-spec/blob/main/docs/claims.md) asks Z3 whether an expression is always true, under assumptions and within a time limit.
- [`model::sequence`](target-model.md#sequences-of-instructions) turns a sequence of instructions into expressions, and proves claims about sequences. It shows that they meet their requirements, for example that accesses are aligned, and never assumes it.

The design is [decided](decisions.md#prover).

## What it does

It decides whether a rule may be used. The input is a rule, the ISA specification and the ABI. The answer is a proof, a counterexample, or the reason why there is neither.

For a `select` rule: take any registers that LLVM may choose, any values in them, any memory, and any constants and addresses to which the rule applies. If the pattern has a defined result, then running the instructions

- gives the pattern's value in `$dst`, or stores the same bytes, or branches in exactly the same cases and to the same label,
- changes nothing else, except registers and flags that the generator tells LLVM about,
- reads only memory that the pattern reads, because another address could be invalid or `volatile`, and
- consists of valid instructions, each with operands that fit.

For a `rewrite` rule: whenever the pattern has a defined result, every operation of the replacement has one too, and the values are equal. This needs no ISA.

## How it works

Both sides of a rule are expressions of `isa-spec`: the instructions have them in the ISA specification, and the operations in `crates/rules/src/operation.rs`. Z3 decides whether they are equal for all inputs.

### What needs care

| Subject | Why |
|---|---|
| Shared registers | `$a`, `$b` and `$dst` may be the same register or not. The rule must hold for every choice that LLVM can make. `registers.rs` already works out these choices for the tester. `Registers::distinct` lists the pairs that are never the same register, because an instruction forbids it, and `Registers::overlaps` those that would overwrite a value too early. The operands and the result can also be the stack pointer. |
| Constants | They are unknown in the proof, limited by the rule's condition and by what the operands can hold. One proof then covers all of them. |
| Addresses of symbols | Unknown too. The proof uses the relocation's formula, so it also shows that `%hi` and `%lo` fit together. A value out of range is an error in the linker, not a wrong program. |
| Words near the code | The proof may assume that the word holds the value. `WordPlacement.cpp` is trusted to put it there. |
| Delay slots | The proof assumes a no-operation in them. The pass that fills them is trusted. |
| Fixed facts | Registers such as RISC-V's `x0` have a known value, and the stack pointer is aligned. The proof may use only facts that the ABI states. |
| Undefined results | Division by zero, shifts by 32 or more, and unaligned accesses. A rule may do anything there, but only if the *pattern* is undefined. If only the result of the pattern is undefined, the rule may give any result, but must not do anything else. [How undefined results spread](decisions.md#prover) is defined exactly. |

### What the current code lacks

- Nothing turns a rule into claims: its pattern, its condition, the choices of registers, relocations and what may change. The two parts above know nothing about rules.
- Nothing says which facts of the ABI a proof may assume, such as an aligned stack pointer.
- **The random tester misses a kind of mistake.** It skips inputs for which the *replacement* has no defined result, although they are mistakes. It accepts `(shl $a $b)` to `(shl (shl $a 1) (sub $b 1))`, which is wrong for `$b` = 0. The tester should report this too.
- **Nothing shows that a rule stays out of undefined cases.** For some register values, a manual does not say what an instruction does, such as a division by 0 on OpenRISC. `isa-spec` marks these cases with `undefined_if`, but still calculates something there, so a proof could rely on it. The code that turns a sequence into expressions must require that no such case happens, and name the reason if this is not shown. **This must exist before any proof counts.** Only the random tester looks at these cases today. (Provisional, [Q44 and Q45](questions.md).)

### Answers and records

A proof has one of four answers, and only the first one lets a rule be used:

- **Proved.**
- **Wrong**, with a counterexample: registers, constants, memory, and what each side gave. The tool runs the counterexample in the evaluator first. If both sides agree there, the prover itself has a mistake, and that is an error.
- **Unknown**, because of a timeout. The [steps for timeouts](decisions.md#proof-timeouts-) come next.
- **Unsupported**, with the reason: the rule uses something that the prover cannot describe.

A rule that can never apply, because its condition is never true or no operand can hold its numbers, would be proved without saying anything. It is refused as an error.

The result is stored with a hash of everything that it depends on: the rule, the ISA specification, the ABI, the meanings of operations and the version of the prover. If one of them changes, the proof runs again. `vb generate` accepts only rules with a valid proof that [come from a run](decisions.md#a-run-uses-only-its-own-rules). `--allow-unproved` and `--allow-hand-written` are for tests. Proved rules of a run go in `rules/`, apart from [the hand-written ones](decisions.md#stand-in-rules-). [Where the proofs are](decisions.md#prover) is decided.

## What is trusted

A proof is about one rule, not about the backend. These parts are only tested:

- the ISA specification, the ABI and the meanings of operations
- `Rules.cpp`, which matches rules, and the Rust code that writes its tables. It also uses commuted operands, swapped and opposite comparisons, and offsets of 0, which no rule mentions. A test proves these few facts once for all ISAs.
- frames, calls, branches and all other templates, among them those that place words near the code, fill delay slots and check addresses in the linker
- LLVM itself, Z3 and the prover's own code

## How to test

A prover that accepts a wrong rule is worse than none, so most tests use wrong rules:

- Change correct rules automatically: another instruction, swapped operands, a constant off by one, a missing or weaker condition, a wrong relocation, a needed register overwritten. Every change must be refused, or shown to be harmless by hand.
- One hand-written wrong rule for each row of the table above.
- For a toy ISA with few and narrow registers, try every input, and compare the answer with the prover's.
- The random tester must never find a mistake in a proved rule.
