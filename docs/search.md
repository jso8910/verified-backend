# Search for rules

**State: finding out what an ISA can do in one or two instructions is built,** in `crates/search`, and so are [larger patterns](#larger-patterns) for one instruction. `vb run search` takes all proved rules in [a run](harnesses.md#the-search-runs-first), also those for larger patterns. Not built: longer sequences.

## What it does

`vb find-operations ISA [--seconds LIMIT]` compares every instruction of an ISA, and every sequence of two, with every operation of [the catalogue](work-list.md#the-catalogue). It also reads what each instruction does as a [larger pattern](#larger-patterns). It proves the matches, and prints them as a [rule file](rules.md). `LIMIT` is the time that the solver has for one proof. The default is 60 seconds (decided on 29 December 2026): with it, everything about single instructions was decided on all eight ISAs. For sequences this is not so: eight for OpenRISC's `mul` by a constant stay undecided.

With `--log`, `vb find-operations` also says [what it does while it runs](#the-log), in the error output.

`vb work-list ISA FILE --seconds LIMIT` does the same search first. Then each entry of the [work list](work-list.md#what-one-instruction-can-do) says which instruction can do it.

It needs no LLM, and has no list or special case for any ISA. The ISA specification says what an instruction does, and the catalogue what an operation means.

## How it works

| Step | Code | What it does |
|---|---|---|
| 1. Patterns | `pattern.rs` | One operation with registers or constants as its operands. Comparisons and stores also with 0, 1 and -1. |
| 2. Candidates | `instructions.rs`, `numbers.rs` | For each instruction form, every choice of its operands that the pattern allows |
| 3. Trials | `trial.rs` | Runs each candidate on a few fixed inputs, and leaves out those that are wrong |
| 4. Decision | `judge.rs` | [Random inputs and then the solver](prover.md) decide about the rest. Random inputs also try the numbers of a rule, so they meet a condition such as `c == 16` |
| Single constants | `constant.rs` | Looks for constants for which an instruction without them [does the same](#instructions-for-one-constant) |
| Larger patterns | `reading.rs` | [Turns what an instruction does into a pattern](#larger-patterns) with several operations, for step 4 |
| Sequences | `pairs.rs`, `code.rs` | Makes and tries [sequences of two](#sequences-of-two), after step 4 for single instructions |

All but step 4 are sources of candidates. Step 4 takes rules from any source, and does not know how they were made. So other sources can be added later without writing it again.

### Candidates

An operand of an instruction can be:

- a register of the pattern, also the same one twice, or in another order
- a register that never changes, such as RISC-V's `x0`
- a fixed number: every value of an operand with up to 5 bits, and otherwise all from -31 to 31, because they can be distances or sizes ([decided](decisions.md#the-search-inside-a-run) on 30 December 2026), and numbers that are one group of ones or its inverse. So Lanai's `sext8` is found, which shifts by 24 and then by -24
- a number from a constant `c` of the pattern: `c`, `-c`, `~c`, `c + 1`, `c - 1`, `32 - c`, the lowest five bits of `c` or `-c`, or the upper part of `c`. `c + 1` is also tried with the condition `c != -1`, and `c - 1` with `c != 0`, because an unsigned comparison is wrong there. For the upper part, the rule gets the condition that all lower bits are 0, or that all are 1.
- the address of a symbol, or a word near the code
- a register for a second result that nobody uses, such as the lower half of a long product

### Trials

The random tester would take too long for all candidates. So `trial.rs` runs one instruction once for each input, and compares the result with all patterns of the same shape. The inputs are fixed, and constants are chosen so that the instruction can hold them.

A trial only leaves out candidates. Whatever it cannot run stays, for example everything with a symbol, because only the linker fills in the address. A trial decides nothing if the register of the result gets [a value that nobody knows](target-model.md#values-that-an-instruction-leaves-unknown). It also leaves out rules for shifts that apply only to distances of 0, or of 32 and more.

### Decisions

For each pattern, the best candidate is proved first. The order is [that of the compiler](decisions.md#rules-that-change-less), `Rule::priority`: fewer cycles, then fewer overwritten operands, additional registers, bytes and flags. If all of this is equal, the one with the fewest fixed numbers comes first. The place is `quality` in `judge.rs`.

The names of found rules begin with `search.`, such as `search.add`. Agents often choose names such as `add` themselves, so the mark avoids two rules with one name (Q415).

If a rule is proved, others for the same pattern are only tried if they apply to constants that it does not apply to. So the output does not list every way to add two registers. Which constants a rule applies to is tried for about 200 numbers, so a rule that only helps for others can be missing.

**All proofs of one pattern together get 10 minutes** ([decided](decisions.md#the-search-inside-a-run) on 30 December 2026). `limits.rs` has this limit:

- Only the solver's times count, added up over candidates with one instruction and with two: whether a rule is right, and whether its result may be in the stack pointer. Waiting and random inputs do not count, and neither do the questions that [look for a constant](#instructions-for-one-constant).
- The proof that uses up the time goes on until its own limit. No new one starts after it.
- Random inputs still sort out wrong candidates afterwards. The others are undecided, with this limit as the reason.
- A run can change it with `--pattern-seconds`. `vb find-operations` and `vb work-list` always use 10 minutes.
- Complete larger patterns with their [cases](#larger-patterns) are tried in a second round. If a pattern was in the first round too, its time there counts.

A candidate that the solver does not decide in time is neither right nor wrong. Only the prover's limit counts here. The setting `--question-seconds` is for other questions: about the target, where an unanswered one is an error that ends the search, and about the rules of a work list. So the output counts these and names each with its operation, as comments. The work list and the saved result name them too, also if another instruction does the operation. An instruction is not named if it was not tried, because a better one had already been proved.

### Instructions for one constant

OpenRISC's `l.extbz` has no number, but does the same as `and` with 255. The rule then has a condition, such as `if c == 255`. There is no list of such constants for any ISA:

- Every instruction is compared with the pattern for each of about 200 constants, the same ones as [below](#decisions).
- For instructions without any number, the solver looks for other constants that agree for all inputs of the trials. It stops after four, and then the result says so. For a rotation, it does not look for others, because 32 more does the same. If the solver has no answer in time, the instruction is listed as undecided, with a rule that has no condition.

The same inputs are used for all constants, so many wrong rules agree by chance: `xor` of a register with itself is 0, like "equal to 17" for every input that is not 17. So each match runs again with registers close to its own constant: the constant itself, one less, one more, and the positions where a row of equal bits ends. Only then does the prover get it. For OpenRISC, this leaves 177 questions for the solver instead of 1,083.

A rule for one constant never makes a more general rule unneeded. A few of them can cover every constant that is tried, but not all that the general one is for.

An instruction with a fixed number, such as ARM's `bic` with 5, is only compared for the first kind of constants. Sequences are not compared with single constants at all.

### Larger patterns

One instruction can do several operations, such as ARM's `add` with a shifted register: `(add $a (shl $b 5))`. There are too many such patterns to compare them all. So this goes the other way: it reads what the instruction does, and makes a pattern from it.

1. **The meaning.** `meaning.rs` in `crates/model` writes what an instruction does for [`find_instructions`](harnesses.md). The search uses the same trees, with a different register for each operand. An operand with a number stays open.
2. **Operations.** The notation calculates with 64 bits. Here it becomes operations with 32 bits. For example, a product of two numbers without a sign, shifted right by 32, is `mulhu`.
3. **Constants.** A number in the pattern that depends on an operand becomes `#c`, if one of the calculations [above](#candidates) gives the operand from `c` for all of about 16 examples. If not, each number of the operand gets a rule of its own.
4. **Cases.** The specification says what a shift does for every distance, for example 0 for 32 and more. In a pattern, such a shift has no defined result. So patterns with only one arm of each `select` are tried first, and the complete one only if none of them is right.
5. **The decision** is the same as for all other candidates.

The rules also use registers that no operand names, such as `sp` in `(load32 (add sp #c))`, and they can put the result into one, as in `(add sp #c) -> sp`.

The result does not have patterns with one operation, because the comparison above finds these. A pattern has at most 32 parts. A load is only its outermost operation, never inside ([decisions](decisions.md#applying-rules-)).

**One rule for each distance on ARM** (Q257, 30 December 2026). The kind of the shift and its distance are one operand there, with names such as `lsl #5`. A rule can only calculate a name that is a number. So the search writes 31 rules instead of one. A shorter notation comes later. The output first lists all larger patterns, and shows those that differ in one number as one line, such as `(add $a (shl $b N)), N from 1 to 31`.

**Every instruction that this does not work for is named with the reason.** The reasons on the eight ISAs are:

- It jumps to an address in a register, or always jumps.
- It can read a flag, which has no known value. The search refuses such an instruction even if its operator does not use the flag, although [the rule check](rules.md#what-the-tool-works-out-itself) accepts it then. This is why Lanai's loads and stores with two registers, such as `LD_RRM`, are missing: the same instruction can add with carry.
- It only changes flags, or does nothing.
- It uses the program counter, a list of registers, or has an effect that the specification does not describe.
- Its pattern would have more than 32 parts. These are OpenRISC's `DIV`, `FF1` and `FL1`. The comparison with the catalogue finds the first one.
- It needs a register whose value does not matter for the result, such as ARM's `UMLAL` for the lower half of its result. A rule must say what is in each operand.

An instruction with a reason can still be in the catalogue's part of the result.

### Sequences of two

The numbers were calculated on 29 December 2026 from the forms and operands of each ISA.

| ISA | Forms | Pairs with operands |
|---|---|---|
| toyshort | 44 | 6 million |
| toymin, toyflags | 38, 43 | 21 and 27 million |
| RV32IM, toymixed | 47, 46 | 51 and 57 million |
| OpenRISC | 71 | 120 million |
| Lanai | 243 | 21 billion |
| ARM | 915 | 96 trillion |

This is the number of ways to fill the operands of the first instruction, times that of the second, added up for all kinds of patterns. Nearly all of ARM's come from fixed shift distances in both instructions and from the 14 conditions.

The search meets fewer: nobody knows the flags before the first instruction, so it cannot be one with a condition. For ARM, at most 44,678 ways are left for a first instruction, and 1.8 trillion pairs. Their results fit into 60 MB, by calculation.

**On ARM, the complete search takes about 47 minutes.** It ran once in one process on 31 December 2026, on a server with 8 threads, in a debug build, with 60 seconds for each proof and 600 for each pattern. It needed at most 0.8 GB, and no shape reached the time limit for its pairs.

- The search for pairs took 23 minutes. The longest part, 9 minutes, is for the 30 patterns with a value from three registers without a constant (`Value 3 0`): 9.8 billion runs, and 3.9 million pairs that agree.
- Single instructions took 11 minutes, nearly all of them for `mul` by a constant.
- **For `mul` by a constant, the [time for one pattern](#decisions) is not enough.** 389 candidates are undecided. Nine took 60 seconds each, and soon after them no proof started any more. These nine multiply by 2^k - 1 with `RSB` and a shift. ARM's register 15 is read in another way than the others, and Z3 does not see early enough that `$a` cannot be there. Without this limit, an earlier version found 27 more rules for `mul`, in 42 minutes for this pattern alone. Everything else is decided.

No solver and no random tester can look at each. So pairs are sorted out by results:

1. **Each first instruction runs once for each input.** First instructions with the same results for all inputs form one group. They stay in a list, because equal results for a few inputs are no proof.
2. **Each second instruction runs once for each result that a first one can have**, one input after the other. After each input, only groups remain that still agree with some pattern. So most of the groups are never looked at one by one.
3. **For each group that agrees with a pattern for every input,** every pair in it is kept.
4. **Pairs with too few comparisons run again.** Each constant had only one set of registers so far. A pair that applies to only two constants was compared with two inputs. A bit field has no defined result for most registers, so nearly every input says nothing about it. Such a pair runs with up to 30 more sets of registers for each constant, until 128 inputs had a defined result (`More::compare`). In half of these sets, some registers are below 32, because they can be a distance or a size. A pattern without constants has only its registers, and starts with 16 sets of them. So its pairs always run with more, up to 128 (`enough_samples`). Whoever agrees with all becomes a candidate.
5. **Each pattern keeps only its best 4,096 candidates** (`MOST`), in the order in which they are decided. So the memory does not grow with the number of pairs. Each shape is decided directly after its search. If the best ones do not decide a pattern, the shape is searched again for those behind the last one. This goes on until nothing is left that could still be needed, so no candidate is left out silently. The exact cost of a pair takes much longer than a lower bound for it (`least_quality`). So a pair is left out early if already the bound is behind the last one that is kept.

Without step 4, Lanai's search did not end in 90 minutes: thousands of wrong pairs for multiplications, divisions and bit fields agreed by chance, and the solver needed up to two seconds for each. With it, 4 minutes are enough. The rules of the four toy ISAs and RV32IM are the same with and without it.

`code.rs` runs one instruction for 32 inputs at once. The evaluator of `isa-spec` would be too slow. A test compares both for every form of every ISA.

For constants, each of the two instructions can also have a part: the lower or the upper bits, the upper bits plus 1 for an instruction that extends the lower ones with their sign, or what is left after the largest number that fits. Two constants of one pattern can be added or subtracted.

The second instruction can use the results of the first one, and the flags that it always writes. A register that nobody wrote before is unknown, so such a pair is no candidate.

The search looks at most 30 minutes for the pairs of one shape, which is a kind of pattern with a number of registers and constants (`SHAPE_LIMIT`). All repeated searches of a shape count together, and so does the time to put its candidates in order. The time for decisions does not count. If the time is over, nothing that this search has found until then counts for the patterns that were still searched, and `vb find-operations` names each of them as not searched for sequences. If it was a repeated search, the rules that the complete searches before it have proved stay, and so do their undecided candidates ([decided](decisions.md#the-search-inside-a-run), Q441 and Q508). The work list then says `found` for an entry with such a rule, `undecided` if there are only undecided candidates, and `not_searched` instead of "nothing fits" if there is neither.

This leaves out a pair only if it is wrong for some input, or for one of these reasons, which do not depend on luck. The result counts or names the last three:

- **It cannot be better.** Proved rules with one instruction cover all constants that are tried, and none costs as many cycles as the sequence. `least_cycles` in `crates/rules` first leaves out pairs whose forms always cost more, whatever their operands are. Then the real cost of each remaining pair decides.
- **The second instruction uses nothing from the first one.** Then one instruction does the same alone. The only exception would be two stores that each write a part.
- **It applies to none of the constants that are tried, or only to a shift by 0.** LLVM leaves out such a shift, and nearly every instruction can do it. Then no entry with this pattern says that nothing fits.
- **The pattern has no defined result for any tried input to which it applies.** Each constant is first tried with one set of registers, so a pair for a single constant can have only one input. An example on toymin is a store of 16 bits that applies only to the constant 0: the address for this constant is odd, and such a store has no defined behavior. The pair is right, but nothing was compared. Then no entry with this pattern says that nothing fits either ([decided](decisions.md#the-search-inside-a-run), Q476).
- **An instruction cannot run in the trial.** Then no entry says that nothing fits.

### The log

`progress.rs` writes these lines, each with the seconds since the start. A shape is written as `Value 2 1`: a value from two registers and one constant.

- when the search for the pairs of a shape begins
- when it ends: the time, the number of candidates, the second instructions that took longest, and the two instructions that most candidates come from
- when the last decision for a shape has ended: the number of candidates, the time for pairs and for decisions, how many questions the solver got, how many are undecided, and whether the time limit stopped the search for pairs
- after that, a line for each pattern with undecided candidates, with their number. So their names are not lost if the search is aborted later.
- when a shape is searched again, because its best candidates were not enough

For two instructions, the number of candidates counts all pairs that agree with a pattern for every input, also those that are refused or cost too much. `Work::candidates` adds those with one instruction.

For two instructions, each shape is decided before the next one is searched, and the patterns of one shape are decided at the same time. So the time for decisions is added up over all processors.

### Saved results

`Found::save` writes a result as JSON, and `Found::read` reads it again. It has three versions:

- the revision of `isa-spec`
- a hash of all files here that can change the result. `crates/search/src/files.rs` lists them: `Cargo.lock`, the root `Cargo.toml`, all of `model`, `prover`, `rules`, `search`, `source-hash` and `toy-isas` without their tests, and the list of targets in `cli`. `crates/source-hash` makes the hash when the tool is built.
- the version of Z3, which `prover::solver_version` asks the loaded library for while the tool runs. An update of the system can change it without a new build. [Stored proofs](prover.md#stored-proofs) use the same function.

`Found::read` returns nothing if one of them has changed. It reads the versions first, because another version can have other fields. If a folder on this computer replaces `isa-spec`, it has no revision, and a saved result is never used again.

[A run](harnesses.md#the-search-runs-first) uses this, so that it does not search again when it continues. **`Found::read` does not compare the time limits.** A result made with `--seconds 1` is also read where 60 seconds are wanted, with everything that was undecided then. The file has its limits in `limit_seconds` and `pattern_limit_seconds`, so whoever reads it can compare. A run does.

Nothing in a saved file counts as proved: whoever uses its rules must prove them again.

## What it finds

### Single instructions and the catalogue

This is about single instructions. On 30 December 2026, with 60 seconds for each proof, everything was decided. The optional operations that one instruction can do for any registers, besides comparisons:

| ISA | Proved rules | Optional operations |
|---|---|---|
| toymin, toyflags, toyshort | 52, 30, 27 | None |
| toymixed | 87 | None. `select` only if one side of the comparison is 0. |
| RV32IM | 86 | `mul`, `mulhu`, `mulhs`, `divu`, `divs`, `remu`, `rems` |
| OpenRISC | 40 | `mul`, `divu`, `divs`, `rotr`. `rotl` only by a constant. |
| Lanai | 50 | `ctpop`, `ctlz`, `cttz` and the versions of the last two that are not defined for 0 |
| ARM | 44 | `mul`, `mulhu`, `mulhs`, `rotr`. `rotl` only by a constant. |

Claude compared the instructions that no rule uses with the ISA specifications, by their names and operands. They need flags or a condition, write back an address, use the program counter or certain registers, do several operations, do the same as an instruction that was found, or are listed below. OpenRISC's `l.ff1` and `l.fl1` count from 1, so counting zeros needs a second instruction, which the search finds for `cttznz`.

### Larger patterns and sequences

Measured on 30 December 2026 in a release build, with 60 seconds for each proof. Other programs ran at the same time, so the times are rough. The numbers are proved rules. "Catalogue" has single instructions and sequences of two, also rules for one constant.

| ISA | Time | Memory | Larger patterns | Catalogue, one instruction | Catalogue, two | Undecided |
|---|---|---|---|---|---|---|
| toyshort | 31 s | 1.0 GB | 18 | 234 | 103 | 0 |
| toymin | 47 s | 1.0 GB | 9 | 288 | 173 | 1 |
| toyflags | 53 s | 1.0 GB | 11 | 258 | 144 | 0 |
| RV32IM | 89 s | 1.0 GB | 15 | 409 | 190 | 0 |
| toymixed | 161 s | 1.0 GB | 18 | 527 | 242 | 0 |
| Lanai | 268 s | 2.3 GB | 50 | 456 | 379 | 0 |
| OpenRISC | 532 s | 1.0 GB | 12 | 270 | 213 | 8 |
| ARM, [on a server, in a debug build](#sequences-of-two) | 2,835 s | 0.8 GB | 2,105 | 454 | 301 | 389 |

**The numbers from -31 to 31** came after this, on 31 December 2026. The numbers of rules for Lanai and OpenRISC are from after it, and the times in the table from before. Both versions ran once, one after the other in one job on a server, in a release build:

| ISA | Before | After | Difference |
|---|---|---|---|
| toyshort | 52 s | 52 s | 0% |
| toymin | 74 s | 76 s | 3% |
| toyflags | 79 s | 86 s | 9% |
| RV32IM | 147 s | 165 s | 12% |
| toymixed | 208 s | 196 s | -6% |
| Lanai | 383 s | 391 s | 2% |
| OpenRISC | 584 s | 598 s | 3% |
| ARM, two runs each on 1 January 2027 | 2,879 and 2,924 s | 3,030 and 2,945 s | 5% and 1% |

On ARM, both versions find the same 2,858 rules. One run of the new version proved one more for `mul` by a constant, because how far these proofs come in their time depends on the computer. ARM's row in the table above is from before this change. Besides Lanai's `sext8`, the new rules are for one instruction. Nearly all are for one constant, such as `mul` by 1024 as a shift by 10. The rules of RV32IM and the toy ISAs did not change, except for one constant that the solver chooses for toymixed's `fshl`. The new version alone gave both of these constants, in two runs on different computers.

**What the new rules for one constant cost on Lanai** ([Q477](decisions.md#the-search-inside-a-run)). Measured on 1 January 2027 on a server where 22 to 119 threads were running, with the 766 rules of `rules/lanai/stage4-lanai`, and with the 113 new ones for one constant added. All in one job, three times each and in alternating order. Times are medians of processor time in seconds, with the smallest and largest. Tool and LLVM were release builds.

| | 766 rules | 879 rules |
|---|---|---|
| `vb generate`, without proofs | 14.3 (13.3 to 16.1) | 12.3 (11.8 to 18.3) |
| `vb work-list` | 25.5 (21.7 to 27.5) | 26.9 (24.5 to 27.3) |
| Building Lanai's part of `llc` and Clang again | 191.6 (190.5 to 192.0) | 178.7 (175.4 to 184.4) |
| Lanai's library for code generation | 1,979,280 bytes | 2,029,384 bytes (2.5% more) |

- **The times show no cost.** The ranges of `vb generate` and `vb work-list` overlap. The build took 190.5 to 192.0 s without the new rules, and only 175.4 to 184.4 s with them. That is probably chance: the server was shared with other programs, and nothing explains why more rules would make the build faster.
- Proving the 113 rules again took 70 seconds in one call, and all are right.
- **On Lanai, 111 of the 113 rules have no effect.** The work list says it: LLVM never makes `clmul` (22), and for `mul`, `mulhu`, `mulhs` and `divu` (89) no rule covers any registers. Only those for `geu` and `gtu` can be used. So this does not show what such rules cost where they are used.

**The same on OpenRISC,** where more of them can be used. The search finds 110 new rules for one constant there, and no longer finds 8 for `clmul`. 66 of the 110 can be used, 22 each for `mul`, `divu` and `mulhu`. `rules/or1k/stage4-or1k` already has 36 of them, among them all for `mulhu`. So it gets 74 new ones, and 44 of these can be used. Measured in the same way on the same day, with 38 to 128 running threads:

| | 432 rules, none of the 110 | 468 rules, `stage4-or1k` | 534 rules, all 110 |
|---|---|---|---|
| `vb generate`, without proofs | 3.6 (3.0 to 4.1) | 2.6 (2.4 to 3.8) | 3.6 (2.9 to 4.4) |
| `vb work-list` | 3.3 (2.4 to 3.7) | 2.6 (2.6 to 2.9) | 3.9 (3.4 to 4.1) |
| Building OpenRISC's part of `llc` and Clang again | 202.1 (190.1 to 208.6) | 205.8 (187.5 to 208.6) | 188.8 (186.6 to 205.6) |
| OpenRISC's library for code generation | 1,830,736 bytes | 1,851,088 bytes | 1,870,080 bytes |

- **The library gets 1.0% larger** than with the rules of `stage4-or1k`, and 2.1% larger than without any of the 110.
- **`vb generate` and the build show no cost,** because the ranges overlap. `vb work-list` took longer with all rules than with those of `stage4-or1k`. But the fewest rules took longer too, so three calls on this busy server do not show whether the rules are the reason.
- The 74 new rules were proved again, and all are right. Whether programs get faster is not measured.

OpenRISC's undecided ones are all for `mul` by a constant, such as `MULI` with `c - 1` and then `ADD`. They take nearly all of its time. The one of toymin is for a symbol, and its reason is that two relocations with the same operator do different things.

### Hand-written rules that it does not find

From an earlier measurement on the same day, without Lanai. Rewrites are not compared.

| Rules | Why |
|---|---|
| Three and more instructions for one operation, such as OpenRISC's `abs`, `ctlz`, `addsats` and `fshl` (21 rules), and 10 on ARM | The search only tries sequences of two. |
| Several operations with several instructions, such as `select_masked`, `sub_shl_sub` and `index_of_4`, on every ISA | A larger pattern is only found for one instruction. **This is left for LLMs.** |
| `(load32 sp)` and `(store32 sp $v)` on toyshort, and branches that compare `sp` with 0 on RV32IM | The search only uses certain registers if the instruction names them itself, and then with the number that it adds. |
| ARM's branches and `select` (30 rules) | They need two instructions, and this measurement had only one. A test finds the branches. |
| OpenRISC's `zext8` and `zext16` | They are found in another form: `(and $a #c)` if `c` is 255 or 65535. |

For many others, the search finds different instructions with the same cost. In one case they cost more: OpenRISC's `rotl` needs 4 cycles for the rules found, and 3 for the hand-written one. The reason is not known yet.

## What it does not find

- **A single instruction that reads flags or other registers which no operand names.** Nobody knows what is in them. As the second of two, it can read what the first one always writes, as in a conditional move after a comparison.
- **Operations on certain registers,** such as adding to the stack pointer with an instruction only for that.
- **Numbers that need another calculation** than those above.
- **A shift by any register on Lanai.** Its `sh` is not defined for distances above 31, so the rule needs a mask first, and more than two instructions.
- **An operand that is a list of registers.** Rules cannot use these.
- **Instructions that no rule can use.** The [work list](work-list.md#instructions-that-need-attention) names them with the reason.

## What is trusted

Nothing. A mistake here can miss a rule, or take longer, but cannot make a wrong rule count as proved. That is up to [the prover](prover.md#what-is-trusted).

"Nothing fits" in the work list is therefore not proved. It says that none of the sequences of one and two instructions that the search tried does the same. A longer one, or one with other constants, can still exist.

## How to test

- `cargo test -p source-hash` changes files in several ways and expects another hash.
- `cargo test -p search`
  - compares the trials with the random tester: for three toy ISAs, the tester must find an example against every candidate that the trials leave out. The only exception is a rule that shifts only by 0.
  - does the same for about 14,000 random sequences on each of four toy ISAs. If the tester finds nothing, the prover must find the mistake. Rules for constants that are not tried are an exception too. A sequence that is proved to be right may be missing only if the search names its pattern as not compared, and if the random tester says for every tried input to which it applies that the pattern has no defined result. Another test checks that both conditions are needed. It also checks that the lower bound for the order is never behind the exact order.
  - compares `code.rs` with the evaluator, for random operands of every form
  - checks that the trials keep an instruction that the evaluator cannot run, that a question about the target without an answer is an error, and that the hash covers every crate that the search is built from
  - checks on two ISAs that leaving out pairs early by the cost of their forms leaves out exactly those that cost more
  - checks on Lanai that two wrong sequences that agree by chance are left out, and that a right one for few constants stays. On toymin, it checks the same for three wrong ones without constants, which agree for the first 16 inputs.
  - keeps only 1, 2 or 10 candidates for each of nine patterns on two toy ISAs, and expects the same result as when all are kept. For some of them, the best ones are all wrong or undecided. It also checks that the log names each undecided pattern.
  - checks on toyflags that a right pair for `load16u` stays, although its load has no defined behavior for odd addresses
  - checks that a pattern is named as not compared, also if the same sequence is right for another pattern, and that only this pattern is named
  - uses up the time for all proofs of a pattern before, during and after the first one, and expects that no new proof starts, that random inputs still find the wrong candidate, and that another pattern has its own time
  - puts a larger pattern into both rounds, and expects that the time of the first one counts in the second
  - gives the candidates of a pattern in two parts, and expects that a rule that was proved before is not forgotten behind the first part, and that the time for all proofs counts over both
  - gives the search for sequences no time, and expects that it names every pattern that it did not search
- `cargo test -p cli --test search`
  - reads larger patterns on three toy ISAs, and compares all of them with a list. On ARM, it proves eight of them.
  - checks that similar patterns are one line
  - finds the rotation of OpenRISC, and that Lanai counts ones and zeros, and compares everything else that these two can do for any registers with a list from their manuals
  - checks for all ISAs that the instructions of every hand-written rule with one or two are among the candidates, if the rule is about one operation and not about certain registers. For ARM, sequences are only compared for branches. This takes 2 seconds. For `copy` and for `select` with four registers, the test would take longer than a minute.
  - finds sequences on OpenRISC, RV32IM, Lanai and toyshort, among them Lanai's `sext8`, and OpenRISC's instructions for `and` with 255 and 65535
  - finds an addition of 24 and of -24 on toymin, which only fixed numbers between the powers of two make possible
  - finds that `sltiu` with `c + 1` compares with "less or equal", but not for `c = -1`
  - checks for every hand-written rule that `least_cycles` is not more than the real cost
  - gives wrong rules, rules without instructions, and no time to the decision
  - checks the four cases in the work list, and saved results
  - searches without any time, and expects that everything that the solver would prove is named as undecided, and also instructions for which it would look for a constant
- The found rules for these operations of OpenRISC and Lanai are the same as the hand-written ones. The check `special_operations` of `scripts/e2e.sh ISA mc` shows that compiled C programs use their instructions.
- `VB_ISA=or1k cargo test --release -p cli --test search measure -- --ignored --nocapture` prints how long each pattern takes, with the number of candidates and questions. Then it reads larger patterns, and prints the time and the number of rules. At the end, it says for each hand-written rule whether the search has found the same instructions, or why not.
