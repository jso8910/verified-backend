# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

Q126 to Q129 are about C features and options that have no effect today, although [nothing may be ignored silently](decisions.md#c-features-that-are-refused) if that could change what the program does or what the user asked for. An agent compiled about 780 small cases with and without a feature, for RV32IM and OpenRISC, and compared the assembly. It chose the list by hand, so something can be missing. The coordinator repeated the cases that have a ✓.

All four block only these parts of the clear errors (point 12 of phase A).

### Q126. Which features without any effect become an error?

Our backend can see these ten, so an error is possible without a change of `llvm/fixed.patch`. Today, there is no message at all.

| | Feature | What happens today |
|---|---|---|
| 1 | The attribute `zero_call_used_regs` ✓ (security) | Registers are not cleared |
| 2 | `-mspeculative-load-hardening` ✓ (security) | No protection |
| 3 | `-fsplit-stack` ✓ | No check of the stack, but the object file claims it |
| 4 | `-fsanitize=safe-stack` (security) | The code reads a thread-local variable as if it were a normal one |
| 5 | `-mregparm=3` ✓ | Arguments stay where they were |
| 6 | `-mstack-alignment=16` | No effect in the examples |
| 7 | `-mstackrealign` ✓ | No effect in most examples. One larger one changed, and nobody knows why yet |
| 8 | The attribute `target("...")` | No effect, whatever the text says |
| 9 | `-funwind-tables`, `-fasynchronous-unwind-tables`, `-fexceptions` ✓ | No tables. `cleanup` variables would not be cleaned up if something unwinds the stack |
| 10 | `-fms-hotpatch` | No effect |

- **a. An error for all ten (recommended).** This is what your rule says. One disadvantage: some build systems always pass `-fexceptions` or `-funwind-tables`, also for C, and would then need a change.
- **b. An error for 1 to 5, 8 and 10, and a warning for 6, 7 and 9.** Such builds keep working, but this is an exception to the rule.

The agent builds an error for 4 in any case, because thread-local variables are [refused](unsupported.md) already.

### Q127. What about options that Clang itself drops without a message?

Clang drops these before our code sees them: `-pg` ✓ (profiling), and options that it accepts and ignores for every target, such as `-fstack-check` ✓, `-fnon-call-exceptions` and `-fprofile`. An error would need a change of `llvm/fixed.patch`.

- **a. [Unsupported](unsupported.md) lists them as silently ignored by Clang (recommended).** This is an exception to your rule, so it needs your approval.
- **b. Change the patch,** only for `-pg` and `-fstack-check`, or for all.

### Q128. Is a warning by Clang enough?

Clang warns about these and ignores them:

- `-fstack-clash-protection` ✓, `-mretpoline` ✓, `-mlvi-hardening` and `-mexecute-only`, which are for security, and `-msoft-float` and `-mtune`
- unknown attributes, such as `interrupt` ✓. The function is then compiled as a normal one, and would not work as an interrupt handler.
- other calling conventions, unknown pragmas, and settings for the rounding and the exceptions of floating point

- **a. Yes, and [Unsupported](unsupported.md) lists them (recommended).** Nothing is silent, and `-Werror` makes them errors.
- **b. An error for the security options and for `interrupt`.** This would fit the error for `-fstack-protector`. The options need a change of `llvm/fixed.patch`. Whether the attribute needs one too is not checked.

### Q129. May these be ignored, with a reason in the documentation?

- `-mno-red-zone`: we have no red zone, so it is always fulfilled.
- `-mstack-probe-size` and `-mno-stack-arg-probe`: they only change checks that nothing switches on.
- `-mrecip` and `-fdenormal-fp-math`: they only permit something.
- `-mrelax-all`, and `-fforce-dwarf-frame` without debug information.
- Hints for loops, such as `ivdep` and `clang loop pipeline`, and prefetching.

The agent's reasons were not checked again.

- **a. Yes, each with its reason (recommended).**
- **b. Some of them become an error or a warning.** Please say which.

The next one is Q130.
