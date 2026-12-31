# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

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
