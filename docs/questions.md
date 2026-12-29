# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q122. Is the cost of the fix for undefined values accepted?

You wanted to hear about it if it is more than 0.1%. Over all programs, it is less on each of the three ISAs that are measured. I calculated this again from the raw counts:

| ISA | Instructions, average of the programs | Instructions, all together | Code size, average |
|---|---|---|---|
| OpenRISC | +0.009% | +0.005% | +0.011% |
| ARM | +0.028% | +0.003% | +0.018% |
| toyshort | +0.011% | +0.060% | +0.023% |

Two single levels are above 0.1%, each because of one program: ARM at `-O1` with +0.123% on average (`loops_goto`, +4.2%), and toyshort at `-Os` with +0.110% for all instructions together (`aha-mont64`, +1.5%). In both, a large loop needs more registers than there are, and the 0 takes one. The other five ISAs are still being measured.

- **a. Accept it (recommended).** If another ISA is above 0.1% over all programs, I ask again.
- **b. As a, and later a unit of its own lets LLVM calculate a constant again,** instead of storing it on the stack. The generator does not tell LLVM today that this is possible. It could help all programs, but nobody has measured how much.

Blocks the merge of the undefined values.

The next one is Q123.
