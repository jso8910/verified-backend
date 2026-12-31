# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Q302: How much of a proof's time limit may the check of its cases use?

**Waits from now:** the merge of the correction for unknown values and cases in proofs, and after it the writer of the rules for `combine`.

An agent can split a proof into cases with [steps](harnesses.md#intermediate-steps), for example `x < 0` and `x >= 0`. The prover must then check that no case is missing. This check and the rule itself share one time limit.

- **(a, recommended) The check gets at most half of the limit.** What it does not use goes to the rule. If it needs more than half, the rule counts as "unknown", also a correct one.
- **(b) The check may use the whole limit.** Then nothing may be left for the rule, and a wrong rule can be reported as "unknown" instead of "wrong", without the example that shows the mistake.
- **(c) The check gets a limit of its own** beside the rule's. Then one rule can take longer than `--seconds` says.

With none of them, a wrong rule counts as proved. The author of the correction chose (a) without asking, so it is in the branch, but not on main. The number is not measured. The author says that checking 51 cases took 8 ms in one trace, and knows no correct rule that needs half of the limit. Claude did not check these two statements.

## Q303: Should the log of a run say which entries the search covered?

**Waits:** the breakdown of a run ([#83](https://github.com/jso8910/verified-backend/pull/83)), which is in review. No run waits for it.

Before the agents start, a run searches for rules without an LLM. The log has the rules that were found, but not which entries of the work list they cover. So the breakdown says "not known" for each entry until an agent changes it. After a run with only the search, it says so for all entries. This comes from the report of the breakdown's author.

- **(a, recommended) The harness writes the state of each entry to the log** when it takes the rules of the search. The breakdown then only reads the log, as for everything else.
- **(b) The breakdown calculates the states from the rules.** This can start the solver again, so the breakdown can take long, and could differ from what the run saw.
- **(c) It stays "not known".**

## The unseen ISA: Q304 to Q306

These need an answer from the designer in the coordinator's chat. **Waits:** only the test that a compiler for a hidden ISA can be built and tested without showing anything. It must work before the last run of [step 5](next-steps.md#5-first-experiments), so there is time. The facts come from the report of the author of [#87](https://github.com/jso8910/verified-backend/pull/87), who read them in the code. Claude did not check them again.

All tests use an invented ISA, which is marked as unseen like the real one.

**Q304: Which rules may the tests of a compiler for a marked ISA use?** Today the tool refuses rules for a marked ISA, because it is not decided where such rules are kept. But without rules, a compiler cannot select any instruction, so most tests cannot run.

- **(a, recommended)** Only the tests may read rules for a marked ISA: a few by hand, in a folder named `unseen-isa`. Everything else, such as `vb generate --rules`, still refuses them.
- **(b)** Until the last run is prepared, only the tests without rules run: assembler, disassembler and object files. Then nobody has tried the rest before that run.

**Q305: How do these tests get the invented ISA?** The list of unseen ISAs in the tool is empty, and the end-to-end tests read that list.

- **(a, recommended)** A Cargo feature, off by default, adds a public toy ISA under another name. A normal `vb` does not contain it.
- **(b)** A test program of its own, with its own list. It needs no feature, but a second entry point for the end-to-end tests.

**Q306: Do files that CMake, Ninja, `llc` and `clang` write also need the warning?** It is [decided](decisions.md#the-warning) that every text file in the folder for the unseen ISA starts with the warning. But these programs write files themselves, such as `CMakeCache.txt`, and may not read them with another first line.

- **(a, recommended)** No. The folder protects them, with a file at its top that has the warning. All files that our own code writes keep the warning.
- **(b)** Yes. Then our scripts change these files after each build, which can break the next build.

The next one is Q307.
