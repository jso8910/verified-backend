# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q119. May the translation to whole numbers also know the lowest bits of a value, and zeros in front?

After a timeout, the prover tries whole numbers. The agent built this for [the decided operations](decisions.md#a-fact-about-division), and it now stops at two more:

- **The lowest bits of a value.** Every number in a rule needs this, because the prover calculates numbers with more bits, and then takes the lowest 32 (`Question::calculate` in `crates/prover/src/question.rs`, checked).
- **Zeros in front.** A comparison gives one bit, and a rule that uses its result as a 32-bit value needs them.

With both, a trial of the agent on OpenRISC proved three rules in at most 0.04 s that had no answer before. An example is "divide by 100, then by 10" to "divide by 1000". Bits alone gave no answer in 3 to 5 s. I did not repeat these measurements.

Both operations are already decided for [the intermediate steps](harnesses.md#intermediate-steps) (B9), as part of "cutting out and extending bits". Q114 had an option b that moved all of that and choices forward, which you did not choose. When I asked, I did not know that every rule with a number needs the first one.

- **a. Yes, both now (recommended).** They are exact: the lowest k bits are the remainder of a division by 2^k, and zeros in front do not change a number. The same tests and deliberate mistakes as for the other operations. Bits from the middle or the top, and choices, stay for B9.
- **b. Only the lowest bits.** Rules with numbers work, and rules that use the result of a comparison do not.
- **c. Neither before B9.** Until then, whole numbers after a timeout help only rules without numbers.

Blocks a part of the second pull request for division, and nothing in phase A.

The next one is Q120.
