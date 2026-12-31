# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Limits of the search by cost: Q502 to Q505

All four are about [choosing the cheapest instructions](decisions.md#choosing-by-the-cost-of-whole-expressions), in the tool (#112) and in the finished compiler (`costs-3`). They block the merge of both, since 31 December 2026, but not the practice run on OpenRISC. None of them can make a wrong program: each is about ways that are not found, or an error.

The numbers were measured by the author of the branch on 31 December 2026, on this computer, with a test build of the tool and a release build of the compiler for `toymin`. I did not repeat them.

### Q502: how deep may the search go?

Decided (Q418): the search counts how many operations it is inside of, and stops at a limit. You wanted to see the number with a measurement.

- Our hand-written rules reach at most 41 levels.
- A stack of 2 MB was full after 156 to 199 levels in the tool. With 200 levels, the compiler needs about 0.8 MB, and the usual stack of a program has 8 MB. Programs that use LLVM as a library can have less, which was not checked.
- 20 rewrites inside each other are allowed. They could need about 170 levels, which is an estimate.

Options:

- **a (recommended): 200 in both.** The tool runs the search in a thread with 16 MB of stack, which is about 80 KB for each level.
- **b: 100.** It needs less stack, but right rules with many rewrites inside each other can stay undecided.
- **c: 500.** The compiler then needs about 2 MB.

### Q503: how large may one constant become in the tool?

A rewrite can calculate a new constant from the old one. If it names the old one three times, the expression grows by three with each rewrite. The decided limit of 1,000,000 steps ends this, but only after much memory: 0.5 GB for 9 rewrites inside each other, 1.5 GB for 10, and more than 4 GB for 11.

- **a: leave it.** No rule of ours does this, but an agent could submit one, and then the program can end because of missing memory.
- **b (recommended): also limit the size of one constant.** A larger one leaves the entry undecided, with a clear message. You get the number with a measurement before the merge.

### Q504: a cost above 32 bits in the finished compiler

Decided (Q419): in the tool, only this entry is undecided then. The compiler stops with an internal error today.

- **a (recommended): such a way does not count,** and the compiler takes another one. It is an error only if there is no other way.
- **b: keep the error.**

### Q505: a `select` inside an address, after register allocation

At this late point, the compiler cannot make a branch for a `select` that no rule covers. But its search still counts the branch as a way. So it can choose it although a way without a branch exists, and then compiling fails. The work list shows this access as open, so nobody accepts such rules without a warning ([documented](work-list.md)).

- **a (recommended): the branch is no way there,** in the tool and in the compiler, as decided for rewrites without a result (Q410.2). Then more right rules are accepted.
- **b: leave it.** Such rules stay refused, although another way exists.

The next one is Q506.
