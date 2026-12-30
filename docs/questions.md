# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q195. Shall Git treat the files of the unseen ISA as binary files?

**Only the designer's own message to the coordinator can answer this,** because it is about the unseen ISA. The corrections of its protection (B10) wait for the answer only in this one point.

Today, only a rule keeps agents from seeing these files by accident: each search with `git grep`, `git diff`, `git show` or `git log -p` must leave out the folder. If somebody forgets it, the content is on the screen.

One line in `.gitattributes`, `**/unseen-isa/** binary`, changes that. The coordinator tried it in an empty repository: `git grep` prints only "Binary file … matches", and the others only that the file differs. Names of files stay visible, and also that a searched word is in one of them. `rg` leaves the folder out already.

- **a) Add the line, in both repositories. Recommended.** The rule for searches stays as well. The author and the reviewer of the specification need the option `--text` to see changes. If both change the same file at the same time, Git does not merge it by itself.
- **b) Do not add it.** Then only the rule protects the files in Git.

The next one is Q196.
