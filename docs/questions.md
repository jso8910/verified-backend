# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Measuring a change: Q378 to Q381

This is part C4 of phase C: the tool runs the visible benchmark programs with and without a set of rules, and shows the difference in cycles and size. An agent has read the decisions and the code for these questions, and I have checked the places that they name.

**Q378: May this part start now, beside phase B?** **Waits:** the whole part, from now on. [Decided](decisions.md#harnesses-for-the-llm) is that phase C gets priority once everything for the three small runs is built, and these runs are done. But the list of parts that may start beside phase B names five others, and not this one.
- **(a, recommended)** Yes, with a place for a writer that phase B does not need. Until the draw of the hidden half, its tests use only programs outside the benchmark, with an invented list of groups. The reason: later parts need it, such as submitting changes in the optimization harness.
- **(b)** It waits until phase B is finished.

**Q379: Where are stored results, and for how long?** **Waits:** the piece that stores them. Decided is that only programs whose compiled file changed run again. In every option, a measurement of the hidden half stores nothing.
- **(a, recommended)** In a file for each run of the harness, with only hashes and numbers, and no names of programs. The results survive a crash of the tool.
- **(b)** Only in memory. Then all programs run again after a restart.
- **(c)** In one file for all runs. This needs the fewest measurements, but runs then share something, which makes them harder to compare.

**Q380: What does the report show if a program fails or reaches its limit of instructions?** **Waits:** only this case. Decided is that such a change is refused, but not what the report says about the means.
- **(a, recommended)** The failures come first. There is no mean for a group with a failed program, and no total for that optimization level. So nobody can use a number that leaves out a program.
- **(b)** A mean of the other programs, clearly marked as incomplete.

**Q381: Do these measurements run with simulated interrupts?** **Waits:** nothing now, only the later connection to the real benchmark. An interrupt overwrites memory below the stack pointer, which finds mistakes in how a program uses the stack. Our own tests in `mc` run with them, and the tool `compile` runs without.
- **(a, recommended)** Without, as in `compile`. The tests in `mc` still find such mistakes, but only later, when they run on the finished compiler.
- **(b)** With them. This finds such mistakes before a change is accepted, but needs more time. Nobody has measured how much.

The next one is Q382.
