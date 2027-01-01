# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Each question says what waits for the answer, and from when. [The chat "vb-advisor"](decisions.md#the-chat-that-may-pass-on-decisions) may pass on the answers.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

The next question is Q637.

**Q631 to Q635: details of the command that measures the hidden half.** The author of the command and the coordinator recommend the same options. Nothing starts because of an answer: [the one measurement of the nine runs](decisions.md#test-programs) still waits for your own message in the coordinator's chat after the ninth run.

**Q631: when does it measure the programs?**

- a) All programs of the benchmark, before the secret file is opened. Then it opens the file, picks the hidden groups in memory, and prints their means.
- b) Only the hidden programs, after it has opened the file.

**Recommended:** a. Then no compiler, file, process, error or time can show which programs are hidden, because everything that runs is the same for both halves. After the opening, there is only arithmetic. A mistake in the build also costs no second opening. **Against it:** it takes about twice as long, and the numbers of single hidden programs are in the memory of the command before you open the file. Nobody sees them, they are never written to a file, and this part also starts only after your message. It is a small exception to Q403, which allows numbers of single programs only for the visible half.

**Q632: how do you open the file?** Q629 says that you type one line that opens it and starts the command.

- a) Two lines. The first starts the command, which prepares and measures everything, and then says "ready". The second opens the file. The command reads it at once and takes the permissions away again before that.
- b) One line, as in Q629. Then the file stays open while everything is built and measured, which takes long.
- c) One line, and the command opens the file by itself. Then everybody who starts the command opens the file.

**Recommended:** a. The file is open for a moment only, and nothing opens it without you. This changes Q629 a little.

**Q633: what if only one or two groups are left in a mean?** The mean of one group is the number of this group. If a kind has only one, the mean of all and that of the other kind show it too.

- a) With fewer than three integer or floating-point groups, only the mean of all is shown. With fewer than three in total, nothing is shown. The command says so without a number.
- b) The means are always shown.

**Recommended:** a. We did not count the real groups.

**Q634: which failures take the means from a run?** Q630 says that a run in which a program fails gets none.

- a) Any program of the benchmark, visible or hidden. If one fails with the rules of the start, or if the time or the memory was not enough, the command stops before the file is opened, and it can be started again.
- b) Only hidden programs.

**Recommended:** a, if Q631 is a. Otherwise the message would say in which half the program is. A failure is no surprise then, because our normal tests already run all these programs with names.

**Q635: how exact are the numbers, and where is the log of the openings?**

- a) Three digits after the point, so steps of 0.1%. The log is a file in git, with the time, the commit, the ISA, and the name and hash of each set of rules. It has no name of a program. The line is written before the file is opened, so an opening without a line cannot happen.
- b) Two digits, and the same log.
- c) Four digits, as in our other reports, and the same log.

**Recommended:** a. Two digits could hide the difference between two models, and more than three say nothing useful.

**Source:** the code of our measurements, read by the author. The author tried here, with invented files, that the folder of the compiled programs exists only in memory and disappears with the command. Not checked: how long it takes.

**Waits:** the end of the command and its review, so an answer today or tomorrow morning is early enough.

**Q636: is the warning about a search for circles that gave up still there after `--continue`?** By Q622, the search for circles gives up after 3,000 steps, and the answer to the submission then has a warning. This question is only about the harness that selects rules, and only about its work list after a run was stopped and continued.

- a) The warning is gone then, and comes back with the next submission that has a `rewrite` rule. The answer to the first submission stays in the log. This is built now.
- b) Each `--continue` searches again. That can take minutes: 428 seconds for the largest list on ARM, before the new limit.
- c) The log gets a line for it, so that the warning stays.

**Recommended:** a, as the author does too. It is only a warning and refuses nothing, and b or c can follow later.

**Source:** the code, read by the author, and our measurement for Q622.

**Waits:** nothing. The change is built with a, and can be changed afterwards.
