# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q631.

**Q627 to Q630: may the nine runs be compared on the hidden half too, once?** You approved that this is prepared: the command gets built and reviewed with invented programs, and nothing of the hidden half is measured, opened or read. **The measurement itself needs your own message in the coordinator's chat, after all nine runs.** Your order for these runs says "Do not open the hidden half", and they do not count as final results (Q600).

**Q627: is there an exception for these nine runs?** Q284 allows such a measurement only after a run that counts.

- a) Yes, once, after all nine runs, with the final rules of each run and against the 650 rules of the start. The numbers may only choose the model, and nobody changes the tool or a prompt because of them.
- b) No. The visible half chooses the model.

**Recommended:** a. The agents saw the visible programs, so only the hidden half shows how much of the gain is general, and whether that differs between the models. **The price:** the choice of the model then depends a little on the hidden half, so the last run with this model can look slightly better there than it is. With only three models this should be little, but nobody can measure it. The final report has to say it.

**Q628: how many numbers does the command show?** In both cases, they are the means of Q284: cycles and size, for all, integer and floating-point groups, at `-O2` and `-Os`.

- a) For each of the nine runs.
- b) Only one for each model, as the mean of its three runs.

**Recommended:** a. Otherwise nobody sees whether a difference between two models is larger than chance. The means name no program in either case.

**Q629: who starts it?** By Q284, you open the secret file, and the command closes it again as soon as it has read it, also after an error.

- a) You type one line that opens the file and starts the command. I prepare this line, and its output has only the means.
- b) You only open the file, and I start the command.

**Recommended:** a. Then no agent is active while the file is open.

**Q630: what does it say if a program fails or gives a wrong result?** Usually, a wrong result is always shown with its name (Q403). Here, the name would be one of a hidden program.

- a) Only that this happened, and for which run. This run then gets no means. Our normal tests compile and run all programs of the benchmark and do show names, so they run with the same rules to find the mistake.
- b) The name is shown.

**Recommended:** a.

**Source:** [the decisions about the hidden half](decisions.md#test-programs). How long the measurement takes is not known.

**Waits:** the measurement, which can only start after the ninth run. The command is built so that each answer fits.
