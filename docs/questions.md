# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

These two come from the review of [the clear errors](decisions.md#c-features-that-are-refused). **The merge of the clear errors, together with #38, waits for Q193.** The other corrections of both start before that. Q194 stops nothing.

### Q193. What do we do with hints for loops that ask for vectors?

Q129 allows us to ignore hints for loops, and says to ask you if one of them can change the result of a correct program. That is the case. The coordinator repeated both examples with the generated compiler for RV32IM, at `-O2`:

- **The result can change.** With `#pragma clang loop vectorize(enable) interleave_count(2)`, a loop that adds up `float` values calculates two separate sums and adds them at the end. This rounds differently. It comes from Clang's optimizer and not from our backend: the installed Clang also calculates several sums for x86, but does not for RV32I. LLVM's page about vectors says that this needs `-ffast-math` or parts of it, but the hint is enough.
- **A right program is refused.** With `#pragma clang loop vectorize_width(4)`, the same loop gives "this operation is not supported: … `G_FADD`" for four values. The user never wrote a vector, and the error does not name the hint.

The options:

- **a) Only correct the documentation.** It says that the programmer allows the different rounding with the hint, as on x86. `vectorize_width` and `simdlen` are listed as refused.
- **b) As a), and Clang makes no vectors out of loops for our targets.** Then programs with `vectorize_width` compile. **Recommended, or a) if b) turns out to be a lot of work.** Nobody has checked how to do it. `llvm/fixed.patch` must not change for it.
- **c) Such hints are an error.** Then programs are refused that Clang compiles for other targets.

### Q194. What about features that only `-Xclang` can switch on?

`-Xclang` passes an option directly to the inner part of Clang, without the checks of its driver. A few such options, such as `-Xclang -fsanitize=shadow-call-stack`, have no effect and give no message. Source: the review, not repeated by the coordinator.

- **a) The documentation says that options after `-Xclang` are not checked. Recommended.** Whoever uses them goes around the checks on purpose.
- **b) An error for every attribute of a function that we do not know.** This is safer, but can refuse harmless ones.

The next one is Q195.
