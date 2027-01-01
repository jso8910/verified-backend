# Assembly parser cases

`scripts/e2e.sh ISA mc` checks these files with `llvm-mc`.

- `ISA.same`: `A => B` means that the statements A and B give the same bytes.
- `ISA.refused`: `A => MESSAGE` means that statement A gives an error with this text.
- `ISA.limits`: `QUESTION => A` means that statement A does what the question is about, with
  the number `{}`, or its opposite `{-}`. The assembler must accept one of the statements of a
  question exactly for the numbers that the backend tells LLVM. `load2` is the offset of a
  load of two bytes, and `load2.shift` is how far its second register is shifted.
