# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## The compiler pass for `combine` rules: Q358 to Q365

A planner prepared this part of step 6. It read the code, but built nothing. The decisions so far are in [combining](decisions.md#combining-). Every recommendation is Claude's.

**Needed soon** (about 31 December, 3:00, for the piece that applies the rules): Q358 to Q360.

**Q358: May a `combine` rule change how the address or the value of a `volatile` access is calculated?** The access itself always stays the same one, with the same size, because [the proof demands it](prover.md). Selection rules and `rewrite` rules already do this.
- **(a, recommended)** Yes. Otherwise code for registers of devices gets no better addresses.
- **(b)** No. The pass leaves such accesses alone, as some of LLVM's own rules for loads do.

**Q359: What does the pass do with an access that has less alignment than the ISA requires?** This should never happen in a program from C, because an earlier pass splits such accesses (`needsSplit` in `LegalizerInfo.cpp`). A proof for such an ISA assumes the right alignment.
- **(a, recommended)** It checks, and leaves the access as it is.
- **(b)** The compiler stops with an internal error.
- **(c)** Nothing checks it, and only tests look for the case.

**Q360: May a rule change a part of a stack address, such as the `+ 8` in "local variable + 8"?** Today, instruction selection puts such an offset directly into the load or store. After a change by a rule, it might not find it any more.
- **(a, recommended)** No. The whole address counts as one operand.
- **(b)** Yes, like every other addition.

**Needed later:** Q361 to Q364 when the pass compares costs, and Q365 in the last piece.

**Q361: A value is used in several places. What does the pass compare before it changes something?** Example with invented costs: a shift costs 2, an addition 1, and "shift and add" 1. `a + (b << 1)` and `c + (b << 1)` cost 2 together. If the pass looks only at the shift, it can turn it into something that costs 1, and then the program costs 3.
- **(a, recommended)** The sum of the value itself, if it stays, and of everything that uses it.
- **(b)** A shared value alone, without its uses. This is faster, but makes the mistake above.
- **(c)** It never changes a value that is used several times.

**Q362: An ISA has no multiplication instruction. Does a rule that makes `x * 5` from a shift and an addition work there?** An earlier pass has already made a call of a library function from the multiplication, so the new pass never sees it.
- **(a, recommended)** Not in this part of the work. The tool says that the rule has no effect, and the documents name it.
- **(b)** Such rules also run before that earlier pass. This is a part of its own, because values there can have other sizes than 32 bits.

**Q363: A rule makes an operation for which no selection rule exists. Who notices?** Without a check, the compiler can fail later.
- **(a, recommended)** Both: `vb generate` refuses the rule, and the pass makes no step to an expression whose cost it does not know.
- **(b)** Only the pass. Then nobody notices a rule that is never used.
- **(c)** Only `vb generate`.

**Q364: Several `combine` rules fit. Which one is taken, and do the random tests look at the costs?** For random tests, it is decided that they choose among all rules that fit, but not whether costs count.
- **(a, recommended)** First LLVM's own rules, then ours: the one with the cheapest result, then the order in the file. The random tests ignore costs, up to a small number of steps for each function, so that they try all rules.
- **(b)** The first one in the file that makes the code cheaper. The random tests also take only those. This is faster, but tests many rules never.

**Q365: Where does a run write that it switches off one of LLVM's rules, and where does this hold?** It is decided that it needs a written reason, and holds only for this ISA and run.
- **(a, recommended)** A line in the rule file, with the name and the reason. It holds only in the pass where our rules work too.
- **(b)** The same line, but LLVM's rule is switched off in the earlier pass too.
- **(c)** A file of its own.

One more question comes after a measurement: how many steps the pass may make in one function.

## The ten new programs in the short tests: Q366

**Waits:** the merge of the ten new benchmark programs, from about 31 December, 0:30, and after it the draw of the hidden half.

**Q366: Which of the ten new programs run in the short version of `mc`?** [The decision](decisions.md#order-of-the-work-and-long-tests) names only GCC's tests and TACLeBench. The times are those of the simulator on the server, without compiling and QEMU, calculated from the log of a complete run.
- **(a, recommended, built like this)** All ten at `-O2` on every ISA. Each other level runs on only one ISA, by the same rule as for the other programs. This takes about 2 minutes on the slowest ISAs, and 7.5 minutes for all eight together.
- **(b)** The four longest (CMSIS-DSP, CMSIS-NN, micro-ecc and Monocypher) also take turns at `-O2`. This takes 3 to 4 minutes for all eight, but finds a mistake in them later on most ISAs.
- **(c)** All programs at every level: 21 minutes for all eight.

## Too many steps while choosing rules: Q367

**Waits:** the end of part 2 of choosing by the cost of whole expressions, from about 31 December, 2:00.

**Q367: What happens when the search for the cheapest rules reaches its fixed number of steps?** [Your condition for Q336](decisions.md#choosing-by-the-cost-of-whole-expressions) asks for such a number, but does not say what happens then. The limit of 20 rewrites inside each other is not enough: with two bad rewrites that turn a subtraction into two subtractions, one subtraction took 51 seconds. With the hand-written rules, the most steps for one expression were 122, or 18,590 if the tool handles four unknown constants at once. The agent measured both on five ISAs.
- **(a, recommended)** It is an error, with a clear message. The compiler stops, and in the work list the entry stays undecided. So no program is compiled in another way than the tool predicted. The limit is 1,000,000 steps in the tool at first. The number for the compiler comes when that part is built and measured.
- **(b)** The compiler takes the best way that it has found so far. Then every program compiles, but near the limit the tool can predict something else than the compiler does.

## The breakdown of a run with a contradiction: Q368

**Waits:** nothing. [#107](https://github.com/jso8910/verified-backend/pull/107) leaves the breakdown as it is until then.

**Q368: Does `vb breakdown` still print something for a run that ended because the prover contradicted itself?** [Q356](decisions.md#stored-proofs) says that the evaluation of a run refuses such a log. The scripts that compare results of runs do not exist yet, and will refuse it. But `vb breakdown` exists. Today it prints everything, and says that the run stopped for good because of a mistake in the tool (read in the code).
- **(a, recommended)** It still prints everything, with "The result of this run does not count" at the top, and ends with an error code. The numbers help to find the mistake, and show what the run cost.
- **(b)** It prints only an error with the line of the contradiction in the log.

## The tool `compile`: Q369 and Q370

**Waits:** nothing yet. The merge of [#101](https://github.com/jso8910/verified-backend/pull/101) goes on with today's behaviour. Needed before the first full run with an LLM. The reviewer found both cases. What is decided is in [the details of the selection harness](decisions.md#details-of-the-selection-harness) (Q266, Q314).

**Q369: A compiled program reaches the limit of 20 million instructions. What happens?** Then its output is not compared, so nobody knows whether the program is only slow, or never ends because of a mistake in the tool (read in the code). Today, the agent hears that the program was stopped, but the log does not mark it. Not checked: whether a program of `tests/c` can need that many with correct rules.
- **(a, recommended)** The answer stays, and the log and the breakdown mark it, so that somebody looks at it after the run.
- **(b)** The run stops, as for a wrong result.
- **(c)** Nothing changes.

**Q370: A build of LLVM failed, and somebody continues the run later with the same rules. Does the tool try this build again?** Q314 says that after a failure, it is only tried again with other rules. Today, the tool forgets the failure when the program ends, and tries again.
- **(a, recommended)** Yes, once each time that somebody continues the run. The reason may be gone, such as a full disk. This is an exception to Q314. If the build fails again, it costs at most two hours of the computer's time, and the agents go on in the meantime.
- **(b)** No. The tool remembers the failure on the disk. Then only another rule set starts a new build.

The next one is Q371.
