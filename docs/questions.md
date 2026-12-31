# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Prompts of the practice run

### Q519: are the complete final prompts right, and may three sentences leave the shared rule format?

The practice run on OpenRISC waits for part 1, as soon as the command `vb run optimization` is merged. Part 2 blocks nothing. Asked on 31 December 2026, 11:53.

**1. The complete prompts.** You wanted to see them before the first run. `vb prompt optimization or1k --without-search` prints them on the branch `prompt-texts`, and Claude sends you the file. Claude has read all of it: the parts that are not built yet are named as not available, and no agent is told its own token limit. Compared with the texts that you have seen, two comments from the code are gone that had reached the agents as descriptions of arguments ("A `RuleId` with the texts of this harness.", "How the work is divided into areas (Q470).").

- **a (recommended): the prompts are right.** This does not start the run. It still needs your own message in the coordinator's chat.
- **b:** you name what should change.

**2. Three sentences in the rule format.** It comes from the section "Instructions" and the table of patterns in [the rule files' document](rules.md#instructions), and both harnesses use it. [The prompt of the selection harness stays the same](decisions.md#runs-of-the-optimization-harness), so this needs your answer:

| Now | New |
|---|---|
| "One of the [operations]\(#operations)" | "One of the operations below" |
| "…such as `lsl #5`, [cannot be calculated yet]\(decisions.md#a-number-inside-a-name)" | The same without the link, which agents cannot open |
| "`Rule::text` in `text.rs` writes a rule as text again, for rules that the tool makes itself." | Not in the prompt. In the document, it moves to the next section |

- **a (recommended): change them in both harnesses.** No fact about rules changes. Later selection runs get a slightly shorter prompt than the runs until now. It is ready on the branch `prompt-leftovers`.
- **b: leave them.** They cost a few tokens and may confuse an agent for a moment.

## Costs of whole expressions: `costs-3`

### Q520: does a value between two rules count as an additional register?

It blocks nothing: option a is what is built. Options b and c would delay `costs-3` and everything on top of it. Asked on 31 December 2026, 11:56.

Decided is that additional registers are [added up over all rules of an expression](decisions.md#choosing-by-the-cost-of-whole-expressions), and that a rule counts those that it needs [besides its operands and its result](decisions.md#rules-that-change-less). So a value between two instructions of one rule counts, but a value between two rules does not, because it is the result of one and an operand of the other. The compiler does exactly this. The consequence was never named to you: **with equal cycles, separate rules win over one large rule with the same instructions.**

Measured by the author on `toyshort`, for the condition of a branch, with the hand-written rules:

| Program | Way | Cycles | Additional registers | Bytes | Changed flags |
|---|---|---|---|---|---|
| `x + 85 == 7` | separate rules (chosen) | 3 | 0 | 6 | 4 |
| | one large rule | 3 | 1 | 6 | 4 |
| `x + y == x - y` | separate rules (chosen) | 4 | 0 | 8 | 4 |
| | one large rule | 4 | 2 | 8 | 4 |

By the text of the rules, the instructions are the same both ways, so both need the same registers. No wrong program is possible with any option.

- **a (recommended by the author and Claude): it stays, and the documents name the consequence.** A large rule still wins when it needs fewer cycles, which is what large rules are for. Separate instructions should also be no worse for LLVM, because it can move and share their values one by one, while most registers inside a large rule are reserved until its end. This last reason is not measured.
- **b: each value between two rules counts as one register.** Then both ways are equal here, and the rule that covers more operations wins. But it is wrong in the other direction: in a chain, each value can take the place of the one before. A large rule counts none for that, and separate rules would count one for each value.
- **c: count the registers that the whole expression needs at the same time.** Exact, but the costs of the parts can no longer be added up, so the search in the compiler would have to be designed again.

The next one is Q521.
