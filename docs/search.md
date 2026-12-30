# Search for rules

**State: finding out what an ISA can do in one instruction is built,** in `crates/search`. Not built: sequences, larger patterns, and using the found rules in a run.

## What it does

`vb find-operations ISA [--seconds LIMIT]` compares every instruction of an ISA with every operation of [the catalogue](work-list.md#the-catalogue). It proves the matches, and prints them as a [rule file](rules.md). `LIMIT` is the time that the solver has for one proof. The default is 60 seconds (decided on 29 December 2026): with it, everything was decided on all eight ISAs.

`vb work-list ISA FILE --seconds LIMIT` does the same search first. Then each entry of the [work list](work-list.md#what-one-instruction-can-do) says which instruction can do it.

It needs no LLM, and has no list or special case for any ISA. The ISA specification says what an instruction does, and the catalogue what an operation means.

## How it works

| Step | Code | What it does |
|---|---|---|
| 1. Patterns | `pattern.rs` | One operation with registers or constants as its operands. Comparisons and stores also with 0, 1 and -1. |
| 2. Candidates | `instructions.rs`, `numbers.rs` | For each instruction form, every choice of its operands that the pattern allows |
| 3. Trials | `trial.rs` | Runs each candidate on a few fixed inputs, and leaves out those that are wrong |
| 4. Decision | `judge.rs` | [Random inputs and then the solver](prover.md) decide about the rest |

Steps 1 to 3 are one source of candidates. Step 4 takes rules from any source, and does not know how they were made. So other sources can be added later without writing it again.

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

For each pattern, the best candidate is proved first: the one with the smallest code, then the one that changes the fewest registers and flags besides its result, then the one with the fewest fixed numbers. Costs of instructions will replace this order. There is one place for it, `quality` in `judge.rs`.

If a rule is proved, others for the same pattern are only tried if they apply to constants that it does not apply to. So the output does not list every way to add two registers. Which constants a rule applies to is tried for about 200 numbers, so a rule that only helps for others can be missing.

A candidate that the solver does not decide in time is neither right nor wrong. Only the prover's limit counts here. The setting `--question-seconds` is for other questions: about the target, where an unanswered one is an error that ends the search, and about the rules of a work list. So the output counts these and names each with its operation, as comments. The work list and the saved result name them too, also if another instruction does the operation. An instruction is not named if it was not tried, because a better one had already been proved.

### Saved results

`Found::save` writes a result as JSON, and `Found::read` reads it again. It has three versions:

- the revision of `isa-spec`
- a hash of all files here that can change the result. `crates/search/src/files.rs` lists them: `Cargo.lock`, the root `Cargo.toml`, all of `model`, `prover`, `rules`, `search`, `source-hash` and `toy-isas` without their tests, and the list of targets in `cli`. `crates/source-hash` makes the hash when the tool is built.
- the version of Z3, which `prover::solver_version` asks the loaded library for while the tool runs. An update of the system can change it without a new build. [Stored proofs](decisions.md#stored-proofs) will use the same function.

`Found::read` returns nothing if one of them has changed. If a folder on this computer replaces `isa-spec` or another library, there is no revision, and a saved result is never used again. The build script asks `cargo metadata` for this, because `Cargo.lock` does not show a folder that `paths` in Cargo's configuration names. It runs again if a file with this configuration changes. Cargo cannot watch a missing file, so the repository has a `.cargo/config.toml` without settings. **Known gap:** a new configuration file in a folder above the repository or in `~/.cargo` is only noticed when the build script runs again for another reason.

A run of the harness will use this, so that it does not search again when it continues. **The time limit is not compared.** A result made with `--seconds 1` is also read where 60 seconds are wanted, with everything that was undecided then. The file has its limit in `limit_seconds`, so whoever reads it can compare.

Nothing in a saved file counts as proved: whoever uses its rules must prove them again.

## What it finds

On 30 December 2026, with 60 seconds for each proof, everything was decided. The optional operations that one instruction can do for any registers, besides comparisons:

| ISA | Proved rules | Optional operations |
|---|---|---|
| toymin, toyflags, toyshort | 52, 30, 27 | None |
| toymixed | 87 | None. `select` only if one side of the comparison is 0. |
| RV32IM | 86 | `mul`, `mulhu`, `mulhs`, `divu`, `divs`, `remu`, `rems` |
| OpenRISC | 40 | `mul`, `divu`, `divs`, `rotr`. `rotl` only by a constant. |
| Lanai | 50 | `ctpop`, `ctlz`, `cttz` and the versions of the last two that are not defined for 0 |
| ARM | 44 | `mul`, `mulhu`, `mulhs`, `rotr`. `rotl` only by a constant. |

Claude compared the instructions that no rule uses with the ISA specifications, by their names and operands. They need flags or a condition, write back an address, use the program counter or certain registers, do several operations, do the same as an instruction that was found, or are listed below. OpenRISC's `l.ff1` and `l.fl1` count from 1, so counting zeros needs a second instruction.

## What it does not find

- **An instruction that reads flags or other registers which no operand names,** such as a conditional move after a comparison. A rule with one instruction does not know what is in them.
- **Operations on certain registers,** such as adding to the stack pointer with an instruction only for that.
- **Numbers that need another calculation** than those above.
- **An instruction for one single constant,** except 0, 1 and -1 in comparisons and stores. For example, OpenRISC's `l.extbz` is `and` with 255. The prover accepts such a rule, but the search does not make it.
- **An instruction that the manual defines only for some values in registers.** Lanai's `sh` is not defined for distances above 31, so it cannot shift by any register alone. This is right: the rule needs a second instruction.
- **An operand that is a list of registers.** Rules cannot use these.
- **Instructions that no rule can use.** The [work list](work-list.md#instructions-that-need-attention) names them with the reason.

## What is trusted

Nothing. A mistake here can miss a rule, or take longer, but cannot make a wrong rule count as proved. That is up to [the prover](prover.md#what-is-trusted).

"Nothing fits" in the work list is therefore not proved. It says that the search compared every instruction in the ways listed above.

## How to test

- `cargo test -p source-hash` changes files in several ways and expects another hash.
- `cargo test -p search` compares the trials with the random tester: for three toy ISAs, the tester must find an example against every candidate that the trials leave out. The only exception is a rule that shifts only by 0. Other tests check that the trials keep an instruction that the evaluator cannot run, that a question about the target without an answer is an error, and that the hash covers every crate that the search is built from.
- `cargo test -p cli --test search`
  - finds the rotation of OpenRISC, and that Lanai counts ones and zeros, and compares everything else that these two can do for any registers with a list from their manuals
  - checks for all ISAs that the instruction of every hand-written rule with one instruction is among the candidates, if the rule is about one operation and not about certain registers
  - finds that `sltiu` with `c + 1` compares with "less or equal", but not for `c = -1`
  - gives wrong rules, rules without instructions, and no time to the decision
  - checks the four cases in the work list, and saved results
  - searches without any time, and expects that everything that the solver would prove is named as undecided
- The found rules for these operations of OpenRISC and Lanai are the same as the hand-written ones. The check `special_operations` of `scripts/e2e.sh ISA mc` shows that compiled C programs use their instructions.
