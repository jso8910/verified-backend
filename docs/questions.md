# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q81. Programs from Google's Lanai backend that use an undefined shift

[Decided](decisions.md#independent-checks-of-the-isa-specifications): programs from Clang's own Lanai backend run in our simulator, to check our specification. The first try ran our C programs at four levels: 87 of 120 give the right result, and none shows a mistake in our specification.

28 of the others stop, because [our simulator stops at a case that the manual does not define](decisions.md#what-the-manuals-leave-open). Google's backend makes 64-bit shifts from two shifts and then selects the right one, and the other can have an amount outside -31 to 31.

- Checked in LLVM's code: `LowerSHL_PARTS` in `LanaiISelLowering.cpp` calculates both, and a comment says that a shift by 32 is "undef" and not selected.
- Checked by the agent in a copy: if such a shift writes a recognizable meaningless value instead, 115 of 120 programs are right. So they do not use the result.
- The other 5 come from Google's backend and not from our specification: 4 with variable arguments, and 1 with a stack frame of more than 32 KB. I read the code for the last one. For the 4, the agent found the cause, and I have not checked it.

Options:

- **a. Only in this one check, an undefined shift writes a recognizable meaningless value (recommended).** The test prints how many programs did so. The simulator stays strict everywhere else.
- **b. Leave these programs out, and list them.** Then most programs with 64-bit numbers do not check anything.
- **c. Always strict,** with 28 known failures.

Blocks only this check.
