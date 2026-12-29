# Rule files

A rule says how a target carries out an operation. The LLM will submit rules in this form, and each one must be proved before it is used. The files in [tests/unproved-rules](../tests/unproved-rules) are hand-written stand-ins for tests and are **not proved**.

`vb check-rules ISA FILE` runs every rule on random inputs through the ISA specification, and lists operations that no rule covers. That finds mistakes. It proves nothing.

## Example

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

## Patterns

| Text | Matches |
|---|---|
| `(add $a $b)` | An operation. The names are in `crates/rules/src/operation.rs` |
| `$a` | A value in a register. The same name twice means the same value |
| `#c` | A constant |
| `24` | This constant |
| `sp` | A register by its name in the ABI |
| `@s` | The address of a symbol. The label, in `branch` |

A rewrite can calculate constants, as in `#(c + 1)`.

## Instructions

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

## What the tool works out itself

- **Ranges.** A rule applies only if every number fits its operand and the ISA allows the instruction. No condition is needed for that.
- **Clobbers.** Registers and flags that an instruction changes besides its operands come from the ISA specification. A rule may read flags only after one of its own instructions wrote them.
- **Coverage.** A branch counts for its swapped and opposite comparisons. `select` and comparisons can fall back to a branch, and multiplication and division to library functions.

Refused with an error: instructions with effects that the ISA does not describe, jumps other than the last instruction of a `branch` rule, and writes to registers that a rule may not change.

## Known gaps

- ARMv4 forbids a multiplication whose result is in the register of its first factor. The ISA specification cannot say so yet, so the ARM file has no multiplication and programs call library functions. [Planned](next-steps.md#1-operands-that-must-differ).
