# Assembly parser cases

`scripts/e2e.sh ISA mc` checks these files with `llvm-mc`.

- `ISA.same`: `A => B` means that the statements A and B give the same bytes.
- `ISA.refused`: `A => MESSAGE` means that statement A gives an error with this text.
