# Instruction selection

**State: built**, except for choosing among combining rules of the LLM and comparing the cost of whole expressions. Between rules that cover the same, [the cycles count](#applying-rules). The C++ is in `crates/emit/templates`.

## What it does

It turns LLVM's intermediate language into instructions of the target, with the [rules](rules.md) of the ISA. It uses GlobalISel, LLVM's newer system for this.

## How it works

LLVM runs these passes on each function:

| Pass | Whose code | What it does |
|---|---|---|
| IR translation | LLVM, with our `CallLowering.cpp` | Turns IR into generic operations such as `G_ADD` |
| Combining, first time | LLVM's rules, listed in `Combiner.td` | Improves the operations. Not with `-O0`. |
| Moving constants | LLVM's `Localizer`, directed by `shouldLocalize` in our `TargetLowering.cpp` | Puts [constants beside their uses](#constants-that-are-calculated-again). Not with `-O0`. |
| Legalization | LLVM, directed by our `LegalizerInfo.cpp` | Rewrites operations until the target can do all that are left |
| Combining, second time | LLVM's rules, a shorter list, then [our `combine` rules](#combine-rules) | Cleans up, and applies the rules of the LLM. Not with `-O0`. |
| Register bank selection | Our `RegisterBankInfo.cpp` | Puts every value in the only bank |
| Selection | Our `InstructionSelector.cpp` and `Rules.cpp` | Chooses instructions by the rules |

### Legalization

After it, every value has 32 bits, and every operation either has a rule or can be written with others that do. `LegalizerInfo.cpp` asks `RuleSelector::covers` whether there is a rule. If not, LLVM's code rewrites the operation into others, or calls a function of compiler-rt. For example, an ISA without a rule for `mul` gets a library call, and one without a rule for `rotr` gets shifts. This holds for [every operation](work-list.md#the-catalogue) that LLVM can make for 32-bit integers, and one table in `Rules.inc` pairs LLVM's operations with those of the rules.

Loads and stores that are too large or not aligned enough are split by our own code, because LLVM's version refuses or miscompiles big-endian ones. Some of them also extend after a load or truncate before a store. If the memory has more than 32 bits, that becomes an operation of its own first.

**Vectors.** LLVM copies some structures as one vector, also in plain C. An example is a structure of five `int` with a `volatile` member. Our code loads and stores each element on its own, so a `volatile` member is accessed once and with its own size, if it is aligned and has at most 4 bytes. The other operations that such copies need are choosing between two vectors, moving elements and changing the type. They work on elements too. LLVM 23 can split vectors itself, but reverses the elements on big-endian ISAs. Its [pull request 256195](https://github.com/llvm/llvm-project/pull/256195) has fixed that for loads and stores. Calculations with vectors do not come from plain C. They are errors that name the operation and the function.

**Alignment on the stack.** LLVM often chooses the alignment of a local variable itself, and it must not choose more than the stack has. So the data layout says that a vector is aligned like its elements. If the stack is aligned to less than 8 bytes, as on OpenRISC, it also says that LLVM should prefer that alignment for structures. [Both are decisions](decisions.md#applying-rules-). If the program itself asks for more than the stack has, it is an error.

**Hints and debug information.** A prefetch disappears, but its operands are still calculated. With `-g`, the compiler gives a warning and [writes no debug information](unsupported.md#debug-information). The descriptions of variables and the lines of the instructions disappear before instruction selection, so [the code is the same](unsupported.md#debug-information) as without `-g`. Errors that are found later cannot name the line of the operation. Some name that of the function, and so does `-fstack-usage` with `-g`. The warning about a call to a function with the attribute `warning` still does, because Clang writes the line at the call. Support for debug information has to change this.

### Errors

A compiler makes two kinds of errors, and `Unsupported.cpp` and `InternalError.cpp` are the only places that write them:

- **The program uses something that is [not supported](unsupported.md#c-features).** This is a normal error, like one about syntax. The compiler reports it and goes on with any code, because LLVM's fatal errors would look like a crash of Clang. LLVM writes no output after an error.
- **The compiler has a mistake.** `internalError` says what happened and in which function, that this is a bug in the compiler backend and not in the program, that no output was written, and where to report it. It names the target and both versions. Nothing is sent. LLVM prints its own message for a crash too, with the same address: both come from `crates/emit/bug-report-url.txt`, which `scripts/build-llvm.sh` gives to LLVM.

Most unsupported features are found by `checkFeatures`, which looks at LLVM's IR before instructions are chosen. Only these errors can name [a line of the source](decisions.md#line-numbers-and-debug-information). If there is one, the function is not compiled further, because later errors would only be consequences. Errors of later passes name the operation and the function, and the file if it is known.

GlobalISel runs in the mode in which it does not stop at an operation that it cannot do. Each of its passes is wrapped in `Reporting`, which turns the reason into an error that names the operation. If the reason is not an operation, it is an internal error. LLVM then empties the function, and `StandIn` gives it a body that the later passes accept. It is never written.

`assert` and `llvm_unreachable` in the templates are for mistakes of ours that a program should not reach. They end in LLVM's message for a crash, which has the same address.

### Applying rules

For each operation, `Operations.cpp` builds a small tree with the operations that calculate its operands, and `InstructionSelector.cpp` asks for it. `Rules.cpp` compares it with the patterns in `Rules.inc`, looks for [the cheapest way to write the whole tree](instruction-costs.md#the-cheapest-way-to-write-an-expression), and inserts its instructions.

- **Order.** Each way starts with a rule for the outermost operation, and needs other rules for the values that this rule does not calculate itself. The best way is the first one in this order ([decision](decisions.md#choosing-by-the-cost-of-whole-expressions)). Points 1 to 5 are sums over all rules of the way, and each criterion counts only if all before it are equal:
  1. [fewest cycles](instruction-costs.md)
  2. fewest operands that an instruction of the rule replaces, as in `$a -> $dst`. If the program still needs such a value, LLVM has to copy it ([decision](decisions.md#rules-that-change-less)). Each value from before the rule counts once. It also counts where the copy is always there: a fixed register with its old value, a result that must be in another register (`$a -> r5`), and an operand of a pseudo-instruction that our own code copies (Q593, 1 January 2027). It counts even if the value comes from another rule of the same way and nobody else needs it. `Rule::overwritten` in `crates/rules/src/registers.rs` calculates this.
  3. fewest additional registers at the same time, besides the operands and the result. Values that take the place of each other need one together, and none if the result can be in the same register. Two values share no register if both are needed at once, if an instruction needs them to be different, or if no register fits both. A value never takes the place of an operand. Each fixed register that is overwritten counts as one, without flags. `Registers::additional` in `crates/rules/src/registers.rs` calculates this. If the ISA wants a result to differ from one operand, as in ARM's `MUL`, it counts as different from all that the instruction only reads, because LLVM can only keep it apart from all ([decision](decisions.md#choosing-by-the-cost-of-whole-expressions)). For a pseudo-instruction, it counts what LLVM reserves, from `Pseudo` in `crates/rules/src/pseudo.rs`. There, only a value that replaces another one in the same operand shares its register.
  4. fewest bytes, with 4 for each word near the code (`pool`) that the rule loads, even if several loads share one
  5. fewest changed flags. A flag is a register with one bit.
  6. most operations, constants and symbols of the program that the outermost rule covers, then most fixed values and registers in it
  7. the order of the file, also for the outermost rule

  `RuleCost` in `crates/rules/src/cost.rs` has these numbers for a rule or a way. The generator sorts the rules by it, and writes the numbers into the compiler's table. [The work list](work-list.md) uses it too, so it predicts the same choices. `cargo test -p rules --test rules` compares two rules for each criterion.
- **A `rewrite`** costs as much as the best way for its result. It does not count if it leads back to an operation around it, if more than 20 are inside each other, or if no rule can write its result.
- **Each question is answered once.** The search remembers the best way for an operation and uses it again, `cheapest` in `Rules.cpp` and in `cheapest.rs`. There are three cases, by what the answer depended on:
  - **Nothing around the operation:** it counts everywhere, if the rewrites that it needs still fit below the limit.
  - **The limit for rewrites:** it counts only inside equally many rewrites.
  - **An operation around it, to which a way led back:** it counts only inside equally many rewrites, and if exactly the same operations are open. Their order does not matter, but for each one it matters whether its last resorts are open too. Without this case, the rules of one run for rv32im needed 923,100 steps for one expression of `tests/c`, because of three rewrites of a `select` in circles. Now 3,371 steps are enough for each (measured on 2 January 2027).

  A remembered answer also says which open operations it led back to. So the operations around it depend on the same as after a new search. After a limit of steps or depth, no such answer is remembered.
- **A cost above 32 bits** does not count either, and the compiler takes another way. The work list is stricter: it leaves the entry undecided.
- **How much is one tree.** `Operations.cpp` reads four operations below the outermost one (`MaxDepth`). Constants do not count, and neither do casts between pointer and number, which need no instruction ([decision](decisions.md#details-of-the-pass-for-combine-rules)). So a constant below the last operation is still a constant. Any other deeper value is in a register for the search, and costs nothing. This includes an undefined value (`G_IMPLICIT_DEF`), although selection makes it a constant 0.
- **A limit of steps.** After 1,000,000 steps, the search follows no more rewrites and compares nothing further, but still looks for a rule with instructions for each operation that has none yet. Our tests [fail](testing.md#random-mixes-of-rules) if they reach it.
  - **Then it searches again from the start,** with at most 1, then 2, then 4 rewrites inside each other, each time with new steps ([decision](decisions.md#choosing-by-the-cost-of-whole-expressions)). The cheapest way of all four searches wins, and the first one if two cost the same. The reason: rewrites are tried first, because they cost nothing themselves. With `a - b` as `a + ~b + 1` and `a + b` as `a - (0 - b)`, the first search ends before it tries the rule for `add`, and its best way for `a + b` on toymin has 13 instructions. With at most one rewrite, it finds the single instruction.
  - The limit of 20 rewrites does not start these searches.
- **A limit of depth.** The search calls itself for each operation inside another one. At more than 200 of them, it stops in the same way and searches again in the same way, because its stack could become full. One takes up to 5 KB (the sum of its stack frames, measured on 2 January 2027), and our rules need at most 41 (measured on 31 December 2026).
- **A larger expression can reach a limit** where each of its operations alone does not: 20 rewrites, the steps or the depth. If there is then no way for it, the compiler searches for the outermost operation alone, with all of its operands in registers, also constants ([decision](decisions.md#choosing-by-the-cost-of-whole-expressions)). This is what [the work list](work-list.md) looks at, so there is a way if the operation is covered. LLVM selects the operands afterwards, and each of them can be split again in the same way. The instructions can be slower than the best ones. The tool does not predict this search: `vb work-list` only answers for single operations.
- **After register allocation,** few registers are free, and the instructions for a stack frame can cost a place on the stack for each new value:
  - If a frame access has a way without a new register, the best one of these is taken, even if another one is cheaper.
  - If the search finds no way with the free registers, it searches again, and then the way that leaves most registers free wins.
- **What fits.** The condition must hold, every number must fit its operand, and the ISA must allow the instruction with these numbers. If registers are already known, as after register allocation, those that must differ must do so, and no instruction of the rule may overwrite a value that it still needs. For example, a rule that writes its result before it last reads the operand cannot move the stack pointer directly. Values that share an operand of a pseudo-instruction are one register from the beginning, so all of these checks see the register that is used. The matcher also tries both orders of operands that commute, and swapped comparisons.
- **What has no register yet.** A constant that fits no rule is first put into a register. Values between the instructions of a rule get new virtual registers.
- **What must stay together.** A branch, or a rule that passes a value in flags or a fixed register, becomes one pseudo-instruction. It is expanded after register allocation. From then on, only rules are used that [change nothing else that is in use](prover.md#what-the-compiler-relies-on-besides-the-proofs), such as flags. Until a branch is expanded, LLVM can turn it around. Then it becomes that of a rule with the opposite condition and otherwise the same pattern, if this rule applies to the constants, can name the registers, and changes no other ones.
- **Rules share a pseudo-instruction** if LLVM would be told exactly the same about both: operands with their registers, which must be equal or different, registers read and written, loads, stores, other effects, delay slots, and whether it is a branch ([decision](decisions.md#harnesses-for-the-llm)). `describe` in `crates/emit/src/rules.rs` compares the whole text of the definition.
  - The instruction has the number of its rule in the table `Rules`, before the constants. In LLVM's machine code text, it is the first number: `P_RULE1 $r_r2, $r_r3, 17, %bb.1` is rule 17.
  - Rules for opposite conditions mostly share one. So when LLVM turns a branch around, often only the number changes. The test `turned_branches` runs such programs.
  - The size comes from the rule, not from LLVM's table.
  - LLVM asks how far a branch reaches without saying which rule it is. The answer is the shortest distance of all rules that share the pseudo-instruction.
- **What nobody reads.** LLVM leaves an instruction where it is if it may write a value that somebody reads, for example an addition in a loop that also writes flags. So each fixed register that an instruction of a rule writes and nobody reads is marked as `dead` ([decision](decisions.md#registers-that-nobody-reads)). Only the result leaves a rule, so a value is read only if a later instruction of the rule reads it before the next write. An instruction that may keep the old value reads it. The result of a rule with `-> REGISTER` is never marked. `Rule::unread_writes` in `crates/rules/src/sequence.rs` calculates this from the model for each instruction, when the compiler is generated. A pseudo-instruction has marks for everything that it changes besides its result, and its instructions get their own when it is expanded. LLVM also makes new branches from old ones, and `insertBranch` marks those. If an instruction can read a flag, but [not with its operator](rules.md#what-the-tool-works-out-itself), its use of the flag is marked as `undef`. Then LLVM needs no value there, and may remove an earlier instruction that only sets the flag.
- **What no rule covers.** A comparison or `select` without a rule becomes a branch, also if nothing can turn the result of the opposite one around. Otherwise the compiler reports an error. It never falls back to another way of selecting.
- **A `select` by a branch** is the pseudo-instruction `P_SELECT` until LLVM's pass `finalize-isel`. There `TargetLowering.cpp` makes the blocks, and searches for the rules of the branch. What this branch compares can need another `select` by a branch, to any depth, and they are replaced at once. It ends, because each one costs less than the one that needs it, by at least a branch and a copy. This does not hold after a limit of the steps or the depth of the search, or with random rules. So more than 1,000 inside each other are an error, and no endless loop ([decision](decisions.md#choosing-by-the-cost-of-whole-expressions), Q669). Right rules could reach this too, if their cheapest way for one branch costs at least as much as 1,000 branches and copies. We know of no such rules, but nothing forbids them.

- **Copies of the stack pointer** are selected with rules too ([decision](decisions.md#applying-rules-)). LLVM's own `COPY` can get any register, but perhaps no instruction can copy the stack pointer to or from each of them. The instruction of a rule limits the choice. All other copies stay LLVM's until registers are allocated.

Stack frames, spills and copies use the same class, `RuleSelector`, later in the compiler. See [calls and frames](calls-and-frames.md).

### Constants that are calculated again

A constant that is needed in several places can stay in a register, or the program can calculate it again. The second way needs no register in between, so fewer values have to be saved on the stack ([decision](decisions.md#undefined-values)). LLVM decides this. The compiler tells it three things, all from the ISA description and the rules:

- **What may be calculated again.** The flag `isReMaterializable` in `Target.td` is for instructions that only calculate one result from their operands. They write no flag and no other register, access no memory, do not read the PC, do not jump and have no undefined case (`depends_on_operands` in `crates/emit/src/description.rs`). The pseudo-instruction of a rule never gets it, because its instructions write a flag or another fixed register. LLVM then only repeats one whose operands are all constant.
- **What is as cheap as a copy.** A constant counts so if one instruction makes it, and no rule that copies a register with one instruction is cheaper, in cycles or bytes (`isCheapConstant` in `Rules.cpp`). LLVM then calculates it again even where a register is free.
- **Which constants move to their uses.** LLVM makes all constants of a function at its start. Its pass `Localizer` moves each one to the blocks that use it, just before the first use. Whole numbers and addresses that are loaded from a word near the code stay where they are, because a load in a loop costs more than a register. `shouldLocalize` asks the same search that later chooses the instructions, so conditions, costs and rewrites count. Of a number with 64 bits, it asks for each half, and the constant stays if one of them is loaded. Floating-point constants always move, also loaded ones: on ARM, whose rules load them, that made the floating-point programs faster and smaller, although a load can then be in a loop ([decision](decisions.md#undefined-values), Q621).

**Addresses in the stack frame** may be calculated again too, and count as cheap as a copy. But their instructions are chosen only when the frame is known. So this holds only if no rule that can take part in such an addition changes anything else (`additions_change_nothing_else` in `crates/emit/src/rules.rs`, which also follows rewrites). On OpenRISC and toyflags, an addition writes flags, so these addresses stay in registers or on the stack.

Two things can make slower code, but not wrong code:

- A frame address far from the stack pointer needs several instructions, and still counts as cheap.
- A constant of several instructions is not one unit. LLVM repeats only those of its instructions that read no register.

### Instructions with undefined cases

After selection, LLVM may move an instruction to where it runs although the program would have skipped it. In a test, it moved Lanai's shift out of a loop that first checks the amount. That is wrong if the ISA's manual [does not define](rules.md#what-the-tool-works-out-itself) the instruction for some values.

So the generator sets LLVM's flag `hasSideEffects` for these instructions, and for pseudo-instructions that contain one ([decision](decisions.md#may-llvm-move-such-instructions)). They are OpenRISC's `l.div` and `l.divu`, Lanai's 27 forms of a shift by a register, and ARM's `ldm` and `stm`, which had it before. An instruction does not count if its undefined cases can never happen, such as five loads and stores of Lanai that shift by a register that is always 0. The price is that LLVM does not move, share or delete them, nor put them into delay slots.

These passes of LLVM 23.1.7 can run an instruction where it did not run before. All of them respect the flag:

| Pass | Where it checks the flag |
|---|---|
| MachineCSE, which also moves two equal instructions before a branch | `isCSECandidate` |
| MachineLICM, which moves instructions out of loops | `isSafeToMove` |
| Early if-conversion and if-conversion. Our targets do not use them | `isSafeToMove` |
| Register allocation, which can repeat a calculation | Only for instructions with another flag, which we never set |

BranchFolding moves an instruction before a branch only if both following blocks start with it, so it runs in any case. MachineSink only moves an instruction to where it runs less often. Tail duplication copies a block only into blocks that always continue there. The schedulers stay inside a block and never cross a call. Our own code for delay slots takes only instructions from right before the jump, which run in any case, and also skips those with the flag.

These tests notice a missing flag:

- `codegen_scaffolding` on Lanai and OpenRISC, for MachineCSE and MachineLICM. MachineCSE never moves an instruction that writes flags. MachineLICM does if they are [marked as dead](#applying-rules), so OpenRISC's divisions need the flag too.
- `checks_before_operations` on Lanai, where a missing flag gives a wrong program.
- Two unit tests in `crates/emit`, for the generated descriptions: `undefined_cases_are_side_effects` for OpenRISC's division, and `keeps_undefined_cases_behind_their_checks` for a pseudo-instruction that contains one.

Check this table again when LLVM changes.

Before selection, LLVM moves operations by its own rules. A division never runs before its check, but a shift can, because LLVM says that only its result is undefined. So a rule must also be harmless [for such inputs](rules.md#known-gaps).

A pseudo-instruction for a stack address, a stack access or a `select` does not have the flag, because its instructions are chosen later. They come from rules for operations that are always defined, so a proof of such a rule must show that no undefined case can happen.

### Undefined values

For LLVM, each use of an undefined value may read something else. A proof gives an operand of a rule one value. So selection puts the constant 0 into a register for each `G_IMPLICIT_DEF` ([decision](decisions.md#undefined-values)). `G_FREEZE` becomes a copy, and all its uses read that one register. This also holds if its operand is the result of an operation that LLVM calls poison, such as a shift by 40: an instruction has written some number to the register.

Selection is late enough, because the combiner that runs after the legalizer still makes new undefined values, and no pass after selection makes one where code runs. This list comes from reading LLVM 23.1.7:

| Passes | Why they make no new undefined value |
|---|---|
| ProcessImplicitDefs, PHI elimination, two-address, copy propagation, expansion of copies, spilling, branch folding | They only pass on one that is there already |
| DetectDeadLanes, RenameIndependentSubregs, live range splitting, the rewriter of virtual registers | Only for parts of registers, which our targets do not have |
| InitUndef | Only for operands that no rule has |
| Register allocation | Only after the error that there are not enough registers |
| Register coalescing | Only for a copy whose source has no value there. **A weak reason:** it depends on LLVM's analysis of live ranges |
| Tail duplication | Only for a block that nothing reaches. **A weak reason:** it depends on how LLVM repairs the values after copying a block |

The tests do not rely on this list. They look for undefined values in the machine code after selection, after register allocation and at the end. Check the list again when LLVM changes, and whether this is still needed once LLVM has a machine instruction `FREEZE`.

### One value, one calculation

If the replacement of a `rewrite` uses a value more than once, `RuleSelector::shareValues` puts it into a register first, and all uses read this register ([decision](decisions.md#one-value-one-calculation)). Otherwise each use could be calculated by another rule. Two proved rules can give different numbers where the result is undefined, as for a shift by 32 or more. This matters also in ordinary code: LLVM writes a 64-bit shift with a `select`, and the side that is not chosen contains such a shift.

If the pattern has a `select`, one use is enough. A `select` can have a defined result although the value that it does not choose is undefined, and the replacement then relies on something like `x & 0`. Another rule that takes `x` into its instructions together with the `&` may give any number there. With `x` in a register, it cannot. No other operation has this property: in `crates/rules/src/tree.rs`, the result of all others is undefined if an operand is.

A constant is not put into a register, because all uses see the same number anyway, and can have it in their instruction.

A `select` rule needs nothing here: each of its operands has one register for the whole rule.

### `combine` rules

`Combiner.cpp` asks `Combines.cpp` about each operation after the legalizer that LLVM's own rules leave as it is ([decision](decisions.md#combining-)). `Operations.cpp` makes the same tree as for selection, `Rules.cpp` compares it with the patterns, and `Combines.cpp` builds LLVM's operations for the replacement. LLVM then looks again at all that changed. So several rules can follow each other.

**A rule applies only where it makes the program cheaper** ([decision](decisions.md#details-of-the-pass-for-combine-rules)): fewer cycles, or as many cycles and fewer bytes. Registers and flags do not count. If several rules fit, or one fits in several ways, the cheapest result wins, then the first in the file. So no rule applies without end, not even `(add (add $a #c) #d)` to `(add $a #(c + d))`, which fits every `a + 5`, because any value counts as the value plus 0.

`StepCosts.cpp` compares what the whole function costs before and after the step, with [the search that selection uses](#applying-rules) for each expression. It builds nothing: `Operations.cpp` reads the program as it would be after the step.

- **The cost of a function** is the sum of its needed expressions: the branches, loads, stores and other instructions that are always there, and each value that one of these reads from a register, and so on. A value costs nothing if every expression that uses it contains it. So a load can contain the addition of its address, and a new operation that no load contains then costs more, although it is cheaper alone.
- **Only what a step touches is priced again.** The pass remembers the price of each value and how many instructions read it, and learns from LLVM's messages what changed. A step changes the prices of the expressions that contain the replaced operation, or an operand that gets more or fewer users: with only one user left, that user can contain it. If these then read other values, those begin or stop to be needed.
- **These expressions are at most 4 operations above** (`MaxDepth` in `Operations.h`), because selection shows a rule at most 4 operations below the outermost one. For a constant it is one more. They can be in other blocks.
- **New operations are those that LLVM's builder really makes** (Q525, 31 December 2026). It calculates with constants, and uses an equal operation or constant of the same block again. That one then has one more user, so an expression that contained it can cost more. LLVM knows only one of several equal operations, so the pass tells it which one the comparison took.
- **Phis, calls and copies** cost the same before and after the step, so they do not count.
- **If a cost is not known before or after the step, there is no step** (31 December 2026, Q515): no rule can write the expression, or the search reached its limit of steps or depth. More than 20 rewrites inside each other are no such limit: the search leaves these ways out, and the cost still counts as known. After a limit, selection takes the best way of [further searches](#applying-rules), but that is only an estimate.

**In one case, a step can make the program more expensive** (accepted: Q518 and Q526, 31 December 2026). It can make it slower, never wrong: the condition of a `select` starts again with 4 operations. A rule that contains the replaced operation in such a condition, and also operations further above, is not seen.

**It can miss a step that would save something** after a limit of the search. Comparing the ways of the further searches would be possible later.

**It can take long** if very many operations use one calculated value, and a step changes for each of them whether another operation can contain that value. Each step then asks again what all of these operations cost, so the time grows with the square of their number. On toyshort, 1,000 of them took 7.6 seconds and 2,000 took 32. Nothing limits this. A value that no other operation can contain, such as an argument, a loaded value or the result of a call, does not cause it.

**The legalizer has run already,** so `vb generate` [refuses a rule that makes an operation without a selection rule](rules.md#combine-rules). [Hidden options](testing.md#random-mixes-of-rules) name the rules to apply, with or without the comparison. In [the random mixes](testing.md#random-mixes-of-rules), the first steps in each function are random and ignore the price.

What differs from selection:

- **One value for all uses.** Each value that the replacement uses more than once, or once if the pattern has a `select`, gets a `G_FREEZE`. A register is not enough, because LLVM's rules still run on the result. Constants need none. Here an undefined value is not the constant 0, so it gets one too.
- **A whole stack address is one value.** Its offset must stay in it, so that the instruction that uses the address can contain it.
- **New operations have no flags** such as `nuw`, because a proof says nothing about them.
- **A value with another use stays,** and is calculated in addition to the replacement.
- **The number of steps has a limit,** because LLVM's rules do not compare costs, and one of them can undo a step of ours: 7 for each operation that the function has when the pass starts, for LLVM's rules and ours together ([decision](decisions.md#combining-)). After that, the function stays as it is, which is right too. Users hear nothing about it, but [our tests fail](testing.md#random-mixes-of-rules). The pass before the legalizer has only LLVM's rules and no limit: if it stopped too early, selection could refuse a function.
- **A branch keeps its target,** and gets another condition.
- **A load or store stays the same access:** its size, its place among the others, and what LLVM knows about it, such as `volatile`. Only its address, its value and the extension of a load change, also for `volatile` ([decision](decisions.md#details-of-the-pass-for-combine-rules)).
- **An access with less alignment than the ISA requires stays as it is.** The legalizer splits such accesses, so none should be left.

### Indexes of vectors

LLVM may read or write an element of a vector before it is clear that the program needs it. The index can be undefined then. LLVM keeps the address inside the vector with an operation such as `index & 3`, but for an undefined operand, a proved rule may give any number there.

So the target's `IRTranslator` puts a `freeze` on each variable index, before LLVM translates the function ([decision](decisions.md#an-undefined-index-of-a-vector)). This is only for `extractelement` and `insertelement`, and not where LLVM can show that the index is defined, as for the parameter of a C function. All other uses of the index read the frozen one too, which saves a copy. LLVM's combining may move or remove the `freeze` later if it can show the same.

[Decisions](decisions.md#applying-rules-) has the details, and [differences](llvm-differences.md#why-not-tablegens-matcher) the reasons for not using TableGen's matcher.

## What is trusted

The matcher, the legalizer's choices and all of LLVM. They are tested, not proved. A proof of a rule says nothing about whether the matcher applies it correctly.

That a constant or address is calculated again is LLVM's work. Nothing about it is proved: neither that LLVM does it only where the result is the same, nor that our flags are right.

## How to test

`scripts/e2e.sh ISA mc` runs these tests, in `crates/cli/tests/mc`:

| Test | What it checks |
|---|---|
| `selection` | Random functions in LLVM IR, run in the simulator. The same calculations in Rust give the expected results. Some keep more products alive than there are registers, with three of LLVM's register allocators, and must reach every instruction of the rules whose registers must differ. On toyshort also a comparison that takes a branch although its opposite has a rule, because this is cheaper. |
| `checks_before_operations` | Loops that check an operand before a division or a shift. The simulator stops at an instruction that the manual does not define. Lanai's rules limit the amount of a shift, so one that LLVM moves is still defined. So the test removes this limit after selection and runs the loops again. Then only the [flag](#instructions-with-undefined-cases) keeps them right. On OpenRISC, a missing flag fails the first loop already: the division's own flags are marked as dead, so LLVM moves it before the check. |
| `applied_combines` | That [`combine` rules](#combine-rules) apply where they should. Most of these rules are wrong, so the results of functions show which one applied, and with which values. They change calculations, branches, loads and stores of all sizes. Also: the number and order of `volatile` accesses, an access with too little alignment, the number of `G_FREEZE`, that new operations have no flags, rules that lead back to each other, to LLVM's or to themselves, the limit of steps, saturating shifts, `-O0` and `-g`. One rule is an ordinary one, which applies without an option. Only toyshort has such rules. |
| `answers_about_combines` | That the prover proves the right ones of these rules, and finds an example against each wrong one. Only toyshort has such rules. |
| `numbers_of_combines` | That the compiler calculates the conditions and constants of `combine` rules like `crates/rules`, at the borders of 32 bits and with larger numbers. Only toyshort has such rules. |
| `constants_again` | In the registers that LLVM chooses, that a constant and a frame address which two calls need are calculated twice. The constant is not if a copy is smaller, as on toymixed. The address is not if a rule for additions or copies changes something else. On ARM, also that a constant is not if its instruction writes flags. |
| `constants_of_loops` | That `Localizer` moves constants of several types into the loop that needs them, except loaded whole numbers and addresses. On toyshort, also a constant for which the first rule that fits loads a word, but the cheapest way does not. |
| `constant_arguments` | That a rule which writes a constant to the register of an argument does not overwrite this argument, if the constant is needed between the arguments of a call. Only toyshort has such a rule. |
| `constant_arguments_selected` | The same just after the selector, so that a mistake there shows up itself. |
| `repeated_constants` | A program that needs many constants and frame addresses at once, also in loops, between comparisons and with odd sizes. It must print the same as on the host, at `-O1`, `-O2` and `-Os`: as usual, with 6 registers, with a large frame, with another register allocator of LLVM, and with each rule for a constant, copy or addition that changes flags. |
| `frame_addresses` | A program that needs the same frame addresses inside of calls with arguments on the stack, and after arrays of variable size. It must print the same as on the host, at four levels, with and without a frame pointer. |
| `undefined_values` | Functions with undefined values and operations whose result is still defined, also with rules that use such a value twice. They must give the right result, and the machine code must have no undefined value. `c_programs` checks the same machine code for all C programs. |
| `codegen_scaffolding` | Among other things, that MachineCSE and MachineLICM move every calculation with two operands before a check, except those with undefined cases. If it writes another register, such as flags, only MachineLICM moves it, and only if that register is marked as dead. |
| `unread_registers` | That LLVM moves an addition out of a loop, also if it writes flags. In all code that LLVM prints, each write to a flag or a hard-wired register must be marked as dead exactly if nobody reads it, neither in its basic block nor in one that follows and has the flag as a live-in. Each flag that an instruction reads must have a value there, from its block or from every block before it. A call leaves no flag with a value. Marks on other registers, such as `lr` on toyshort, are not checked. `c_programs` and `embench` check the same for their code. |
| `flags_by_operator` | Only on Lanai: a load that adds the carry flag keeps the instruction before it that sets the flag. The same load with `add` has no such instruction, also if the rule has one, and its use of the flag is `undef`. All tests that look for undefined values accept only this mark, and only if the operator in the same line reads no flag ([decision](decisions.md#what-llvm-asks-about-the-processor)). LLVM's verifier accepts all of them, and they load the right word. |
| `special_operations` | [Special integer operations](work-list.md#the-catalogue), such as counting zeros, with special and random operands. The meanings in `crates/rules` give the expected results. An operation must stay after the legalizer exactly if there is a rule. For OpenRISC and Lanai, C code must use the instructions of the rules. |
| `fixed_point` | Fixed-point operations, which have no rules: [two give the right results, and the others are errors](work-list.md#the-catalogue) |
| `wide_copies` | `volatile` loads and stores of vectors with every type of element, 2 to 5 elements, and more or less alignment than an element needs. Each byte must arrive, no other may change, and each must be accessed once, in the largest pieces that are allowed. Also the other operations on vectors that work, and integers of 5 to 16 bytes, with extensions and truncations. |
| `work_list` | For random operations and constants, that the compiler uses the instructions of the same rules as [the work list's copy of it](work-list.md#how-it-is-decided), or fails if that does. Also, that both find the same cost |
| `limits_in_larger_expressions` | That the compiler selects random larger expressions of covered operations, also with limits that are only just enough for each operation alone, and that the searches after a limit find what the work list finds |
| `opposite_branches` | That LLVM turns a branch around only into its opposite, also if a comparison compares the result of another one, and if the opposite rule has a condition |
| `turned_branches` | That a branch turned around does the opposite, for each comparison, with a register and a constant. A hidden option gives branches a short reach, so LLVM must turn them around on every ISA. The programs run. The test also counts branches where only the number of the rule changed. |
| `rule_constants` | For every rule and many constants, that the C++ and the Rust code agree on whether it applies and which numbers its instructions get |
| `rule_calculations` | The same for more than 2000 rules with random conditions and numbers, because the hand-written rules use only some of the operators. Only toyshort has them. See [testing](testing.md#rules-in-generated-c). |
| `opposite_branch_condition` | That a branch is turned around only with a rule whose condition holds for its constant. This needs the extra rules of toyshort too. |
| `scavenger_slots` | That LLVM's scavenger saves registers without a rule that needs another register, also if that one comes first. This needs the extra rules of toyshort too. |
| `memory_operands` | That LLVM hears about a store only at the instruction that stores, if another one of the same rule loads a word near the code. This needs the extra rules of toyshort too. |
| `remembered_answers` | That the search does not take the answer for one expression for another in which a rule names a value twice, but finds two different ones. This needs the extra rules of toyshort. |
| `nested_conditions` | That a rule applies only if its conditions on constants inside other operations hold. This needs the extra rules of toyshort too. |
| `combining` | Operations that LLVM's combining rules should replace |
| `saturating_shifts` | That LLVM's combining rules do not change saturating shifts, where [one of them is wrong](decisions.md#a-wrong-combining-rule-in-llvm), and still change normal ones. Also the results in the simulator. |
| `combining_steps` | The C programs with at most 0, 1 and 5 combining steps in each function, before and after the legalizer. They must print the same. One known exception: `volatile_structs` with 0 steps before the legalizer is an error, because copies of undefined vectors stay that nobody uses. This can happen with any limit there, if the limit comes before all such copies are gone, because each can need a step. [A hidden option](testing.md#random-mixes-of-rules) makes reaching the limit an error, which must name the last rules, with the right number. |
| `unsupported_features` | That unsupported code is an error, and that LLVM never chooses more alignment for a local variable than the stack has |
| `refused_features` | For every feature that [is refused](unsupported.md#c-features), the text of the error, that it does not look like a crash, and that no output file is left. Also the warnings, the functions of the C library that operations call, the text of internal errors, and the address in the messages for real crashes of Clang and llc. It fails if a feature is missing in the document. |
| `calls_of_setjmp` | [Functions that call `setjmp`](unsupported.md#setjmp-of-a-c-library) of a C library, at all levels: 24 values that are still needed after `longjmp`, and the program of LLVM's issue 235647. `setjmp` and `longjmp` are made from the ABI, so the test runs on every ISA. |
| `many_arguments` | Functions that need more registers than there are, and then call one with up to 9000 arguments. Each must compile, or be a clear error. The test searches a number that works and whose next one does not. |
| `c_programs`, `without_frame_pointer`, `device_libraries`, `embench`, `gcc_torture`, `tacle_bench` | Whole programs. See [testing](testing.md). |
