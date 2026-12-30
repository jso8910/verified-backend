# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

None is urgent.

### Q266: six details of `compile`

**Waits for it:** `compile`, which must exist before the first full run. Point 6 comes first, perhaps today, and the others from about 31 December.

[Planned](harnesses.md#tools): `compile` compiles sample programs with the current rules, and shows the assembly, the size, the number of executed instructions and which rules were used. It names all used rules, but never who wrote them. The hidden half of the benchmark is not chosen yet, so no program of Embench or TACLeBench is offered until it is.

1. **What can an agent compile?**
   - **a) Only named programs from `tests/c`.**
   - b) Also C code of its own. The compiler then needs a sandbox: the text of a file outside showed up in Clang's error message when a program included it (tried on 30 December).
   - **Recommendation:** a, and b later if agents ask for it.
2. **After how many executed instructions is a program stopped?**
   - **a) 20 million.** The largest program of `tests/c` needs 3.2 million at `-O2` on ARM (measured by the planner of this task).
   - b) 500 million, as in our tests (`USUAL_STEPS` in `crates/cli/tests/mc/run.rs`).
   - **Recommendation:** a. A program that runs without an end is then noticed sooner.
3. **How long may an answer be?**
   - **a) 100,000 characters,** like `work_list`. An argument `function` shows only one function.
   - b) Less, such as 20,000.
   - **Recommendation:** a. A few programs are longer. The assembly of `volatile_structs` has 540,000 characters on ARM (measured by the planner).
4. **A rule with a new description needs a new build of LLVM. What does the call do?** It took 14 s in [an earlier measurement](harnesses.md#time-of-a-trial), but it can wait behind long tests.
   - **a) It answers "not yet",** and the build runs in the background.
   - b) It waits.
   - **Recommendation:** a.
5. **Which levels of optimization?**
   - **a) `-O2`, and `-Os` if the agent asks for it.**
   - b) Only `-O2`.
   - **Recommendation:** a. Our tests use both for Embench.
6. **Where does the code go that compiles, links and runs a program?** Today it is part of the tests in `crates/cli/tests/mc`.
   - **a) A new crate,** which the tests use too.
   - b) A module of `crates/harness`.
   - **Recommendation:** a. The benchmark of the optimization harness needs it too.

The next one is Q267.
