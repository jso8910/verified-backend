# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q169. Should the compiler mark flags that nobody reads as `dead`?

**What waits:** the new order of the rules (second part of point 9), since 21:10 on 29 December 2026. The rest of that part continues.

You decided that [flags come only after the size](decisions.md#rules-that-change-less), because no flag passes a value from one rule to another. You wanted to hear it first if code after instruction selection does profit from free flags. **It does: three passes of LLVM.** None of them needs the flags. They only cannot see that nobody reads them, because our compiler never marks them as `dead`.

| Pass | What it no longer does with an instruction that writes flags | Checked in LLVM 23.1.7 |
|---|---|---|
| MachineLICM | move a calculation out of a loop | `MachineLoopInfo.cpp:264`: "A def that isn't dead can't be moved" |
| MachineSink | move a calculation to the branch that needs it | `MachineSink.cpp:1439` |
| MachineCSE | remove a repeated calculation, unless the flags are overwritten soon after | `MachineCSE.cpp:320`, read only by the agent |

Tested by the agent: in a small loop, `toymin` moves an addition out of the loop. `toyflags`, whose arithmetic writes flags, leaves it inside. In Embench at -O2, LLVM moved 5608 instructions to a branch on `toymin` and 234 on `toyflags`. The two ISAs also differ in other ways, so the flags do not explain all of this. How much slower the programs get was not measured.

- **a. Mark them, and keep the decided order (recommended).** Directly after a rule is applied, each flag that no later instruction of the same rule reads is marked as `dead`. LLVM's older instruction selector does the same (`InstrEmitter.cpp:1218`). Then the reason for the order also holds for these passes, and all code on ISAs with flags may get better, whatever the order is. It is a small change of the C++ templates, not tried yet. A wrong mark could give a wrong program, so it gets its own tests, deliberate mistakes, `mc` on ISAs with flags, and a measurement before and after. It becomes a step of its own, before the new order.
- **b. Keep the order, and change nothing else.** The compiler may then take a shorter instruction that stays in a loop.
- **c. Flags before the size:** cost, additional registers, flags, size. This does not help rules that have no other choice, such as all arithmetic of `toyflags`.

The next one is Q170.
