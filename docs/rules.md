# Rule files

**State: built**, in `crates/rules`. [`combine` rules](#combine-rules) are read, tested, proved and stored, and the compiler applies them. The optimization harness takes them.

## What it does

A rule says how a target carries out an operation. The LLM will submit rules in this form, and each one must be proved before it is used. The files in [tests/unproved-rules](../tests/unproved-rules) are hand-written stand-ins for tests and are **not proved**.

A rule file must not have control characters, except tabs and the line breaks LF and CRLF, or invisible Unicode characters, also not in comments.

`crates/rules` reads rule files, refuses rules that cannot become code, tests rules on random inputs, and lists [what is missing](work-list.md).

## How it works

A rule goes through these steps:

1. **Parsing** (`parse.rs`). An error names the line.
2. **Checks** (`check.rs`) that hold whatever the rule calculates. For example, every name must be defined, and an instruction may not change a register that the rule does not mention, unless the ABI allows it.
3. **The random tester** (`test.rs`), in `vb check-rules` and [first in `vb prove`](prover.md#random-inputs-come-first). For each rule it chooses registers [as the compiler may](register-choices.md#the-random-tester), constants, addresses and memory, many of them values that are easy to get wrong. It evaluates the pattern (`tree.rs`), runs the instructions through the ISA specification, and compares the results and everything else that changed. [Some inputs are skipped](#random-inputs).
4. **The proof**, only in `vb prove`. [The prover](prover.md) tries to show that the rule is correct for all inputs. It can also find a counterexample or give up. The generator does not ask for a proof yet.
5. **The generator** writes the rules as tables, and [the compiler applies them](instruction-selection.md#applying-rules). `vb generate` needs [a stored proof](prover.md#stored-proofs) for each rule. For the hand-written ones, tests use `--allow-hand-written` and `--allow-unproved`.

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

combine mul_5
  (mul $a 5)
  (add (shl $a 2) $a)
```

- `select NAME` gives instructions, one on each line. `rewrite NAME` gives one replacement made of other operations, which need rules of their own. `combine NAME` has the same form as a `rewrite`, and [another purpose](#combine-rules).
- No two rules of a file have the same name, also if one is a `select` and the other a `combine`.
- The first line of a rule is its pattern. A line may continue while a parenthesis is open, and has at most 500 words and symbols. `;` starts a comment.
- A rule has at most 50 instructions, and its name at most 100 characters. [This is checked](decisions.md#attacks-on-the-harness) when the file is read, before any expensive work.
- `if EXPRESSION` may follow the pattern. The rule applies only if the expression, made of the pattern's constants, is not 0.
- `(add sp #c) -> sp` puts the result in a fixed register instead of `$dst`.

### `combine` rules

A `rewrite` is for an operation that has no instructions of its own. A `combine` is for one that has them, where other operations are better, such as a shift and an addition instead of a multiplication ([decision](decisions.md#combining-)). [It applies](instruction-selection.md#combine-rules) before instructions are selected. Its replacement can calculate constants too, as in `#(c + 1)`.

**A compiler has them if `vb generate` takes them.** They need a proof like all other rules. The other rules must cover everything without them, because the compiler applies them [only where that is cheaper](instruction-selection.md#combine-rules). LLVM replaces each operation that no selection rule covers for any registers:

- **An error if the replacement of a `combine` rule has such an operation** (Q363, `RuleSet::check_combines`). A larger selection rule can cover it in some programs, but not in each one.
- **A warning if the pattern has one,** such as `x * 5` on an ISA without a multiplication (Q362). LLVM has made a library call of it before `combine` rules apply, so the rule has no effect. [The same warning](work-list.md#warnings) comes for the other kinds of rules.

Nothing may use or skip a `combine` rule silently:

| Who reads the file | What happens to a `combine` rule |
|---|---|
| `vb check-rules` | Random inputs test it. It covers nothing in the work list, and a line on stderr names it. The error and the warning above come here too. |
| `vb prove` | It is proved and [stored](prover.md#stored-proofs) like a `rewrite`. |
| `vb work-list` | It covers nothing, and a line on stderr names it. A selection rule for an operation that only its replacement has counts as used. The error above does not come here, because the list is also for rules that are not complete yet. |
| `vb generate`, `crates/emit` | The compiler has it. `--only-required` leaves it out, because no entry of the work list requires it. |
| Everything about selecting instructions, such as the order and the cost of rules | An error names it. |
| The selection harness | A submission with one is refused. A log with one does not continue. |

A `combine` rule has the limits of a `rewrite`, and more (`check_combine` in `check.rs`). Each refusal has its own error:

| Part | Allowed | Why |
|---|---|---|
| Calculations, comparisons, `select` | On both sides | This is what the rules are for |
| Load or store | In the pattern only as the outermost operation. The replacement has the same single access, and no other. | A proof knows one state of the memory. The program can store something between a load and the operations around it. |
| Branch | Outermost on both sides, or on none | For example `a - b != 0` to `a != b` |
| `sp` and other fixed registers, also as `-> sp` | No | Addresses on the stack get their `sp` later, during selection |
| Symbols, such as `@s` | No | A rule cannot calculate with one |
| `copy`, and `value` in the pattern | No | LLVM has no operation for `copy`, and `value` would match every constant. The replacement can have `value`. |

### Patterns

| Text | Matches |
|---|---|
| `(add $a $b)` | One of the operations below |
| `$a` | A value in a register. The same name twice means the same value |
| `#c` | A constant |
| `24` | This constant |
| `sp` | A register by its name in the ABI |
| `@s` | The address of a symbol. The label, in `branch` |

A pattern has at most 32 parts, because the compiler has a bit for each one. Every operation, value, constant, number, fixed register, symbol and label is a part: `(add $a #c)` has three, and so has `(add sp 24)`. A larger pattern is refused.

A rewrite can calculate constants, as in `#(c + 1)`.

### Patterns for a group of rules

`Outline` in `outline.rs` describes many left sides at once, such as `(add _ (shl _ #_))`. The [areas](harnesses.md#areas) of the optimization harness use it. It has only operations, `_` and `#_`, and the outermost part is an operation.

| Text | Fits |
|---|---|
| `_` | Anything |
| `#_` | A constant, with a name or as a number. Not a symbol |
| `(add _ _)` | This operation. Operands can be swapped where the order does not matter, and `(ltu _ _)` also fits `(gtu $b $a)` |

- `Outline::fits` compares it with the left side of a rule. The condition of the rule, equal names and the size of a constant make no difference.
- One is at least as specific as another if everything that fits it fits the other one too.
- `Outline::common` gives the most general patterns that fit both. There can be several: `(add (shl _ #_) _)` and `(add (shl #_ _) _)` have `(add (shl #_ #_) _)` and `(add (shl _ #_) (shl #_ _))`.

**A rule cannot use this notation.** `_` in a rule is refused, and `#_` there is only a constant with the name `_`.

### Operations

The operations are those of LLVM's [Generic Machine IR](https://llvm.org/docs/GlobalISel/GMIR.html) (gMIR). GlobalISel translates LLVM IR into gMIR, and works on it until instructions are selected. LLVM documents most of these operations in [Generic Opcodes](https://llvm.org/docs/GlobalISel/GenericOpcode.html). The short names, such as `ctlznz`, are ours. At their end, `u` stands for unsigned and `s` for signed.

All values have 32 bits, because LLVM has already split or extended the others. Everything is defined for all operands unless the last column says otherwise. It has two cases:

- **Result**: the result has no meaning, and neither has anything calculated from it, except by a `select` that does not choose it. The operation does nothing else. A rule for it may give any result there too, but must not trap or write to memory.
- **Behavior**: the program must never do this, and an instruction may trap. For unaligned accesses, this is so only if the ISA has `strict_alignment`. Then the compiler has split all others. Otherwise a rule must be right for unaligned addresses too.

[Decisions](decisions.md) says how a rewrite must treat both. For `bfxu` and `bfxs`, LLVM's documentation gives the allowed range, but not what happens outside it, and LLVM only makes constants inside. The designer decided that only the result is undefined outside that range.

[The work list](work-list.md#the-catalogue) says which operations need a rule, and what LLVM does without one for the others.

| Operation | In gMIR | Result | Undefined |
|---|---|---|---|
| `(value #c)`, `(value @s)` | `G_CONSTANT` for a number, `(value #c)`. `G_GLOBAL_VALUE`, `G_BLOCK_ADDR`, `G_JUMP_TABLE` or `G_CONSTANT_POOL` for an address, `(value @s)`. | The number, or the address of a symbol, in a register | |
| `(copy $a)` | None. Register copies: `COPY`, and generic operations that change no bits, such as `G_INTTOPTR` | `$a`, in another register | |
| `(add $a $b)` | `G_ADD`. Also `G_PTR_ADD`, and the addresses of stack objects as `(add sp #c)`. | The sum modulo 2^32 | |
| `(sub $a $b)` | `G_SUB` | The difference modulo 2^32 | |
| `(mul $a $b)` | `G_MUL` | The lower 32 bits of the product | |
| `(mulhu $a $b)` | `G_UMULH` | The upper 32 bits of the 64-bit product of unsigned numbers | |
| `(mulhs $a $b)` | `G_SMULH` | The same for signed numbers | |
| `(divu $a $b)` | `G_UDIV` | The quotient of unsigned numbers, rounded down | Behavior, if `$b` is 0 |
| `(divs $a $b)` | `G_SDIV` | The quotient of signed numbers, rounded toward 0 | Behavior, if `$b` is 0, or if `$a` is `0x80000000` and `$b` is -1 |
| `(remu $a $b)` | `G_UREM` | What the division `divu` leaves | Behavior, if `$b` is 0 |
| `(rems $a $b)` | `G_SREM` | What the division `divs` leaves. It is 0 or has the sign of `$a`. | Behavior, if `$b` is 0, or if `$a` is `0x80000000` and `$b` is -1 |
| `(and $a $b)` | `G_AND`. Also `G_PTRMASK`. | Bitwise and | |
| `(or $a $b)` | `G_OR` | Bitwise or | |
| `(xor $a $b)` | `G_XOR` | Bitwise exclusive or | |
| `(shl $a $b)` | `G_SHL` | `$a` shifted left by `$b`, with zeros from the right | Result, if `$b`, as an unsigned number, is 32 or more |
| `(shru $a $b)` | `G_LSHR` | `$a` shifted right by `$b`, with zeros from the left | Result, if `$b`, as an unsigned number, is 32 or more |
| `(shrs $a $b)` | `G_ASHR` | `$a` shifted right by `$b`, with copies of the sign bit from the left | Result, if `$b`, as an unsigned number, is 32 or more |
| `(rotl $a $b)` | `G_ROTL` | `$a` rotated left by `$b` modulo 32 | |
| `(rotr $a $b)` | `G_ROTR` | `$a` rotated right by `$b` modulo 32 | |
| `(fshl $a $b $c)` | `G_FSHL` | The upper half of the 64-bit number with `$a` above `$b`, after a shift left by `$c` modulo 32. If that is 0, `$a`. | |
| `(fshr $a $b $c)` | `G_FSHR` | The lower half of the same number, after a shift right by `$c` modulo 32. If that is 0, `$b`. | |
| `(mins $a $b)` | `G_SMIN` | The smaller of two signed numbers | |
| `(maxs $a $b)` | `G_SMAX` | The larger of two signed numbers | |
| `(minu $a $b)` | `G_UMIN` | The smaller of two unsigned numbers | |
| `(maxu $a $b)` | `G_UMAX` | The larger of two unsigned numbers | |
| `(abs $a)` | `G_ABS` | The absolute value of a signed number. For the smallest one, `0x80000000`, that number itself. | |
| `(abds $a $b)` | `G_ABDS` | The larger of two signed numbers minus the smaller one. The result is unsigned, so it can be 2^31 or more. LLVM never makes this operation. | |
| `(abdu $a $b)` | `G_ABDU` | The larger of two unsigned numbers minus the smaller one. LLVM never makes this operation. | |
| `(avgflooru $a $b)` | `G_UAVGFLOOR` | The exact sum of unsigned numbers divided by 2, rounded down | |
| `(avgceilu $a $b)` | `G_UAVGCEIL` | The same, rounded up | |
| `(avgfloors $a $b)` | `G_SAVGFLOOR` | The exact sum of signed numbers divided by 2, rounded down, also if it is negative | |
| `(avgceils $a $b)` | `G_SAVGCEIL` | The same, rounded up, also if it is negative | |
| `(addsatu $a $b)` | `G_UADDSAT` | The exact sum of unsigned numbers, or `0xffffffff` if it is larger | |
| `(addsats $a $b)` | `G_SADDSAT` | The exact sum of signed numbers, or the nearest signed number that 32 bits can hold | |
| `(subsatu $a $b)` | `G_USUBSAT` | `$a` minus `$b` for unsigned numbers, or 0 if `$b` is larger | |
| `(subsats $a $b)` | `G_SSUBSAT` | The exact difference of signed numbers, or the nearest signed number that 32 bits can hold | |
| `(shlsatu $a $b)` | `G_USHLSAT` | `$a`, unsigned, times 2^`$b`, or `0xffffffff` if that is larger | Result, if `$b`, as an unsigned number, is 32 or more |
| `(shlsats $a $b)` | `G_SSHLSAT` | `$a`, signed, times 2^`$b`, or the nearest signed number that 32 bits can hold | Result, if `$b`, as an unsigned number, is 32 or more |
| `(ctlz $a)` | `G_CTLZ` | How many bits are above the highest bit that is 1. For 0, 32. | |
| `(cttz $a)` | `G_CTTZ` | How many bits are below the lowest bit that is 1. For 0, 32. | |
| `(ctlznz $a)` | `G_CTLZ_ZERO_POISON` | The same as `ctlz` | Result, if `$a` is 0 |
| `(cttznz $a)` | `G_CTTZ_ZERO_POISON` | The same as `cttz` | Result, if `$a` is 0 |
| `(ctls $a)` | `G_CTLS` | How many bits directly below the sign bit are equal to it, from 0 to 31. For 0 and -1, 31. | |
| `(ctpop $a)` | `G_CTPOP` | How many bits are 1 | |
| `(bswap $a)` | `G_BSWAP` | The four bytes in the opposite order | |
| `(bitreverse $a)` | `G_BITREVERSE` | The 32 bits in the opposite order | |
| `(cmps $a $b)` | `G_SCMP` | For signed numbers: -1 if `$a` is less than `$b`, 0 if they are equal, 1 if it is greater | |
| `(cmpu $a $b)` | `G_UCMP` | The same for unsigned numbers. The result is still -1, 0 or 1. | |
| `(clmul $a $b)` | `G_CLMUL` | The lower 32 bits of the product if its partial products are combined with exclusive or instead of addition. LLVM never makes this operation. | |
| `(bfxu $a $l $w)` | `G_UBFX` | The `$w` bits of `$a` from bit `$l` up, extended with zeros | Result, unless `$l` < `$l + $w` <= 32, as unsigned numbers and without overflow in the sum. So `$w` is at least 1. |
| `(bfxs $a $l $w)` | `G_SBFX` | The same bits, extended with copies of the highest one | Result, unless `$l` < `$l + $w` <= 32, as unsigned numbers and without overflow in the sum. So `$w` is at least 1. |
| `(sext8 $a)` | `G_SEXT_INREG` with 8 bits | The lowest 8 bits, extended with copies of the highest one | |
| `(sext16 $a)` | `G_SEXT_INREG` with 16 bits | The same for 16 bits | |
| `(eq $a $b)` | `G_ICMP` with `eq` | 1 if the operands are equal, else 0 | |
| `(ne $a $b)` | `G_ICMP` with `ne` | 1 if the operands are different, else 0 | |
| `(ltu $a $b)` | `G_ICMP` with `ult` | 1 if `$a` < `$b`, unsigned, else 0 | |
| `(leu $a $b)` | `G_ICMP` with `ule` | 1 if `$a` <= `$b`, unsigned, else 0 | |
| `(gtu $a $b)` | `G_ICMP` with `ugt` | 1 if `$a` > `$b`, unsigned, else 0 | |
| `(geu $a $b)` | `G_ICMP` with `uge` | 1 if `$a` >= `$b`, unsigned, else 0 | |
| `(lts $a $b)` | `G_ICMP` with `slt` | 1 if `$a` < `$b`, signed, else 0 | |
| `(les $a $b)` | `G_ICMP` with `sle` | 1 if `$a` <= `$b`, signed, else 0 | |
| `(gts $a $b)` | `G_ICMP` with `sgt` | 1 if `$a` > `$b`, signed, else 0 | |
| `(ges $a $b)` | `G_ICMP` with `sge` | 1 if `$a` >= `$b`, signed, else 0 | |
| `(select $c $a $b)` | `G_SELECT`. A condition of another kind is compared with 0, by `ne`. | `$a` if the comparison `$c` is true, else `$b`. `$c` must be a comparison, such as `(eq $x $y)`. | |
| `(load8u $a)` | `G_ZEXTLOAD` or `G_LOAD` of 8 bits | The 8 bits in memory at the address `$a`, extended with zeros | |
| `(load8s $a)` | `G_SEXTLOAD` of 8 bits | The 8 bits in memory at the address `$a`, extended with copies of the highest bit | |
| `(load16u $a)` | `G_ZEXTLOAD` or `G_LOAD` of 16 bits | The 16 bits in memory at the address `$a`, extended with zeros, in the byte order of the ISA | Behavior, if the address is not a multiple of 2, if the ISA has `strict_alignment` |
| `(load16s $a)` | `G_SEXTLOAD` of 16 bits | The 16 bits in memory at the address `$a`, extended with copies of the highest bit, in the byte order of the ISA | Behavior, if the address is not a multiple of 2, if the ISA has `strict_alignment` |
| `(load32 $a)` | `G_LOAD` of 32 bits | The 32 bits in memory at the address `$a`, in the byte order of the ISA | Behavior, if the address is not a multiple of 4, if the ISA has `strict_alignment` |
| `(store8 $a $b)` | `G_STORE` of 8 bits | No result. Writes the lowest 8 bits of `$b` to memory at the address `$a` | |
| `(store16 $a $b)` | `G_STORE` of 16 bits | No result. Writes the lowest 16 bits of `$b` to memory at the address `$a`, in the byte order of the ISA | Behavior, if the address is not a multiple of 2, if the ISA has `strict_alignment` |
| `(store32 $a $b)` | `G_STORE` of 32 bits | No result. Writes `$b` to memory at the address `$a`, in the byte order of the ISA | Behavior, if the address is not a multiple of 4, if the ISA has `strict_alignment` |
| `(branch $c @l)` | `G_BRCOND`. A condition of another kind is compared with 0, as for `select`. | No result. Jumps to `@l` if the comparison `$c` is true, else goes on with the next instruction. `$c` must be a comparison, as for `select`. | |

The compiler also makes some of these operations itself. For example, stack frames use `add`, loads and stores, and `G_SEXT_INREG` with other sizes becomes `shl` and `shrs`.

### Instructions

`FORM operand=value ...` names an assembly form and every operand of it, in any order.

| Value | Meaning |
|---|---|
| `$a`, `$dst`, `$t` | A value of the pattern, the result, or a value passed between instructions. Each is written once |
| `$a -> $dst` | The register is read and then written |
| `r0` | A register by its name in the ABI |
| `c & 0xffff` | A number calculated from the pattern's constants. An operand with names gets the name that is written as this number. A number inside a longer name, such as `lsl #5`, cannot be calculated yet |
| `eq`, `"#1"` | One of the operand's names |
| `@s`, `reloc("%hi", @s)` | An address, or the part of it that a relocation with this operator stores |
| `pool(c)`, `pool(@s)` | A PC-relative operand that points to a word near the code with this value |

Numbers are signed and 64 bits wide while they are calculated. Constants start sign-extended, so the constant `0xffffffff` is -1. An operand receives the result modulo 2^32.

- Only patterns write `#c`. Conditions and operands write `c`.
- Operators, from the loosest: `||`, `&&`, comparisons (`==`, `!=`, `<`, `<=`, `>`, `>=`, which give 1 or 0), `|` and `^`, `&`, `<<` and `>>`, `+` and `-`, `*`, and then `-` and `~` before a number. Unlike in C, `&`, `|` and `^` bind more tightly than comparisons.
- `>>` keeps the sign, so `c >> 16` can be negative. `zext(n, 16)` and `sext(n, 16)` keep the lowest 16 bits of `n`, and extend them with zeros or with copies of the highest one.
- Another operand can follow a calculation with spaces, as in `imm=c & 0xffff ra=$a`.

### What the tool works out itself

`Rule::text` in `text.rs` writes a rule as text again, for rules that the tool makes itself. What is not built yet for operands is in [decisions](decisions.md#a-number-inside-a-name).

- **Ranges.** A rule applies only if every number fits its operand and the ISA allows the instruction. No condition is needed for that. A shift by less than 0 or more than 63 in a condition or numeric instruction operand can keep a rule from applying. The rule check already refuses such a shift in an instruction operand that uses no pattern constants. In `pool(...)` and `#(...)`, such a shift makes the rule wrong if the rule applies to those constants.
- **Clobbers.** Registers and flags that an instruction changes besides its operands come from the ISA specification. A rule may read flags only after one of its own instructions wrote them.
- **Operators that read no flag.** Sometimes only some operators of an instruction read a flag. On Lanai, `LD_RRM` reads the carry flag with `op="addc"` and `op="subb"`, but not with `op="add"`, and `SEL` and `SCC` read none with the conditions `t` (always) and `f` (never) ([decision](decisions.md#what-llvm-asks-about-the-processor)). This holds for every operand that has names, on every ISA. `InstructionModel::reads_no_flag` in `crates/model` lists the operators with which an instruction reads no flag at all. It puts the operator into the description of the instruction, simplifies that, and looks for a flag in what is left. No solver is asked, so the answer does not depend on time.
  - **If in doubt, the instruction reads the flag:** if a flag is left anywhere in the simplified description, also in an undefined case, if a flag may keep its old value, or if the rule does not name the operator itself but calculates it from a constant of the pattern.
  - `Step::implicit` in `crates/rules/src/sequence.rs` is the only place that applies this to an instruction of a rule. The check, the prover, the random tester and the marks for LLVM use it.
  - **If no instruction of the rule wrote the flag, the prover does not rely on it.** The flag has an unknown value there, so a rule whose result depends on it has no proof.
  - **If one did, the prover relies on it.** The flag keeps its value there, as if nothing came between the two instructions. Only `Sequence::passes_value` keeps them together, and it asks `reads_no_flag`. So a mistake in that function could lead to a proof of a wrong rule. Before the proof, the random tester also runs instructions that are not kept together in other orders, and refuses such rules in our tests. This is a test and no proof ([what is trusted](trust.md)).
- **Registers that must differ.** Some instructions forbid the same register in two operands, such as the result and the first factor of ARM's `mul`. The ISA specification says so, and LLVM then chooses different registers. A rule is refused if it forces one register on both, which means the same `$name` or fixed register. In `rd=$a -> $dst rm=$a` only `$dst` counts for `rd`, because LLVM copies `$a` to another register first.
- **One value in a fixed register.** A rule is refused if an instruction replaces the value of a fixed register and also needs the old one, as in `ADD rd=$a -> r5 ra=r5 rb=$b`, because `r5` would need two values at the same time ([decision](decisions.md#an-instruction-that-overwrites-a-fixed-register-and-reads-it)). The error names the way out:
  - If an operand reads `r5`, copy the old value in an instruction before, and read the copy. This includes `ra=r5 -> $x`, which reads `r5` and leaves another value elsewhere.
  - If the instruction reads `r5` by itself, or may leave it as it is, write a new value, and copy that to `r5` in an instruction after it.
  - If two operands put different values in `r5`, as in `rd=$a -> r5 ra=$b -> r5`, write one of the results to a new value.

  `rd=r5 -> r5 ra=r5` is allowed, because all of them are the same value.
- **Which fixed registers keep their value.** The instructions of a rule and the replacement of a `rewrite` can read the stack pointer, registers that the pattern names, and registers that the hardware never changes. Other code can change any other register in between, so a rule that reads one is refused. The PC is always refused, also if the pattern names it, because it has another value at each instruction ([decision](decisions.md#mistakes-found-by-a-review-of-main)).
- **Registers that a rule may not change.** The rule check refuses an instruction that changes a register or flag that the ABI reserves, or one that a function must restore, besides the result of the rule. It also refuses a rule that uses the register with the return address for a value in between, or overwrites it without need, because each function that calls others saves it at its start. The error names the register. Pass the value in a new `$name` instead. A rule can still have its result there, as `(copy $a) -> lr`, and calls still set it. If calls push the return address, there is no such register ([decision](decisions.md#details-of-proofs)).
- **Words near the code.** A rule for `branch` cannot use `pool(...)`, because branches become instructions after these words have got their places. Use a register in the pattern, and load the constant or address in a rule of its own, for `(value #c)` or `(value @s)`.
- **Copies inside a rule.** If an instruction changes a register whose old value must stay, or must come from another register, the compiler copies it first. After the rule's first instruction, flags can be in use. So some rule must copy these registers and change nothing else, not even flags: a rule for `copy`, or one for `add` that fits 0. Otherwise `vb generate` and `vb check-rules` refuse the rule set, and name the rule, the instruction and the registers ([decision](decisions.md#details-of-proofs)). They never take another copy. If the instructions of a rule need not stay together, no flags are in use between them. Then a copy that changes flags is enough, but there must be one. If no rule needs a copy that keeps flags, it does not matter that all of them change flags.
- **Coverage.** A branch counts for its swapped and opposite comparisons. `select` and comparisons can fall back to a branch, also inside a rewrite. For multiplication, division and the special operations, LLVM needs a rule for any registers to keep the operation. Otherwise it expands it, calls a library function or cannot legalize it. This happens before rules are applied. A rewrite that introduces one of these operations needs a rule that fits the operands it supplies.

Refused with an error: instructions with an effect that the ISA specification does not describe, or with numbers in the rule that the ISA does not allow, [loads into a register that never changes](target-model.md#accesses-that-a-specification-leaves-out), jumps other than the last instruction of a `branch` rule, writes to registers that a rule may not change, and flags as values, because they have fewer than 32 bits. A symbol and a label cannot have the same name.

The error for an undescribed effect gives the reason from the specification: "`SWP` cannot be used in a rule. It has an effect that the ISA specification does not describe: it locks the memory bus between the load and the store. A proof would ignore this effect." `vb model ISA` shows the reason of every such instruction.

**Undefined cases.** A manual leaves some cases undefined, such as a division by 0 on OpenRISC. The specification still calculates something there. A proof about instructions [must show that none of these cases happens](target-model.md#sequences-of-instructions). The random tester reports a rule that reaches such a case with inputs for which the behavior of the pattern is defined. This includes inputs for which only its result is undefined, such as a shift by 32 or more. LLVM may still run the instructions there and drop the result, so they [must not do anything else](decisions.md#prover) ([decision](decisions.md#what-the-manuals-leave-open)). `vb model ISA` lists the cases as "the manual does not define it if".

**Unknown values.** Some of Lanai's instructions leave a flag with [a value that nobody knows](target-model.md#values-that-an-instruction-leaves-unknown). The random tester gives it a random one each time, and a rule must be right for all of them. An example of a wrong rule names the value.

### Random inputs

A rule gets random inputs until it has passed for 1000. `vb prove` gives this about one second per rule, and `vb check-rules` as long as it needs. An input *counts* if the rule applied, and the result of the pattern was defined.

The inputs are random words. Many of those are special, such as 0, the smallest negative number, or a number with few bits.

A rule that contains numbers is tested twice, each time until it has passed for 1000. The first time, a quarter of the registers and constants get a number of the rule itself, or one next to it: 49, 50 or 51 for `if c == 50`. These numbers come from the pattern, the condition, and the instructions or the replacement, cut to 32 bits. The result of a calculation without constants, such as `1 << 12`, is one of them too. The second time, it gets the same inputs as if it had no numbers.

**Both tests share the time** ([decision](decisions.md#random-inputs-for-narrow-conditions)). In `vb prove`, each gets half of the second, and if one ends early, the other may use the rest. So a rule with numbers can get fewer of the inputs that it would have without them. `vb prove` says if one of the tests was not finished.

An input is skipped, and its reason is counted, if

- a constant does not meet the rule's condition or does not fit an operand,
- the behavior of the pattern is not defined, or its result is not. Without a defined result, everything else is still tested,
- the linker would refuse the distance to a label or symbol,
- [too few registers are free](register-choices.md#the-random-tester) after some choices, or
- a word near the code is not aligned, or lies where the pattern or another such word has other bytes. The compiler places the words in separate slots from the code and can share a slot for identical operands.

A rule that was hardly tested must not look like one that passed. So there are two more answers, which say neither that the rule is right nor that it is wrong:

- **It applied to none of the inputs:** 5000 were skipped, and none passed.
- **Nearly all inputs were skipped:** more than 1000 per requested pass, or more than 1000 per actual pass if the time runs out ([decision](decisions.md#random-inputs-and-the-prover)). The limit is one constant, `NEARLY_ALL` in `test.rs`.

If the first test passed for all requested inputs near the rule's numbers, the second one stops earlier: after 5000 skipped inputs if fewer than 5 passed. That is the same ratio, 1000 to 1. For a narrow condition, more inputs would show next to nothing. If the first test did not pass, the second one goes on as before.

**A rule can also pass only near its own numbers.** Then the first test passed, and the second one ended with one of the two answers above. A mistake elsewhere would stay hidden: `if c & 0xffff == 0x1234` holds for 65,536 constants, but the only one near a number of the rule is `0x1234` itself. So `vb check-rules` and `vb prove` print a notice, which is no error. A rule such as `if c == 0x1235` gets it too, although no other constant exists. The proof decides.

For `vb check-rules` the two answers above are errors. Otherwise it names the rule that skipped the most inputs, with the reasons. Of the 639 hand-written rules, 261 skip nothing. All others except two on ARM skip at most 84 inputs for each one that passes. `add_inverted` skips 120, because its constant must fit after inverting all bits, and `add_too_high_first` skips 257, because its constant must fit after subtracting it from 1024. A rule with `if c == 50` on RV32IM passes with the notice, because 50 is one of its numbers. With `if c - 20 == 30`, which contains no number near 50, nearly all inputs are skipped. None of the 639 gets the notice (measured on 30 December 2026).

## What is trusted

The meanings of the operations, the ISA specification, and the code that turns rules into tables. The random tester finds mistakes but proves nothing. A rule that passes is still unproved.

## How to test

- `cargo test -p rules`: correct rules pass, and wrong ones are refused with the reason. Rules that apply to few inputs, or that load words near the code, have tests of their own. This includes a wrong rule for each special operation, and the results of these operations for special operands. It also checks that the [table of operations](#operations) agrees with the code, and which operations commute.
- `cargo test -p rules --test combine`: right and wrong `combine` rules, one refusal for each row of [the table](#combine-rules), and that nothing about the compiler takes one. Each of these rules and each hand-written `rewrite` gets both kinds, and the random tester and the prover must have the same answers. `--test changes` does the same with every changed `rewrite` that it tries.
- `cargo test -p cli --test combine`: a file with one `combine` rule beside complete selection rules, for each command. Tests in `crates/harness` and `crates/cli/tests/search.rs` do the same for a run and for the result of a search.
- `cargo test -p rules --test flags_by_operator`: on Lanai, a load with an operator that reads no flag needs no earlier instruction that sets one, and a load with `addc` is refused without it. With a wrong list, the prover alone refuses it too. But if an instruction of the rule sets the flag, only the random tester notices that nothing keeps the two together. `cargo test -p model` compares the list for all eight ISAs with the solver.
- `cargo test -p rules --test given`: instructions that run on [given values](harnesses.md), with flags, memory, jumps and cases that the manual does not define.
- `cargo test -p rules --test outline`: which left sides fit a [pattern for a group of rules](#patterns-for-a-group-of-rules), and what two patterns have in common. It compares many small patterns with many left sides.
- `cargo test -p cli --test text`: every hand-written rule that is written as text and read again is the same.
- `cargo test -p cli --test fits`: which numbers an operand can hold is decided in two ways. `select.rs` does it for known constants, and `fits.rs` for unknown ones, as an expression for the solver. The test compares both for every operand of every ISA.
- `vb check-rules ISA FILE`: tests the rules of a file on random inputs, and lists what [no rule covers](work-list.md). It also names the rules whose result the compiler never puts in the [stack pointer](prover.md#the-stack-pointer-between-two-instructions).

## Known gaps

- The random tester uses only values in the stack pointer that it can have between two functions: aligned addresses, and where calls push the return address, as on Lanai, also addresses that are the pushed bytes below one, for half of the inputs. A rule may not rely on that, and the prover refuses one that does.
- A rule can use an instruction that needs two different registers for operands that it only reads only with two different fixed registers. LLVM cannot keep two values apart, because both can be the same one. The rule check names the two operands. No known ISA has such an instruction. [Decision](decisions.md#rule-files-).
