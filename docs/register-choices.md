# Which registers the compiler may choose

**State: the description is complete. [A test with every choice of registers](#how-to-test) and [the random tester](#the-random-tester) follow it.**

## What it does

A rule names values, and LLVM chooses a register for each. An instruction can do something else for one certain register, or if two operands are the same register. So a rule is right only if it is right for every choice that LLVM may make.

This page says which choices these are. **It was written from the code of LLVM and from what the generated compiler gives to LLVM, and not from [the prover](prover.md)** ([decision](decisions.md#random-inputs-and-the-prover)). The checks that follow it use `crates/rules/src/choices.rs`, which shares no code with the prover. So they do not repeat a mistake of the prover about registers.

One part of the page depends on the generator, because LLVM knows only what the generator tells it: [which values must be apart](#one-pseudo-instruction). So the test also takes the generator's own list, and looks for choices that this page excludes.

## How it works

The source of each fact is a function of LLVM, at the revision in `llvm/revision`, or a file of the generated compiler.

### Two ways to insert a rule

| | Separate instructions | One pseudo-instruction |
|---|---|---|
| Which rules | All others | Branches, and rules where an instruction reads a fixed register or flags that an earlier one wrote (`Rule::is_pseudo` in `crates/rules/src/sequence.rs`) |
| Order of the instructions | Any that keeps the meaning. Other instructions can come between them. | As in the rule |
| Registers | New ones for each instruction | One for each value, for the whole rule |

After register allocation, for copies and stack frames, only rules of separate instructions are used. There each value has one register too, which is one of the choices for separate instructions.

A rule may change from one way to the other when the generator changes. So a rule should be right for both. If it is wrong only for separate instructions although it becomes a pseudo-instruction, programs are not wrong today.

### Separate instructions

LLVM sees what each instruction reads and writes, also without an operand. It promises one thing: every operand that is read holds the right value, and no value is lost that is still needed. It promises nothing about which registers these are. So:

1. **Order.** An instruction can move before another one if neither reads or writes what the other writes (the schedulers, MachineSink, MachineLICM, MachineCSE). Two instructions that write the same register can also change places if nobody reads either value, as with flags (`ScheduleDAGInstrs::addPhysRegDeps` adds nothing between two dead results, and `markDead` in `Rules.cpp` marks them). Then a fixed register can have its last use earlier than in the rule.
2. **Every instruction has registers of its own.** Between two instructions, LLVM can copy a value, or store and load it (live range splitting, spilling).
3. **A register that is read** can be any of the operand's class that holds the value at that moment. That is
   - a register that holds nothing else that is still needed, or
   - one that holds an equal value already. This can be the register of another operand, a fixed register such as `sp` that is still in use, or the register of a result that replaces an equal value. LLVM removes copies and calculates equal things once (`RegisterCoalescer`, `MachineCopyPropagation::forwardUses`, `MachineCSE`, and "Replace other (un-tied) uses" in `TwoAddressInstructionPass`).

   So two operands with different names can be one register if their values are equal, and must be different ones otherwise.
4. **The same name twice in one instruction** is one register when LLVM allocates registers. Afterwards, `MachineCopyPropagation::forwardUses` looks at each operand by itself, and can replace the register of only one of them by another one with the same value:
   - One operand is read and written, and the other is only read. It never replaces the first.
   - The operands have different classes. It replaces only an operand whose class has the new register (`isForwardableRegClassCopy`). This can be the first or the second operand. LLVM 23.1.7 does this: on AArch64, `$q1 = COPY $q20` and `MULv8i16_indexed $q1, $q1, 0` become `MULv8i16_indexed $q20, $q1, 0` with `llc -run-pass=machine-cp`.
   - Only one of them is `renamable`. No way is known for this to happen: the register allocator marks all operands with values alike, and what our C++ inserts later is not marked at all.

   So in LLVM, two operands with the same name and class are one register, as far as is known. The prover should not rely on this (Q180). `SameName` in `choices.rs` has both ways.

   An implicit operand is never replaced either, and `hasImplicitOverlap` keeps an operand in the register of an implicit one. So it makes no difference between two operands that are only read. An implicit operand itself is a fixed register, and a value beside it can be there or in another register, as in point 3.
5. **A register that is written** can be any of the operand's class, except
   - one that another result of the instruction uses, also a result without an operand,
   - a fixed register whose value is needed after the instruction,
   - one that the ISA wants to be different. LLVM knows this as `@earlyclobber`.

   It can be the register of an operand that is read, whatever value that has, because the instruction reads first.
6. **An operand that is read and written,** `$a -> $b`. Directly before the instruction, `TwoAddressInstructionPass` copies `$a` to the register of `$b`. So:
   - `$a` itself stays where it was.
   - The register of `$b` must be free before the instruction reads. It cannot be that of another operand, unless that has an equal value.
   - It cannot be a fixed register that the instruction still reads. For the stack pointer, [only the generator ensures this](#the-result-in-the-stack-pointer), and it allows one case: `$a` is in `sp` already, so that the copy changes nothing.
   - If the register of `$b` is a fixed one, its old value is lost before the instruction reads. An operand that names this register reads `$a`. The rule check refuses such rules.
   - If `$a` is a fixed register, the copy is its last use there, if nothing reads it later. Then the instruction can already have another operand in this register.
7. **A fixed register of the rule** holds its value from the start of the rule, or from the instruction that writes it, until the last instruction that needs it there. If it is the result, it holds it until the end. Outside of these times, LLVM can use it for anything, if it can allocate it at all. It cannot allocate the stack pointer, so that always holds its own value. The register that a rule names, but does not change, can be in use after the rule or not.

   An instruction with `rd=r5 -> $b` does not need `r5` there, but only a copy of it. **LLVM can move this copy up, before other instructions of the rule,** and then use `r5` for something else. The scheduler prefers to put a copy from a fixed register next to where the value comes from (`biasPhysReg` in `MachineScheduler.cpp`). `llc` 23.1.7 does this for AArch64 with `-run-pass=twoaddressinstruction,machine-scheduler -mcpu=cortex-a57`: the copy of `$x5` for `%4:gpr64 = MOVKXi killed $x5, 7, 0` moves above an `ADDXrr` and a `MADDXrrr`. If the copy is written out before `machine-scheduler`, it also moves for `cortex-a53`, `cortex-a72` and `apple-m1`. It does not move for the generic processor. Nobody has tried this with our own compilers.

   For `rd=r5 -> r6`, `choices.rs` keeps `r5` in use until this instruction. LLVM could move that copy too, if `r6` is free for so long.

#### The result in the stack pointer

If the program copies a value to `sp`, for example for `llvm.stackrestore`, `selectCopy` in `InstructionSelector.cpp` gives the rule `sp` itself as the register of `$dst`. So `$dst` is there before LLVM allocates registers, and **every choice from above is possible for the other operands at the same time**: values in one register, or one value in two.

LLVM does not follow the value of a reserved register such as `sp`. If `$a -> $dst` replaces a value, the copy of `$a` to `sp` comes before the instruction, and an operand `sp` of the same instruction then reads `$a`. Only `keepsApart` in `Rules.cpp` prevents this, with the list from `Registers::overlaps`. `keeps_sp` in `choices.rs` says whether the list has this pair.

This is only so for `sp`:

- For every other register, such as those of arguments and return values, `selectCopy` leaves a copy, and `$dst` is a virtual register. Then LLVM chooses its register, or joins the two where no value is lost.
- A rule with `-> REGISTER` writes this register itself, also from the start. The rule names it, so its instructions read and write it in their order. The rule check refuses an instruction that replaces it and reads it in another operand.

What LLVM never does: write a value to a register that is still needed, even if the new value is equal to the old one.

### One pseudo-instruction

LLVM sees one instruction with all operands of the pattern, and one result for each value that is written. The generator tells it which results must not share a register with an operand. After register allocation, the instructions are expanded in their order, with one register for each value.

- Two operands of the pattern can share a register only if their values are equal. Values between the instructions never move to another register.
- A choice is possible if each instruction finds each value that it reads in its register. **This holds only if the generator knows every pair that must be apart** (`Registers::overlaps` in `registers.rs`), because after register allocation nothing but `keepsApart` in `Rules.cpp` checks it. If a pair is missing there, the compiler can make a choice that this page calls impossible.
- An operand that is read and written gets its copy directly before the instruction, as above.

### The random tester

`test.rs` chooses registers with `choices.rs`, and with nothing from the prover or `registers.rs` ([decision](decisions.md#the-random-tester-and-the-choice-of-registers)):

- For half of the inputs that it chooses, each value has one register for the whole rule.
- For the other half, it chooses an order of the instructions, and new registers just before each one. It takes registers that hold an equal value more often than chance would. An instruction that reads one value twice can have it in two registers.
- After half of those inputs, it runs the rule again, with one operand of the pattern equal to another value of the rule. This counts as one more input. Without this, a calculated value is nearly never equal to an operand.

It tries both ways for every `select` rule, also if today the generator inserts the rule in only one of them ([decision](decisions.md#the-random-tester-and-the-choice-of-registers)). The prover does the same. An example says which way failed: "inserted as separate instructions" or "inserted as one pseudo-instruction".

If too few registers are left after some choices, the input counts as skipped.

### Which registers there are

- **A value between instructions:** every register that LLVM allocates and that all operands with this value can name. It is never in the stack pointer, but only because the class `GPR` of the generated compiler has no `sp`. Otherwise, LLVM could put a value there whose only use is a copy to `sp` (`RegisterCoalescer::joinReservedPhysReg`). The comment at `becomes` in `InstructionSelector.cpp` says this too.
- **An operand of the pattern:** also the stack pointer, the frame pointer and the return address, if the program's value is there.
- **The result `$dst`:** also these, if the program wants it there. The generator can forbid the stack pointer for a rule.

- **An operand of the pattern can also be in a register that never changes,** such as `zero`, if its value is the same: [see below](#registers-that-never-change).

### Registers that never change

RISC-V's `x0` and Lanai's `r0` and `r1` always hold the same number. If an instruction does something else for the number of such a register, a rule can be wrong only there. This is where the compiler can use one, at the revision in `llvm/revision`:

| Where | Can a rule get one? | Tried with |
|---|---|---|
| **A rewrite names it in its replacement.** `replacement` in `Rules.cpp` passes the register on, `match` takes it as an operand of the next rule, and `allows` only asks whether every instruction with this operand can name it. | **Yes, both ways.** This is the only way that is known today. | A compiler for `toymixed` with such rewrites. `(sub zero $a)` became `sub r18, r0, r18`, and `(branch (ne $a zero) @l)` became a pseudo-instruction with `r0`. |
| **The program has a copy of it.** `RegisterCoalescer` (`joinReservedPhysReg`) replaces the copy by the register. | Not today. It does so only if the class of the value has the register, and copies have the class `GPR`, which leaves these out. | Two functions for `llc -run-pass=register-coalescer` on RV32IM. With `gpr`, the copy stayed. With a class of all registers, the operand became `$r_zero`. |
| **The same after register allocation.** `MachineCopyPropagation::forwardUses` leaves out reserved registers, but not constant ones (`isConstantPhysReg`). | Not today. It only replaces operands that are `renamable`, and our targets mark none ([Q180](decisions.md#an-instruction-that-reads-the-same-value-twice)). | `llc -run-pass=machine-cp` on RV32IM changed nothing |

In all three, only an operand that is read can get it, and only one whose value was there before the rule:

- **A result is never there.** LLVM does not allocate these registers, and no pass gives a result to one.
- **An operand that is read and written, `$a -> $b`, is never there.** The instruction uses the register of `$b`. `$a` itself can be in such a register before the copy, and other instructions of the rule can read it there.
- **A value between instructions is never there,** because an instruction writes it. The passes above replace only copies.

`Registers::constants` in `registers.rs` has these registers for the prover, and `choices.rs` has them for the random tester and for the test of every choice. The two are written independently. `Registers::classes` leaves them out, because the generator gives those classes to LLVM.

**Three problems of the generated compiler,** the first two found with the same programs. No hand-written rewrite names such a register, so nothing shows them today:

- If the operand is `$a -> $b`, an `assert` of LLVM fails: "cannot make instruction into two-address form", because `TwoAddressInstructionPass` wants a virtual register there. `scripts/build-llvm.sh` turns assertions on. Without them, the behavior is undefined.
- In a pseudo-instruction, LLVM's verifier reports "Illegal physical register for instruction", because the class of the operand leaves the register out.
- If no rule covers a `select` with such an operand, `selectByBranch` in `Rules.cpp` treats the register like a virtual one, and `TargetLowering.cpp` puts it into a `PHI`. Found by reading, and not tried.

## What is trusted

That this page is right about LLVM. It comes from reading, and no test compares it with LLVM. LLVM may do less than the page says: "an equal value" means here that two numbers are equal, but LLVM must know that they always are. For most pairs of values some program exists where it knows, because an operand of the pattern can be the same calculation as a value inside the rule.

## How to test

### Every choice of registers

`cargo test -p rules --test choices` compares the prover with this page, for about 2,400 rules that the rule check accepts. It must find each kind of mistake that the prover has had, and `former_mistakes_are_wrong` checks that the list has a rule for each one which is wrong for no other reason. It also fails if the prover gives no answer about a rule, and if the numbers of right, wrong and refused rules change. The complete list has 363,185 rules, and takes about 8 hours of processor time:

`DOMAINS=0 RIGHT=10 VB_BACKGROUND=1 scripts/heavy.sh cargo test -p rules --test choices all_short_rules -- --ignored --nocapture`

With `DOMAINS=1`, it also asks about each pattern only for equal and only for different inputs. That is 2,435,379 rules, and has not run completely. `THREADS=8` uses more threads, and `PART=0/2` and `PART=1/2` are the two halves of a list. The test prints every wrong proof at once, and how far it is. `STEP=199` takes all rules of one instruction, but only every 199th program of two. `RIGHT=10` asks the prover about every wrong rule, but only about every tenth right one, because only a wrong one can show a wrong proof. The test prints how many it asked. `EXAMPLES=100` prints more examples of each kind.

The test uses `toytiny`, [a toy ISA](toy-isas.md) with four registers for operands and values of two bits. Its instructions do something else if one certain register is named, or if two operands are one register.

1. **`programs.rs` writes the rules.** They are all of one or two instructions within these limits: at most one instruction with such an odd case, one fixed register and two other values in the pattern. For each, it writes the patterns that say what the instructions do in their usual and their odd case. Each pattern is also asked about only for two equal inputs, and only for two different ones.
2. **`runs.rs` runs each rule** for all inputs with every choice from `choices.rs`, in every order and in both ways to insert a rule. If the generator's list lets the result replace `sp` while an operand reads it, it does so. It calculates with the evaluator of `isa-spec`, and not with the prover. It also runs every choice of one register for each value that the generator's own list (`Registers::conditions`) allows. If this page excludes such a choice, the test fails and names the rule, whether the rule is right with it or not.
3. **`main.rs` asks the prover.** A rule that it calls proved must be right in every run. The test also counts the rules that are right although the prover refuses them. These are no mistakes.

**The complete list on the prover of f372c75,** on 30 December 2026 with `DOMAINS=0 RIGHT=10`, in two halves of 8 threads and 35 minutes each. This includes the correction of point 7 (a copy of a fixed register can move up). Against the list before it, 118 rules went from right to wrong, also for the prover. **No rule that it proved is wrong,** no proof ended without a decision, and the generator allowed no choice that this page excludes:

| Rules | Number |
|---|---|
| All | 363,185 |
| The rule check refuses them | 159,598 |
| Wrong, also for the prover | 112,474 |
| Right only because they become a pseudo-instruction. The prover refuses them. | 2,876 |
| Unsupported, or the prover says that they can never apply | 1,728 |
| Right. **The prover was asked about 8,648 of them.** | 86,535 |

Of those 8,648, it proved 8,023. It called 599 wrong: 215 because one value can be in two registers, and 384 because it lets a value be where this page says that LLVM never puts it. It gave no answer for the other 26, which are also among the 1,728.

**What the short list finds in older versions of the prover,** on 30 December 2026, before `ign_sp` and `cmp_sp` were added. The numbers are rules that it proved although they are wrong:

| Mistake | aaf2f9f | e919b92 | 464dda0 | b6b099a |
|---|---|---|---|---|
| It counted the old value of a fixed register as needed until the end, also where an instruction replaces it | 12 | 0 | 0 | 0 |
| It counted a fixed register as in use after its last use | 9 | 9 | 0 | 0 |
| An instruction replaces a fixed register that it also reads (Q170). The rule check refuses these now. | 5 | 5 | 0 | 0 |
| One instruction changes a copy of `sp`, and the pattern does not name `sp` | 8 | 8 | 6 | 0 |
| One value is in two registers (Q180) | 3 | 3 | 3 | 0 |

In the first two versions, two of the rules with `sp` may belong to the second mistake.

**A pair that the generator's list missed in b6b099a:** an instruction reads `sp` with an operand, the pattern does not name `sp`, and the result replaces another value in `sp`. The table does not count these rules. The short list has two kinds:

- Rules that are right in spite of it, such as `IGN_SP rd=$a -> $dst ra=sp`. The test names the choice.
- Wrong rules that b6b099a proved, such as `IGN_SP rd=sp -> $t ra=sp` before `CMP_SP rd=$a -> $dst ra=sp rb=$t`. They are wrong only if `$dst` is in `sp` and `$t` in `r1`, which has an equal value.

**A register that never changes.** A second list has 579 rules for `toytiny0`. That is `toytiny`, but `r1` is always 0, and `ADD` adds 1 more if `ra` names it. The prover is asked about every right rule there. `an_operand_can_be_in_a_register_that_never_changes` has the rule for this `ADD`. It asks the prover, the random tester and the runs of this test one after the other, and each must find that the rule is wrong. `a_register_can_always_be_minus_1` asks the prover and the random tester the same about a register like Lanai's `r1`.

**Forms with a fixed register,** which is `r1` or `r2`:

- an operand that is read, written, or both, as in `ra=r1`, `rd=r1`, `rd=r1 -> $t`, `rd=$a -> r1` and `rd=r1 -> r1`
- a value that is changed on the way from one fixed register to another, as in `rd=r2 -> r1`. Only here can a rule name both.
- the same with the stack pointer, as in `rd=sp -> r1` and `rd=sp -> $dst`, and two instructions that name it, as in `IGN_SP rd=$a -> $dst ra=sp`. The pattern names `sp` only if the usual or odd result depends on it.
- two instructions that write the same flag, which nobody reads. Only `former_mistakes_are_wrong` has a rule where their order matters, because it names `r1` and `r2`.
- instructions that read `r1`, write it, or read it and change another register, without an operand for it
- the result of the rule in `r1` or `r2`, written by the first or the second instruction

**What the test does not cover:**

- rules of three instructions, two odd instructions, or two fixed registers in any other form
- `sp` as a result, and the question of whether the result may be there
- memory, branches, flags that an instruction reads, and constants
- rules that name a register which never changes, or an instruction that uses one by itself. [The list for such registers](#every-choice-of-registers) only has operands that the compiler puts there.
- an operand that reads `sp`, except in `ign_sp`, whose result does not depend on `sp`, and in `cmp_sp`, where it depends on `sp` only if `rb` is `r1`
- the reviewer's rule that found the gap in b6b099a, because it has three instructions. `cmp_sp` shows the same gap with two.
- mistakes in this page, in `choices.rs`, or in the evaluator
