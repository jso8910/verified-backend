# Rule files

**State: built**, in `crates/rules`, except for `combine` rules and proofs.

## What it does

A rule says how a target carries out an operation. The LLM will submit rules in this form, and each one must be proved before it is used. The files in [tests/unproved-rules](../tests/unproved-rules) are hand-written stand-ins for tests and are **not proved**.

`crates/rules` reads rule files, refuses rules that cannot become code, tests rules on random inputs, and lists [what is missing](work-list.md).

## How it works

A rule goes through these steps:

1. **Parsing** (`parse.rs`). An error names the line.
2. **Checks** (`check.rs`) that hold whatever the rule calculates. For example, every name must be defined, and an instruction may not change a register that the rule does not mention, unless the ABI allows it.
3. **The random tester** (`test.rs`), only in `vb check-rules`. For each rule it chooses registers as LLVM's allocator or the generated compiler may, constants, addresses and memory, many of them values that are easy to get wrong. It evaluates the pattern, runs the instructions through the ISA specification, and compares the results and everything else that changed.
4. **The proof.** [Not built](prover.md).
5. **The generator** writes the rules as tables, and [the compiler applies them](instruction-selection.md#applying-rules).

What an operation means is in `operation.rs`, as expressions of `isa-spec`. So both sides of a rule are in the same language.

### Example

```
; Small constants fit one instruction.
select add_constant
  (add $a #c)
  ADDI rd=$dst ra=$a imm=c

rewrite sext8
  (sext8 $a)
  (shrs (shl $a 24) 24)
```

- `select NAME` gives instructions, one on each line. `rewrite NAME` gives one replacement made of other operations, which need rules of their own.
- The first line of a rule is its pattern. A line may continue while a parenthesis is open. `;` starts a comment.
- `if EXPRESSION` may follow the pattern. The rule applies only if the expression, made of the pattern's constants, is not 0.
- `(add sp #c) -> sp` puts the result in a fixed register instead of `$dst`.

`combine`, for improvements such as a multiplication that becomes a shift, is planned and [not built](decisions.md#combining-).

### Patterns

| Text | Matches |
|---|---|
| `(add $a $b)` | An operation. The names are in `crates/rules/src/operation.rs` |
| `$a` | A value in a register. The same name twice means the same value |
| `#c` | A constant |
| `24` | This constant |
| `sp` | A register by its name in the ABI |
| `@s` | The address of a symbol. The label, in `branch` |

A rewrite can calculate constants, as in `#(c + 1)`.

### Instructions

`FORM operand=value ...` names an assembly form and every operand of it, in any order.

| Value | Meaning |
|---|---|
| `$a`, `$dst`, `$t` | A value of the pattern, the result, or a value passed between instructions. Each is written once |
| `$a -> $dst` | The register is read and then written |
| `r0` | A register by its name in the ABI |
| `c & 0xffff` | A number calculated from the pattern's constants. An operand with names gets the name that is written as this number |
| `eq`, `"#1"` | One of the operand's names |
| `@s`, `reloc("%hi", @s)` | An address, or the part of it that a relocation with this operator stores |
| `pool(c)`, `pool(@s)` | A PC-relative operand that points to a word near the code with this value |

Numbers are 64 bits wide while they are calculated. Constants start sign-extended. An operand receives the result modulo 2^32.

### What the tool works out itself

- **Ranges.** A rule applies only if every number fits its operand and the ISA allows the instruction. No condition is needed for that.
- **Clobbers.** Registers and flags that an instruction changes besides its operands come from the ISA specification. A rule may read flags only after one of its own instructions wrote them.
- **Registers that must differ.** Some instructions forbid the same register in two operands, such as the result and the first factor of ARM's `mul`. The ISA specification says so, and LLVM then chooses different registers. A rule is refused if it forces one register on both, which means the same `$name` or fixed register. In `rd=$a -> $dst rm=$a` only `$dst` counts for `rd`, because LLVM copies `$a` to another register first.
- **Coverage.** A branch counts for its swapped and opposite comparisons. `select` and comparisons can fall back to a branch, and multiplication and division to library functions.

Refused with an error: instructions with an effect that the ISA specification does not describe, jumps other than the last instruction of a `branch` rule, and writes to registers that a rule may not change.

The error for an undescribed effect gives the reason from the specification: "`SWP` cannot be used in a rule. It has an effect that the ISA specification does not describe: it locks the memory bus between the load and the store. A proof would ignore this effect." `vb model ISA` shows the reason of every such instruction.

**Undefined cases.** A manual leaves some cases undefined, such as a division by 0 on OpenRISC. The specification still calculates something there. The random tester reports a rule that reaches such a case with inputs for which the pattern is defined. `vb model ISA` lists the cases as "the manual does not define it if".

## What is trusted

The meanings of the operations, the ISA specification, and the code that turns rules into tables. The random tester finds mistakes but proves nothing. A rule that passes is still unproved.

## How to test

- `cargo test -p rules`: correct rules pass, and wrong ones are refused with the reason.
- `vb check-rules ISA FILE`: tests the rules of a file on random inputs, and lists operations that no rule covers.

## Known gaps

- The random tester skips inputs for which a replacement has no defined result, so it accepts some wrong rewrites. [Details](prover.md#what-the-current-code-lacks).
- **No proof looks at undefined cases yet.** The check belongs to the code that turns a sequence of instructions into expressions. [It must exist before any proof counts](prover.md#what-the-current-code-lacks).
- **Lanai's three hand-written rules for shifts by a register reach an undefined case**: `shl`, `shru` and `shrs`, if the amount is 32 or more. Lanai's manual defines amounts from -31 to 31. For `shl`, the undefined amounts are 32 to 2^32 - 32, because higher ones mean -31 to -1. For the two others, which negate the amount first, they are the same. LLVM's shift has an undefined result there, but a rule [must not do anything else](decisions.md#prover), and `undefined_if` says that nothing about the instruction may be relied on. So these rules cannot be proved as they are, and need an instruction that masks the amount (provisional, [Q47](questions.md)). The random tester does not report them, because it skips inputs for which the pattern has no defined result.
- A rule cannot use an instruction that needs two different registers for operands that it only reads. LLVM cannot guarantee this, because both can be the same value. The rule check names the two operands. No known ISA has such an instruction. [Decision](decisions.md#rule-files-).
