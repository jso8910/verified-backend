# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

None is urgent.

### Q271: which programs are in the benchmark, and how is the hidden half chosen?

**Waits for it:** the hidden half, which is [chosen and written down before the first run](decisions.md#test-programs), so the first full run, from about 31 December. The run with only the search does not wait for it.

Embench and TACLeBench have 74 programs in 42 groups. All numbers here were measured on all eight ISAs, at `-O2` and `-Os`, by the agent that wrote [the list](https://github.com/jso8910/verified-backend/pull/74). The numbers of instructions are exact, the times are not: they vary by about 40%.

1. **Which programs are too small?** Clang calculates some of them while compiling, so there is nearly nothing left to measure.
   - **a) Below 10,000 instructions** on any ISA: 13 programs. 36 groups are left.
   - b) Below 5,000: 10 programs, 37 groups are left. c) Below 50,000: 24 programs, 34 groups are left.
   - **Recommendation:** a. One instruction more or less is then at most 0.01%.
2. **Which programs are too slow?** Five need more than 200 million instructions, which is more than about 60 s in the simulator on one ISA: `ammunition` (1,106 million), `pm`, `mpeg2`, `test3` and `filterbank`. All others together are measured in 20 to 40 s for one change on RV32IM (estimated). The faster simulator, which is decided, could make them fast enough. But the hidden half is chosen only once.
   - **a) They get their place in the visible or hidden half now,** like all others, but are not measured until the simulator is faster. Then you decide again whether they count.
   - b) They are left out for good.
   - c) They count from the start. A measurement then takes three to six times as long.
   - **Recommendation:** a. Nothing has to be chosen again later. The four groups that have only slow programs are paired with each other, so both halves stay about equal with and without them.
3. **When is a group "mostly floating point"?**
   - **a) If more than half of its instructions** are in the functions of the floating-point library, as an average over all ISAs and both levels. Only one group is close, `fft` with 54%. It counts as floating point.
   - b) Another limit.
   - **Recommendation:** a.
4. **Which kinds of application are there?** They are for the [profiles](decisions.md#test-programs), which come later.
   - **a) Seven:** control, signal processing, images, security, data, mathematics, machine learning. The agent assigned the programs by their names and what it knows about them. Machine learning has only two programs.
   - b) Fewer: mathematics joins signal processing, and machine learning joins data.
   - **Recommendation:** a. More programs can be added later.
5. **How is the hidden half chosen, and where is it kept?** Integer and floating-point groups are sorted by length, and neighbours form pairs. A random seed decides which one of each pair is hidden. A script does it once, prints nothing, and refuses to run again. This repository is public, so the seed must not be in it before the last run.
   - **a) The seed and the list are in a file outside of every repository.** Git gets only its hash, which later shows that nothing was changed. All agents get a rule not to read it, as for the unseen ISA.
   - b) The same, but encrypted with a password that only you know. Then no agent on this computer can read it, but you must type it for each measurement of the hidden half.
   - **Recommendation:** a. With a, only a rule protects the file from agents that develop the tool, because they work with your account. Agents of a run have no access to files.


The next one is Q272.
