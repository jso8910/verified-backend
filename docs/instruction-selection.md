# Instruction selection

**State: built**, except for combining rules of the LLM and choosing by cost. The C++ is in `crates/emit/templates`.

## What it does

It turns LLVM's intermediate language into instructions of the target, with the [rules](rules.md) of the ISA. It uses GlobalISel, LLVM's newer system for this.

## How it works

LLVM runs these passes on each function:

| Pass | Whose code | What it does |
|---|---|---|
| IR translation | LLVM, with our `CallLowering.cpp` | Turns IR into generic operations such as `G_ADD` |
| Combining, first time | LLVM's rules, listed in `Combiner.td` | Improves the operations. Not with `-O0`. |
| Legalization | LLVM, directed by our `LegalizerInfo.cpp` | Rewrites operations until the target can do all that are left |
| Combining, second time | LLVM's rules, a shorter list | Cleans up. Not with `-O0`. |
| Register bank selection | Our `RegisterBankInfo.cpp` | Puts every value in the only bank |
| Selection | Our `InstructionSelector.cpp` and `Rules.cpp` | Chooses instructions by the rules |

### Legalization

After it, every value has 32 bits, and every operation either has a rule or can be written with others that do. `LegalizerInfo.cpp` asks `RuleSelector::covers` whether there is a rule. If not, LLVM's code rewrites the operation into others, or calls a function of compiler-rt. For example, an ISA without a rule for `mul` gets a library call, and one without a rule for `rotr` gets shifts. This holds for [every operation](work-list.md#the-catalogue) that LLVM can make for 32-bit integers, and one table in `Rules.inc` pairs LLVM's operations with those of the rules.

Loads and stores that are too large or not aligned enough are split by our own code, because LLVM's version refuses or miscompiles big-endian ones.

### Applying rules

`InstructionSelector.cpp` builds a small tree for each operation, with the operations that calculate its operands. `Rules.cpp` compares it with the patterns in `Rules.inc`, and inserts the instructions of the first rule that fits.

- **Order.** The generator sorts the rules: the largest pattern first, then the most specific, then `select` before `rewrite`, then the fewest bytes, then the order in the file. Choosing by cost will [replace this](harnesses.md#costs).
- **What fits.** The condition must hold, every number must fit its operand, and the ISA must allow the instruction with these numbers. If registers are already known, as after register allocation, those that must differ must do so, and no instruction of the rule may overwrite a value that it still needs. Otherwise the next rule is tried. For example, a rule that writes its result before it last reads the operand cannot move the stack pointer directly. The matcher also tries both orders of operands that commute, and swapped comparisons.
- **What has no register yet.** A constant that fits no rule is first put into a register. Values between the instructions of a rule get new virtual registers.
- **What must stay together.** A branch, or a rule that passes a value in flags or a fixed register, becomes one pseudo-instruction. It is expanded after register allocation.
- **What no rule covers.** A comparison or `select` without a rule becomes a branch. Otherwise the compiler reports an error. It never falls back to another way of selecting.

- **Copies of the stack pointer** are selected with rules too (provisional, [question 52](questions.md)). LLVM's own `COPY` can get any register, but perhaps no instruction can copy the stack pointer to or from each of them. The instruction of a rule limits the choice. All other copies stay LLVM's until registers are allocated.

Stack frames, spills and copies use the same class, `RuleSelector`, later in the compiler. See [calls and frames](calls-and-frames.md).

[Decisions](decisions.md#applying-rules-) has the details, and [differences](llvm-differences.md#why-not-tablegens-matcher) the reasons for not using TableGen's matcher.

## What is trusted

The matcher, the legalizer's choices and all of LLVM. They are tested, not proved. A proof of a rule says nothing about whether the matcher applies it correctly.

## How to test

`scripts/e2e.sh ISA mc` runs these tests, in `crates/cli/tests/mc`:

| Test | What it checks |
|---|---|
| `selection` | Random functions in LLVM IR, run in the simulator. The same calculations in Rust give the expected results. Some keep more products alive than there are registers, with three of LLVM's register allocators, and must reach every instruction of the rules whose registers must differ. |
| `special_operations` | [Special integer operations](work-list.md#the-catalogue), such as counting zeros, with special and random operands. The meanings in `crates/rules` give the expected results. An operation must stay after the legalizer exactly if there is a rule. For OpenRISC and Lanai, C code must use the instructions of the rules. |
| `fixed_point` | Fixed-point operations, which have no rules: [two give the right results, and the others are errors](work-list.md#the-catalogue) |
| `rule_constants` | For every rule and many constants, that the C++ and the Rust code agree on whether it applies and which numbers its instructions get |
| `combining` | Operations that LLVM's combining rules should replace |
| `unsupported_features` | That unsupported code is an error |
| `c_programs`, `embench` | Whole programs. See [testing](testing.md). |
