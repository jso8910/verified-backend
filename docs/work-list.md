# Work list

**State: the list, [the catalogue](#the-catalogue) of operations and [the search for instructions](#what-one-instruction-can-do) are built.** The list is in `crates/rules`: `work_list.rs`, `compiler.rs` and `paths.rs`. The search is in [`crates/search`](search.md). The design is [decided](decisions.md#legalization), except for phase 3.

## What it does

The LLM needs to know what to write, and the tool must know when it is finished. The list says what the rules of an ISA do not cover yet, which rules have no effect, and which instructions no rule can use.

## How it works

An entry of the list is an operation, not an instruction of LLVM's IR. LLVM translates IR into operations such as `G_ADD`, which are the same for all backends. Each backend says which ones its CPU can do, and LLVM's legalizer rewrites the others until only those are left.

`operation.rs` has one catalogue for all ISAs. The list of what an ISA should have must depend on the ISA (decided on 28 December 2026): OpenRISC can rotate, and Lanai can count ones and zeros. The list shows open optional entries even when the ISA cannot do them, and [says at each one](#what-one-instruction-can-do) whether an instruction of the ISA can do it:

| Phase | Entries | Where they come from |
|---|---|---|
| 1. Core | 24: any constant, the address of a symbol, `copy`, 8 for arithmetic and shifts, 2 sign extensions, 5 loads, 3 stores and 3 branches | The same for every ISA. LLVM rewrites the others into these, so they must exist. |
| 2. More operations | Multiplication, division, comparisons, `select`, rotation, minimum, counting zeros and so on | [A catalogue](decisions.md#legalization) of all 32-bit integer operations with one result, without those that LLVM never makes, reduced to those that this ISA can do. |
| 3. Larger patterns, in the [optimization harness](harnesses.md#optimization-harness) | Several operations in one instruction, or a special case, such as adding a constant, a load with an offset, or a shift and an addition | Open. Depends on the ISA. |

**Finding out what an ISA can do needs no LLM** (decided on 28 December 2026). The specification says what each instruction does, and the catalogue what each operation means. The tool [compares every form with every operation](search.md), for all values, and lists the matches. `crates/model` already finds jumps, calls and returns this way. An operation then becomes legal exactly if there is a proved rule for it, as it is for multiplication today. An LLM can still suggest an operation that takes two or three instructions, if that is better than what LLVM would write.

The same search can go further, which is not built. The meaning of a single instruction, such as "add a register and a shifted register", is already a pattern of phase 3. So the tool can write many rules with one instruction by itself, and prove them like all others. What is left for the LLM is what needs several instructions. See [the search that runs first](harnesses.md#the-search-runs-first).

Not solved: an instruction that adds with a carry passes a flag from one operation to the next. Rules can pass flags only between their own instructions.

A [`combine` rule](rules.md#combine-rules) covers nothing, because the compiler applies it only where that is cheaper. `vb work-list` and `vb check-rules` name each one on stderr, and make the list from the other rules. [The warnings](#warnings) are also about `combine` rules.

An entry can need several rules. The hand-written RV32IM rules use three for constants. It can also need a `rewrite` instead, if the ISA has no such instruction.

### The catalogue

`operation.rs` has 73 operations. 34 of them are the special ones that calculate one 32-bit result from 32-bit integers. An ISA needs no rule for them. A rule for any registers makes the 32-bit operation legal. Without one, LLVM's legalizer writes it with others where it can. The seven below have no such expansion. [Rule files](rules.md#operations) says what each one gives.

A test compares each meaning with LLVM's own code for the operation, for special and random operands. For seven there is no such code, so their meanings are compared only with a separate calculation in Rust:

| Operations of LLVM | Compared with |
|---|---|
| `G_ROTL`, `G_ROTR`, `G_FSHL`, `G_FSHR`, `G_SMIN`, `G_SMAX`, `G_UMIN`, `G_UMAX`, `G_ABS`, `G_ABDS`, `G_ABDU`, `G_UADDSAT`, `G_SADDSAT`, `G_USUBSAT`, `G_SSUBSAT`, `G_USHLSAT`, `G_SSHLSAT`, `G_CTLZ`, `G_CTTZ`, `G_CTLZ_ZERO_POISON`, `G_CTTZ_ZERO_POISON`, `G_CTLS`, `G_CTPOP`, `G_BSWAP`, `G_BITREVERSE`, `G_SCMP`, `G_UCMP` | LLVM's own code |
| `G_UAVGFLOOR`, `G_UAVGCEIL`, `G_SAVGFLOOR`, `G_SAVGCEIL`, `G_CLMUL`, `G_UBFX`, `G_SBFX` | A separate calculation in Rust |

LLVM makes the averages, `G_UBFX` and `G_SBFX` only if they are legal, so a program never needs a rule for them.

**LLVM never makes `G_CLMUL`, `G_ABDS` and `G_ABDU`** (`Operation::is_made_by_llvm`), neither from LLVM IR nor in its own rules. They must not become entries of a list. A rule for one can take effect if a `rewrite` makes it. For example, `llvm.clmul.i32` is an error on OpenRISC, although there is a rule for `clmul`. A future `combine` rule could also make them.

**Exception:** LLVM's combining rule `shift_of_shifted_logic_chain` is wrong for saturating shifts (`G_USHLSAT`, `G_SSHLSAT`). So [our compiler applies none of LLVM's combining rules that start at such a shift](decisions.md#a-wrong-combining-rule-in-llvm), until we use a version of LLVM with the correction. A rule that starts at another operation can still change the operands of such a shift, for example one for `G_FREEZE`.

LLVM also uses a rule for smaller values, by extending them first, but not for rotations, funnel shifts, `G_SCMP`, `G_UCMP`, averages, `G_UBFX`, `G_SBFX` or `G_CLMUL`: its legalizer cannot do that.

Left out, with the reason:

| Operations | Why |
|---|---|
| `G_SMULFIX`, `G_UMULFIX`, `G_SDIVFIX`, `G_UDIVFIX` and their `SAT` versions | They have a constant scale. LLVM's documentation leaves the direction of rounding open, so they have no single meaning. The designer decided to leave them out (29 December 2026). |
| `G_TRUNC_SSAT_S`, `G_TRUNC_SSAT_U`, `G_TRUNC_USAT_U` | The result has fewer than 32 bits. |
| `G_SDIVREM`, `G_UDIVREM`, and additions, subtractions and multiplications with a carry or overflow flag | Two results |
| `G_PTRMASK`, `G_PTR_ADD` | The same as `and` and `add`, whose rules select them |

Plain C has no fixed-point numbers, but Clang's `-ffixed-point` and LLVM IR do. Without rules, this happens on every ISA:

| Operation | A program that uses it |
|---|---|
| `G_SMULFIX`, `G_UMULFIX` | Compiles with LLVM's own code, which rounds down. The test runs it with 8, 16 and 32 bits, and accepts both rounding directions. With 64 bits, it is refused like the others. |
| `G_SMULFIXSAT`, `G_UMULFIXSAT`, `G_SDIVFIX`, `G_UDIVFIX`, `G_SDIVFIXSAT`, `G_UDIVFIXSAT` | Is refused with an error that names the operation and the function. LLVM has no code for these in GlobalISel. |

### Entries

`vb work-list ISA FILE` prints the list for the rules in a file, and `vb check-rules` and `vb generate` use it. Every entry is about something that programs can need:

| Section | Entries | Required |
|---|---|---|
| Core | The 24 of phase 1 | Yes |
| Frame | What the compiler does with rules after LLVM has chosen registers, see below | Yes |
| Optional | The operations of phase 2 that LLVM makes, the 10 comparisons as values, and `select` for each kind of comparison | No |

A comparison also serves the opposite one and swapped operands, so there are three kinds: `eq`, `ltu` and `lts`.

After LLVM has chosen registers, a rule often cannot get another one. So these entries say how many it may use:

| Entry | Other registers |
|---|---|
| A copy of any register that LLVM allocates. If they are special registers of their own, also a copy of the frame pointer and of the return address. | None |
| A copy of the stack pointer, and one to it | None between it and the frame pointer. For all others, the rule itself [limits the choice](instruction-selection.md#applying-rules). |
| Moving the stack pointer by its alignment, down and up. Other distances can take several steps. If a call pushes less than the alignment, as on Lanai, also by the rest of it: this is the first step of a function and the last. A rule counts only if [it may move the stack pointer](prover.md#the-stack-pointer-between-two-instructions). If there is no answer about that, for example because the time ran out, the entry stays open and says so. | None |
| Storing and loading a register near the stack pointer or the frame pointer, for every offset that saved registers and the compiler's own slots can have, without [arguments of calls](#what-it-does-not-decide) | None |
| The same for the return address, near the stack pointer | One |
| An address, and every load and store, at any distance from both | As many as they need |
| The address of a far jump | One |

Before LLVM expands pseudo-instructions, a rule may change flags, because none are in use between two instructions. [Later, fewer rules apply](prover.md#what-the-compiler-relies-on-besides-the-proofs), and the list follows this too:

| Entry | When | Which rules do not count |
|---|---|---|
| A copy of a register, except those of the stack pointer | While LLVM expands pseudo-instructions | Those that become a pseudo-instruction |
| The address of a far jump, and storing and loading the registers that it borrows | After that | These, and those that change a flag which some rule passes between its instructions |
| All others | Before | None |

A far jump borrows two registers that are not reserved: the first one that its instruction can name, for the address, and the first other one. So the frame pointer is only borrowed in functions that do not need one. If the instruction can name nothing but the frame pointer, no rule can help, and the list is an error.

An entry has one of four states:

- **Covered:** the compiler can always do it with these rules alone. It can still take a branch for a `select` or a comparison, if that is [cheaper](instruction-costs.md#the-cheapest-way-to-write-an-expression).
- **Open:** it cannot, or not for all constants. For a required entry, this is an error. Without a rule for an optional one, LLVM avoids making it, uses other operations, or calls a library function. The compiler can also branch for comparisons and `select`.
- **Undecided:** the list gave up on an optional entry, [see below](#how-it-is-decided). This is no error.
- **Broken:** a rule is there for it, but the compiler finds no way with it, or no rule can write the result of a `rewrite` for it. This is an error for optional entries too. An entry is not broken if the compiler finds another way. For example, with a rule for `eq` but none for `xor`, `ne` is open if there are rules for constants, because the compiler branches, and broken otherwise.

`vb generate` refuses rules with errors and names each entry. It only prints the optional entries that are open, and the warnings.

### How it is decided

**Whether a result may be in the stack pointer** comes from the [stored proofs](prover.md#stored-proofs) beside the rule file (decided on 30 December 2026, [Q269](decisions.md#the-search-inside-a-run)). `vb work-list` takes an answer only if the proof is valid, as for `vb generate`. It asks the solver about each rule that has changed, or has no proof or no answer there. If the first line is out of date, or the file is missing or damaged, it asks about every rule. `cli::rule_files::mark` does this.

`compiler.rs` follows the generated compiler, `RuleSelector` in `Rules.cpp`, step by step: [the search for the cheapest way](instruction-costs.md#the-cheapest-way-to-write-an-expression), swapped operands, rewrites, registers, and what happens if no rule applies. A constant is not a number there but [any number](rules.md). Where a rule applies only to some, both cases are followed, and Z3 says whether there are any numbers of each kind. So a covered entry is covered for every constant and offset. If Z3 has no answer [in time](target-model.md#how-it-works), this is an error for the entry or for the whole list, and never an answer. While one list is made, each condition is built once and each question is asked once. A question without an answer is asked again.

**Several lists can share the solver's answers.** `KnownCases` in `cases.rs` keeps them, and `WorkList::decided_with` uses them. The [harness](harnesses.md#the-state-of-a-run) has one for each run, and `vb work-list` starts with an empty one.

- **The key is the whole question:** every condition that is known, in order, and the one that is asked. They are compared as complete expressions, not by a hash. The name and the place of a rule are not part of it.
- **The answer** is "there are none", or an example. Each use calculates again whether the example fits. Two threads can ask the same question at once, and the first answer stays.
- **Nothing else is kept:** no answer that came too late, and no other error. So the next list asks again.
- **It belongs to one ISA and one limit,** because it holds the target's model. It is only in memory, and has no limit of its size.

**What is decided for some constants is not asked again for a part of them.** To count values, the search goes through the same rules again for each case, which has more conditions than before. So the question is a new one, but its answer is not. Each `Path` in `paths.rs` keeps the conditions that hold for all of its constants (`facts`): its own ones, and those whose opposite Z3 has ruled out. If no example of the path meets a condition and a fact is the opposite of it, the answer is "there are none". The examples, the cases and the steps stay the same. Tests make each list again with a solver that is asked anyway, for the hand-written rules of all public ISAs and for random rules: no answer and no list may differ. They also prove each fact again from the conditions of its path, whether or not a question is about it.

- **Why this is right:** a path only gets more conditions and never loses one, so what holds for all of its constants also holds for a part of them. Each of the two parts of a split only gets its own side.
- **One effect:** a question that is not asked cannot run out of time. So rules can get a list where the repeated question had no answer in time before, and the whole list was refused.

**Rust and the solver must mean the same by a condition** ([Q595](decisions.md#more-details-of-the-optimization-harness)). Rust calculates it for known values, with `Number::evaluate` and `Rule::applies`. Z3 gets an expression for all values. If the two differed, a case could have constants for Rust and none for Z3, and then everything would follow from it. So `Solver::compare` calculates each condition of a case in both ways, for one of its constants. The expression is calculated by isa-spec's `evaluate`, without a question to Z3. A difference stops the list, and the error names the condition and the constants.

- **All conditions of the case, not only the newest one:** after a split, a case can have another example than before. And for one that Z3 found, Rust has only calculated the newest condition. What was calculated for the same constants already is not repeated.
- **What this shows:** Z3's conditions of each case can be met together, as far as `evaluate` is right, because its example meets all of them. It does not show that both mean the same for all constants.
- **Also conditions whose expression is the same for all constants,** such as that a number without shifts can be calculated.
- **What is not compared:** what only Rust decides, because no unknown constant is part of it:
  - **Matches whose constants are all known numbers,** if they have no other conditions. There is no expression then.
  - **Conditions without unknown constants:** while a pattern is matched, and when the search asks whether it is back at an operation that it has seen. They are decided at once and left out, also if other constants of the match are unknown.
  - **Numbers without constants:** in patterns and replacements (`Tree::constant`), and as operands of instructions (`fitted`). There is an expression, but it already has the answer from Rust. So comparing it would compare Rust with itself.

A rewrite whose result no rule can write does not count, here and in the compiler. This is an error only if no other way is left. If it never helps, there is a warning that it is never used. But for every rewrite that LLVM can lead to, the list checks that its numbers can be calculated wherever it applies: a shift by too much would stop the compiler. The prover checks this for every rule too, but only later (`Compiler::check_numbers`).

For a frame access, other operations count as done, because they have entries of their own. But when the list counts how many values it needs at once, it follows each value to the end, and only on ways that rules can write.

- **Rewrites that lead back to each other** do not count, so an entry is open or broken if there is no other way. Its reason names them. `cycles` also finds them for operations that nothing covers yet, and [the harness](harnesses.md#the-state-of-a-run) refuses them at once. It does so only if no other rule can write the operation.
  - **This search of `cycles` ends after 3,000 steps** for each rewrite and each choice of registers (`MAX_STEPS_FOR_CYCLES`, Q622), because some sets of rewrites lead to millions of ways. Then the harness does not refuse the rewrite, and it gets a [warning](#warnings). Circles that the search found before are still refused. The final rules of our runs needed at most 1,250 steps, and the rule sets of stage 4 in `rules/` at most 607 (1 January 2027). Tests check that the sets of stage 4 stay below the limit, and that it is between 2,967 and 3,122 steps.
  - **Circles of more than 20 rewrites are not found,** because of the next limit, and this search says nothing about them.
- **More than 20 rewrites inside each other** do not count either. If there is no other way, the list could not decide. A required entry is then open, and its reason shows the chain of rewrites where it gave up. An optional entry is then `undecided`, with the same reason, and `vb generate` accepts the rules. The rule where it gave up also gets a warning. An example is an addition of a large constant that becomes many of small ones. So `vb generate` also refuses rules that are right but need more of them. A larger expression can need more than 20 although each of its operations is covered. The compiler then [splits it](instruction-selection.md#applying-rules).
- **After 1,000,000 steps,** the search ends with an error instead of an answer, see [its limit](instruction-costs.md#the-cheapest-way-to-write-an-expression). The same happens at more than 200 operations inside each other, and if rewrites make one constant with more than 1,000 operations. The search runs in a thread whose stack is large enough for them. The work list does not search again, so an operation without an answer does not count as covered, although the compiler [does search again](instruction-selection.md#applying-rules) after too many steps or operations.

If a rule changes an operand in the middle of a pseudo-instruction, the operand must be copied there without changing anything else. This is no entry, because programs in general do not need this copy. But `vb work-list` runs the same check as `vb check-rules` and `vb generate`, and says at the end why they [refuse](rules.md#what-the-tool-works-out-itself) the rules.

### What one instruction can do

`vb work-list ISA FILE --seconds LIMIT` first [searches](search.md) for one or two instructions that do the same as each entry. `LIMIT` is for each proof. Without it, nothing is searched. The list tells four cases apart:

| Case | Meaning |
|---|---|
| Found | At least one instruction or sequence of two does the same, and this is proved. The list names all that the search kept, a sequence as `FF1 + ADDI`. For `a constant`, it is enough that the instructions can hold some constants. |
| Nothing fits | None of the sequences of one and two instructions that the search tried does the same for any registers. **A longer one, or one with other constants, can still exist.** |
| Undecided | The prover did not decide in time about some instructions, or some candidates were left out [without being compared](search.md#sequences-of-two), and no other one fits. This is not a "no". It is only about the search: rules can still cover the entry. |
| Not searched | There was no limit |

The list names every instruction that was not decided, also at entries that are covered or that another instruction can do.

If an instruction only does the operation with a number, such as a shift by a constant, it is named separately. Such a rule alone does not cover the entry.

Entries of the section Frame have none of these cases, because they are about certain registers. The search does not add rules, and does not change what is covered.

### Warnings

- **A rule that is never used**, because there is always a better way without it, or because no program has its pattern (see below). The first is decided for all constants, but only for the rule's own pattern and for rules that can be used wherever it can: with each of their inputs in all registers that it takes for any input, with their result in all that it takes for its result, with no more additional registers, also if its result is the stack pointer, and at least as late (Q637, Q641, Q642 and Q649). So some of these rules are not found. Three things are not compared: how many registers several of these rules need together, operands that must be in different registers, and operands in registers that never change, such as `zero`. If these rules give no way at all, which only a `rewrite` can have, there is no warning (Q643). It still comes if only some of the constants have a better way, and the others have none. **The same must hold beside all other rules** (Q650), as in the real compiler. What the compiler does [without a rule](instruction-costs.md#the-cheapest-way-to-write-an-expression) counts as a better way too, if it costs less (Q651). For a rule for a branch, there is no warning if another one is for the opposite comparison, because LLVM can turn a branch around and then uses its opposite. If a rule is the best one for an example, it has no warning, and the solver is not asked (`Compiler::why_hidden`). Only the solver can say that a rule is never used. The warning names the rule that is always better. Before the tool searches for all constants whether one rule is enough, it tries up to 10 examples (`MAX_EXAMPLES_FOR_WARNING`): if another rule is the best for one of them, this rule is not enough. If only several rules together are, it names all of them, and if the compiler needs no rule for some constants, none (Q415.6). If the search for this takes [too many steps](instruction-costs.md#the-cheapest-way-to-write-an-expression), there is no warning either.
- **A rule whose pattern no program has** gets the same warning, for every kind of rule (Q362, Q592). Either LLVM never makes one of its operations, or LLVM replaces it because no `select` or `rewrite` rule covers it for any registers. An example is `(mul $a 5)` on an ISA without a multiplication. The warning names the rule that would help, and goes away when such a rule comes. This needs no solver (`why_never_made` in `work_list.rs`, and `never_made` for a list without the rest).
  - An operation counts also if another rule makes it, but only if a program can have the pattern of that rule. Otherwise, a rule for `x * 10` that makes `x * 5` would be a reason for itself.
  - For a `combine` rule, only other `combine` rules count, because all others apply later.
  - Not found: a constant that LLVM replaces although the operation has a rule, such as a product by 8, which becomes a shift.
- **A rewrite that was not followed to its end**, with the chain of rewrites where the list gave up, see above.
- **A rewrite of which nobody knows whether it ends**, because the search for circles reached its limit of steps (Q622), see above. Only the harnesses search for circles, so only they have this warning, and `vb work-list` and `vb generate` do not.

If there are only rules for some operands of an optional operation, such as rotation by a constant, they have no effect. LLVM replaces the operation before it looks at them. The entry says so and names them.

### Instructions that need attention

The list names those that no rule can use, with the reason:

- **It has an effect that the ISA specification does not describe.** The reason gives this effect, such as "it locks the memory bus between the load and the store".
- **It has a list of registers as an operand,** as ARM's `LDM`. Rules cannot write one.
- **It jumps, but not to a label,** such as a jump to a register. A rule can only jump to the label of its pattern. A call to a label is not in the list: a rule can use it, if the proof succeeds.
- **It accesses memory, but the specification leaves this out** whatever registers a rule uses, because [a register that never changes](target-model.md#accesses-that-a-specification-leaves-out) is part of its encoding. No known ISA has such an instruction. If only some registers do this, rules can use it with others, and the list does not mention it.

It also names those that rules can only use with care:

- **It needs two different registers for operands that it only reads.** LLVM cannot keep two values apart, because both can be the same one. So a rule can use it only with two fixed registers ([decision](decisions.md#rule-files-)). No known ISA has such an instruction.
- **The manual leaves some cases undefined,** such as a division by 0 on OpenRISC. A rule must [avoid these cases](rules.md#what-the-tool-works-out-itself).

`unusable` in `check.rs` gives the reasons of the first kind. If a rule uses such an instruction, the error has the same words.

### JSON

`vb work-list ISA FILE --json` prints one object:

| Field | Meaning |
|---|---|
| `isa` | The name of the ISA |
| `entries` | A list of all entries, also those that are covered |
| `warnings` | A list of objects with `rule`, its name, and `text` |
| `instructions` | A list of objects with `name`, `is_usable` and `reason`. Instructions that are not in it have nothing special. |
| `refused` | Why `vb generate` refuses the rules although they may cover every entry, or `null` |

An entry has:

| Field | Meaning |
|---|---|
| `name` | Such as `` `add` `` or `` a copy to `sp` ``. No two entries have the same one. |
| `section` | `core`, `frame` or `optional` |
| `is_required` | `true` or `false` |
| `state` | `covered`, `open`, `undecided` or `broken` |
| `pattern` | What the pattern of a rule can look like. An entry can need several rules. |
| `comment` | What a rule must take care of, or what happens without one |
| `problem` | Why it is open, undecided or broken, with an example of a constant if there is one, or `null` |
| `search` | [What one instruction can do](#what-one-instruction-can-do), or `null` for the section `frame`. An object with `state` (`not_searched`, `found`, `nothing_fits` or `undecided`) and four lists of names: `instructions` (found), `only_with_numbers` (found, but only with a number), `undecided` and `undecided_with_numbers`. |

### New values for the stack frame

Instructions for the stack frame get their registers last. If the program uses all of them, LLVM's register scavenger saves one on the stack for each new value, and the compiler has three places for this (`MAX_FRAME_VALUES` in `frame_values.rs`, also used by the generated compiler and the prompt). So an entry for an access at any distance is open if some offset needs [more than three](decisions.md#legalization) new values at the same time. The reason names the number, the rules and an example.

- **The rules that the compiler takes** count: the best way without a new register, if there is one, and otherwise the best one.
- **All rules for the access count together**, also copies, constants and rewrites. A copy of the stack pointer and a constant with three values make four.
- **A rule that changes one of its operands** needs a copy of it first, and this is one more value. LLVM joins no registers any more at this point. The cost of the access has these copies too.
- **What counts** is a value in a register that the instructions write, from there until its last use. The next value can take over its register. Constants inside an instruction and registers of the program do not count.
- **A pseudo-instruction** needs all of its registers at once, because LLVM sees only one instruction.
- **A stored register** counts as one more while new values are in use after its last read ([Q228 and Q248](decisions.md#legalization)). LLVM can give this register to a value of a later access. It then saves the register right after its last read, which takes one place. A rule that reads the register in its last instruction needs no more places than before.
- **The result's own register** does not make the number smaller, although LLVM can use it before the result is written. In a test, loads with four new values always compiled and stores did not (30 December 2026). The limit is still about new values, so both are open.
- **If the values cannot be counted**, for example because no rule copies the stack pointer, the entry for what is missing is open. If there is no such entry, the access itself is open. The list also gives up if there are too many different cases of constants, although the rules may work. The reason then says that fewer rewrites or fewer rules can help.
- **A `select` in an address** needs a rule. Usually, the compiler makes a branch for a `select` without one, but not after register allocation. There, the branch is no way, and the access is open if there is no other one.

### What it does not decide

- **Calls with very many arguments.** The arguments on the stack lie below the compiler's own slots. With very many, no load or store reaches a slot, and compiling stops with an error. No rule can solve this, so no entry includes it. It will be [fixed later](decisions.md#calls-with-very-many-arguments).
- **What is only slow.** An optional entry is shown as open, and whether one instruction could do it, but not whether a sequence would be better than what LLVM writes.
- **Values that fit only some registers.** The list counts new values, and assumes that any saved register is good for each of them. If the instructions of one access need different kinds of registers, the compiler could need more places, one for each register that it keeps saved through an access that cannot use it. This follows from reading LLVM's scavenger, and no test has shown it, because toyshort has no two such kinds.
- **Accesses that affect each other.** LLVM can keep a register saved from one access into the one before. This is why a stored register counts. That this is enough for every rule follows only from reading LLVM's scavenger. [The tests](#how-to-test) are examples.
- **Which larger patterns are useful.** That is phase 3.

## What is trusted

The list decides only whether something is missing, not whether a rule is correct. A mistake in it can lead to an error while compiling a program, or to slower code, but not to a wrong program. The meanings of the operations are trusted, as for the [prover](prover.md#what-is-trusted).

## How to test

- `cargo test -p rules` has rule sets with gaps and with rewrites that never end, and compares the meanings of special operations with results from LLVM's documentation.
- `one_constant_decides_whether_a_rule_is_hidden` in the same tests has rules that differ from hidden ones in only one constant. `examples_and_the_solver_find_the_same_hidden_rules` asks the solver also where an example is enough, for the hand-written rules of all ISAs. The whole list must be the same, and the solver must agree with the rules about each example that it finds. This test also searches for one rule that is always better where an example rules it out. `an_example_never_shows_that_one_better_rule_is_enough` has rules for which an example alone would give the wrong name.
- `conditions_are_compared_again_for_another_example` in `paths.rs` and the tests beside it have conditions that are wrong in Rust or for the solver. `shifts_by_too_much_are_no_difference` in `work_list.rs` has rules whose shifts are not possible for all constants.
- `kept_answers_change_no_list` in `work_list.rs` makes lists that share the answers, also three at once, for the hand-written rules of all ISAs. Each must be the same, byte for byte, as one that asks everything itself, and no question may be asked twice. `a_late_answer_is_asked_for_again` and `only_the_same_question_has_the_same_answer` in `paths.rs` test the key and what is kept.
- `cargo test -p cli --test work_list` leaves out rules for each kind of entry and expects exactly the right entries. `--test combine` adds a `combine` rule, and the list must stay the same. It also checks the warnings, the JSON, and that the hand-written rules of all ISAs are complete.
- `only_valid_stored_proofs_count` in the same file stores wrong answers on purpose. The list must take the one with a valid proof, and none of a changed rule, an old version, another answer than "proved", or a damaged file.
- `values_at_the_same_time` in the same file has rules that need exactly three and exactly four new values, in one rule and in a chain. A one-off test compiled 120 functions for toyshort with each: every one with three, but with four most of those with stores failed (30 December 2026). The compiler also compiled all of them with ARM's hand-written rules, which need up to three.
- `values_after_the_last_read_of_a_stored_register` has stores that need exactly three and exactly four places. `addresses_that_need_a_branch` has a `select` in an address. One-off tests compiled 40 functions for toyshort that only store at far addresses (30 December 2026):
  - Rules for `store32` that need four places stopped the compiler in 9 functions with three values in use across the last read, in 9 if the reading instruction writes one of them, and in 4 if one is made later.
  - Rules at the limit compiled in all 40: for `store32`, for `store8`, and for a far `store32` with two parts of the address in use after the last read. Also in all 40 that load as well.
- `cargo test -p cli --test fits` compares which rules apply for unknown constants with the same for random ones, for all hand-written rules.
- `scripts/e2e.sh ISA required` runs all machine tests with a compiler that has only the rules for required entries. `RuleSet::only_required` leaves out all others, so the compiler must then not use the instructions of optional rules either. If the list forgets something that programs need, a test program does not compile.
- `work_list` in both stages gives the compiler random operations and constants, right before it selects instructions. It must use the instructions of the same rules as `compiler.rs`, or fail if that fails. Both must also find the same cost, and the same rules in the same order. Some of these trees use one value several times. This compares only what happens before register allocation, and only with complete rules. It leaves out trees that are deeper than those that the compiler reads at once.
- `limits_in_larger_expressions` in both stages lowers one limit of the compiler after the other (steps, rewrites inside each other, and operations inside each other), until each covered operation and each constant can only just be selected alone. Random larger expressions of them must then compile too. No way may cost less than the cheapest one without a limit, and the test prints how much more the others cost. It also lowers the limit of steps to 10, 30 and 100 and the one of operations inside each other to 3, 5 and 8, and compares the [searches with few rewrites](instruction-selection.md#applying-rules) with those of the work list.
- `special_operations` in `scripts/e2e.sh ISA mc` compares the meanings of special operations with LLVM's own code, or runs the rules if there are some.
- `cargo test -p cli --test search` [tests the search](search.md#how-to-test): it finds operations of OpenRISC and Lanai without help, and the list tells the four cases apart.
