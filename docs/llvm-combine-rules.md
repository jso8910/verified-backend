# What LLVM's own combine rules are worth

Measured on 1 January 2027 by vb-advisor, without an LLM run. This is about LLVM's own RISC-V backend, not about ours.

**Most of LLVM's combine rules did nothing for the programs that we measured.** A combine rule replaces a few operations by better ones before instructions are selected.

| GlobalISel's combine rules | Rules | Change no program when switched off alone | Cycles at `-O2` without all of them |
|---|---|---|---|
| Before legalization | 266 | 228 | +3.6% |
| After legalization | 40 | 30 | +2.4% |
| Both | 306 | 258 | +9.0% |

- **Ten rules did nearly all the work of the first group.** With only these, and all rules of the second group, programs needed 0.3% more cycles than with all rules.
- **Only three rules cost more than 1% each** when they are missing: `not_cmp_fold` 9.7%, `mul_to_shl` 2.0% and `extending_loads` 1.1%.
- **Some rules only work together.** `opt_brcond_by_inverting_cond` turns the condition of a branch around, and `not_cmp_fold` cleans that up. Without the second one, cycles rise by 9.7%, and without both by only 0.1%. So measuring one rule at a time can mislead, also for our rules.
- **Two rules are needed for another reason.** Without `copy_prop`, one program did a misaligned access and failed. Without `integer_of_truncate`, Clang did not finish four programs within 120 seconds. With only the ten rules, `integer_of_truncate` is off too, and everything worked. We have not looked for the cause of either.

## What it means for this project

**The designer's interpretation:** an efficient LLVM backend may need less work than its size suggests, except for the last 5 to 10% of performance. If so, a small number of well-chosen rules could bring a generated backend close to one written by hand.

The measurement fits this, but does not prove it:

- It is one ISA and [a few mostly small programs](testing.md#benchmark-programs). Other programs may need other rules.
- The ten rules were chosen with the same programs that measured them.
- LLVM's steps before the backend stayed on, such as InstCombine, which has many rules of its own. So did everything else in the backend, such as register allocation.
- It holds for GlobalISel, which our backends use too. **Clang's usual way for RISC-V, SelectionDAG, depends much more on its combines:** it needs 30% more cycles without them. Single rules were not measured there. With all rules, GlobalISel needs 3.5% more cycles and 4.8% more bytes than the usual way.

## Combine rules and peephole steps

Each number is divided by the same compiler with everything switched on.

| Switched off | Cycles at `-O2` | Bytes at `-Os` |
|---|---|---|
| All combine rules, usual way | 1.301 | 1.232 |
| All combine rules, GlobalISel | 1.090 | 1.049 |
| All peephole steps that have a switch, usual way | 1.001 | 1.002 |
| All peephole steps that have a switch, GlobalISel | 1.001 | 1.005 |

**Peephole steps bring little there.** This suggests that they are worth little for us too, but [our own measurement](next-steps.md#7-is-a-peephole-step-worth-it) has to show that: our code has other redundancies, and steps without a switch were not measured.

Twenty random halves of the 266 rules were switched off too. Cycles rose by 0.1% to 11.6%, and by 4.0% on average. Much of that depends on whether the half contains `not_cmp_fold` without its partner.

## How it was measured

Clang 23.1.7 for RV32IM, with the options of [the comparison with a mature compiler](testing.md#compared-with-a-mature-compiler). The numbers are geometric means over the 21 groups of the visible half. Each variant compiled 34 programs. **The table of single rules compares only 29 programs,** because five failed or did not finish in one of its variants. The random halves compare 33.

A temporary change of `vb compare-compilers` measured Clang once for each list of options, and also compared the files that Clang wrote. "Changes no program" means that all of them were the same at `-O2` and `-Os`. The change is not in git. The options:

| What | Options of Clang |
|---|---|
| GlobalISel | `-fglobal-isel` |
| Combine rules before or after legalization off | `-mllvm -riscvprelegalizercombiner-disable-rule=LIST` or `-mllvm -riscvpostlegalizercombiner-disable-rule=LIST`, with numbers of rules, or `*` for all |
| All combines of the usual way off | `-mllvm -combiner-disabled` |
| Peephole steps off | `-mllvm -disable-peephole`, `-mllvm -riscv-disable-sextw-removal`, `-mllvm -riscv-enable-machine-combiner=false`, and `-mllvm -opt-disable=` with `riscv-merge-base-offset,riscv-fold-mem-offset,riscv-copyelim,riscv-late-branch-opt,machine-latecleanup` |

The ten rules, with their numbers in LLVM 23.1.7: `copy_prop` (19), `mul_to_shl` (20), `mul_by_neg_one` (23), `extending_loads` (74), `match_selects` (133), `not_cmp_fold` (143), `opt_brcond_by_inverting_cond` (144), `fold_binop_into_select` (204), `urem_by_const` (206) and `srem_by_const` (207). `llvm-tblgen -gen-global-isel-combiner -combiners=RISCVPreLegalizerCombiner` shows the number of each rule.
