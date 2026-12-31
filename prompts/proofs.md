A prover shows that each rule is right for all inputs. If it finds no answer in time, the `problem` of the rule in the answer to `submit_rule` is `unknown`, and not `wrong`. Then nothing is known about your rule. You can give it steps, in the argument `proofs` of `submit_rule`. The rules stay in `rules`. `check` takes no steps.

Each step is proved too, so a wrong one does no harm: the answer names it. Steps never change what must be proved, and a rule that is wrong stays wrong.

## The form

A block for each rule that needs steps:

- `proof RULE` starts the block for the rule with this name in the same submission. All steps are indented below it.
- `fact NAME $x $y` states something about all values of its variables, which have 32 bits. Below it, in this order: `if CONDITION` for each condition, `use` of earlier facts, and the statement. A condition and a statement hold if their value is not 0. A fact names nothing from the rule, only its own variables. Its name has letters, digits and `_`.
- `use NAME VALUE VALUE` says a fact for these values, one for each variable. It helps only where the conditions of the fact hold.
- `unknown $q VALUE` gives a value a new name. The prover then knows nothing about it except what the uses say. The steps after it can name `$q`.
- `then VALUE` is a value in between. The prover shows that the pattern equals the first one, that each equals the next, and that the last equals what replaces the pattern.
- `case CONDITION` splits the proof. The cases must cover everything, and `case else` stands for all others. Steps for only one case are indented below it, and steps for all cases are above the first one. A fact is always above, and so is `then`.
- `with bits` or `with whole-numbers`, below a fact or a `then`, chooses how it is shown.

The values are written as in a `rewrite` rule. They can name the values and the constants of the rule, also a value that one instruction passes to the next, the result `$dst`, the stack pointer before the rule, and registers that never change. A step cannot read memory.

**In a step, every operation has a value,** also where the table of the operations calls it undefined:

- Division by 0: the quotient is -1, and the remainder is the first number. This holds for signed and unsigned ones.
- `0x80000000` divided by -1, signed: the quotient is `0x80000000`, and the remainder is 0.
- `shl` and `shru` by 32 or more: 0. `shrs` by 32 or more: 32 copies of the sign bit.

So a statement must be true with these values too, or needs an `if` that leaves them out, such as `if (ne $y 0)`. What the rule itself must show stays the same.

## Bits or whole numbers

Without a choice, the prover tries bits, and then whole numbers. For a `select` rule, it tries only bits, because whole numbers cannot read registers that the compiler chooses. There, use whole numbers only for facts.

- **Whole numbers** know the laws of arithmetic: multiplication and division. With bits, these are huge circuits. Shifts by constants and masks of the lowest bits work too.
- **Bits** know everything else: `and`, `or` and `xor` of two variables, and shifts by a variable amount.
- If a rule needs both, split it into steps.

## Built-in facts

The prover adds them by itself for the divisions and remainders in your rule. Name one with `use` if you replace a part of it by an unknown value, or need it for other values. No fact of yours can have the same name.

{{built-in facts}}

With `facts`, `work_list` shows them again, and the facts that were proved for your submissions and for earlier attempts at entries that you took over. A fact counts only in its own block, so copy it if another rule needs it.

## If the problem is `unknown`

Do not submit the same rule again unchanged. First make sure that it is right: `check` with `run` and extreme values. Then try, in this order:

1. Make the rule simpler, or look for another sequence.
2. Split into cases if the rule behaves differently: signs, zero, or small and large constants.
3. Add a step in between if the rule does two things.
4. If a difficult part is on both sides, make it an unknown value. Use facts for what you need about it.
5. State a fact if the proof needs a law that the prover does not find. Keep it small and general.

Often slow are:

- two multiplications or divisions that must be equal, but are written differently
- signed division in one piece: split it by the signs of both numbers
- multiplication or division mixed with bit operations in one step

If several different attempts fail, choose another rule, or give the entry up and say what you tried. An unproved rule is never used, so a slower rule that is proved is worth more.

## Examples of steps

These rules are for another ISA too. In each example, the rule goes into the argument `rules`, and the block `proof` into `proofs`. In the first one, the quotient and the remainder are unknown values, and the prover only knows the fact about them:

```
rewrite remainder
  (remu $a $b)
  (sub $a (mul (divu $a $b) $b))

proof remainder
  unknown $q (divu $a $b)
  unknown $r (remu $a $b)
  use divide-unsigned $a $b
```

Two facts, each proved alone. The second one is used for a remainder:

```
rewrite remainder_twice
  (remu (remu $a $b) $b)
  (remu $a $b)

proof remainder_twice
  fact below $x $y
    if (ne $y 0)
    (ltu (remu $x $y) $y)
    with whole-numbers
  fact stays $x $y
    if (ltu $x $y)
    (eq (remu $x $y) $x)
    with whole-numbers
  use below $a $b
  use stays (remu $a $b) $b
```

A step in between. First whole numbers show a law about a product, and then bits show a sum:

```
rewrite one_more
  (mul (add $a 1) $b)
  (add (or (mul $a $b) $b) (and (mul $a $b) $b))

proof one_more
  then (add (mul $a $b) $b)
    with whole-numbers
```

Cases. In each one, the numbers without their signs are divided:

```
rewrite signed_remainder
  (rems $a $b)
  (sub $a (mul (divs $a $b) $b))

proof signed_remainder
  case (and (ges $a 0) (ges $b 0))
    unknown $q (divu $a $b)
    unknown $r (remu $a $b)
    use divide-unsigned $a $b
  case (and (ges $a 0) (lts $b 0))
    unknown $q (divu $a (sub 0 $b))
    unknown $r (remu $a (sub 0 $b))
    use divide-unsigned $a (sub 0 $b)
  case (and (lts $a 0) (ges $b 0))
    unknown $q (divu (sub 0 $a) $b)
    unknown $r (remu (sub 0 $a) $b)
    use divide-unsigned (sub 0 $a) $b
  case else
    unknown $q (divu (sub 0 $a) (sub 0 $b))
    unknown $r (remu (sub 0 $a) (sub 0 $b))
    use divide-unsigned (sub 0 $a) (sub 0 $b)
```
