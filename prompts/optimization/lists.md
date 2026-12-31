An area has a list of entries that says which rules belong to it. An entry is a pattern with `_` for anything and `#_` for a constant, and at most two operations inside each other, such as `(mul _ #_)`, `(add _ (shl _ #_))` or `(add _ _)`.

- A rule belongs to an entry if its left side fits it, also with swapped operands where their order does not matter. `(gtu $b $a)` fits `(ltu _ _)` too, because both compare the same. A number in a rule fits `#_`, and a symbol only `_`.
- If a rule fits several entries, the most specific one counts. So `(add _ (shl _ #_))` comes before `(add _ _)`.
- A list cannot name a certain number, the size of a constant, a symbol, a fixed register, two equal operands or the condition of a rule.
