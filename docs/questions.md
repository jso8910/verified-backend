# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Choosing by the cost of whole expressions: Q333 to Q338

**Waits:** the second and third piece of [this part](decisions.md#choosing-by-the-cost-of-whole-expressions) (C1 of step 6), in a day or less. The first piece is being built and needs no answer. Later, the measurements of `combine` rules need the second piece. The facts come from the decisions and from the code of the next version (branch `joint-i`), read on 30 December 2026.

**Q333: One search or two?** [Costs](harnesses.md#costs) says that the compiler and the server use the same code for costs. But the compiler is C++ and knows the constants of a program, and the server is Rust and needs an answer for all constants. Our Rust code forbids `unsafe`, so it cannot call C++. Today, the choice of a rule [exists twice](work-list.md#how-it-is-decided) for the same reason, and a test compares both on 600 random expressions for each ISA.
- **(a, recommended)** The numbers, how they are added and the order come from one place, in Rust, and go into the compiler's table. Only the search exists twice, as today, and the test also compares the costs. A difference between the two would give a slower program or a wrong work list, but never a wrong program.
- **(b)** One search in C++, in a separate program that the server starts. Most of the present Rust code for it would be written again, and `cargo test` would need a C++ compiler.
- **(c)** Allow `unsafe` for this, so that one side can call the other.

**Q334: How are the additional registers of a whole expression counted?**
- **(a, recommended)** Added up over its rules, like cycles, bytes and flags. Then the best parts always give the best whole, and the search finds it. The sum can be larger than what is needed at the same time. It only counts between ways with equal cycles.
- **(b)** The number needed at the same time. This is more exact, but the search becomes harder and slower.

**Q335: What does "most operations, constants and symbols covered" compare?**
- **(a, recommended)** The outermost rules of the two ways, as today.
- **(b)** The sum over the whole expression. It is nearly always equal, so the order of the file would decide.

**Q336: What if rewrites lead back to each other?** Today the compiler would not end, so the harness refuses such rules at once. When costs are compared, the compiler can always end, because going in a circle is never cheaper.
- **(a, recommended)** Such a way does not count, and neither does one that needs more rewrites than the limit. It is only an error if no other way is left. **This loosens a check:** some rules that are refused today would be allowed. Wrong programs cannot come from it, because each rewrite is proved.
- **(b)** The refusals stay as they are. More rules may then be refused than today, because more rewrites are looked at.

**Q337: What does a `select` or a comparison cost if it has no rule of its own?** The compiler then uses a branch around a copy.
- **(a, recommended)** It stays a last resort, as today, and never wins against a rule. Inside a larger expression, it costs its cheapest branch rule and one copy.
- **(b)** It is compared with the rules, and can win.

**Q338: Do fixed numbers and registers in a pattern still count?** Today, "most fixed values and registers" comes directly after "most operations, constants and symbols", so `(add $a 1)` goes before `(add $a #c)`. The new order from Q281 doesn't mention it. It only matters if cycles, registers, bytes and flags are all equal.
- **(a, recommended)** It stays there, as the second half of point 5. Then the more special rule wins, whatever the order of the file.
- **(b)** It is dropped, and the order of the file decides.

## The areas of the optimization harness: Q327 to Q332

**Waits:** the module for [the areas](decisions.md#areas-of-the-optimization-harness) (part C7 of step 6), from now on. Its plan is written, and one agent can build it. No run needs it yet. The facts come from the decisions and the code of main, read on 30 December 2026.

**Q327: May the module be built beside phase B?** You named [four parts of phase C](decisions.md#harnesses-for-the-llm) that may start early (Q280), and this is not one of them.
- **(a, recommended)** Yes, with a place for a writer that phase B does not need. Nothing in phase B depends on it.
- **(b)** Only after phase B.

**Q328: What may stand in an entry, besides operations, `_` and `#_`?** You decided on "the notation of our rules" (Q287), which also has numbers, registers such as `sp`, and symbols.
- **(a, recommended)** Nothing else, and the server refuses it with a clear error. In a rule, a number such as `24` fits `#_`, and a symbol fits only `_`.
- **(b)** Also numbers and registers, such as `(xor _ -1)` or `(load32 (add sp #_))`. This is finer. But the rule `(mul $a #c)` with `if c == 3` would not fit `(mul _ 3)`, although it means the same.

**Q329: Does a rule for `(gtu $b $a)` fit the entry `(ltu _ _)`?** Both mean the same, "b > a" and "a < b", and the compiler already uses one rule for both. You decided that swapped operands fit "where the order does not matter", but here it matters.
- **(a, recommended)** Yes. Otherwise the same rule could belong to two areas, depending on how it is written.
- **(b)** No.

**Q330: [Rules that belong together](decisions.md#areas-of-the-optimization-harness).** An agent may add a rule outside of its area if a rule inside of it needs it.
- **Q330.1: The added rule fits no list. Who owns it?** You decided that it "belongs to the area that its operation belongs to", but here there is none.
  - **(a, recommended)** It is allowed without the orchestrator, and belongs to its author until the end of the round, as in Q288.
  - **(b)** The orchestrator is asked first.
- **Q330.2: May a rule that the orchestrator allowed also bring such a rule with it?**
  - **(a, recommended)** Yes, it counts as inside the area. Otherwise agents for larger patterns could rarely use this.
  - **(b)** No, only rules that fit the agent's own list.

**Q331: How does a single rule move to another agent?** [The harness](harnesses.md#structure-of-the-optimization-harness) says that the orchestrator "moves a rule to another agent if needed". Your later decision only says that it changes the lists.
- **(a, recommended)** Only through the lists, so that each rule has one clear owner. If an agent crashes, its rules that fit no list go to the agent that takes over its area.
- **(b)** Also single rules by name, which then count before the lists.

**Q332: How do agents for larger patterns get an area?** Some agents always work on these, but an entry has at most two operations. If another area has `(add _ _)`, every larger pattern that begins with `add` belongs to that one, unless a more specific entry fits.
- **(a, recommended)** Such an area may have an empty list, and its agent asks the orchestrator for each idea. The instructions of the orchestrator warn about general entries such as `(add _ _)`. This costs tokens, which the report counts anyway.
- **(b)** Entries may be deeper than two operations. This changes Q287.
- **(c)** An entry can also name a smallest number of operations. This is a new form.

The next one is Q339.
