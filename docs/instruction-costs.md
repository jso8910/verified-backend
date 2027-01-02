# Instruction costs

**State: approved on 29 December 2026, and built in part.** `isa-spec` has the tables, and the simulator counts cycles. The compiler [chooses by them](instruction-selection.md#applying-rules). The average sizes of ARM's factors are not in the table yet. [Costs of instructions](decisions.md#costs-of-instructions) has the decision.

## What it does

Gives each kind of instruction a cost on one processor, so that the tool can compare two ways to write the same expression, and weight the executed instructions of the benchmark programs. [Costs](harnesses.md#costs) says where the numbers are used.

## How it works

A cost is the number of clock cycles by which the instruction makes the program longer, on one published processor for each ISA. All tables assume:

- Memory answers without waiting, and a cache always has the data.
- Every number is the same for all operand values, except for ARM's multiplications and for instructions with a condition. Where the real time of another one depends on its operands, the table says which case was chosen.
- A no-operation in a delay slot is an instruction of its own, so the branch does not include it.
- Another processor with the same ISA can have very different numbers. So each table carries the name of its processor, and [an ISA can have several](decisions.md#costs-of-instructions). Today each has at most one, which is the default.

The tables are in `isa-spec`, in `src/costs.rs` of each ISA's crate, and [its documentation](https://github.com/jso8910/isa-spec/blob/main/docs/costs.md) describes their form. `Machine::costs` lists them, and the first one counts.

- **Running a program:** the simulator adds up the exact cost of each instruction, with its real operands and its real condition, and returns it as [`cycles`](simulator.md).
- **Comparing two sides of a rule:** `PreparedInstruction::expected_cycles` answers for one instruction. It uses the higher cost if there is a condition, and ARM's typical m, or the real one if the factor is known.
- **The instructions of a rule:** `Rule::cost` in `crates/rules/src/cost.rs` adds up their costs, without delay slots. The real m of a factor counts only if the rule itself calculates it from numbers. For a constant of the program, such as `#c`, the typical one counts. A `rewrite` has no cost of its own.
- **A whole expression:** `Compiler::costs` in `crates/rules` finds the [cheapest way to write it](#the-cheapest-way-to-write-an-expression) with a set of rules.

### The cheapest way to write an expression

**State: built.** The compiler [selects instructions](instruction-selection.md#applying-rules) this way, and [the work list](work-list.md#how-it-is-decided) predicts it. The search exists twice: `RuleSelector::Search` in `Rules.cpp`, and `crates/rules/src/compiler/cheapest.rs`. The test `work_list` compares both.

The search tries every rule for an operation. The values that a rule needs are written in the cheapest way too, and the cheapest of all these ways wins, [in the decided order](decisions.md#choosing-by-the-cost-of-whole-expressions). `RuleCost` in `cost.rs` has this order, and `orderOf` in `Rules.cpp` compares the same numbers from the compiler's table.

- **A value between two rules** does not count as an additional register, but one between two instructions of the same rule does ([decision](decisions.md#choosing-by-the-cost-of-whole-expressions)). So with equal cycles, separate rules win over one large rule with the same instructions, if the large one needs a register inside and both overwrite equally many operands. A large rule can overwrite fewer: an instruction that replaces a value of its own rule overwrites no operand, but in a separate rule it does. For example, on toyshort `x + 85 == 7` costs 3 cycles and 6 bytes either way, but one large rule counts 1 additional register, and two rules count none.
- **Unknown constants:** only the tool has them. The answer is a list of cases with a cost for each. Each case has some of the constants, and together they have all. So the costs of two expressions can be compared for every constant: ask about the second one for each case of the first.
- **Values with other uses** cost nothing for whoever only uses them. This includes constants and symbols. The caller says which parts of the expression these are.
- **A value in a register** costs nothing either. Only if the result must be in a certain register, it needs a copy.
- **`x + 0`** is only left out if the compiler made the addition itself, as for the offset of a load. An addition in the program needs a rule, because the compiler does not leave it out either.
- **A last resort** needs no rule of its own, and [competes with the rules by its cost](decisions.md#choosing-by-the-cost-of-whole-expressions). If all numbers are equal, the rule wins. `fall_back` in `compiler.rs` and `fallBack` in `Rules.cpp` have all of them, in the same order:
  - a copy, by adding 0,
  - a comparison, by the opposite one and `xor` with 1, or as a `select` of 1 and 0,
  - a `select`, by the opposite condition with its values swapped, or by a branch and a copy. This costs the two values, a taken branch for the condition or its opposite, and one copy,
  - any operation whose result must be in a certain register, by calculating it in a new one and copying it. This is also the only way for a branch there, because LLVM joins both values in a new register.
- **The opposite operation** counts only with rules, and not with its own last resorts. Otherwise, two opposite ones would lead to each other. Inside of such a rule, everything counts again. So an operation can be open twice, once with rules alone and once as a whole, and the cost does not depend on where the search starts.
- **No cost at all** is the answer if the rules cannot write the expression. That is also so if every way leads back to itself, or needs more than 20 rewrites inside each other.
- **Whether there is a way at all** is a simpler question. If only this matters, as in `Compiler::has_way`, the first way is taken. With several unknown constants, this is much faster, because their costs would give a case for each combination.
- **After a limit, the cost is an estimate** ([decision](decisions.md#choosing-by-the-cost-of-whole-expressions)). If the search takes more than 1,000,000 steps, or looks at more than 200 operations inside each other, `Compiler::costs` searches again with at most 1, 2 and 4 rewrites inside each other, and answers with the cheapest cost of these. One that reaches a limit too does not count. The compiler [does the same](instruction-selection.md#applying-rules), but:
  - It can be cheaper, because it also knows the best way that the first search found before the limit.
  - In rare cases it can be dearer, because it counts other steps than the tool. So one of these searches can reach the limit only in the compiler.
- **The operations one by one** are not in the answer. The compiler [splits an expression](instruction-selection.md#applying-rules) if a limit leaves no way for it as a whole. The tool then has no cost, or no answer.
- **No answer** is something else, and only in the tool. `Compiler::costs` then returns an error:
  - If a cost does not fit into 32 bits, or if the searches after a limit leave some constants without a way, it is `NoCosts::Undecided`. [A step](decisions.md#choosing-by-the-cost-of-whole-expressions) is one operation that the search looks at, or one rule that fits there and is tried. Each operation in a constant that a rewrite makes is a step too, because the tool keeps `(c + 1) * 2` as an expression if `c` is unknown. The compiler only has a number there.
  - The work list does not search again after a limit, because it asks whether there is a way, and not for its cost. Only the entry that needs this answer is undecided, and the work list says why.
  - It is the same if one constant has more than 1,000 operations, also for `Compiler::costs`. A rewrite that names its constant twice can double it each time, so a few of them could need more than 4 GB. The hand-written rules make no constant with an operation (31 December 2026). The designer saw this last number on 31 December 2026: with it, the worst rules that we tried needed 374 MB for a whole work list.
  - If a question to Z3 has no answer, it is `NoCosts::Failed`. `Compiler::failure` has the error too, and then there is no work list at all.

It would be far too slow to calculate everything again each time:

- A rule is skipped if it alone already costs more than the best way so far. Rules that cost less are tried first.
- The result for an operation is remembered. It does not count for others if a way was left out only because it led back to an operation around this one. If the limit of 20 rewrites mattered, it counts only for the same number of rewrites around the operation.
- A question to Z3 about one constant leaves out what is known about unrelated ones, so the same question comes back in more cases.
- If a rewrite matches in both orders and only swaps operands of its result, such as `$a ^ $b` and `$b ^ $a`, only the first order is tried. Otherwise, a rewrite that matches its own result has a million results after 20 times.
- The list of the rules used shares its parts, so an expression that becomes millions of instructions needs little memory.

**What a `combine` rule saves.** `Compiler::compare_sides` in `crates/rules/src/compiler/worthwhile.rs` gives the costs of both sides of a `combine` rule, by cases of its constants. The cases have exactly the constants that meet its condition, each one once. Only selection rules are used to write the sides, never another `combine` rule. `Cost::is_cheaper_step` compares two costs [as decided for these rules](decisions.md#costs-before-the-proof): first the cycles, then the bytes, and nothing else. A side without a cost is neither cheaper nor more expensive.

**Whether a rule is ever used** has a limit of its own, 2,000 steps for each rule (`MAX_STEPS_FOR_WARNING`). After that, there is no warning about the rule. The hand-written rules need at most 1,001 (1 January 2027).

Rewrites that make an operation larger in several ways reach the limit of steps. The patterns of the hand-written rules do not, and a test checks this for those without symbols, labels and certain registers. With pairs of such rewrites for one subtraction, this took at most 10 s, and at most 0.9 GB for all pairs together (31 December 2026, in a test on a laptop).

**Very deep expressions** need much stack, because the search calls itself for each operation inside another one: up to 13 KB for each in a test build (31 December 2026). So whoever asks `Compiler` runs it in `with_enough_stack`, a thread with 16 MB. The work list does. The limit of 200 always fits there.

### RV32IM

The [Ibex](https://github.com/lowRISC/ibex) core in its default configuration: two pipeline stages, the "fast" multiplier, and no separate adder for branch targets. An instruction that stalls for X cycles takes X + 1.

| Instructions | Cost | Stall in the manual |
|---|---|---|
| Calculations, `lui`, `auipc`, CSR | 1 | 0 |
| Loads and stores | 2 | At least 1 |
| `mul` | 3 | 2 |
| `mulh`, `mulhu`, `mulhsu` | 4 | 3 |
| `div`, `divu`, `rem`, `remu` | 38 | 37, or 1 for a division by zero |
| `jal`, `jalr` | 2 | At least 1 |
| Branch, taken | 3 | At least 2 |
| Branch, not taken | 1 | 0 |
| `fence`, `fence.tso` | 1 | Not named. The code says "FENCE is treated as a NOP" (`rtl/ibex_decoder.sv`, line 651) |

Source: `doc/03_reference/pipeline_details.rst`, "Multi- and Single-Cycle Instructions", revision `35c95d7`. Another page of the same manual says that a division takes 37 cycles in all, so 37 is possible too.

### ARM

The ARM7TDMI. The manual counts sequential (S), non-sequential (N) and internal (I) cycles. Without waiting for memory, each is one clock cycle.

| Instructions | Cost | In the manual |
|---|---|---|
| Calculations, also with a shift by a constant, `mrs`, `msr` | 1 | S |
| Calculations with a shift by a register | 2 | S + I |
| `mul` | 3 | S + mI |
| `mla`, `umull`, `smull` | 4 | S + (m+1)I |
| `umlal`, `smlal` | 5 | S + (m+2)I |
| `ldr` and other loads | 3 | S + N + I |
| `str` and other stores | 2 | 2N |
| `ldm` of n registers | n + 2 | nS + N + I |
| `stm` of n registers | n + 1 | (n-1)S + 2N |
| `swp` | 4 | S + 2N + I |
| `b`, `bl`, `bx`, `swi` | 3 | 2S + N |
| Any other instruction that writes the PC | 2 more | + S + N |
| Any instruction whose condition is false | 1 | S |

`m` depends on the last factor: 1 if it fits in 8 bits, 2 for 16, 3 for 24, and otherwise 4. For `umull` and `umlal`, only leading zeros count. For the others, leading ones count too, as in a small negative number (ARM7TDMI data sheet, section 4.8.3, corrected on 29 December 2026). The simulator uses the exact m. The table shows m = 2, which only a comparison of two sides of a rule uses, until the real sizes are measured. [After that](decisions.md#costs-of-instructions), it uses their average.

Source: ARM7TDMI Technical Reference Manual, ARM DDI 0210C, Table 6-23 on pages 6-28 and 6-29. `bx` is from section 6.4.

### OpenRISC

The OR1200, the original open core, with rotations turned on (`OR1200_IMPL_ALU_ROTATE`). That is not its default, but [our rules need them](unsupported.md#openrisc-chips-without-optional-instructions).

| Instructions | Cost | In the manual |
|---|---|---|
| Calculations, comparisons, shifts and rotations | 1 | 1 |
| `l.mul` and other multiplications | 3 | 3 |
| `l.div`, `l.divu` | 32 | 32 |
| Loads | 2 | 2, if the cache has the data |
| Stores | 1 | 1, if the cache has the data |
| Jumps and branches | 1 | "Others: 1". The delay slot counts on its own. |
| `l.nop` | 1 | "Others: 1" |
| `l.adrp` | 1, like other calculations | The OR1200 does not have it |

Source: OpenRISC 1200 IP Core Specification (preliminary draft) in [openrisc/or1200](https://github.com/openrisc/or1200), revision `83ac6b4`, `doc/openrisc1200_spec.pdf` (version 0.13), Table 3.2 on page 16, and sections 3.2.4 and 3.3.1 for loads and stores. All numbers were checked against it on 29 December 2026. A multiplication can also take 32 cycles if the core is built with the serial multiplier. The default is the parallel one (`rtl/verilog/or1200_defines.v`).

### Lanai

No public manual gives timings. The numbers come from LLVM's own Lanai backend, which Google wrote.

| Instructions | Cost | In LLVM |
|---|---|---|
| Calculations, `popc`, `leadz`, `trailz`, `sel` | 1 | Latency 1 |
| Loads | 2 | Latency 2 |
| Loads that write the PC, such as the normal return from a function | 2 | No timing given. They are a load (2) and a jump (1), and the higher cost counts. |
| Stores of a word | 1 | Uses the memory unit for 1 cycle |
| Stores of 8 or 16 bits | 2 | Uses the memory unit for 2 cycles |
| Jumps and branches | 1 | No timing given. The delay slot counts on its own. |

Source: `LanaiSchedule.td` and `LanaiInstrInfo.td` in LLVM 23.1.7. The file gives stores latencies of 2 and 4, but nothing waits for the result of a store, so the table uses how long they occupy the memory unit.

### Toy ISAs

Every instruction costs 1. They have no processor.

## What is trusted

The numbers decide which correct code is preferred. A wrong number can make programs slower, but never wrong.

## How to test

- In `isa-spec`, `cargo test --test costs` reads the tables a second time by the names of the assembly forms, and compares random words of every form. It also runs small programs whose cycles are counted by hand, and ARM's multiplications with factors at every limit.
- `cargo test -p isa-spec --test machine` checks that the default is 1, and that a table is refused if it leaves out an instruction form or names one that does not exist.
- `cargo test -p sim` compares the cycles of two compiled functions with numbers counted by hand.
- `cargo test -p rules --test rules cost` compares the costs of rules with numbers calculated by hand.
- `cargo test -p rules --test cheapest` tests the cheapest way to write an expression, with rules in circles, rules that grow, chains up to the limit, and each criterion of the order. `the_least_cost_is_that_of_all_ways` writes random expressions in every way with at most 4 rewrites inside each other, one by one, and compares the least cost. `unknown_constants_cost_the_same_as_known_ones` and `the_place_of_an_operation_changes_nothing` check for rules in circles that each constant is in exactly one case, with the cost that it has if it is known. The tests in `circles.rs` check that rules in circles need few steps, and that an answer inside one circle is not used in another one. The tests in `last_resort.rs` are about each last resort against a dearer, a cheaper and an equal rule. The tests in `sides.rs` compare both sides of `combine` rules, also for a rule that is cheaper only for some of its constants. The second program for the least cost shares no code with the search, except for what one rule costs and whether its condition holds.
- `scripts/compare-costs.sh OUT` asks a generated compiler the same questions as these tests, with the same rules, which are mostly wrong on purpose. Most are for toymin. Those in `overwritten.rs` are for Lanai, because toymin has no instruction that replaces an operand. The cost and the instructions must be the same as in the tool, and none of these expressions may need more than 20,000 steps. It leaves out what no program can ask, for example a calculation that occurs twice but is not one shared value. The compiler [reads only four operations inside each other](instruction-selection.md#applying-rules), but the tool sees the whole expression. So the questions with deeper expressions are fixed ones, and the test says the right answer. It asks each question four times: without a smaller limit, and with at most 1, 2 and 4 rewrites inside each other, as [after a limit](instruction-selection.md#applying-rules). Then it lowers the limit of steps, and the cheapest way of all searches must win. An expression that does not reach the limit must have the same way after the same steps. No way may be cheaper than without the limit. The script also compiles four expressions that reach a usual limit: 20 rewrites inside each other, 1,000,000 steps, or 200 operations inside each other. Two of them must become a single instruction. A fifth one writes the stack pointer, where a branch for a `select` is not possible. `limits_in_larger_expressions` in `scripts/e2e.sh ISA mc` tests the same with random expressions and the real rules. The script needs its own LLVM build, so it is not a part of `cargo test`: run it after a change of the search.

### The sizes of ARM's factors

`crates/sim/examples/arm_factors.rs` runs programs in the simulator. For each program and each of the six multiplications, it prints how often the multiplication ran and its average m. A multiplication whose condition is false does not count.

```sh
scripts/e2e.sh arm7tdmi mc
cargo run --release -p sim --example arm_factors -- target/tmp/VBArm7tdmi/Embench-{ud,edn}-O{2,s}.elf
```

The averages for the table may only use the [visible benchmark programs](testing.md#benchmark-programs). The hidden half is chosen since 31 December 2026, and nobody has measured this with the visible programs only. Until then, m = 2 stays in the table.

### Compared with published numbers

Done once, on 29 December 2026, with CoreMark on Ibex. The simulator needs 1.3 % more cycles than published. **This is no measurement of real hardware, and no proof that the table is right.**

| | CoreMark/MHz | Cycles for one iteration |
|---|---|---|
| Published by Ibex, configuration `small` | 2.47 | about 404,900, calculated from the score |
| Our simulator | 2.44 | 410,086 |

- **Published:** [Ibex's README](https://github.com/lowRISC/ibex/blob/c06c5bde6c73315f37d5523c5a3827380d71a7bf/README.md), revision `c06c5bd`. The number comes from a simulation of the processor's source code, with memory that answers in one cycle. `ibex_configs.yaml` describes `small` as our table does: 3 cycles for `mul`, 4 for `mulh`, no separate adder for branch targets, and no writeback stage.
- **Ours:** the CoreMark sources in the same revision, with the options of its makefile (`examples/sw/benchmarks/coremark/ibex/core_portme.mak`) for `rv32im`, which its documentation calls the best choice for `small`. CoreMark's own checksums were right. The number is the difference between 20 and 10 iterations, divided by 10, so start and end do not count.
- **No official result:** Ibex's copy of CoreMark is changed so that it accepts a run of less than 10 seconds.
- **What differs:** we used GCC 16.1.0, and the README does not name its compiler. The code for time and output is our own. So the 1.3 % also contains the difference between two compilers, and mistakes in the table could cancel each other out.
- **How much the setup matters:** [a paper](https://carrv.github.io/2021/papers/CARRV2021_paper_8_Gallmann.pdf) (Gallmann and others, CARRV 2021, Table 2) has 2.36 for the default Ibex, with GCC 10.2.0 and similar options. That is 4.7 % more cycles than in Ibex's README.

For the ARM7TDMI and the OR1200, we found no numbers that can be compared fairly. The Dhrystone and CoreMark scores that we found do not name the compiler, its options or the memory.
