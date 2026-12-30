# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q148. How does the work list learn what an ISA can do in one instruction?

The tool will compare every instruction with every operation, and prove the matches. The work list then names the instruction at an optional entry that has no rule. This search takes time, which is not measured yet. But `vb generate`, the harness after each change, and many tests build the work list too.

- **a. Only when asked (recommended).** A new command, `vb find-operations ISA --seconds LIMIT`, prints the matches as rules. `vb work-list ISA FILE --seconds LIMIT` runs the same search first. `LIMIT` is the time for each proof, as in `vb prove`. Without it, the list says that nothing was searched, so nobody takes a missing instruction for "there is none". A run of the harness searches once at its start, and uses the result for every list.
- **b. Always.** The list is always complete, but every `vb generate` and every test waits for the search.

Blocks only the connection to the work list. The search itself continues.

The next one is Q149.
