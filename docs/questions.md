# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q278: What if the benchmark list changes after the hidden half is chosen?

The secret file has the names of the groups and the SHA-256 of `tests/benchmark.txt`. Git gets only the hash of the secret file, as decided. So before the last run, nothing notices by itself if somebody renames a group or moves a program to another one. The history in git shows it. New numbers of instructions do no harm. Source: the code on the branch `hidden-half`, and its review.

- **a) (recommended)** No test. [Testing](testing.md) names the commit of the draw as the list that counts. The program that reads the secret file for the last run compares the hashes and shows any difference. That program does not exist yet.
- b) `tests/hidden-half.sha256` also gets the hash of the list, which is no secret, and a test fails after every change of the list. Then new programs also need a change of this file.

**What waits:** only a sentence in the documentation. Best answered before the draw.

### Q279: What if the prover crashes on a rule that the search found?

`vb run search` proves each found rule a second time. A late answer gets two more tries (Q274). Any other error of the tool, such as a crash of the prover, leaves the rule out after one try. The report names it. A reviewer showed this with a simulated crash. Nobody has seen a real one there. Source: `prove_one` in `crates/harness/src/run/search.rs` on the branch `search-in-run`.

- **a) (recommended)** Two more tries, as for a late answer. Then the rule is left out and named. So a rare crash does not change which rules a run gets, and a crash that always comes back does not block the run.
- b) The program stops, and `--continue` tries again. No rule gets lost, but a crash that always comes back blocks the run for good. A run that continues does the same if one of its own rules is not proved again (`unproved` in `crates/harness/src/proved.rs`). The reviewer recommends this one.
- c) As built: left out after one try.

**What waits:** nothing yet. It should be answered before the run with only the search.

The next one is Q280.
