# Rule files

**State: built**, in `crates/rules`, except for `combine` rules and proofs.

## What it does

A rule says how a target carries out an operation. The LLM will submit rules in this form, and each one must be proved before it is used. The files in [tests/unproved-rules](../tests/unproved-rules) are hand-written stand-ins for tests and are **not proved**.

`crates/rules` reads rule files, refuses rules that cannot become code, tests rules on random inputs, and lists [what is missing](work-list.md).

## How it works

A rule goes through these steps:

1. **Parsing** (`parse.rs`). An error names the line.
2. **Checks** (`check.rs`) that hold whatever the rule calculates. For example, every name must be defined, and an instruction may not change a register that the rule does not mention, unless the ABI allows it.
3. **The random tester** (`test.rs`), only in `vb check-rules`. For each rule it chooses registers as LLVM's allocator may, constants, addresses and memory, many of them values that are easy to get wrong. It evaluates the pattern, runs the instructions through the ISA specification, and compares the results and everything else that changed.
4. **The proof.** [Not built](prover.md).
5. **The generator** writes the rules as tables, and [the compiler applies them](instruction-selection.md#applying-rules).

What an operation means is in `operation.rs`, as expressions of `isa-spec`. So both sides of a rule are in the same language. The file also says when a result is undefined, and where LLVM's documentation describes each special operation.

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

### Special integer operations

These have names after LLVM's operations. `u` or `s` at the end stands for unsigned or signed. [The work list](work-list.md#the-catalogue) says what LLVM does without a rule for them.

| Names | Result |
|---|---|
| `rotl`, `rotr` | Rotation. The distance counts modulo 32. |
| `(fshl $a $b $c)`, `fshr` | The upper half of `$a` and `$b` in a row, shifted left by `$c`, or the lower half, shifted right. The distance counts modulo 32. |
| `mins`, `minu`, `maxs`, `maxu` | The smaller or larger number |
| `abs`, `abds`, `abdu` | The absolute value, and that of the difference. For the smallest number, `abs` gives that number. |
| `avgflooru`, `avgfloors`, `avgceilu`, `avgceils` | The average, rounded down or up. The sum cannot overflow. |
| `addsatu`, `addsats`, `subsatu`, `subsats`, `shlsatu`, `shlsats` | The nearest number that 32 bits can hold. Shifts by 32 and more are undefined. |
| `ctlz`, `cttz` | How many zeros come before the first one, from the top or from the bottom. 32 for 0. |
| `ctlznz`, `cttznz` | The same, but undefined for 0 |
| `ctls` | How many bits after the sign bit are equal to it |
| `ctpop`, `bswap`, `bitreverse` | The number of ones, the bytes in the other order, the bits in the other order |
| `cmps`, `cmpu` | -1, 0 or 1, for less, equal or greater |
| `clmul` | The low half of a product that is added without carries |
| `(bfxu $a $l $w)`, `bfxs` | `$w` bits of `$a` from bit `$l` up. Undefined unless `$w` is at least 1 and the bits exist. |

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
- **Coverage.** A branch counts for its swapped and opposite comparisons. `select` and comparisons can fall back to a branch, also inside a rewrite. LLVM replaces multiplication, division and the special operations if no rule matches them for any operands. This happens before rules are applied, so a rewrite may only use an operation that has a rule.

Refused with an error: instructions with effects that the ISA does not describe, jumps other than the last instruction of a `branch` rule, and writes to registers that a rule may not change.

## What is trusted

The meanings of the operations, the ISA specification, and the code that turns rules into tables. The random tester finds mistakes but proves nothing. A rule that passes is still unproved.

## How to test

- `cargo test -p rules`: correct rules pass, and wrong ones are refused with the reason. This includes a wrong rule for each special operation, and the results of these operations for special operands.
- `vb check-rules ISA FILE`: tests the rules of a file on random inputs, and lists operations that no rule covers.

## Known gaps

- The random tester skips inputs for which a replacement has no defined result, so it accepts some wrong rewrites. [Details](prover.md#what-the-current-code-lacks).
- ARMv4 forbids a multiplication whose result is in the register of its first factor. The ISA specification cannot say so yet, so the ARM file has no multiplication and programs call library functions. [Planned](next-steps.md#1-operands-that-must-differ).
