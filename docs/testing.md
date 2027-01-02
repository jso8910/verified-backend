# Testing

**State: built.** The tests of whole targets are in `crates/cli/tests/mc`, their inputs in `tests`, and the scripts in `scripts`. `crates/programs` compiles, links and loads the C programs. Its module `suites` knows how each program of `tests/c`, Embench, TACLeBench and the device libraries is built and checked, and which ones cannot work on an ISA. The crate returns errors, so that other parts of the tool can use it too, such as [measuring a change](harnesses.md#measuring-a-change).

## What it does

It checks that a generated target makes correct programs. `vb prove` can prove single rules. For everything that is not a rule, tests stay the only evidence.

## How it works

| Command | What it runs | Needs |
|---|---|---|
| `cargo test` | Tests of each crate. Those that need LLVM are skipped and shown as ignored. | Clang |
| `scripts/e2e.sh ISA model` | Compares the [target model](target-model.md) with the expected one | |
| `scripts/e2e.sh ISA mc` | Generates all targets, builds LLVM with them, and runs all tests of one ISA, with [short versions](#short-and-complete-versions) of GCC's tests, TACLeBench and the device libraries. [Missing answers about the stack pointer](prover.md#stored-proofs) are asked for, never left out. | A long LLVM build the first time |
| `scripts/e2e.sh ISA mc-all` | The same with the complete versions, in the background | The same |
| `scripts/e2e.sh ISA required` | The same with only the rules for [required entries](work-list.md#entries) of the work list | Another LLVM build. Not at the same time as `mc` for one ISA. |
| `vb check-rules ISA FILE` | Runs each [rule](rules.md) on random inputs | |
| `scripts/check-llvm-patch.sh NAME` | Tests [the LLVM patch](../llvm/README.md) alone | An LLVM build |
| `scripts/check-c-tests.sh` | Checks the C test programs themselves, on the host with Clang's sanitizers | Clang |

### Unseen ISAs

The CLI keeps the mark in `crates/cli/src/unseen.rs`. The test registers an
invented ISA in its own copy of the CLI. The public target list and normal
model and machine-code checks leave out marked targets.

The CLI checks the arguments before parsing options or opening files. By default,
a marked command runs in a child with both output streams connected to the null
device. It prints a fixed result from the child's exit status, including when the
child crashes. Its exit code is 0 or 1. For example, a passed work-list command
means the list was computed. A successful proof establishes that a rule is correct
in the model. The child reads the same standard input, so rules can come from a
pipe. `--show-unseen-details` prints the warning and explains it on both streams
before the command runs.

- **Core dumps** are off for a marked command, with and without details, and in
  `scripts/heavy.sh` and the machine-code tests for all ISAs. The limit
  is 1 byte, because with 0 Linux still starts systemd-coredump, which logs the
  command line.
- **After Ctrl-C** or another signal that ends the command, Linux ends the child
  too, so no long proof goes on in the background. This is not certain for a public
  ISA, or for a marked one with details: the solver handles Ctrl-C itself during a
  question, and `vb prove` once went on after it. Then end it with `kill`.
- **Protected files need a marked target.** Otherwise the command prints only
  `not passed`. A file is protected if its path leads into an `unseen-isa/`
  directory, also through a link or from inside it, if its text has the warning, or
  if its name contains the name of an unseen ISA. A copy without the warning and
  with another name is not found.

Only `model`, `check-rules`, `work-list`, `prove`, `find-operations`, and
`generate` without rules can open a marked target. All but `generate` write no
files: a test runs the two that search for instructions in an empty folder, which
stays empty. New commands start in the public dispatcher. `prompt`, `mcp`, `run`,
and `generate --rules` refuse a marked target before they write any file, so no
agent gets anything about it. Where the rules, proofs and logs of a run about an
unseen ISA go is an open question.

`generate` writes a marked target only into `target/unseen-isa`,
[as decided](decisions.md#the-warning). `README.md` at its top has the warning, and so
does the first line of each generated file. A kind of file whose comments `add_warning`
does not know is an error. If the command also names public ISAs, their files get the
warning too.

`generate` also deletes other files in the folder of a target, `DIRECTORY/NAME`. So for
every ISA, it checks this folder just before it writes:

- It refuses if this folder is itself a link, and removes links inside it.
- `DIRECTORY` can be or contain a link. Where it really leads must be in a folder
  `unseen-isa` for a marked target, and in none for a public one.

This is no protection from somebody who changes the folders at the same moment.

**`scripts/e2e.sh ISA mc`, `mc-all` and `required`** have a protected form for a marked
target. The script asks `vb unseen-folder`, which succeeds only for one. Then all output
of CMake, Ninja and the tests goes to `target/unseen-isa/logs/STAGE.log`, and the terminal
shows only `passed` or `not passed`. With `--show-unseen-details` at the end, the output
goes to the terminal, after the warning. An error of the script itself also gives only
`not passed`, such as for a full disk.

| Files | Where, for a marked target |
|---|---|
| Generated targets | `target/unseen-isa/llvm-targets` |
| Files of the machine-code tests | `target/unseen-isa/tests`. `Tools::write` of the crate `programs` puts the warning into each text file, also for later callers of this crate. |
| Temporary files of compilers and of ccache | `target/unseen-isa/tmp` |
| The LLVM build | `build/unseen-isa/NAME` in `VB_ROOT`. Above it are `README.md` with the warning, and `.ignore`, so that `rg` leaves out the build. |

Text files that CMake, Ninja and LLVM write have no warning, and are only in these
folders. The compiler cache is shared, so such a build only reads it. The script does not
check for links that somebody put into these folders on purpose, or for a `VB_BUILD` with
`..`: both can lead out of them.

**A real run is not possible yet.** The tests need rules, and where those of a marked
target are is an open question. So the script prints `not passed` when it generates the
target. Only stubs of Cargo, CMake and Ninja have tested the rest. The stage `model`
refuses a marked target.

Every call of Cargo in the script goes through one function, also for public ISAs. Each call
can repeat stored warnings, which quote code. If what Cargo says names a folder
`unseen-isa`, the function leaves out all of it, and prints only `not passed` if Cargo
failed. Other errors and warnings, mistyped names of public ISAs, and what the started
programs print stay visible. **Known gap:** once an unseen specification has a crate of its
own, a compiler error or warning can still quote it when somebody calls `cargo` directly,
or through another script. Direct machine-code tests also refuse marked targets before constructing a
model.

Keep private material in `unseen-isa/` directories. Start every file with the
warning, using a comment prefix where the file format requires one. The names that
a warning may have are in `WARNING_NAMES`, so files can come before the
specification. The header check reads only the first line of each file, in every
folder `unseen-isa` that has files in Git, and also of files there that Git does not
know yet. A missing file is a failure. **It only prints how many files are wrong,**
never a name or a line. Only if a sparse checkout leaves out a whole folder, as on the
server, the test prints that files are not checked, without their number. Leaving out some files of a
folder is a failure.

`.ignore` excludes these directories from ordinary `rg` searches. `.gitattributes`
marks their files as binary, so Git prints no content, but still the names of files
that match. Git and GNU grep need explicit exclusions. From the repository root, use these forms.

```sh
git grep -e PATTERN -- . ':!docs/unseen-isa' ':(exclude,glob)**/unseen-isa/**'
grep -r --exclude-dir=unseen-isa -- PATTERN .
```

Use the same path exclusions for Git history and patch searches. Raw
`grep -r`, Git with `--text`, explicit file reads, and searches that override
ignore rules can show private contents. These checks prevent accidental
disclosure through the supported entry points. They rely on the operating
system and trusted tools, including `prlimit` and `setpriv` from util-linux for
marked commands. File permissions and process inspection are outside these checks. A caller such as
`scripts/quiet.sh` can also display the original command line.

### Limits for memory and time

A compiler with a mistake can need all memory of the computer, and then Linux may end other programs too. So there are limits for everything heavy:

- **Each program that a test starts** gets at most 4 GB of data and a time limit: 120 seconds for a compiler or linker, and 60 seconds for a compiled program. If it needs more, the test fails and names the program and its files. `run_limited` in `crates/programs` does this. Our simulator is part of the test and has a limit of 500 million instructions instead, or of 4000 million and 45 minutes for the [large programs](../tests/tacle-bench/large.txt) that need more.
- **`scripts/heavy.sh COMMAND`** runs a heavy command. Two of them run at once, for all worktrees together, and the others wait. Each has 8 GB for all its processes, and 4 GB for each of them. If it needs more, Linux ends a process of this command and nothing else.
- `scripts/e2e.sh ISA mc`, `scripts/build-llvm.sh` and `scripts/check-c-tests.sh` use it themselves. Start other long commands with it by hand, such as all of `cargo test`, or `vb prove` for all rules, because the solver runs inside those programs. A rule that stays undecided can take [twice its limit](prover.md#bits-first-then-whole-numbers).
- **With `VB_FIRST=1`,** a command that a merge waits for goes before all others that wait for a normal place, also if it has `VB_SMALL=1` too. It does not stop one that already runs.
- **`heavy.sh` prints the time twice:** when a command begins to wait, and when it starts.
- **`scripts/quiet.sh LOG scripts/heavy.sh COMMAND`** writes all output to the file `LOG`, and prints one line with the number of tests if all is well. Otherwise, it also prints the errors.
- **With `VB_BACKGROUND=1`,** `heavy.sh` runs a command of many hours in a separate place, one at a time. With systemd, it gets at most four processors' worth of CPU time and 6 GB by default. It runs at low priority.
- **With `VB_SMALL=1`,** a command has a third place of its own, one at a time. It also takes one of the two others if nobody waits for it. It is only for commands that build no part of LLVM and need at most 4 GB for all their processes, such as `cargo test`. It starts only if 4 GB stay available even when it uses all of its memory. If it needs more, it fails and says so, and then has to run in a normal place.
- **In the tests of optimizations,** only a few start or continue at the same time, because each start proves all accepted rules again. `one_start` in `crates/harness/tests/common/base.rs` has the limit. It holds inside one test program, so two test programs at once can need twice as much memory.

The limit for a whole command needs systemd. Without it, only the limits for single processes hold, and the script says so.

### Where expected results come from

A test is only useful if the expected result does not come from the code that it tests:

| What is tested | Compared with |
|---|---|
| Encodings and assembly text | The syntax table, and an independent assembler where there is one |
| Relocations and calls | `isa-abi` |
| Random functions | The same calculations in Rust |
| Calculations in rule operands and conditions | `Number::evaluate` in `crates/rules` |
| Meanings of special integer operations | LLVM's own code for them, on ISAs without a rule. [Seven](work-list.md#the-catalogue) have none, and are compared with a separate calculation in Rust. |
| C programs | The same program on the host |
| GCC's torture tests | Each program checks its own result |
| Embench | Each program checks its own result, and must print nothing |
| TACLeBench | As for Embench, except that [eight programs](../tests/tacle-bench) are compared with the host, and two with published digests |
| Device libraries | The same program on the host. The two with cryptography also with official test vectors. |
| The specification of Lanai | [Programs from Google's backend](#lanai-programs-from-another-backend) |

### Programs

- **[C programs](../tests/c)**, one for each topic, at four optimization levels. Agents can compile them too, with [`compile`](harnesses.md#compiling-a-program). Each must also give the same object file with `-g`, and with `-gline-tables-only`, as without them.
  - The check `without_frame_pointer` repeats them with `-fomit-frame-pointer` at `-O2` and `-Os`, because everything that is [measured](harnesses.md#measuring-a-change) is compiled so. All other checks keep Clang's default for our targets, which is a frame pointer.
- **[Programs for single parts of LLVM](../tests/passes)**, GlobalMerge and TypePromotion, at three levels, and two for [constants and addresses in the stack frame](instruction-selection.md#constants-that-are-calculated-again) at three and at four. They are not in `tests/c`, because all programs there also take part when rules are optimized.
- **[Embench](../tests/embench)**, a set of programs for embedded processors by other authors, at `-O2` and `-Os`.
- **[GCC's torture tests](../tests/gcc-torture)**, 1626 small programs, many of them made from a reported bug, at four levels. Four set an optimization level themselves, which then replaces ours.
- **[TACLeBench](../tests/tacle-bench)**, 55 larger programs by many authors, at four levels.
- **[Device libraries](../tests/device-libraries)**, ten libraries that real devices use, such as a file system and a network stack, at four levels. Each has a small program of our own.

`scripts/fetch-programs.sh` downloads the last four, but not our own small programs. The tests fail if a program of the last three is missing. Only their C files are used, never their scripts. They call [a small C library](../tests/libc) of our own, which `library.c` and `library_wide.c` compare with the host's. Its `memcpy`, `memmove` and `memset` [have a test of their own](../tests/libc). All tests of a run share the compiled library and runtime: one set for the simulator, one for QEMU, and one for the installed Clang.

In the machine code of all these programs, no instruction may read or make an undefined value, because proved rules rely on that.

**Programs that do not count.** There are [two kinds](decisions.md#test-programs):

- **Left out,** in a list for [GCC's tests](../tests/gcc-torture/left-out.txt) and one each for [Embench](../tests/embench/left-out.txt) and [TACLeBench](../tests/tacle-bench/left-out.txt): the program itself cannot work, for example because only GCC does what it expects. "It fails" is not a reason.
- **[Known failures](../tests/gcc-torture/known-failures.txt)** need something that [our compilers do not support yet](unsupported.md#c-features).

The tests compile and run these programs too, and print the lists with the reasons. Each group in a list names texts of the expected error. A test fails if a listed program works in the simulator, or fails with another error. A program that fails while it runs must have a listed error both with and without [interrupts](simulator.md#interrupts), because one that fails only with them shows a mistake of ours. So the lists stay true. A text can be as general as `exit status 134`, which means that the program called `abort`. Then a new mistake of ours stays hidden if it also ends in `abort`. At each level, a program can be in only one group. If a compilation is known to need far too much time or memory, the list says so, and the compiler gets only 5 seconds of processor time.

### Short and complete versions

On all eight ISAs together, GCC's tests take about 80 minutes and TACLeBench about 70. So `mc` runs [short versions](decisions.md#order-of-the-work-and-long-tests), which should take less than 30 minutes each. From the measured times of the single programs, both need about 18. The [device libraries](../tests/device-libraries) follow the same rule, and none of them counts as large. Their short version needs about 8 minutes on all eight ISAs together, and the complete one about 21. This is calculated from the time in the simulator, without compiling and QEMU. This is [decided](decisions.md#order-of-the-work-and-long-tests) too.

The rule:

- **At `-O2`, all programs run on every ISA,** except for the large ones: [three of GCC's tests](../tests/gcc-torture/large.txt) and [eight of TACLeBench](../tests/tacle-bench/large.txt).
- **At `-O0`, `-O1` and `-Os`, each program runs on only one of the ISAs,** and so do the large ones at `-O2`. A fixed rule chooses it from the numbers of the program, the level and the ISA, so together they cover every program at every level. `is_in_short` in `crates/cli/tests/mc/suites.rs` is this rule, and `cargo test` checks it.
- **Seven of the large programs take turns only on RV32IM, OpenRISC and ARM,** until the simulator is faster. The two lists name them.
- **Not known yet:** how long `test3` runs at `-O0` on `toyflags` and `toymixed`. It takes more than 15 minutes there, and only the complete version runs it on them.

**Before a merge, `mc` runs only on OpenRISC, ARM and `toyshort`,** as far as the change can affect them. The other five ISAs run directly after it. So a turn on one of these five comes only then.

The test prints how many programs it leaves out, and the file that names them. It cannot find a mistake that shows only at `-O0`, `-O1` or `-Os` on one ISA, unless the program has its turn there. In 18 cases, the ISA whose turn it is has the program on a list for that ISA, so only the complete version, `mc-all`, runs it successfully at that level. `mc-all` runs in the background after each larger change to the C++ templates, and once at the end of phase A.

The hand-written rules for OpenRISC cover all special integer operations, and those for Lanai cover counting ones and zeros. The other ISAs have none, so their tests run LLVM's code for these.

All programs run in the [simulator](simulator.md), [with interrupts](simulator.md#interrupts). Only the programs that [Google's compiler for Lanai](#lanai-programs-from-another-backend) made run without them. RV32IM, OpenRISC and ARM programs also run in QEMU, which knows these ISAs from its own source.

### Rules in generated C++

`rule_constants` checks how the generated compiler applies the hand-written rules. For the other tests here, `scripts/e2e.sh ISA mc` adds rules to the compiler of toyshort, from `crates/cli/tests/common/test_rules.rs`. This ISA has short conditional branches, and immediate operands that can show the result of a calculation.

- `rule_calculations` checks all operators with a fixed seed: 517 calculations with two constants, each in four rules. Three have it in their condition: compared with the right result, compared with everything else, and as the condition itself. These check all 64 bits. The fourth has pieces of the result in its operands. The calculations include negative results, wraparound and invalid shifts. An invalid shift must reject the rule in either place. Each rule is then also compared for the same constants as the hand-written rules.
- `opposite_branch_condition` checks which rule the branch relaxation pass chooses. The restricted opposite rule applies at zero. At one, the pass must use the unrestricted opposite rule.
- `scavenger_slots` prefers a rule for stores to the stack that needs another register, while all registers are in use. LLVM's scavenger must save registers without that rule. Then it prefers a rule with three new values, which must work, and one with four, where the compiler must stop with an error. Without the option, it must find another way.
- `memory_operands` prefers a rule for a store that loads its offset from a word near the code. The load must not get the memory operand of the store.
- `remembered_answers` compiles a difference of two averages, `avg(c & b, c)` and `avg(a & b, c)`, where `c` is `d ^ e`, in both orders. One rule names a value twice, so it fits only the first average. The search reads the inner `c` only as a register, and must still tell the two apart. The cost and the rules must be those of the work list.
- `nested_conditions` has rules for two or three additions of constants, with conditions on each of the constants. For constants at the borders of these conditions, the compiler must take the right rule or none, and add the right number.
- `costs_of_steps` puts each `combine` rule of the test compiler into random programs. The compiler must print the same change of cycles and bytes for the step as the costs of the work list give for the whole program before and after it. The first operation of the pattern is nowhere else in the program. If the rule fits there in several ways, one of the printed changes must be the right one. The programs are single expressions, small enough that the compiler sees them whole. The rule `other_shift` is left out, because it makes a large constant twice, which LLVM calculates only once. Programs in which LLVM uses an equal operation or constant again are left to the next test.
- `real_costs_of_steps` compiles random functions with shared values, memory and several blocks, and long chains, with the `combine` rules that are right. The change that the compiler expects of each step must be the real change of the whole function, whose cost it calculates again from nothing. The compiler cannot see its own mistakes this way, so the test also compares the expected cycles with those of the selected instructions, for the long chains and for fixed examples. Only [the condition of a `select`](instruction-selection.md#combine-rules) may make a difference. The functions must also give the right results.

These rules are not proved, and exist only for these tests. No program uses those with calculations, because LLVM never makes their pattern. LLVM also adds nested constants itself, so no program should use those rules. The one for branches has the same instructions as the rule that it stands before. The one for stores has more instructions than the usual rule, so the compiler tries that one first. Run `scripts/e2e.sh toyshort mc` after a change to `Rules.cpp`, `crates/rules/src/number.rs`, or how branches are turned around.

### Random mixes of rules

The normal compiler always takes [the cheapest way](instruction-selection.md#applying-rules). So a mistake in the C++ templates can stay hidden if it shows only when rules meet in an unusual order. `random_mixes` in `crates/cli/tests/mc/mixes.rs` compiles the C programs again with hidden options of the generated compiler, and compares what they print with the same programs on this computer. These tests look for mistakes in our C++ code. They are no evidence that [proved rules work together](trust.md#why-proved-rules-also-work-together).

| Option, after `-TRIPLE` | What it does |
|---|---|
| `-test-seed=N` | Picks at random among the rules that fit. The first steps of `combine` rules in each function are random too. |
| `-test-random-combines=N` | How many of these steps are random with a seed. The usual number is 8. |
| `-test-costs` | Prints the cost, the steps and the rules of each expression that the compiler looks for. If a search after a limit has found them, also how many rewrites it allowed. The steps are those of the first search. |
| `-test-cost-steps=N` | Each search for the cheapest instructions of an expression has at most N steps. |
| `-test-cost-rewrites=N` | The search follows at most N rewrites inside each other. |
| `-test-cost-depth=N` | The search looks at no more than N operations inside each other. |
| `-test-cost-steps-error` | Reaching this limit is an internal error. Tests that run programs or functions use this, so they fail at the usual limit. |
| `-test-registers=N` | Only N registers can have values. Without optimization, this only limits the registers for our own code after register allocation. |
| `-test-frame-bytes=N` | Each stack frame is N bytes larger. A function without a frame gets none. |
| `-test-reach=N` | Jumps and branches reach at most N bytes. |
| `-test-no-offsets` | LLVM hears that no load or store can add a number to its address. The mixes do not use it. |
| `-test-used-rules=FILE` | Appends the name of each rule that the compiler uses. |
| `-test-rule-marks` | Writes [a symbol with the rule](harnesses.md#where-the-time-goes) at each instruction that a rule wrote, how often each function uses each rule, and which operations of the program each instruction calculates. The code stays the same. |

Five more options are for the [combining rules](instruction-selection.md). `PASS` is `PreLegalizer` or `PostLegalizer`. The mixes use only `-test-combines`, and the errors at the limits. The tests `combining_steps`, `applied_combines` and `real_costs_of_steps` use the others:

| Option, after `-TRIPLE` | What it does |
|---|---|
| `-test-PASS-steps=N` | The pass applies at most N rules in each function. After that, the function stays as it is. Without the option, `PostLegalizer` has [its usual limit](instruction-selection.md#combine-rules), and `PreLegalizer` none. |
| `-test-PASS-steps-error` | Reaching the limit is an internal error. Tests that run programs or functions use this for `PostLegalizer`, so they fail at the usual limit. It names the last 8 rules: the operation, and the name of a `combine` rule or LLVM's number of the rule. That number stands beside its name in the file that TableGen writes (`*Combiner.inc`). For `PostLegalizer`, the next line says [what the last of them changed](#the-expression-at-the-limit). |
| `-test-combines=A,B` | The pass after the legalizer applies only these [`combine` rules](instruction-selection.md#combine-rules), wherever they fit, also if they save nothing. With a seed, this holds only for the random steps. Without the option, it applies those that are not only for tests, where they make the program cheaper. An unknown name is an error. |
| `-test-compare-combines` | The rules with names apply only where they make the program cheaper, too. |
| `-test-check-combines` | Prints for each step of a `combine` rule the change of cycles and bytes that the comparison expected, and the real one. `condition` after it means that the step changes an expression that the comparison does not see. It is an internal error if the cost that the pass keeps is not the one of the whole function. |

Another hidden option, `-test-buffer-errors`, makes printing the machine code faster for the tests that read it: LLVM writes each word on its own. `long_branch` at `-O0` took 96 seconds with printing and takes 17 with the option. The text is the same, also in a crash, which `codegen_scaffolding` checks. Only the message of a fatal error can come before earlier text.

- **The choice has no state.** It depends on the seed, the function, the operation and its registers. So it can be repeated.
- **Rewrites end,** because only four choices inside one another are random. After that, the cheapest way is taken.
- **Random steps of `combine` rules ignore how much they cost.** All other checks stay: a step also needs a known cost before and after it, because there may otherwise be no way to select the result. LLVM's rules still come first.
- **These steps end too.** Each function gets at most 8 random ones, and each rule at most one of them. Otherwise a rule that fits its own result could take them all. If no other rule fits, or after 8 random steps, the usual comparison of costs decides ([decision](decisions.md#details-of-the-pass-for-combine-rules)). Random steps count towards [the limit of all steps](instruction-selection.md#combine-rules), which stays an error in the mixes. 8 are so few that they do not reach it by themselves. `mix_options` tests this with the smallest functions.
- **Which `combine` rules the mixes use:** all of the ISA's rule file, and on toyshort also the right ones of `crates/cli/tests/common/test_rules.rs`. The files of the other seven ISAs in `tests/unproved-rules` have no `combine` rules. Two right test rules are left out, `growing` and `against_llvm`: in some C programs, one of LLVM's rules undoes their steps again and again, up to the limit. `applied_combines` tests them.
- **If only some registers are free, the cheapest way is taken,** because a random rule could need more than there are.
- **Two errors are allowed:** too few registers for a function, which is a known error of LLVM, if the option limits the registers (LLVM's last search for registers then has no limits, because it otherwise gives up with another error), and [too many long jumps to one target](calls-and-frames.md#after-register-allocation), if the option limits the reach. Such a case is skipped, and the test prints how many there were for each error. A crash or any other error is never skipped, and the test fails if all mixes were skipped.
- **A failure prints one command that repeats it.** `VB_SEEDS=FIRST..END` tests other seeds.
- **The test prints the rules that no mix used,** with a list of its own for `combine` rules. Skipped mixes do not count. A used rule did not always run: LLVM can remove its code later.
- **`mix_options`** compiles one program with and without each option for the seed, the registers, the frames and the reach. Each option must change the object file. Otherwise the mixes could pass because the options do nothing. It also checks that another seed or another function leads to other steps of `combine` rules, that without random steps the usual ones are left, and that no random step has an unknown cost.
- **`mixes_with_mistakes`** gives a wrong expected result to one mix. The test must fail, and print the seed and all options.

**The number of seeds** is 5 for each ISA in the short test, and 100 in the long one ([decided](decisions.md#rules-together)).

**What the seeds change:** on toyshort, each of the seeds 0, 1 and 2 changed the assembly of all 148 files (37 C files at four levels). But the mixes used 55 of the 70 rules, and the normal order already uses 54. So the mixes test other orders of the rules, and hardly any other rules. This is different for `combine` rules (31 December 2026): the 5 seeds apply 11 of 16 there, and only 2 without random steps. The other 5, `difference_for_branch`, `stored_byte`, `saturating_by_0`, `shift_apart` and `usual_difference`, each fit alone in no program of `tests/c`.

**Not built yet:** mixes with rewrites that use an operand twice, with operands that can be undefined. They come with the second piece of this work.

The libraries that the programs call are compiled normally.

#### The expression at the limit

If a step was made, the error of the pass after the legalizer has a line of this form, right after the one with the last rules:

```
The last rule changed: (xor (shl %3 2) 1000).
```

It is the operation that the last rule replaced, as it was before that step, with the operations of its operands up to 4 levels deep. The words are those of the rule files:

- `(NAME OPERAND...)` is an operation, for example `(load32 (add %1 8))` or `(branch (eq %0 %1) %bb.2)`.
- A decimal number from -2147483648 to 2147483647 is a constant.
- `%N` is a value that is not read further, for example an argument, or an operation deeper inside. The same name is the same value. `%bb.N` is the target of a branch.
- If none of our rules could change the operation, but one of LLVM's did, NAME is LLVM's, for example `G_MERGE_VALUES`. An operand that is no value and no number is `_` there.

### Lanai programs from another backend

QEMU does not know Lanai. Clang has a backend for it by Google, which does not use our specification. The check `installed_clang` of `scripts/e2e.sh lanai mc` compiles the same programs with it, and runs them in our simulator, without [interrupts](simulator.md#interrupts): at the end of a function, Google's code reads below the stack pointer. If one goes wrong, the specification, the simulator or Google's backend has a mistake. It needs a Clang with the target `lanai` in the `PATH`, such as the one of Arch Linux.

- **It is no check of single instructions.** It prints the forms that ran and those that did not. On 30 December 2026, 90 of 243 forms ran.
- **Undefined shifts.** When compiling 64-bit shifts, Google's backend can emit shifts by amounts that the manual leaves undefined, and then leave the result unused. The simulator stops at such a shift. This check then runs the program again, with a copy of the specification in which the shift writes `0x5badf00d`. It prints how many programs need this. On 30 December 2026, 52 of 200 needed it.
- **Sixteen programs fail because of mistakes in Clang,** and the check names them with their errors. It fails if one of them works, or fails in another way, so that the list stays right.
  - `varargs` at all four levels: a function with variable arguments gets a small `struct` itself, but `va_arg` expects a pointer to it. `LanaiABIInfo` in Clang classifies the argument, but inherits `EmitVAArg` from `DefaultABIInfo`.
  - `library_wide` at all four levels: `va_arg` rounds the address of a `long long` or `double` up to a multiple of 8, but the caller puts it directly after the argument before it.
  - `long_branch` at `-O0` and `debug_info` at all four levels: with more than 32 KiB of local variables, `LanaiRegisterInfo::eliminateFrameIndex` puts the distance of a variable from the frame pointer in the register that holds the value to store.
  - `volatile_structs` at `-O1`, `-O2` and `-Os`: Clang aligns a vector on the stack to 16 bytes, but Lanai's stack is only aligned to 8. LLVM then calculates the address of an element with `or`, which is wrong if the stack pointer is not a multiple of 16.
- **`vector_layout` is left out,** because it checks how our own compilers align vectors. The test that `-g` changes nothing is also only for them, because Clang writes debug information for Lanai.

### Benchmark programs

**State: the list exists, and nothing uses it for optimization yet.** The optimization harness improves the code of the programs in [tests/benchmark.txt](../tests/benchmark.txt), from Embench, TACLeBench ([decided](decisions.md#test-programs) on 29 December 2026) and our [device libraries](../tests/device-libraries) ([decided](decisions.md#more-programs-for-the-benchmark) on 30 December 2026). The tests `embench`, `tacle_bench` and `device_libraries` check that the list has exactly the programs of each suite.

- **84 programs in 52 groups.** A whole group is either visible to the LLMs or hidden. The groups come from what the programs do, and from a comparison of how much code they share. Each device library is a group of its own.
- **Not in the list:** `susan` and `epic`, because of their licenses, and three parallel programs of TACLeBench, `DEBIE`, `PapaBench` and `rosace`, because they are made of several tasks.
- **Four programs work only on little-endian ISAs:** `md5sum`, `isqrt`, `rijndael_enc` and `rijndael_dec`. The lists for [Embench](../tests/embench/left-out.txt) and [TACLeBench](../tests/tacle-bench/left-out.txt) give the reasons, and the tests fail if such a program works on a big-endian ISA.
- **Integer or floating point:** a group is mostly floating point if more than half of its executed instructions are in the functions of the floating-point library. Integer functions such as `__mulsi3` count when this library calls them. The share of a group is the average of its programs, over all ISAs and both levels. This holds for 8 groups. `fft` is close: 0.49 to 0.63, depending on the ISA. All others are below 0.2 or above 0.55 on every ISA.

**Measured** on 30 and 31 December 2026, at `-O2` and `-Os`, on all eight ISAs:

- All programs compile, and give the right results. The four above were not measured on the three big-endian ISAs.
- At these two levels, they execute between 30 instructions (`cover`) and 1,137 million (`ammunition` on toyshort).
- The three programs with the longest times, `ammunition`, `pm` and `mpeg2`, take 37 to 58% of the time in the simulator, depending on the ISA.

**Not all of them count** ([decided](decisions.md#test-programs) on 30 December 2026):

- **13 programs are left out,** because they need fewer than 10,000 instructions on at least one ISA: `cover`, `fac`, `prime`, `binarysearch`, `petrinet`, `insertsort`, `recursion`, `jfdctint`, `iir`, `duff`, `matrix1`, `bitonic` and `countnegative`. So 46 of the 52 groups are left. The tests still run these programs.
- **Five programs wait for a faster simulator,** because they need more than 200 million instructions on at least one ISA: `ammunition`, `pm`, `mpeg2`, `test3` and `filterbank`. They get their place in the visible or the hidden half like all others, but are not measured until then.

**The groups stay as they are.** The test `the_groups_stay_as_they_are` fails if a program moves to another group, or if one is added, removed or renamed. New numbers of instructions do no harm. Whoever adds programs on purpose, after a decision of the designer, changes its hash in the same commit.

**The hidden half is chosen** since 31 December 2026, 1:36. The script [hidden-half](../crates/cli/examples/hidden-half/choose.rs) did it once, for all ISAs and runs, and printed nothing. [A command](#the-list-of-the-visible-half) has written the visible names to [a public list](../tests/visible-half.txt). [`vb run optimization`](harnesses.md#starting-an-optimization) and [the measurement of the hidden half](#the-measurement-of-the-hidden-half) read it:

- **Pairs:** integer groups, floating-point groups, and groups that have only programs that wait are sorted by length. Neighbours form pairs. If the longest group of a kind is left over, it forms a pair with that of another kind. The pairs are no secret.
- **The length of a group** is the geometric mean of its programs that count, from the numbers in the list. The number of a program is the geometric mean over all ISAs and both levels.
- **The choice:** one random bit for each pair says which group is hidden.
- **The secret file** has the seed, both halves and 128 more random bits. It is `~/.local/share/verified-backend-hidden-half/hidden-half.txt`, outside of every repository. **No agent reads it.** It begins with a warning, and has no permissions from the first moment, so nobody can read it without `chmod`. This prevents accidents, but not reading it on purpose.
- **Git gets only its SHA-256,** in `tests/hidden-half.sha256`. The script refuses to run if one of the two files exists. After the last run, `chmod 400` on the secret file, and then `sha256sum --check` in its folder with the path of the public file, show whether it is still the same.
- **The draw** ran once, as the designer had ordered, in a clean checkout of main at 7d7752a8, with [the new programs and memory functions](decisions.md#more-programs-for-the-benchmark) and all lengths measured again. It ended without an error, and `tests/hidden-half.sha256` was committed and pushed one second later, in 2228a3ea.
- **If the script stops with an error or in the middle,** nobody opens, changes or deletes one of the two files, and nobody starts it again. The designer decides what happens. The secret file can be complete although the hash is missing.

`cargo test -p cli --test hidden_half` tests this with invented groups only. **Never run the script to try it.**

#### The list of the visible half

**State: done.** This command ran once, on 31 December 2026 at 10:08, in a checkout of `main` ([decided](decisions.md#test-programs), Q402 and Q451). The chat "vb-advisor" ran it, with [the designer's permission for this one time](decisions.md#log-of-exceptions). [The list](../tests/visible-half.txt) has 23 groups:

```sh
cargo run --package cli --example visible-half once
```

It writes the names of the visible groups to `tests/visible-half.txt`, sorted, one in each line, and prints one line with the commands that commit the file. The code is in [visible-half](../crates/cli/examples/visible-half/write.rs):

1. **Before it opens the secret file,** it checks that `tests/visible-half.txt` does not exist, that `tests/hidden-half.sha256` does, and that the list of all groups gives pairs.
2. **It opens the secret file once.** The file must have no permissions. The command gives its owner the right to read, opens it, and takes the right away before it reads anything. So no later error or stop leaves the file open.
3. **It checks** the public hash, and that each half has exactly one group of each pair from today's list. Then it reads the new list with `benchmark::visible`, the function that the optimization harness will use.
4. **Only then it writes,** first to `tests/visible-half.new`. It never replaces a file.

- **An error says only which check failed,** never a name, a number of groups, the seed, or another part of the secret file. Then nothing is written.
- **If the command is killed in the moment between giving and taking the right,** its owner can still read the secret file. The next start notices this and stops. Nobody reads the file, and the designer decides what happens.
- **The pairs are public, so whoever knows the visible half knows the hidden one too.** The list prevents accidents, as the permissions do.

**Nobody runs this command again, also not to see an error.** `cargo test -p cli --test hidden_half` tests it with invented groups. By hand, it runs with `--test-folder FOLDER` instead of `once`, and then it uses only files in this folder.

#### The measurement of the hidden half

**State: built, and never used with the real lists.** It compares the rules of several runs with those of the start. **Nobody starts it before [the designer orders this measurement](decisions.md#test-programs):**

```sh
scripts/heavy.sh cargo run --package cli --bin vb -- hidden-half rv32im once \
    start=FOLDER first=FOLDER second=FOLDER
```

It prints one table, with a row for all, integer and floating-point groups of each run. The numbers are geometric means of new divided by old cycles and bytes, at `-O2` and `-Os`. **How a single hidden program or group does stays hidden,** and so does its name. The code is in [hidden.rs](../crates/cli/src/hidden.rs):

1. **The hidden groups come from the two public lists:** of each pair in `tests/benchmark.txt`, the group that is not in `tests/visible-half.txt`. If the second list does not have exactly one group of each pair, the command stops. It never opens the secret file, and never shows which groups it found.
2. **What can fail without the results of a hidden program comes first:**
   - `vb` must be built from committed files, and each rule needs a valid proof, as for `vb generate`.
   - The files of all programs in `tests/benchmark.txt` must be there. This makes no difference between the halves, so its errors have names.
   - The hidden programs are prepared. Some of them run on this machine, for the output that they should have. If this fails, the command says only that.
   - The compiler with each set of rules must compile all library functions and a small program from `tests/c`.
3. **Then it writes a line to [the public log](hidden-half-measurements.txt):** the time, the commit, the ISA, and the name and the SHA-256 of each set of rules. The end of the output says how to commit this file. **If it already has a line for this ISA, the command refuses,** and names the line. Only after the designer's own message, `once-more` in place of `once` allows another measurement. The file is in `docs`, because a change in `tests` would count as a changed source of `vb`.
4. **Only now it compiles the hidden programs and runs them in the simulator,** except those that are too short or too long, or that cannot work on the ISA. It does not say whether there are any. The rows of a run are printed as soon as they are known.

- **If a program fails with the rules of a run,** the command says only that, and this run has no means. If this happens with the rules of the start, no run has any.
- **If the computer stops a program,** for example because Clang needed more than 120 seconds for it, the same set of rules is measured again, at most twice. This does not hold for a library function: if that is stopped here, the run has no means. If it still happens, the command says only this, and the run has no means. A wrong result, or a program that does not end in the simulator, is never repeated.
- **After an error that is not about a program,** only this run has no means. The error is shown if it comes from building the compiler.
- **With fewer than three integer or floating-point groups,** only the row for all groups is there. With fewer than three in total, there is no table.

**What could show more, and what prevents it:**

| What | How it is closed, or what remains |
|---|---|
| Object files, linked files, programs for this machine, temporary files of Clang | They are in a folder in memory that processes outside of the command do not see. It is never in swap, and it disappears with the last process of the command, also if something kills it. |
| Core dumps, crash reports of Clang | The limit of core dumps must be 1 byte: with 0, systemd-coredump could log the names. Clang writes no report. **Remains:** if a program crashes that runs on this machine for its expected output, the log of the kernel can have its name. |
| Errors, and messages of a panic | Fixed texts, as soon as the hidden programs are used. Only errors of building the compiler are shown, which are about the rules and the library. |
| Counts, and programs that are left out | Not printed. |
| The results | Only in the memory of the command, without a file. **Remains:** this memory can be in swap, which only root can read. |
| The list of processes | **Remains:** while the command runs, the arguments of Clang have the names of the source files. Whoever lists the processes of this computer then sees them. |
| Time | **Remains:** whoever watches the command sees how long all hidden programs together take with each set of rules. |
| The time when a source file was last read | **Remains,** if the file system stores it. |
| The printed means | **Remains:** the pairs are public, so somebody could measure all programs himself. |

Nobody is supposed to look there. All of this prevents accidents, not somebody who searches on purpose.

**It needs** `unshare`, `mount`, `setpriv` and `prlimit` of util-linux, and the right to make a user namespace, but not root.

**How to test.** `cargo test -p cli --bin vb hidden` runs the command with invented groups and programs, and scripts in place of LLVM. It compares everything that is printed, and looks for each name and number in all files that are left. Programs fail, give a wrong result and never end, the computer stops some, a build fails, and the command is killed while it measures. By hand, `--test-folder FOLDER` instead of `once` uses the lists and the log in this folder. It refuses a list with a group of the real benchmark. **Nobody tries it with the real lists.**

### Speed and size

For each successful simulator run, the tests write one line to `target/tmp/VB<ISA>/*.quality`: the name of the program, the number of executed instructions, the size of the ELF `.text` section in bytes, the [cycles](instruction-costs.md), and the seconds that the simulator needed. `scripts/compare-quality.sh BEFORE AFTER` compares the first three numbers of two runs. The cycles are an estimate, and the toy ISAs have no costs of their own: there, each instruction counts as one. The full messages of programs that fail are in `*.problems`.

**The size counts only code that a program can use.** For Embench, TACLeBench and the device libraries, the linker leaves out functions that nobody calls ([decided](decisions.md#more-programs-for-the-benchmark) on 30 December 2026). The test `unused_functions` checks that they are gone, and that functions stay if only a table has their address. On rv32im, the code of Embench's programs is on average 63% smaller than before, so older sizes cannot be compared with new ones. All other tests link everything, because the linker would not notice what is missing in a function that nobody calls.

### Compared with a mature compiler

**State: built,** for RV32IM, ARM, Lanai and OpenRISC. This command compiles the visible programs of [the benchmark](#benchmark-programs) with our compiler, once for each folder of rules, and with a mature compiler for the same processor. It prints one table with the commit that `vb` was built from:

```sh
scripts/heavy.sh cargo run --package cli --bin vb -- compare-compilers rv32im \
    start=RULES_AT_THE_START after=RULES_AFTER_THE_RUN hand-written=tests/unproved-rules
```

- **The table has only geometric means over the groups,** of cycles and bytes at `-O2` and `-Os`, divided by those of the mature compiler. It never has a number of one program.
- **"Bytes" are only those of the section `.text`,** with the library functions, as in the harness. Constants and jump tables in `.rodata` do not count. Constants inside `.text` do, such as those that ARM code loads from beside it.
- **Above the table** are the file and the hash of each version's rules, which of them have no valid proof, and a warning if the final compiler could give other cycles than [the one for trials](generator.md#a-compiler-for-trials).
- **A program counts only if it gives the right result in all versions, at both levels.** All others are named with the reason, and mistakes of our own compiler come first. If our compiler reaches a time limit, there is no table. All versions are compiled with `-fomit-frame-pointer`, also the library functions.
- **The measuring code is that of [the optimization harness](harnesses.md#measuring-a-change),** with the same programs, library, limits and simulator. Rules without a valid proof are allowed here, as in the tests.

| ISA | Mature compiler | Linker |
|---|---|---|
| RV32IM, ARM | The installed Clang | The installed LLD |
| Lanai | The installed Clang, whose target Google wrote | Our LLD |
| OpenRISC | GCC, through [scripts/or1k-gcc](../scripts/or1k-gcc). `VB_OR1K_GCC` is the folder where the package `or1k-elf-gcc` of Arch Linux is unpacked. | GNU ld |

[mature.rs](../crates/cli/src/mature.rs) has the options. **What is different for the mature compiler:**

- **ARM:** the simulator accepts a stack that is aligned to 4 bytes between functions (Q538). Ours keeps 8.
- **Lanai:** [undefined shifts](#lanai-programs-from-another-backend) write a meaningless number instead of stopping the program.
- **OpenRISC:** GCC gets the options for the optional instructions that our specification has (Q539). Each program starts with two instructions more, which set `r0` to 0. The library is an archive, and GNU ld may arrange sections in another way than LLD.

**What the numbers do not say:**

- The cycles come from [our own cost tables](instruction-costs.md), and not from hardware. The rules are chosen for these tables, and the mature compiler is not.
- A mature compiler also optimizes in places that this project does not touch, so a ratio is not only about rules.

**No LLM of a harness gets these numbers.** The command is a module of the program `vb`, so no other crate can call it, and no harness starts it or reads its folder `target/compare-compilers`. Keep it so, and put no result in `prompts` or `docs/rules.md`.

## What is trusted

The simulator and the ISA specification, except where QEMU or another assembler checks them too. Random tests can miss mistakes, so a passed test is never a proof.

## How to test

The tests of the tests are:

- `cargo test -p cli --test unseen` checks the fixed output and exit status, the
  detailed warning, failures and crashes, core dumps and signals, the folder rules,
  links and copies of protected files, generated files and their warnings, also
  those of the tool `compile` with a stand-in for LLVM, links in the
  folders that `generate` empties, the search in an empty folder, and the public
  end-to-end script's early refusal and hidden errors. Stubs of Cargo, CMake and Ninja
  print names of the ISA, fail or crash at each step, and nothing may be on the terminal or
  outside of the protected folders. The real Cargo builds a small workspace with a warning
  in a crate below `unseen-isa`. With `git check-attr`, it checks that every file below a folder `unseen-isa` has the attribute `binary`. The test
  that no core dump is possible says little where core dumps are off already, as in
  `scripts/heavy.sh`. These are
  tests of the output guard. They prove no property of an ISA or backend.
- `cargo test -p runner --test swarm search_first` starts runs that search before
  their agents. It needs no LLM and no real search: the agents are a script, and the
  result of the search is a small saved file. [Harnesses](harnesses.md#how-to-test)
  has the other tests of the harness.
- `scripts/check-c-tests.sh`, which looks for undefined behavior in the C programs.
- Rules and ISAs that are wrong on purpose, which must be refused, in `cargo test -p rules` and `cargo test -p model`.

Report which tests ran, and which did not. Tests that need LLVM do not run in `cargo test`.
