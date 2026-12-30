# Search for rules

**State: finding out what an ISA can do in one or two instructions is built,** in `crates/search`. Not built: larger patterns, longer sequences, and using the found rules in a run. For ARM, sequences were [not searched for all patterns](#sequences-of-two) yet.

## What it does

`vb find-operations ISA [--seconds LIMIT]` compares every instruction of an ISA, and every sequence of two, with every operation of [the catalogue](work-list.md#the-catalogue). It proves the matches, and prints them as a [rule file](rules.md). `LIMIT` is the time that the solver has for one proof. The default is 60 seconds (decided on 29 December 2026): with it, everything about single instructions was decided on all eight ISAs. For sequences this is not so: on a busy computer, one for OpenRISC's `mul` by a constant stayed undecided.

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
| Sequences | `pairs.rs`, `code.rs` | Makes and tries [sequences of two](#sequences-of-two), after step 4 for single instructions |

All but step 4 are sources of candidates. Step 4 takes rules from any source, and does not know how they were made. So other sources can be added later without writing it again.

### Candidates

An operand of an instruction can be:

- a register of the pattern, also the same one twice, or in another order
- a register that never changes, such as RISC-V's `x0`
- a fixed number: every value of an operand with up to 5 bits, and otherwise numbers that are one group of ones or its inverse
- a number from a constant `c` of the pattern: `c`, `-c`, `~c`, `c + 1`, `c - 1`, `32 - c`, the lowest five bits of `c` or `-c`, or the upper part of `c`. `c + 1` is also tried with the condition `c != -1`, and `c - 1` with `c != 0`, because an unsigned comparison is wrong there. For the upper part, the rule gets the condition that all lower bits are 0, or that all are 1.
- the address of a symbol, or a word near the code
- a register for a second result that nobody uses, such as the lower half of a long product

### Trials

The random tester would take too long for all candidates. So `trial.rs` runs one instruction once for each input, and compares the result with all patterns of the same shape. The inputs are fixed, and constants are chosen so that the instruction can hold them.

A trial only leaves out candidates. Whatever it cannot run stays, for example everything with a symbol, because only the linker fills in the address. It also leaves out rules for shifts that apply only to distances of 0, or of 32 and more.

### Decisions

For each pattern, the best candidate is proved first. The order is [that of the compiler](decisions.md#rules-that-change-less), `Rule::priority`: fewer cycles, then fewer additional registers, bytes and flags. If all of this is equal, the one with the fewest fixed numbers comes first. The place is `quality` in `judge.rs`.

If a rule is proved, others for the same pattern are only tried if they apply to constants that it does not apply to. So the output does not list every way to add two registers. Which constants a rule applies to is tried for about 200 numbers, so a rule that only helps for others can be missing.

A candidate that the solver does not decide in time is neither right nor wrong. Only the prover's limit counts here. The setting `--question-seconds` is for other questions: about the target, where an unanswered one is an error that ends the search, and about the rules of a work list. So the output counts these and names each with its operation, as comments. The work list and the saved result name them too, also if another instruction does the operation. An instruction is not named if it was not tried, because a better one had already been proved.

### Instructions for one constant

OpenRISC's `l.extbz` has no number, but does the same as `and` with 255. The rule then has a condition, such as `if c == 255`. There is no list of such constants for any ISA:

- Every instruction is compared with the pattern for each of about 200 constants, the same ones as [below](#decisions).
- For instructions without any number, the solver looks for other constants that agree for all inputs of the trials. It stops after four, and then the result says so. For a rotation, it does not look for others, because 32 more does the same. If the solver has no answer in time, the instruction is listed as undecided, with a rule that has no condition.

The same inputs are used for all constants, so many wrong rules agree by chance: `xor` of a register with itself is 0, like "equal to 17" for every input that is not 17. So each match runs again with registers close to its own constant: the constant itself, one less, one more, and the positions where a row of equal bits ends. Only then does the prover get it. For OpenRISC, this leaves 177 questions for the solver instead of 1,083.

A rule for one constant never makes a more general rule unneeded. A few of them can cover every constant that is tried, but not all that the general one is for.

On 30 December 2026, the search for one instruction needed 27 seconds for OpenRISC, in a debug build with all processors, and 569 seconds before with three. With three processors, it now needs 60 to 68 seconds. Most of that is the random tester: it never meets a condition such as `c == 16`, and gives up after a second.

An instruction with a fixed number, such as ARM's `bic` with 5, is only compared for the first kind of constants. Sequences are not compared with single constants at all.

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

On 30 December 2026, ARM's pairs were searched for all patterns without a constant and with at most two registers, and for branches, stores and values with a constant and no more than one register, except values from one register and one constant. That one did not end in 24 minutes. With one instruction alone, `mul` by a constant needs 33 minutes, because the solver does not decide 30 rules for one constant in 60 seconds each, one after the other. These multiply by 2^k - 1 with `RSB` or `RSBS` and a shift, and are listed as undecided. The constant is not the reason: a number in its place is as slow. ARM's register 15 is read in another way than the others, and Z3 does not see early enough that `$a` cannot be there. All other patterns need at most 32 seconds each. The other patterns have not run. The largest one that ended needed 262 seconds and 1.1 GB. That was with the size as the first criterion. With cycles, more patterns need sequences, and the same one needed 286 seconds.

No solver and no random tester can look at each. So pairs are sorted out by results:

1. **Each first instruction runs once for each input.** First instructions with the same results for all inputs form one group. They stay in a list, because equal results for a few inputs are no proof.
2. **Each second instruction runs once for each result that a first one can have**, one input after the other. After each input, only groups remain that still agree with some pattern. So most of the groups are never looked at one by one.
3. **For each group that agrees with a pattern for every input,** every pair in it becomes a candidate.

`code.rs` runs one instruction for 32 inputs at once. The evaluator of `isa-spec` would be too slow. A test compares both for every form of every ISA.

For constants, each of the two instructions can also have a part: the lower or the upper bits, the upper bits plus 1 for an instruction that extends the lower ones with their sign, or what is left after the largest number that fits. Two constants of one pattern can be added or subtracted.

The second instruction can use the results of the first one, and the flags that it always writes. A register that nobody wrote before is unknown, so such a pair is no candidate.

The search looks at most 30 minutes for the pairs of one shape, which is a kind of pattern with a number of registers and constants (`SHAPE_LIMIT`). The time for decisions does not count. If the time is over, nothing that was found for this shape counts, and `vb find-operations` names each of its patterns as not searched for sequences. The work list then says `not_searched` instead of "nothing fits".

This leaves out a pair only if it is wrong for some input, or for one of these reasons, which do not depend on luck. The result counts or names the last two:

- **It cannot be better.** Proved rules with one instruction cover all constants that are tried, and none costs as many cycles as the sequence. `least_cycles` in `crates/rules` first leaves out pairs whose forms always cost more, whatever their operands are. Then the real cost of each remaining pair decides.
- **The second instruction uses nothing from the first one.** Then one instruction does the same alone. The only exception would be two stores that each write a part.
- **It applies to none of the constants that are tried.**
- **An instruction cannot run in the trial.** Then no entry says that nothing fits.

### Saved results

`Found::save` writes a result as JSON, and `Found::read` reads it again. It has three versions:

- the revision of `isa-spec`
- a hash of all files here that can change the result. `crates/search/src/files.rs` lists them: `Cargo.lock`, the root `Cargo.toml`, all of `model`, `prover`, `rules`, `search`, `source-hash` and `toy-isas` without their tests, and the list of targets in `cli`. `crates/source-hash` makes the hash when the tool is built.
- the version of Z3, which `prover::solver_version` asks the loaded library for while the tool runs. An update of the system can change it without a new build. [Stored proofs](prover.md#stored-proofs) use the same function.

`Found::read` returns nothing if one of them has changed. If a folder on this computer replaces `isa-spec`, it has no revision, and a saved result is never used again.

A run of the harness will use this, so that it does not search again when it continues. **The time limit is not compared.** A result made with `--seconds 1` is also read where 60 seconds are wanted, with everything that was undecided then. The file has its limit in `limit_seconds`, so whoever reads it can compare.

Nothing in a saved file counts as proved: whoever uses its rules must prove them again.

## What it finds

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

## What it does not find

- **A single instruction that reads flags or other registers which no operand names.** Nobody knows what is in them. As the second of two, it can read what the first one always writes, as in a conditional move after a comparison.
- **Operations on certain registers,** such as adding to the stack pointer with an instruction only for that.
- **Numbers that need another calculation** than those above.
- **A shift by any register on Lanai.** Its `sh` is not defined for distances above 31, so the rule needs a mask first, and more than two instructions.
- **An operand that is a list of registers.** Rules cannot use these.
- **Instructions that no rule can use.** The [work list](work-list.md#instructions-that-need-attention) names them with the reason.

## What is trusted

Nothing. A mistake here can miss a rule, or take longer, but cannot make a wrong rule count as proved. That is up to [the prover](prover.md#what-is-trusted).

"Nothing fits" in the work list is therefore not proved. It says that the search compared every instruction and every sequence of two in the ways listed above.

## How to test

- `cargo test -p source-hash` changes files in several ways and expects another hash.
- `cargo test -p search`
  - compares the trials with the random tester: for three toy ISAs, the tester must find an example against every candidate that the trials leave out. The only exception is a rule that shifts only by 0.
  - does the same for about 14,000 random sequences on each of four toy ISAs. If the tester finds nothing, the prover must find the mistake. Rules for constants that are not tried are an exception too.
  - compares `code.rs` with the evaluator, for random operands of every form
  - checks that the trials keep an instruction that the evaluator cannot run, that a question about the target without an answer is an error, and that the hash covers every crate that the search is built from
  - checks on two ISAs that leaving out pairs early by the cost of their forms leaves out exactly those that cost more
  - gives the search for sequences no time, and expects that it names every pattern that it did not search
- `cargo test -p cli --test search`
  - finds the rotation of OpenRISC, and that Lanai counts ones and zeros, and compares everything else that these two can do for any registers with a list from their manuals
  - checks for all ISAs that the instructions of every hand-written rule with one or two are among the candidates, if the rule is about one operation and not about certain registers. For ARM, only those with one instruction.
  - finds sequences on OpenRISC, RV32IM, Lanai and toyshort, and OpenRISC's instructions for `and` with 255 and 65535
  - finds that `sltiu` with `c + 1` compares with "less or equal", but not for `c = -1`
  - checks for every hand-written rule that `least_cycles` is not more than the real cost
  - gives wrong rules, rules without instructions, and no time to the decision
  - checks the four cases in the work list, and saved results
  - searches without any time, and expects that everything that the solver would prove is named as undecided, and also instructions for which it would look for a constant
- The found rules for these operations of OpenRISC and Lanai are the same as the hand-written ones. The check `special_operations` of `scripts/e2e.sh ISA mc` shows that compiled C programs use their instructions.
- `VB_ISA=or1k cargo test --release -p cli --test search measure -- --ignored --nocapture` prints how long each pattern takes, with the number of candidates and questions. At the end, it says for each hand-written rule whether the search has found the same instructions, or why not.
