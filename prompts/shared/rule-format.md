A submission has one or more rules, with an empty line between them. A rule looks like this:

```
select add_constant
  (add $a #c)                 ; gMIR: the operation that the rule replaces
  ADDI rd=$dst ra=$a imm=c    ; assembly of your CPU: the instruction that replaces it
```

- `select NAME` starts a rule that gives instructions, one on each line.
- `rewrite NAME` starts a rule that gives one replacement made of other operations, which need rules of their own. Rewrites must not lead back to each other without an end.
- Prefer `select` if you can write the instructions directly. Use `rewrite` if the CPU has no instruction for the operation, but other operations can express it.
- A name has letters, digits, `_` and `.`, and does not begin with a digit. No two rules of the run have the same name, but a rule can keep the name of the one that it replaces.
- The first line after it is the pattern: the operation that the rule carries out.
- `if CONDITION` may follow on the next line. The rule applies only if the condition is not 0. It can use the constants of the pattern, but no registers.
- `$dst` is the register for the result. `(add sp #c) -> sp` puts the result in a fixed register instead, here the stack pointer.
- Each name is written only once, also `$dst`. Use a new name for each value in between, even if you do not need the old one any more.
- `;` starts a comment.
- A line has at most 500 words and symbols.
- A rule has at most 50 instructions and 100 characters in its name.

## Patterns

{{patterns}}

## Operations

All values have 32 bits. The last column says when an operation is undefined:

- **Result:** the result can be anything, but the instructions must not trap or write to memory.
- **Behavior:** programs never do this, so the instructions can do anything.

{{operations}}

## Instructions

{{instructions}}

## What the tool does by itself

- **Ranges.** A rule applies only if every number fits its operand. So you need no condition for the range of a constant. Several rules for the same operation are normal. The compiler takes the rules that write the whole expression with the fewest cycles, then the fewest overwritten operands, then the fewest additional registers, then the fewest bytes, then the fewest changed flags. After that, it takes the rule with the largest pattern, then the most specific one, then the oldest. An operand is overwritten if an instruction replaces a value from before the rule, as in `$a -> $dst`. If the program still needs the value, a copy is necessary. Values that the rule made itself, such as `$t`, do not count. A `rewrite` costs as much as the best way to write its result. So a rule for a larger pattern is mostly useful only if it saves cycles, registers or bytes compared with separate rules.
- **Order of operands.** The compiler also tries `(add $b $a)` for `(add $a $b)`, and `a > b` for `b < a`. One rule is enough for both.
- **Changed flags.** If an instruction also changes flags or other registers, the tool knows it, and you do not have to write it.
- **Copies.** If an instruction overwrites a value that is still needed, the compiler copies the value first. For this, some rule must copy the register and change no other register. The copy may change flags, except between the instructions of a rule that uses flags or branches. If it is missing, the submission is refused and says so. You can add that rule in the same submission.
- **Delay slots.** If your CPU still runs the instruction after a jump before it jumps, the compiler fills that place. Your rule ends with the jump.
- **Warnings.** An answer can warn that a rule is never used, and why. That is no error, but the rule has no effect. Remove it, or add what the warning says is missing.
- **Comparisons.** A comparison or a `select` without a rule still works: the compiler can turn the condition around (`a != b ? x : y` is `a == b ? y : x`) and use a rule for that, or use a branch around a copy. It also does this instead of using your rule if it costs less.

## Limits

- An instruction with an effect that the ISA description does not explain cannot be used. `find_instructions` says which ones these are.
- A register always has the same value only if the first message says so. The prover assumes any value for all others.
- A rule can read a flag only after one of its own instructions wrote it.
- Only a rule for `branch` can jump, and only with its last instruction.
- **Rules for stack frames can need at most {{frame values}} new values at once.** {{which frame rules}} The compiler often has no free register there, and only {{frame values}} places to save one. A new value is a name such as `$t` that your instructions pass from one to the next, and also a constant that a rule needs in a register. The values of all rules for one access count together, also a copy of the stack pointer. In a store, read the stored register as late as possible: while new values are in use after its last read, it counts as one more.{{too many values}}

# Examples

These rules are for another ISA. Its instructions are not yours, even if a name is the same. They show the format.

A constant. If the lower half is 0, one instruction is enough. The more specific rule goes first by itself:

```
select constant_high
  (value #c)
  if (c & 0xffff) == 0
  LUI rd=$dst imm=zext(c >> 16, 16)

select constant
  (value #c)
  LUI rd=$high imm=zext(c >> 16, 16)
  ORI rd=$dst ra=$high imm=c & 0xffff
```

The address of a symbol. `reloc` names the part of the address that the linker writes into the operand. `$high` is a value that one instruction passes to the next:

```
select symbol
  (value @s)
  LUI rd=$high imm=reloc("%hi", @s)
  ORI rd=$dst ra=$high imm=reloc("%lo", @s)
```

A load with an offset. `(add $a #c)` also matches an address without an addition, with `c` = 0. So this one rule is enough, if the operand can be 0:

```
select load32
  (load32 (add $a #c))
  LW rd=$dst imm=c ra=$a
```

An ISA without an instruction for the operation. The replacement uses operations that have rules of their own:

```
rewrite sext8
  (sext8 $a)
  (shrs (shl $a 24) 24)
```

A rewrite can calculate a constant. This CPU can only rotate to the right:

```
rewrite rotl_constant
  (rotl $a #c)
  (rotr $a #((32 - c) & 31))
```

A branch that passes flags from one instruction to the next:

```
select branch_lts
  (branch (lts $a $b) @l)
  CMP ra=$a rb=$b
  BLT target=@l
```
