# LLM harnesses

**State: the state of a run of the selection harness and seven of its tools are built,** in `crates/harness`, and so are the MCP server and the prompts, in `crates/server` and `prompts/selection`, and [the runner](#the-runner), which starts the agents, in `crates/runner`. `search_sequence` is not. An LLM has used it once, in [the practice run](#the-practice-run). Of the optimization harness, [the state of an optimization](#the-state-of-an-optimization) with the [areas](#areas) and most tools is built, and so are [measuring](#measuring-a-submission) and [accepting](#accepting-a-submission) a submission. [An orchestrator](#leading-an-optimization) can lead agents in it. [`vb run optimization`](#starting-an-optimization) starts and continues it. No real LLM has used it, and its final rules cannot be written yet. They are steps 4 and 6 of the [next steps](next-steps.md). The designer approved this design on 29 December 2026, with [additions](decisions.md#harnesses-for-the-llm). Settings, models and the plan of the [experiment](#experiment-areas-or-a-message-board) come with the plan for step 6.

## What they do

A harness lets LLMs write rules for a backend, and nothing else. There are two, because the work is different (decided on 28 December 2026):

| Harness | Result | [Work list](work-list.md) |
|---|---|---|
| [Selection](#selection-harness) | A backend that works | Phases 1 and 2 |
| [Optimization](#optimization-harness) | A backend that makes faster programs | Phase 3, without a list |

Every rule goes through the [prover](prover.md) first, and [a run uses only its own rules](decisions.md#a-run-uses-only-its-own-rules). [What an LLM does](deterministic-or-llm.md) lists which parts are deterministic.

## How it works

### Selection harness

#### Structure

A swarm. Rust code starts one LLM process for each entry of the work list, several at once, and no LLM coordinates them. Entries that depend on each other go to the same worker, such as all loads. [A fixed table](decisions.md#harnesses-for-the-llm) says which these are, and a setting limits the size of a group.

None of the tools below has to be trusted, except the prover. A search with a mistake or a confused worker wastes time, but cannot make a wrong rule acceptable.

#### The search runs first

Decided on 28 December 2026. Before an LLM starts, the tool searches for selection rules itself, with a short time limit for each entry. It tries all instructions, then short sequences, and proves the ones that do the same as the operation. For larger patterns, it goes the other way: it reads the meaning of each instruction as a pattern. The LLM gets the results, and whatever the search could not solve.

**Built: the run with only the search.** `vb run search ISA RUN [--continue] [--seconds LIMIT] [--pattern-seconds LIMIT] [--larger-rules CHOICE] [--proofs-at-once N]` needs no LLM, no server and no key ([decided](decisions.md#the-search-inside-a-run)). `LIMIT` is for the solver and one rule, in the search and in the proofs after it. Without the option, it is 60 seconds. `--pattern-seconds` is [the limit for all proofs of one pattern together](search.md#decisions) in the search, 600 without the option. The command ends the run for good, writes its rules to `rules/ISA/RUN`, and prints a report, which is also in `report.txt` beside the log. After an error or a stop, `--continue` goes on. It refuses a run that has agents, because it would end that one too. `vb run selection --continue` refuses a run of `vb run search`: the runner writes `began` before everything else, and continues only a run that has it.

**Built: a run asks before it takes very many rules for larger patterns** ([decided](decisions.md#the-search-inside-a-run), Q321, 30 December 2026). With more than 200, it stops after the search with an error that has their number. No rule is added, and no agent starts. The result is saved, so `--continue` with the same limits does not search again. `--larger-rules take` takes them all, `--larger-rules leave-out` takes none, and a number replaces the 200. Without a choice, the run stops at the same place again. `vb run selection` has `--pattern-seconds` and `--larger-rules` too. Both change nothing with `--without-search`, or if a continued run has the rules of its search already.

**What `leave-out` costs:** on toymin, toymixed, RV32IM, OpenRISC and Lanai, four *required* entries then stay open, which load and store a register near the stack pointer and near the frame pointer (measured on 30 December 2026, only on toymin with sequences of two). In `vb run selection`, agents get them. toyshort, toyflags and ARM were not measured. **A run on ARM still needs the designer's answer first.**

**Built: agents get what the search leaves.** `vb run selection` searches before any agent and the server start, with `--seconds` as the limit for the solver and one rule. Rules that another run found are not used. [The runner](#the-runner) then gives out the open entries. Each entry in the first message and in the answers of `work_list` says in its field `search` which instructions do the same, which do it only for certain numbers, and which were not decided. It says no time and no limit. If nothing is left open, the run ends without an agent. `--without-search` starts a run without all this, to see what the search is worth.

**Not built:** if a run continues with another version of the tool or of Z3 after the search has changed the rules, nothing searches again for the entries that are still open, although this is [decided](decisions.md#the-search-inside-a-run). The run keeps the rules that it has, and `work_list` says `not_searched`. If this happens before the first agent starts, optional entries get no agent.

`Run::search` in `crates/harness/src/run/search.rs` does the work:

1. It [searches](search.md), and writes the whole result to `search.json` beside the log. If a file is there already, it counts only with the same ISA, versions and time limits. A damaged one does not count either, and neither does one without all fields, such as from before there were sequences. Then the run searches again.
2. It writes `searched` to the log, with a hash of `search.json`. If the file has changed when the run continues, or the log is so old that it has no hash, it writes a new line. After `changed`, nothing uses a changed file any more: the report says so, and `work_list` says `not_searched`. The line is the number of all rules that come from the search, like the line of the call for the rules of an agent. So the log shows where each rule comes from.
3. It proves each rule again, several at once, like a rule of an agent. **Nothing in the saved file counts as proved.** If a rule is wrong now, or two answers contradict each other, the run ends for good, as when a run continues.
4. It checks all proved rules together like `vb generate`. If they are refused, it looks for the shortest beginning of the list that is refused, leaves out the last rule of it, and tries again. Rules for copies are tried first, because others can need them. The run keeps the rules in the order of the search, with those for larger patterns at the end. Their place makes no difference: the compiler [prefers the pattern that replaces more operations](instruction-selection.md#applying-rules), and the order of the file is only its last criterion. **Known loss:** on RV32IM and toymixed, storing the lowest 8 or 16 bits of a number where these are 0, such as `store8` of 256, needs one instruction with the zero register. The larger rule for a store with an offset comes first, and needs one more for the number. [Choosing by the cost](decisions.md#choosing-by-the-cost-of-whole-expressions) replaces this order later.
5. It writes `search_checked` with the rules that are left out, the reasons, and the state of each entry with all others ([decided](decisions.md#the-search-inside-a-run) on 30 December 2026). If whoever ran it left out the rules for larger patterns, `larger_left_out` has their number. Then it writes `changed` with these others.

If a proof takes longer than the limit, it gets a second and third try with twice and four times the limit, as when a run continues ([decided](decisions.md#the-search-inside-a-run) on 30 December 2026). The search has proved the rule already, so the computer is probably busy, and two equal runs should not end with different rules. If that is not enough either, the rule is left out and named, and the run goes on. A crash or another error of the tool gets the same tries (Q279, 30 December 2026). An instruction that the prover does not support is left out after one. The question [about the stack pointer](#the-question-about-the-stack-pointer) gets the same tries. Without an answer in time after them, the rule is taken, and the compiler never puts its result in the stack pointer. The report says for how many rules this happened. The limit of 50 rules for a submission does not hold here. The search must come before every other change of the rules. No lock is held while it searches and proves.

After a stop, the next start does only what is missing: before `searched`, it reads the file if it is complete, and searches otherwise. Before `changed`, it proves the rules of the file again. After it, only the proofs for continuing are repeated.

The report has the versions, limits and times, how many rules were found, taken and left out, the covered entries by group, what the search says about each open one, also for which of its forms the time was over, and every rule that was left out or not decided. It says that only single instructions and sequences of two were tried, and names [what was not compared](search.md#sequences-of-two), such as patterns for which the time was over. The run also takes the rules for [larger patterns](search.md#larger-patterns) ([decided](decisions.md#the-search-inside-a-run), Q310, 30 December 2026). The report lists their patterns, and each instruction that could not be read as a pattern, with the reason. `searched` in the log has the numbers for one operation and, in `larger`, those for larger patterns. `limit_seconds` and `pattern_limit_seconds` are the limits. An older log has no `larger`, because a run did not take them then. The report says so.

Drescher and Engelke already [synthesize GlobalISel rules](attribution.md) with a solver and without an LLM. So the search is also the baseline that shows what the LLM adds.

#### Tools

These are all that a worker has: no shell, no files, no network, no direct access to a solver and no subagents.

Built as functions: `work_list`, `find_instructions`, `check`, `submit_rule`, `remove_rule`, `compile` and `report_problem`. [The state of a run](#the-state-of-a-run) says which parts of them are missing.

| Tool | What it does |
|---|---|
| `work_list` | Shows what is missing, optionally only one phase. For one entry, also earlier attempts, counterexamples and the current rules for it. Can also list [the facts that the agent may see](decisions.md#facts-and-the-proof-helper). |
| `find_instructions` | Finds instructions by operation, operands, or registers and flags that they change, and shows their exact meaning and their [cost](instruction-costs.md). ARM has 915 forms, too many for a prompt. |
| `check` | Compares a pattern or instructions with other instructions, without submitting. Can also run them on given values and show each step. Comparing instructions with instructions is not built. |
| `submit_rule` | Takes one or more rules that belong together. Runs all checks, compares [costs](decisions.md#costs-before-the-proof), and proves the rules, then adds them. Can replace a rule for one of the agent's own entries in one step. Can take [intermediate steps](#intermediate-steps). |
| `remove_rule` | Removes a rule for one of the agent's own entries, if no entry gets worse |
| `search_sequence` | The superoptimizer. Searches for a cheaper sequence, or fills the gaps in one, such as "`LUI`, then `ADDI`: find the constants". |
| `compile` | Compiles a sample program from `tests/c` with the current rules, never a program of the benchmark. Shows the size, the cycles, the number of executed instructions, which rules were used and the names of the functions, and for one function its assembly. [How it works](#compiling-a-program). |
| `report_problem` | [Reports](#reports-from-agents) anything that gets in the way: the specification, the rule format, the harness itself, or a general complaint. Also gives up on an entry, with a reason. |

[All eight](decisions.md#harnesses-for-the-llm) are built with this harness.

- The prompt has the [rule format](rules.md), with examples from another ISA.
- `check` is the prover, called without submitting. A second checker would drift away from the first.
- Every submission also analyses all rules together, for rules that hide one another or rewrite forever. The LLM cannot skip this. It is refused if `vb generate` would refuse the rules with it, [with the reason](decisions.md#harnesses-for-the-llm).
- `search_sequence` uses the same [costs](#costs) of instructions as the optimization harness, then their size.
- Left out on purpose: a tool that finds the missing condition of a rule, because counterexamples usually show it, and one that suggests intermediate steps, because the LLM can do that.

#### The state of a run

Built, in `crates/harness`. `Run` in `run.rs` answers the calls of all agents, from many threads. What the optimization harness will need too is in `shared.rs`, in the type `Shared`: the log, the rules, their checks and proofs, the compiler and the end of a run. `Run` is this type with the work list and the search, and one lock protects all of its state. It knows nothing about LLMs, MCP or HTTP. [Decisions](decisions.md#details-of-the-selection-harness) has the reasons.

**The log is all that a run needs on disk:** `$VB_RUNS/RUN/log.jsonl`, or `~/Research/compiler/vb-runs/RUN/log.jsonl` if `VB_RUNS` is not set. Beside it, [the search](#the-search-runs-first) saves its result, so that it need not run again. Nothing trusts that file. Each line of the log is a JSON object with its number, the time and an event:

| Event | When |
|---|---|
| `started`, `continued` | The program starts the run, or continues it. With the time limits for each proof, and for each question to the solver about the work list. The limit for [the stack pointer](#the-question-about-the-stack-pointer) is always 60 seconds. For a `rewrite` rule, [whole numbers get the limit again](prover.md#bits-first-then-whole-numbers) when bits have used it up. `continued` also has [the proofs](#times-and-methods-are-only-in-the-log) that were repeated. Both have, in `prover`, the versions of the tool, of `isa-spec` and of Z3 that give all answers until the next such line. |
| `assigned` | An agent gets entries. They replace the ones that it had. |
| `called`, `malformed` | A tool is called. If nobody can read the arguments, they are kept as text, with the error that the agent gets and the [reason](#reasons-for-refusals). |
| `refused` | A call is over a limit. The error that the agent gets, the [reason](#reasons-for-refusals) and the name of the limit, but not its text. |
| `searched` | [The search](#the-search-runs-first) is complete, and its result is saved. With a hash of the saved file, its versions, limit, numbers and time. The time is missing if the program was killed right after it had saved the result. |
| `search_checked` | The rules of the search are proved again. With [the proofs](#times-and-methods-are-only-in-the-log), the rules that are left out, with the reasons, and the state of each entry with the others. Older logs have no states. |
| `changed` | The rules change: the names of the removed rules, and the texts of the new ones. With the line of the call, of `searched` or of `better_rules`. In the last case, also the old rule whose place each new one gets. |
| `better_rules` | The run had ended, and takes [better rules of a new search](#better-rules-for-a-finished-run) as a later part. |
| `needed_rules` | Just before a change: the warnings that a rule is never used that no tool shows, because an entry needs the rule, as described below. It replaces the last such line. Older logs have none, and then all warnings are shown. |
| `answered` | The agent gets this answer. The line also has what the agent does not see: the time of the call, [the proofs](#times-and-methods-are-only-in-the-log), and the [reasons](#reasons-for-refusals) if the call was refused. |
| `proved_again` | All rules are proved again before `ending`. With [the proofs](#times-and-methods-are-only-in-the-log). |
| `contradicted` | Two answers about a rule contradict each other, or a rule that was proved before is wrong. With the text of the rule, both answers, the versions that gave the last one in `prover`, and whether it is only about the stack pointer. If the first answer is in the log, `earlier` has its line and versions. The line has a list, with everything that is known at this moment, so a stop of the program loses none. Older logs have one line for each rule. The run never continues. |
| `compiler_failed` | [`compile`](#compiling-a-program) failed without a mistake of an agent. With the reason, and with the program if it gave a wrong result. The run stops then, but can be continued. |
| `compiler_noted` | [`compile`](#compiling-a-program) worked, but somebody should look at this after the run: a program reached its limit of instructions, or the compiler has a register class that these rules do not need. |
| `writing` | All rules are proved again, and these files are written next: the texts of the rules, their proofs and perhaps `INCOMPLETE.txt`. Only files that such a line names are ever replaced. |
| `ending` | The same, and the run ends. If the program is killed before `finished`, the run accepts no more changes, and ending it can be repeated. |
| `finished` | The rules are in `rules/`, and never change again |

- A line is on the disk before anybody sees what follows from it. If the program is killed while it writes a line, the next start removes this incomplete line. A call without an answer then gets an error as its answer.
- A line is only written if it can be read again. What agents can nest deeply, such as arguments and messages of Claude Code, is JSON as text, because `serde_json` reads at most 127 levels.
- Only one program at a time can use a run. It locks the log, and releases the lock when it closes the run. If the program is killed at the moment when it starts another one, the lock can last a little longer, until that one has begun. Then starting the run again gives an error, and nothing changes.
- Continuing a run proves all its rules again, several at once. It does not use the proofs beside the rules in `rules/`. A rule that is wrong now ends the run for good, also if another one has no proof in time. So the tool tries all rules, even if one is not proved in time. It also asks again [about the stack pointer](#the-question-about-the-stack-pointer).
- **Every new answer of the prover about a rule is compared with all earlier ones about the same rule,** whether it is right and whether its result may be in the stack pointer. This holds in every `check`, every submission, the search and when a run continues. If one contradicts another, the run ends for good too ([decided](decisions.md#stored-proofs), Q308 and Q355), also if it does not have the rule any more. For a rule that is wrong, an example of the random inputs counts like one of the solver. `crates/harness/src/answers.rs` does this. The call and the name of the rule do not count: the prover gets the same question whatever the name is. So the log has the `text` of the rule beside each such answer. In an older log, the tool finds it in the call, the search or the rules of the run. It also compares answers that are not in the log yet, because several calls can run at once. If two opposite answers are already in an old log, only the next answer about the rule shows it. No answer in time contradicts nothing. The message says which versions gave each answer, and it makes no difference whether they are the same. "Not supported" contradicts nothing either ([decided](decisions.md#stored-proofs), Q319): only a "no" with an example does. So the log has `is_unsupported` with such an answer. A "no" in an older log, which cannot have it, counts as one with an example. `contradicts` in `crates/harness/src/log.rs` is the only place of this. An old log does not say beside a proof whether the rule was right. The tool then takes it from the rest of the line, such as the answer that the agent got.
- A log from before this question existed is read too. Nothing in it counts as proved, so its rules go through the checks of today. An entry that only an unsafe rule covered is open then, and a rule that the tool refuses today stops the run with an error that names the line.

**A submission** goes through these steps. A step that fails refuses all of it, and the later ones do not happen:

1. Read the rules.
2. Check that the replaced rules are still the same, and that each one is for an entry of this agent. An entry and a rule belong together if they have the same outermost operation.
3. Try each new rule with [random inputs](prover.md#how-it-works). If they show that rules are wrong, the answer has an example for each of them, and nothing is proved. They never accept a rule, and step 7 repeats them. If a rule passed them [only near its own numbers](rules.md#random-inputs), the answer to step 7 says so in `random_inputs`, and that this is no error and the proof decides.
4. Ask whether the compiler may put the result of each new rule [in the stack pointer](#the-question-about-the-stack-pointer). No answer in time does not refuse the submission.
5. Check the whole new rule set like `vb generate`. No covered entry may get open, broken or [undecided](work-list.md#entries) ([decision](decisions.md#harnesses-for-the-llm)). What counts is the state after the whole submission. A new rule is also refused if [rewrites surely lead back to each other](work-list.md#how-it-is-decided) with it, even if nothing covers their entries yet ([decided](decisions.md#harnesses-for-the-llm)). The answer names them, and those that are in the run already with their numbers. If the tool gave up before it knew whether a rewrite ends, this refuses nothing, and the rewrite gets a [warning](work-list.md#warnings) (Q622).
6. Check that each new rule is for an entry of this agent, or that the submission would be refused without it, for a reason that it does not have with it. This happens also if step 5 found something.
7. Prove each new rule, with its [steps](#intermediate-steps) if the submission has some. Other agents can work in the meantime. If they changed the rules, steps 2, 5 and 6 are repeated, but not what steps 3, 4 and 7 found out about each rule alone.
8. Write the change to the log, then make it. If the run has ended in the meantime, the submission is refused.

**If two answers about a rule contradict each other,** in a submission or a `check`, [the prover may have a mistake](decisions.md#random-inputs-and-the-prover). So the whole run stops: no rule is added any more, every call and the end of the run fail with the same message, and the runner stops its agents. The message names the rule, has both answers, and says that the designer must hear about it. The error of the command has this message also if Ctrl-C, the budget or another reason stopped the work first, and a proof that still ran found the contradiction then. If Ctrl-C comes twice, the runner ends at once, and prints the contradictions found until then, with [a known gap](#the-runner). There are two cases: random inputs and the solver contradict each other, or the solver calls a rule wrong and the evaluator finds nothing wrong for the solver's own example, which is then in the message. `prover::is_contradiction` recognizes the error. **Known gap:** after that, nothing more is written to the log. So it does not have the tokens and messages that other agents still use until they stop, and the costs of this run are a little too low.

**The files of the run say it too.** If the run has written [its rules](#the-file-with-the-proofs) already, the line of the rule in `ISA.proofs` becomes `wrong contradicted` at once. So `vb generate` refuses the rule. A `vb prove` with a newer version of the prover changes neither (Q356). If only the answer about the stack pointer is contradicted, the line becomes `not-sp contradicted`, and the proof stays. The other lines stay as they are ([decided](decisions.md#stored-proofs), Q317). `store_contradictions` in `crates/proofs` does this, with the same choice as [`vb prove`](prover.md#stored-proofs). The name of the rule and the names of its values do not count, and each line about the same rule changes. If the file does not have the rule at all, it stays as it is, and the message says so (Q357). The files of other runs are not searched, but [those of all optimizations of this run](#the-final-rules-of-an-optimization) are. The log gets its line first. If the program is killed in between, the next `--continue` changes the file, and then fails like every later one. If the file or the `ISA.rules` beside it is missing or damaged, or if a `vb prove` is at work on it, the message says that the file does not have the contradiction. The tool does not wait for `vb prove`, and the next `--continue` tries again. **Nothing refuses the log of such a run yet,** because the scripts that compare the results of runs do not exist. `vb breakdown` will say at the top that the result does not count, and end with an error code ([decided](decisions.md#stored-proofs), Q368, not built).

Steps 5 and 6 ask the solver for which constants the rules apply. Each question has the limit that `question_limit` of the target's model sets, 60 seconds by default. If one has no answer, nothing changes, and the answer says that the time ran out. The tool never calls an entry open or broken for this reason.

**A run asks each of these questions only once** ([decided](decisions.md#the-search-inside-a-run), Q268), except if two calls need the same answer at the same time. `Shared` keeps [the answers](work-list.md#how-it-is-decided) while the program runs, for the submissions, the work list and the costs of both harnesses. A late answer is not kept. Nothing of this is in the log, so a run that continues asks again. `a_run_asks_the_solver_only_what_is_new` and `an_optimization_asks_the_solver_nothing_twice` test it.

**Limits,** all settings of a run ([decided](decisions.md#attacks-on-the-harness)): all arguments of a call have at most 128 KiB together, with the name of the tool, a submission or a `check` has at most 64 KiB, with the names of the rules that it replaces, and 50 rules, a `check` with `run` 64 KiB and 50 instructions, a report 10,000 characters, and an agent 4 calls at once. A call over a limit gets an error at once, which says what the limit is. The line in the log has its name as `limit`, for every tool: `call_bytes`, `submission_bytes`, `submission_rules`, `run_instructions`, `report_characters`, `note_characters`, `question_characters`, `submissions` or `calls_at_once` ([decided](decisions.md#harnesses-for-the-llm)).

**[A refusal names all problems](decisions.md#details-of-the-selection-harness), as far as they are known then:**

- All new names that exist already, whichever step fails. If the old rule is for entries of other agents, the answer does not propose to replace it.
- All rules for entries of others that the submission does not need, or without which the other problems stay, together with everything that step 5 found. The answer says "Leave it out" only if nothing is wrong without them. Otherwise, a missing part can be the reason that they look unneeded, so the answer says only what is certain. For this, the tool looks at the rules as if every name were free. If a replaced rule is not right, or random inputs show a wrong rule, nobody knows yet whether the others are needed, and the answer does not say it.
- Not yet: if nobody can read the rules, the answer has only the first error.

**`all_yours_are_covered`** is in every answer of `submit_rule`, `remove_rule` and `work_list`, unless the answer is only an error. It is true if rules cover all entries of the agent, also if the call changed nothing. **A warning has the name and the number of its rule,** in the form that `remove_rule` needs.

**The warning that a rule is never used** comes only if the work list stays as good without the rule. [The check behind it](work-list.md#warnings) looks only at the pattern of the rule itself. An entry can still need the rule, for example for an address with an offset that does not fit in the instruction. Agents then tried to remove the rule, and the tool refused. So before a change is made, the tool asks for each new warning what `remove_rule` would say, with the same function (`try_rules` in `run.rs`). If it would refuse because of the other rules, no answer shows the warning ([decided](decisions.md#harnesses-for-the-llm), Q348 and Q384). 30 seconds after the first check for an answer, no further one starts, and the other new warnings are shown without one (Q590, `needed_limit` in `Settings`). They can be wrong, but `remove_rule` still checks every removal.

- **Only new warnings are checked.** A warning is new if it has another rule, number or text than all before the change. For the others, and in `work_list`, the last result counts. A later change can make it outdated: then a warning is missing, or `remove_rule` refuses, because it always checks again.
- **Each warning is checked alone.** Of two equal rules, each can go, but perhaps not both.
- **Without an answer in time, the warning is shown,** as if nobody had checked it. The same holds for the warnings about the rules of the search, and for a log without `needed_rules`.
- Which rules are accepted or removed does not depend on any of this.

**`work_list` joins the warnings with the same text** (Q598): `rules` has all their rules, and `text` starts with "for each of these rules:" if there is more than one. Answers about a submission still have one warning for each rule, and so has `vb work-list`.

**The warning that nobody knows whether a rewrite ends** (Q622) comes from the check of a submission with a new `rewrite`. A later change without one keeps it for the rules that stay, and nothing searches again. So it can be outdated: the rewrite may end now, because a rule that it led to is gone. It is not in the log as a state of the run, and a run that continues does not search again, because this can take minutes. So `work_list` has it again only after the next submission with a `rewrite` ([decided](decisions.md#choosing-by-the-cost-of-whole-expressions), Q636).

**In the optimization harness,** the answer about a submission has `warnings` only for two kinds of rules:

- Rules [whose pattern no program has](work-list.md#warnings) with the accepted rules and this submission (Q592). They are calculated for each answer, without the solver. A rule whose reason in `not_worthwhile` says the same has none.
- Rewrites of which nobody knows whether they end (Q622), from the last check of the submission. They can be accepted ones that the submission leads to. After `--continue`, a submission that still goes on is checked again and has them again, but one that is accepted already does not.

They refuse nothing, and a refused submission has none.

For one entry, `work_list` shows the newest submissions that have at most 100,000 characters together, and `attempts_left_out` says how many are missing. One that is longer alone is skipped. The same limit holds for the new versions of outdated rules in a refusal, which only names the others. The answer to a `check` with `run` is an error if it would be longer.

A rule is named by its name and a number, which is the line of the call that added it. So an old number never names a newer rule with the same name.

**`find_instructions`** searches by a part of the name, an operation, the kinds of all operands, and changed registers and flags. `crates/model/src/meaning.rs` writes the meaning, such as `$rd = $ra + imm`, and every answer explains the notation. It shows the operands as a rule writes them, such as `imm: from 0 to 0xffff, or reloc("%hi", @s)` or `cond: one of eq (0), ne (1)`. At least three names that only differ in a number become a range with a formula, if their numbers have one: `"lsl #N" for N = 1..31 (4*N)`. If an effect depends on a long condition of such an operand, it only has the name, `if cond: $rd = $rn + imm`, and the field `conditions` of the answer says once what the name stands for (Q566). On one ISA, a name never stands for two conditions: another one would be written in full. The operation can be a word of the answers, such as `+` or `load8`, or an operation of rules, such as `shl` or `mulhs` (Q415). If the answers use another word for it, they say which one was searched. So a search for `mulhs` finds every multiplication. A flag that an instruction can leave [unknown](target-model.md#values-that-an-instruction-leaves-unknown) is shown as `if COND: z = VALUE, otherwise z is unknown`. What the notation cannot express is listed: today only the new value of the base register in 16 forms of ARM's `LDM`, and effects that the ISA specification itself only describes in words.

**Its answers have a limit,** as those of `list_rules`: `listed_characters`, 10,000 in a real run. The names of all instructions that fit count first and are never cut, and the meanings get the rest, for at most 20 instructions (`full_matches`). There is always at least one meaning, even one that is too long alone. So an answer can be longer than the limit: if one meaning does not fit beside the names, and for a search without filters on ARM, whose names alone need about that much. The explanation of the notation and the note do not count. The note says how many instructions are left, asks for a name or more filters first, and then names the instruction that shows the next meanings as `after`. The new texts are in `prompts/shared/find-instructions.md`.

**Agents see costs,** because [the goal is the lowest cost, then the smallest code](decisions.md#what-the-prompt-says). `crates/harness/src/costs.rs` asks `Rule::cost_with` for them, and nothing compares or refuses a rule because of them.

- `find_instructions` shows the cycles of each instruction that it shows with its meaning: what the instruction adds to a rule that does not know its operands. For an operand with several registers, such as that of ARM's `ldm`, it says `varies`. If the cost cannot be calculated, it says `unknown`.
- `check` and `submit_rule` show the cycles and the size of each rule, such as `5 (8 bytes)`, also if the rule is not proved. Each `pool(...)` counts as [4 more bytes](decisions.md#choosing-by-the-cost-of-whole-expressions). A `rewrite` has none.

**`check` with `run`** runs instructions on [values that the agent gives](decisions.md#details-of-the-selection-harness), and shows what each one reads and changes. It uses the evaluator of the random tester (`crates/rules/src/test/given.rs`).

- It proves nothing. No rule is made, no solver is asked about one, and the log has no proof for it.
- No value is made up. The answer lists missing ones. The run stops at a missing byte of memory, at a case that the manual does not define, and before an instruction that reads [a value that nobody knows](target-model.md#values-that-an-instruction-leaves-unknown).
- It refuses only what cannot run: wrong operands, one register that needs two values, also if a new value has the name of another input, two operands that must differ, and a jump before the end. It also refuses instructions with effects that the ISA specification leaves out, because the answer would leave them out too.
- Different names are in different registers in each instruction, and a name keeps its value between them. So it does not show what happens if the compiler puts two names in one register.

**The end:** `Run::finish` proves all rules again, several at once, and writes `rules/ISA/RUN/ISA.rules`. If required entries are missing, `INCOMPLETE.txt` beside it lists them. [The file with the proofs](#the-file-with-the-proofs) is there too.

**The files of the finished runs are in git,** in `rules/`: those of stage 4 on four ISAs, with an LLM (`stage4-ISA`) and with only the search (`stage4-search-ISA`). Their proofs are from the version of the prover that their first line names, so a newer `vb generate` wants them proved again. Today's prover refuses one rule of `stage4-lanai`, `value_sli.2` ([why](decisions.md#starting-and-continuing-an-optimization), Q569).

##### The file with the proofs

`ISA.proofs` beside the rules is [a file with stored proofs](prover.md#stored-proofs), as `vb prove` writes it. So `vb generate` accepts the folder of a finished run without an option. If required entries are missing, it names them and stops.

- **Nothing is proved only for this file.** The answers come from the proofs that let the rules in. A rule without an answer about the stack pointer gets `sp-unknown`.
- **The origin of a rule comes from the log.** The number of a rule is the line that brought it in: `searched` makes it `search:RUN`, [`better_rules`](#better-rules-for-a-finished-run) makes it `search:RUN/PART`, and a call of an agent makes it `llm:RUN`. So the origin is still right after a stop, and if an agent submits a rule of the search again. `vb prove` keeps the origins. Only a rule that somebody changed becomes `hand-written`.
- **Rules and proofs are always from the same moment,** because [the files are replaced as a whole](#the-runner). A later proof can have another answer, for example with another version of the tool. So the log names the new files before they replace the old ones, also at the end of a run. The files of a finished run stay as they are, unless [two answers contradict each other](#the-state-of-a-run).
- **`vb generate` does not read the log.** It refuses a changed rule, a rule without a proof, `hand-written`, and names of two runs. It cannot notice if `search` and `llm` of the same run are swapped, or if the file is from another run with the same rules. So `vb breakdown` [compares the origins with the log](#the-breakdown-of-a-run).
- **If somebody else changes the folder,** for example with a newer `vb prove`, the run does not replace it and says so. The same happens if a run is continued that had finished before this file existed.
- **An optimization writes the same files** [into a folder of its own](#the-final-rules-of-an-optimization).

##### Times and methods are only in the log

No answer, error, prompt or description of a tool shows an agent how long a proof took, a time limit, which method the solver used, or the log ([decided](decisions.md#details-of-the-selection-harness)). If a proof has no answer, the agent hears what is open, and whether the time was not enough or the solver gave up.

The log has for each proof, and for each [question about the stack pointer](#the-question-about-the-stack-pointer):

- `method`: `bits` or `whole_numbers`, [whichever gave the answer](prover.md#bits-first-then-whole-numbers), or was tried last
- `bits_milliseconds` and `whole_numbers_milliseconds`, or `null` for a method that was not used
- `open`: why there is no answer, with the time limit

If a rule was proved again with more time, only the last attempt is there.

**What is missing,** besides the other two tools:

- `submit_rule` compares no [costs](decisions.md#costs-before-the-proof), and if a proof has no answer in time, it does not name [the facts that fit the rule](decisions.md#facts-and-the-proof-helper).
- `vb mcp selection` does not [search](#the-search-runs-first). So the field `search` of each entry in `work_list` always says `not_searched` there, or `null` for the section `frame`. A run with `--without-search` says the same.
- `check` cannot compare instructions with instructions. That comes later, and the answer says so.
- The [proof helper](decisions.md#facts-and-the-proof-helper), [which is only built if a run shows the need](decisions.md#built-only-if-a-run-shows-the-need). The log has a place for its steps already, and no answer shows them.
- A limit for the size of an answer, except for the earlier submissions in `work_list` and for `check` with `run`.

#### The question about the stack pointer

It is [the second one that the prover answers](prover.md#the-stack-pointer-between-two-instructions) about a rule. `Marked` in `proved.rs` holds the answer, and only a rule with one can be proved, so no rule gets into a run without both. The proof itself does not use the answer.

- **"No"** means that the rule stays, but the compiler never puts its result there. So the rule covers no entry that needs this. The answer to the agent gives the reason in `stack_pointer`.
- **"No answer in time"** counts as "no" ([decided](decisions.md#stored-proofs)). The answer says that the time ran out, what this means, and that the agent can help the proof or leave the rule. If an entry is open only because of this, the work list says so there. If several rules for the entry have no answer, it names all of them, although one may be enough.
- **When a run continues,** a question without an answer in time is asked again with two and four times the limit ([decided](decisions.md#details-of-the-selection-harness)). If there is still no answer, and an entry of the work list depends on it, the run does not continue, and nothing changes. The error names the rules and these entries. If no entry depends on it, the run continues, and the rule still counts as "no".
- **The log** keeps the answers apart: `yes`, `no` or `timed_out`. So a lack of time never looks like a proved "no".
- **The end of a run** repeats only the proofs. [The file with the proofs](#the-file-with-the-proofs) gets the answer about the stack pointer from the last start of the run, or from the submission if a rule is newer.

#### The server

Built, in `crates/server`. `serve` starts it for a run, and it ends when the closure that it gets returns. It only passes calls to `Run`, and never changes what they do.

- **It listens only on 127.0.0.1,** on a free port that the system chooses.
- **The key** has 32 random bytes from the operating system, and is new at each start. It is only in the MCP configuration, a file that only this user can read.
- **The agent's name is in a header** that the program that starts the agents writes, `X-VB-Agent`. No tool takes it as an argument. Names must be registered first.
- **Each agent has a role, and each role its own list of tools.** The runner gives the role when it registers the agent, and it stays the same, also if the process starts again. The selection harness has one role (`serve`). With `serve_roles`, a call of a tool of another role gets the same answer as a tool that does not exist, and never reaches the run. So such calls are only in the messages of the agent in the log. No harness uses several roles yet.
- **Without the key and a registered name, the answer is an empty 401.** `rmcp` refuses a foreign `Host` or `Origin` header with 403, and messages above 4 MiB with 413.
- **Each call runs in a thread of its own.** If the connection closes, the call still ends, and its answer is in the log. When the server stops, it waits for the calls that run, because nobody can end a call of the solver early.
- **There are no sessions.** Each request stands for itself, so an agent whose process starts again can go on at once.
- **A long call sends progress at once, and then every 20 seconds.** According to its documentation, Claude Code needs a first response within 60 seconds, and gives up after 5 minutes without progress. Tested on 29 December 2026 with version 2.1.358 and Haiku 5.5: it waited for a call of 6 minutes with progress, and for one that was silent for 70 seconds, with the time limit that the configuration sets.
- **The descriptions of the tools and their arguments** are in `crates/harness/src/tools.rs`. A test checks that each is shorter than the 4096 characters that Claude Code shows.
- **Long answers:** Claude Code writes an answer above 50,000 characters to a file, which agents cannot read. The server raises this to 500,000, the most that is possible. The longest answers without any earlier submissions had 24,000 for `work_list`, and 53,000 for `find_instructions` on ARM (measured on 29 December 2026). The field `search` adds about 9,000 to `work_list` on toymin (30 December 2026).

`vb mcp selection ISA RUN --seconds LIMIT` starts a new run and this server without agents. It prints the path of the configuration for one client that has all entries, and ends when its input ends. `--seconds` is the limit for bits. For a `rewrite` rule, whole numbers get the same again, so it can take twice as long.

#### Compiling a program

Built: the tool `compile`, in `crates/harness/src/compiler.rs`. [Decisions](decisions.md#details-of-the-selection-harness) has the reasons. `vb mcp selection` and `vb run selection` give each run its compiler. A run of `vb run search` has none.

1. **The program.** The name must be one of `tests/c`. Every other name gets the same answer with the list of these names, before anything makes a path of it. So nobody learns from an answer which other programs exist, such as those of the benchmark.
2. **The compiler** is [one for trials](generator.md#a-compiler-for-trials). It loads all rules of the run, which are proved, from a small library. New rules need only another library, unless LLVM does not know one of their pseudo-instructions yet. Then LLVM is built again.
3. **The build of LLVM** is `$VB_ROOT/build/run-RUN`. It runs in the background, through `scripts/heavy.sh`. The first one begins before the agents start. Until it has ended, `compile` answers that the result will be ready later. With `wait`, it waits for at most two minutes. A build has two hours, without the time that it waits for its place and for other builds (`VB_BUILD_LIMIT` of `scripts/build-llvm.sh`).
4. **Everything is compiled with `-fomit-frame-pointer`,** as [in measurements](#measuring-a-change), so that agents see the same kind of code ([decided](decisions.md#compared-with-other-compilers) on 31 December 2026).
5. **The C library** and the functions for division and floating-point numbers are compiled at `-O2`, once for each set of rules. If a program cannot be linked because a symbol is undefined, and a function failed for another reason than the rules, such as too little memory, the next call compiles all of them again.
6. **The program** is compiled, linked and run in [the simulator](simulator.md), and what it prints is compared with the same program on this computer. Each compiler and linker gets 120 seconds and 4 GB, and the program 20 million instructions. A run does this for one program at a time. Another call without `wait` gets the answer at once that it must come again later.

| What goes wrong | What the agent hears | The run |
|---|---|---|
| An operation has no rule yet, or the generator refuses the rules | The error, with the function | goes on |
| The compiler, the linker or the tool fails in any other way | That its rules are not the reason | goes on |
| LLVM cannot be built | That too. It is only tried again with other rules. If a build with other rules has started since, the answer says both. | goes on |
| The program prints something else, or ends with an error | The name of the program | stops, and the log still gets the last tokens of the agents. [The runner](#the-runner) does not continue it by itself. A person can, with `--continue`. |

Except for the first row, the log has the reason, as `compiler_failed`. No tool shows it, because it can have paths of this computer. Paths in the errors of the first row are replaced.

**The files** are in `$VB_RUNS/RUN/compiler`, beside the log: the generated target, the library with the rules, the output of the build in `build.log`, and temporary files. No tool takes a path or shows these files, except for the assembly of a function.

**Never two builds of LLVM for one run:** a build holds a lock on the file `lock.txt` until its last process has ended. So the next start sees it, even if the program was killed. A build ends together with its run. The file `complete.txt` exists only after a build that has ended well. Without it, or if somebody has deleted the build, the next start builds again, which is fast if little is missing.

**An unseen ISA:** `vb run` and `vb mcp` still refuse one, and where such a run keeps its files is not decided. But if the folder of a run is in a folder `unseen-isa`, every file that our code writes for `compile` starts with [the warning](decisions.md#the-warning), and the build of LLVM is in `$VB_ROOT/build/unseen-isa`, which has the warning too. Temporary files of the build are there as well, and it only reads the cache of compiled files, as with `scripts/e2e.sh`. Core dumps are switched off, as for every run.

When the run has ended for good, its build is deleted. The files beside the log stay. The same happens when `vb mcp selection` ends, because no command continues its run.

**Known limits:**

- A program that reaches the limit of 20 million instructions is not compared. The agent hears that it was stopped. The log and `vb breakdown` name the program and its options, so that somebody looks at it after the run ([Q369](decisions.md#details-of-the-selection-harness)).
- A failed build is only remembered until the program ends. So the same rules build again, once each time that somebody continues the run ([Q370](decisions.md#details-of-the-selection-harness)).
- After a rule was removed or replaced, the compiler can keep a register class that no rule needs any more. Then the number of instructions may differ from the final compiler. Only the log says so, once for each such set of rules ([Q373](decisions.md#details-of-the-selection-harness)). `vb trial-rules` [warns about the same](generator.md#a-compiler-for-trials).
- Only the builds of LLVM go through `scripts/heavy.sh`. The compilers and linkers for the library, the C library and the programs do not: up to four run at once, each with a limit of 4 GB. They have a common limit only if the run itself was started with `heavy.sh`.
- After SIGKILL or a second Ctrl-C, a build of LLVM goes on until it ends or its two hours are over. The next start waits for it, and then builds again, which is fast if little is missing.
- Two runs with the same name in different folders `VB_RUNS` use the same build, but each has its own lock. They can build again for each other, and the one that ends first deletes the build of the other.

#### Reasons for refusals

If `submit_rule` or `remove_rule` changes nothing, the answer explains it in words, and `refused` in the log has a fixed kind for each reason, so that [the reports](decisions.md#refused-submissions-in-the-reports) can count them. One call can have several. It is empty if the rules changed, and for all other tools.

| Kind | Meaning |
|---|---|
| `arguments` | Nobody can read the arguments of the call |
| `limit` | The call is over a [limit of the run](#the-state-of-a-run) |
| `format` | Nobody can read the rules, one of them does not fit the ISA, or there is none |
| `wrong`, `unknown`, `unsupported`, `proof_error` | What [the prover](prover.md) says about a rule. `unknown` usually means that the time was not enough. |
| `missing_copy` | A rule needs a copy of a register, and no rule makes one that fits |
| `rule_set` | `vb generate` refuses the rules together for another reason |
| `no_answer` | The time was not enough to say what the rules cover together. This says nothing about the rules. If the solver fails for another reason, or the specification of an instruction does not say what the check needs to know, it is `tool_failed`. |
| `breaks`, `uncovers` | An entry would break, or rewrites would surely lead back to each other. An entry that was covered would be open or undecided. |
| `names` | The name of a new rule is taken, or a rule is replaced twice |
| `not_yours` | The rule is for none of the entries of the agent |
| `no_such_rule`, `outdated` | The replaced or removed rule does not exist, or has changed |
| `ended` | The run has ended |
| `tool_failed`, `stopped` | The tool failed or crashed, or the program was stopped during the call |

#### The runner

Built in `crates/runner`. [The decisions](decisions.md#the-runner) have the reasons. The [first runs with a real LLM](#the-first-runs-with-a-real-llm) are described below.

**It needs Linux and util-linux.** `setpriv` from util-linux starts each agent, so that Linux ends the agent if the runner is killed. Before a run, the runner checks that `setpriv` knows `--pdeathsig`, and otherwise stops with an error.

`vb run selection ISA RUN` starts a run. Add `--continue` to continue one. **This calls a real LLM.** The command needs the model, effort, budget, and Claude Code program and version. It also needs the limits listed in its help. It [searches](#the-search-runs-first) first, unless `--without-search` is given. Then agents work on what is left:

- All entries for which the compiler would fail: the required ones that are open, and optional ones that are [broken](work-list.md#entries).
- Open optional entries for which the search found one or two instructions only for certain numbers, did not decide about a candidate, had no time left for one of the forms, or found a rule that was left out. If only some candidates could not be compared, the entry gets no agent ([decided](decisions.md#the-search-inside-a-run)). `Run::optional_for_agents` has this choice. The log keeps it with the first round, so the second round and `--continue` have the same entries. A run without the search gives out none of these.
- With `--entries`, exactly the named ones that are not covered, whatever the search says about them. The report names those that the search covered. A name that the work list does not have is refused before the run starts, because the search can take long. Until the first round is in the log, `--continue` needs the same `--entries`, and otherwise refuses. Later, nobody has to repeat them, and neither for a run that has finished without a round.

[The three small runs](decisions.md#the-search-inside-a-run) name the open required entries, and the optional ones for which nothing fits, also not for certain numbers. The report of `vb run search` has these. This takes them from it, for `bash`. The tool must have the same version in both runs, because the names and what is open can change with it:

```sh
mapfile -t entries < <(sed -nE \
  's/^- (.*) \((required, [^)]*\).*|optional, open\)\. Nothing that was tried fits)$/\1/p' \
  "$VB_RUNS/SEARCH/report.txt")
vb run selection ISA RUN ... --entries "${entries[@]}"
```

The log goes to `$VB_RUNS/RUN`. When the work ends, the harness proves the rules again and writes them to `rules/ISA/RUN` under the current folder. Run the command from the main folder of the repository.

When the budget is used up, the runner prints a report. It also proves the rules again and writes them to `rules/ISA/RUN`, with `INCOMPLETE.txt` if something is missing. Work can resume from that point, and later files replace these. Only the designer may add `--raise-budget-to N` to `--continue`. Give the last recorded budget as `--budget` and a strictly larger one as `N`. The log and the report name both budgets. A budget stop without a raise returns the same report.

**The files are replaced as a whole.** The new ones are first written to a folder beside the old one, and then the folders change places. A runner that is killed in between leaves all old files, all new files, or no folder `RUN`. In the last case, the old files are in `.RUN.old`, and `--continue` writes the new ones. The runner only replaces files that the log of the run names. If somebody changed them, it stops with an error.

**`--only-required` is the setting for only required entries.** It is `only_required` in the log, and the report says it. Without it, agents also get some optional entries because of the search, as above. With `--without-search`, it makes no difference. An optional entry that is broken is given out with this setting too, because `vb generate` refuses such rules. It cannot be used together with `--entries`.

**`--continue` needs the same version, model, cache time, effort level, `--only-required` and `--without-search`.** The log has the last one as `search`. A run from before this setting had no search, so it only continues with `--without-search`. `--continue` also refuses a run whose log does not name the effort level, such as those of the first small tests. For the same reason, it refuses a run that the runner did not begin, such as one of `vb mcp selection` or `vb run search`.

**Ctrl-C asks the agents to stop.** It gives them the same time as a budget stop to report their final token counts. A second Ctrl-C kills their process groups. Then the runner ends at once with exit code 130, also during a proof. The tokens of the agents are in the log by then. The solver is a library in the same process, so nothing of it stays behind. Z3 normally handles SIGINT itself during a question. The runner switches that off (`ctrl_c=false`), because it would miss the signal, and the proof would count as undecided. The proof is lost, and the run can be continued. But if the run has a contradiction already, the runner prints it instead of the hint about `--continue`, in both harnesses. **Known gap:** a second Ctrl-C does not know what some proofs have found: those inside the search itself, until it has its result (not the proofs of its rules afterwards), and those that prove all rules again, at a start, at `--continue` and at the end of a run. Nothing about it is in the log then. No rule is used without a proof because of this, and the next start or `--continue` proves these rules again, or searches again. It probably finds the same contradiction, but not certainly, because answers of the solver can depend on time limits. After only one Ctrl-C, the runner waits for proofs that are already running, and for the end of the search if no agent has started. Then no agent starts.

**Memory at the start.** A run proves all its rules again when it starts or continues, several at once. One proof needs about 50 to 70 MB. Measured with the hand-written rules of `toymin` and RV32IM: 0.6 GB for 8 at once, 1.1 GB for 16, and 3.4 GB for 64. Without enough memory, a right rule can be refused, or the program ends. A wrong rule was never accepted in about 7,000 tries. So [a setting limits the number](decisions.md#the-runner) (Q440), in both harnesses: `proofs_at_once` in `harness::Settings`, 16 without it, and never more than one for each processor. It also holds for the rules of the search, which a run proves at its start, and at the end of a run, where all rules are proved again ([decided](decisions.md#the-runner), Q501). The search itself has no such limit. `--proofs-at-once N` of `vb run` changes it, also with `--continue`, and 0 is refused.

- **Two rounds.** The first gives each [group of entries](decisions.md#details-of-the-selection-harness) to one agent. The second gives the entries that are still open to new agents, in new groups. In both, groups with optional entries wait until the required ones are finished.
- **Loads and stores of stack frames wait** until all groups with the general ones have ended, with or without success, because general rules often cover them too. They are never in one group with the general ones. A free agent takes another group in the meantime, or waits.
- **When a group starts, only entries that still need an agent are given out:** not those that are covered by then, and not optional ones that are no error any more. For example, all comparisons of `toymin` are broken without rules, because they become branches that have none. When the branches are covered, the comparisons work. An entry that `--entries` names is given out until it is covered.
- **One agent** is one session of Claude Code. It can need several processes, for example after a rate limit. Each process gets all options again, including effort.
- **A group ends** when its entries are covered, the agent has nothing more to do, the token limit is reached, or it reaches the failure limit. After the first crash or stuck agent, the replacement starts a new session and works on the entries that are still open.
  - **It gets the texts of the rules that the agents before it had proved with `check`, and that nobody has submitted** ([decided](decisions.md#the-runner), Q416.1 and Q500), also if there is no note. The list has at most 10,000 characters, as it is shown (`checked_characters`), the newest first, and the text says how many are missing. The same rule under another name counts as submitted, and so does one whose submission was refused: `work_list` shows it with the answer. A changed form is another rule. `Run::checked_rules` reads this from the log. These rules do not count as proved, and `submit_rule` proves them again. An optimization run does not do this.
- **A process is stuck** after 5 minutes with no message and no running tool. Waiting for a rate limit does not count. The runner sends SIGINT and gives it 60 seconds to finish. After the signal it cannot call tools. The runner kills the process group if the process times out or starts another answer. The log has the longest silence of each agent when its process ends. The time before an agent is stuck, the stop time and the number of attempts are settings.
- **A round that gets new places while agents work.** It is for [the optimization harness](#leading-an-optimization), where the orchestrator asks for agents during a round. A place is what a group is in the selection harness: one agent at a time works on it, and gets replaced as above. `Round` in `crates/runner/src/swarm/round.rs` has it, and the rest of the runner is the same for both.
  - A free worker takes a new place at once. Otherwise, it waits, in the order in which the places were added. At most as many agents as in the settings work at once, and one place beside them, for the orchestrator.
  - Each place has its own limit in tokens, which all of its agents share. The harness gives a highest limit for normal places and another one for the place beside them. A limit above it is refused, and never reduced silently.
  - `drop_waiting` ends all places that have had no agent, with a reason in the log. The others go on. This is for the end of a round whose orchestrator is gone ([decided](decisions.md#details-of-the-optimization-harness)).
  - The round ends when nobody works, nothing waits, and whoever adds places has said that no more come. A stop, Ctrl-C and a panic end every wait. If whoever adds places waits for something else, it must look for a stop itself.
  - The log gets each place before its agent starts (`place`), with its round, number, limit and text, and the end of adding (`round_closed`). A killed runner continues with the same places, limits, sessions and order.
- **A reserve for the final report** (`Budget`), only in the optimization harness. It is a part of the budget of the run. All agents, also the orchestrator, stop when the budget without it is used up. In a selection run, there is none, and nothing changes.
  - `Swarm::write_report` starts a new agent in a place of its own, when no round works. Only then the rest can be used. The agent and its replacements together get at most the reserve, and all agents of the run never more than the budget, except for [answers in progress](#budget-rate-limits-and-context). It gets no more if more is left ([decided](decisions.md#more-details-of-the-optimization-harness), Q408).
  - The last answers of the others can go above the budget without the reserve. Then the report has less. So the reserve must be larger than one answer of each agent that works at once.
  - After Ctrl-C or a crash of the runner, the report goes on with `--continue`. If the budget is raised, the round goes on, but the old report stays, because nothing writes a new one yet. The reserve stays the same. While the report is written, no round works or gets places.
  - The place of the report can end without a report, because its agents used up the reserve or failed too often. The harness must look whether there is one.
  - A new round starts only if a certain part of the budget is left without the reserve. A round that has started goes on with less. The budget may be raised after this end too, if the designer says so ([decided](decisions.md#the-runner), Q407). That is not built: until then, the runner refuses it.
  - None of these numbers has a default. The log has them at each start (`budget_divided`), and the reason for each stop. A run cannot continue with other numbers, except for a raise of the budget.
- **A message before the limit of a place,** only in the optimization harness. The harness gives a share of the limit, without a default, and a text. An agent whose place has used this share gets the text in its session, only when all its calls have their results. Then it works until it ends or reaches the limit. Nothing is accepted automatically.
  - It comes once for each place, also after a crash or `--continue`, and the log has it (`limit_near`). If the agent is replaced before it got the message, the next one has it in its first message. An agent that takes over later hears it at its start ([decided](decisions.md#more-details-of-the-optimization-harness), Q411), without another line in the log. If the conversation gets too long at the same time, the note comes first.
- **Each place can have [a role](#the-server),** which decides the tools of its agents. It follows from the place, so it stays the same after `--continue`.
- **An error that every agent would have** stops the run. Examples are a login error, a different version or model, no usage left, a tool that is not ours, an unreachable server, or tokens that cannot be counted.
- **After a budget stop, only a raise in the log lets agents go on,** also if the last count is lower than the estimate that stopped them. The same holds for the final report, if it used up the whole budget (`reserve_used`).
- **The state is in [the log](#the-state-of-a-run).** A killed runner continues with the same groups, sessions, notes and token counts. The last estimates for a cut-off answer and for [summaries](#budget-rate-limits-and-context) stay in the count unless a final result corrects them.
- **What a stopped agent has already printed counts.** If its process is killed, whatever the reason, the runner first refuses its calls, and then reads the lines that are left, for at most 5 seconds. They only count, but an error in them that concerns every agent still stops the run. If the exact output of an answer never came, a line could not be read, the time ran out, or the count has an estimate for a summary, the log says that the count is not exact (`count_uncertain`), and why. It names at most ten lines, and how many more there were. The report says after how many processes this was so. Then [the estimate](decisions.md#the-runner) counts, and nothing is added. What the LLM has used without printing it is not known.
- **Estimates go into the log about once a second,** and before a stop and at the end of a process. The budget counts each part of an answer at once, in memory. So a runner that is killed can lose the estimates of about the last second, and what an agent wrote that the runner had not read yet. Exact numbers go into the log at once.

The log also has every message of Claude Code, except partial ones and the results of tools. **Nothing from it goes into git before somebody has looked at it.** It has the names of the environment variables that agents get, but not their values.

`Settings::new` has the decided defaults. `crates/runner/src/models.rs` has the weights and the conversation limits of each model. The log records the settings at each start and continuation. It records the Claude Code version and the names of the environment variables. Paths to the program and values of the environment variables stay out of this record.

**Each process gets the budget of the whole run in dollars,** as `--max-budget-usd` ([decided](decisions.md#the-runner)), rounded up to a cent. So Claude Code keeps a second limit, which also works if the runner counts wrongly. According to its documentation, it uses an estimate, and can be passed a little. Claude Code seems to tell the model about it: in [the second small test](#the-first-runs-with-a-real-llm), 4 of 24 agents thought about a budget of 0.10 dollars, and nothing from us names it. The prices are in `models.rs`, and come from [the table](next-steps.md#costs-of-the-models).

**If a process reaches this limit, the whole run stops,** because it was the budget of all agents together, and our own count should have stopped them earlier. No new agent starts, and the others are asked to stop. The error has the number of Claude Code and ours. The run can go on with `--continue`, like after other errors that concern every agent. Such a process ends with the subtype `error_max_budget_usd`. The name is from [the documentation of the Agent SDK](https://code.claude.com/docs/en/agent-sdk/agent-loop#handle-the-result), and is also in the program 2.1.358. No real run has reached the limit yet. If our own count has reached the budget too, it is a normal budget stop. A subtype that the runner does not know counts as a failed attempt.

**What a run can cost more than its budget:** the budget counts live output estimates from all agents. It also counts an estimate for each summary of a conversation. Hidden thinking, work in progress between messages and other helper requests can still make the actual cost higher. The runner cannot know that cost until Claude Code reports it. One answer can also take a conversation of Haiku above 90,000 tokens. Above 100,000 each token costs five times more. The weights do not know this.

**What Claude Code prints goes into the log,** also its errors. The runner writes no secret itself, but it does not search these texts for one.

#### The breakdown of a run

Built in `crates/runner/src/breakdown.rs`, for [the evaluation](next-steps.md#what-to-evaluate). `vb breakdown RUN` prints what a run did, as Markdown for a file in `docs/runs/`. It works for each run in `$VB_RUNS`, also for one that was stopped. It calls no LLM and proves nothing. If two answers about a rule [contradict each other](#the-state-of-a-run) in the run, it still prints everything, says at the top that the result does not count, and ends with an error code ([decided](decisions.md#stored-proofs), Q368, 31 December 2026). [Its form](decisions.md#the-breakdown-of-a-run) was decided on 30 December 2026.

- **It has** the versions, the settings, the budget and what was used, the time, and the state of each entry with its submissions. It counts entries by kind, by required and optional, and by the shortest known rule. It groups refused changes by reason, proofs without an answer by entry, entries that were given up, and the reports from agents.
- **Every number comes from the log.** What the log does not have is named, for example the tokens for one entry, because an agent gets several. Only the entries themselves, their kinds, and which of them a rule is for come from the tool that prints it. If the program was killed right after a change, nobody knows what the change did. Then the state of the open entries is "not known".
- **A rule needed the proof helper** if the proof that let it into the run had steps of the helper, or a repeated one did. Proofs of `check` and of refused rules do not count, also if a rule there had the same name.
- **Waiting for a rate limit** also counts if the run stopped during the wait, but without the time until it continued.
- **Rules of [the search without an LLM](search.md) are counted separately,** never as accepted rules of agents. A section of its own has their number, the versions, limits and times of the search, and the rules that were left out. A run without the search says so there. The log has the state of each entry with them. In an older log without these states, the state of an entry is "not known" until a change of an agent changes it.
- **A rule for `ltu` also counts for `gtu`,** the same comparison with swapped operands, because the compiler uses it for both.
- **[An optimization](#the-state-of-an-optimization) can be read, but its submissions are not counted yet.** The breakdown says so.
- **`combine` rules are in no table** ([decided](decisions.md#starting-and-continuing-an-optimization), Q596), because they change operations before instructions are chosen. One line says how many there are at the end, if there are any. They count in the numbers of added and remaining rules, and their origins are compared like all others. A file with hand-written rules cannot have them here.
- **It compares [the files of the run](#the-file-with-the-proofs) with its log** ([decided](decisions.md#a-run-uses-only-its-own-rules), Q220). It reads them in `rules/` of the current folder, or in the folder of `--rules FOLDER`. Each rule must be in both, with the same content and the origin that the log gives it. A rule too many, a missing one, `hand-written` or the name of another run is a mismatch. Then the breakdown says at the top that the result does not count, and names up to five rules for each kind of difference. It ends with an error code. `origin_mismatches` in `crates/harness/src/origins.rs` does this. It proves nothing.
  - **If the run has not finished,** the log counts up to the line where the run wrote its files last. What it changed later is not in them, and that is no mistake.
  - **A later `vb prove` is no mismatch** if only answers and versions have changed. A rule that somebody changed is one.
  - **Another order of the same rules is a mismatch too,** because [the order of the file](decisions.md#rules-that-change-less) can decide which rule the compiler takes ([decided](decisions.md#a-run-uses-only-its-own-rules), Q568).
  - **If the files are not there,** the breakdown says at the top that the origins were not checked, why, and that the result does not count as final until they are. It ends with an error code. This also holds for older runs, which wrote no file with the proofs. A run that has not finished and has written no files yet has the same sentence, but no error code. If there are files although its log has no line about writing them, that is an error, because the log is incomplete or the files are from somewhere else.
  - **For an optimization, `vb breakdown RUN/NAME` does the same** with [its files](#the-final-rules-of-an-optimization). It also reads the logs that the first line names, because the rules at the start keep their origin. If one of them cannot be read, or does not have the rule any more, that is a mismatch. An optimization from before it wrote files counts as one that has written none yet.
  - If everything matches, one line says "The origins were compared with the log".
- **A damaged log gives an error** with the number of the line. Only an incomplete last line is left out, as when a run continues, and the breakdown says so.
- **`--hand-written FILE`** also shows the lengths of the rules in this file. This is no comparison of their quality: the log has no costs and no results of programs.
- **Nothing about hidden programs or [the unseen ISA](decisions.md#the-isa-that-nobody-used) gets in.** The command refuses the log of an unseen ISA. It has no results of programs. It withholds each text from the log that names an unseen ISA, a suite or any program of the benchmark, or that has a path in the home folder, and gives the line in the log instead. This holds for answers to refused rules, reports, settings, reasons and errors. Names of rules and notes between agents are never printed alone, except for the names of rules in the list of differences between the files and the log. What may not be shown is withheld there too. `crates/cli/src/names.rs` compares all names, without capitals and without everything between the words. So `CRC-32` and `crc 32` are found too, and so is a name after an escaped line break. The name of a program inside a longer word is not found, such as `crc32step`. At the end, the whole breakdown is checked again, and nothing is printed if something got in. No agent may know which programs are hidden, so all count. Some of them have normal words as names, such as `cover`, so harmless texts are withheld too.
- **Somebody must read it before it goes into git,** because it quotes agents. It shows names of source files that differ from the program's name (`mont64.c` of `aha-mont64`), other parts of a name, and paths outside of the home folder of whoever prints it.

Since this was built, the settings in the log of `vb run` have the revision of the specification, the version of Z3, [the hash of the tool that the search uses](search.md), the git commit, and whether files were changed. Runs that began before can still continue and be read.

- **The commit is the one that the program was built from** (`crates/cli/src/commit.rs`). The build script asks git. So it stays right if somebody commits later, or runs the program in another folder. If the program was built outside of a git checkout, the log and the breakdown say that nobody knows it. A checkout around the source code does not count.
- **Changed files** are those that can get into the program: the crates, prompts, tests, `llvm`, `docs/rules.md` and the settings of Cargo. New and missing ones count too.
- **`vb mcp selection`** starts no agents and writes no settings, so its log has none of this.

`crates/runner/tests/swarm/breakdown.rs` tests it with the scripted client, also for runs that were stopped, continued or ended at the budget, for old logs and for damaged ones. `crates/cli/tests/breakdown.rs` and `unseen.rs` test what it may not show.

### Optimization harness

This harness writes two kinds of rules (decided on 28 December 2026). They differ in their right side:

| | Left side | Right side | Example |
|---|---|---|---|
| `select`, for larger patterns | Operations | **Instructions** | `a + (b << 2)` to one ARM `ADD` with a shift |
| `combine` | Operations | **Operations** | `x * 5` to `x + (x << 2)` |

Combining runs before selection. A larger pattern cannot be a `combine` rule, because no operation means "add and shift", only an instruction does. The two help each other: on ARM, both examples together turn `x * 5` into one instruction. So an agent can submit both kinds together, and they are measured together.

[Decisions](decisions.md#combining-) has more on `combine` rules. The tool can already [test and prove them](rules.md#combine-rules), [the compiler applies them](instruction-selection.md#combine-rules), and [the optimization harness](#waiting-because-of-costs) takes them. The selection harness refuses them.

#### Structure of the optimization harness

An orchestrator and subagents, both LLMs (decided on 28 December 2026). There is no list to work through, so somebody has to decide where to look. The orchestrator gives each subagent an area, such as multiplications by constants or address calculations, and decides when to stop. Several agents always work on larger patterns, above all on those that need several instructions, which the search does not find.

Submitting and accepting are separate (decided on 28 December 2026):

1. A subagent submits a change: one or more rules to add, replace or remove together, and the name of the [note](#notes) that explains the idea. It gets a number.
2. The tool tests the rules with random inputs and compares [costs](#costs): both sides of each `combine` rule, and each `select` rule with the other rules. If the change is worthwhile, the prover checks the rules. Otherwise it [waits without a proof](decisions.md#costs-before-the-proof).
3. The tool compiles and runs many programs with and without the change, and reports executed instructions and size for each program. No LLM can forget this, and it costs no tokens.
4. The subagent submits other versions, then accepts the best one by its number. Only this changes the rules.

It can accept only one submission, so what it accepts is always exactly what was measured. Rules that belong together go in one submission. [Decisions](decisions.md#harnesses-for-the-llm) says what the server refuses, and a submission could also [switch off a combining rule of LLVM](decisions.md#combining-), which is [only built if a run shows the need](decisions.md#built-only-if-a-run-shows-the-need).

Subagents do not start subagents (decided on 28 December 2026). If an area is too large, a subagent tells the orchestrator, which divides it. Then one agent knows all areas, and the budget has one owner.

**Several rounds** (decided on 28 December 2026). When all agents of a round are finished, new ones start, with new areas. [More agents can start during a round](decisions.md#details-of-the-optimization-harness). They know the rules that exist, but neither [notes](#notes) nor experiments of earlier rounds, so they look at the rules with fresh eyes. It ends after a number of rounds that can be set, when the [budget](#budget-rate-limits-and-context) is used up, or when a round improves the programs by less than a limit. Several agents in the same area at once are possible as a setting, but they get in each other's way, and all start from the same rules. A later round starts from better ones.

New agents will repeat old attempts. The server remembers every proof and measurement. If the rules and their basis are the same, it does not calculate again. It [does not say](decisions.md#a-run-uses-only-its-own-rules) that the answer was stored (decided on 29 December 2026). Facts are the exception: [they are proved again](decisions.md#facts-and-the-proof-helper). Only proofs may be kept for other runs.

**The orchestrator does not pass on experiments.** It writes to an agent [only when it starts it](decisions.md#details-of-the-optimization-harness). Its instructions say that it must not tell one subagent about the experiments of another. Ideas then stay independent, and the message board is the only way to share them. Nothing can enforce this, so its messages are logged and checked. For the same reason, the server's answers do not mention what other agents tried. The orchestrator itself needs the notes to divide areas, to see which are worth more work, to notice two agents with the same idea, and to write its last note. [A new agent writes the final report](decisions.md#details-of-the-optimization-harness), with a summary of the [reports from agents](#reports-from-agents). Accepted rules are visible to everybody, because all measurements start from them.

#### Notes

Each subagent can write notes about its experiments. The server stores them by name, not by path, so they outlast the subagent's context and a restart. There are two kinds (decided on 28 December 2026):

- **Running notes**, one or more: what the subagent tried, found and plans.
- **One note for each submitted idea.** It explains the idea: why it should work, when it helps, and what is known to go wrong. A submission names this note, and is refused without it. Several versions of the same idea can share one.

| Who | Reads |
|---|---|
| The subagent | Its own notes |
| The orchestrator | All notes |
| An agent that takes over an area in the same round | The notes of the agents that it follows. With one agent for each area, these are all notes about the area ([decided](decisions.md#more-details-of-the-optimization-harness), Q417) |
| An agent of a later round | No notes, except those of ideas that are handed to it |

An idea is handed over if its rule waited because of its [cost](#costs), became worthwhile, and its author is gone. [Ideas that were left over](decisions.md#more-details-of-the-optimization-harness) at the end of a round are handed over too (Q467). The agent that now has the area gets the submission with its results and its note. So the note must make sense alone, and should not describe other experiments, which the new agent is not supposed to know.

The server keeps a copy of the note as it was when the idea was submitted, so that it always fits the rules that were measured.

#### Costs

A `combine` rule must make the program cheaper (decided on 28 December 2026), or [smaller at the same cost](decisions.md#costs-before-the-proof):

- **The cost of an expression** is that of the cheapest instructions with which the current selection rules can write all of it, not the sum of its operations.
- **Instructions have different costs.** A multiplication, load or store can cost more than an addition. The ISA specification gives the costs, and an instruction without one costs 1.

So the answer depends on the selection rules, and changes with them. A proof does not, so it is never repeated for this reason:

- **A rule that costs too much is kept, not thrown away.** It waits, and [is only proved when it becomes worthwhile](decisions.md#costs-before-the-proof) (changed on 29 December 2026).
- **When selection rules change,** the server computes the costs of all `combine` rules again. If a waiting rule became good, it is proved if it was not yet. The orchestrator and its author hear about it, and it can be measured and accepted. If the author is gone, the agent that now has the area gets the idea with its [note](#notes). If an accepted rule is no longer cheaper, the server will switch it off and say so. This is planned, and is built [after the first run on RV32IM](decisions.md#runs-of-the-optimization-harness). It can happen too when nothing is removed, because a new selection rule can make the left side cheaper.
- **Agents must not guess.** Their instructions say: submit every rule that could be cheaper with some set of selection rules, even if it is not with the current ones. Only then does the server know it. Agents use their own idea of costs only to choose what to try.

**This no longer guarantees that combining ends.** Take an ISA where a shift costs 2, an addition 1, and an instruction that shifts and adds 1. Both rules make their left side cheaper:

| Rule | Cost |
|---|---|
| A: `b << 1` to `b + b` | 2 to 1 |
| B: `a + (b + b)` to `a + (b << 1)` | 2 to 1, with the shift-and-add instruction |

In `a + (b << 1)`, A applies to the part in parentheses, then B turns it back, then A applies again, without end. A looks only at the shift, and does not see that it breaks a larger pattern.

So before the compiler applies a rule of the LLM, it compares the cost of the whole expression around it, not only of the part that changes (decided on 28 December 2026). Here A would raise the cost from 1 to 2, so it is not applied. Each step then makes the program cheaper again, or smaller at the same cost, so the LLM's rules must end. LLVM's own rules do not follow our costs, so a limit on the number of steps stays as a safety net, and our tests fail if it is reached.

This is in our own fixed C++ templates, which are the same for every ISA, not in LLVM's code. [`StepCosts.cpp`](instruction-selection.md#combine-rules) does it. `llvm/fixed.patch` does not change, and LLVM's own combining rules run as before, without this comparison.

**The backend must choose by cost too** (decided on 28 December 2026, [built](instruction-selection.md#applying-rules)). Before, `Rules.cpp` took the rule that covers most operations. That is a good guess if all instructions cost the same, because fewer instructions are then cheaper. But if the shift-and-add instruction cost 3, it would still be used, although a shift and an addition for 1 each are cheaper. The computed cost would then be 2, and the program would pay 3. So the backend has to find the cheapest way to write the whole expression, with the same code that computes the costs. That is a well-known method for one expression. It is not always the best for a whole function, because a value that is used several times belongs to several expressions. [The order, and what such a value costs](decisions.md#choosing-by-the-cost-of-whole-expressions), is decided.

**Why not decide this once, when a rule is added?** That works for one case: a larger pattern that costs more than smaller rules which cover the same operations is never useful. The server finds such rules and lets them wait. But a rule can be better alone and worse in some places. Take the same costs, and also an instruction that adds three registers for 1:

| Expression | With the three-register addition | Without |
|---|---|---|
| `x + (y + z)` | **1** | 2, two additions |
| `x + (y + (z << 2))` | 3, with a separate shift | **2**, a shift-and-add and an addition |

So the rule must exist, and only the program shows whether to use it.

LLVM's targets mostly solve this by hand. Selection prefers larger patterns, and authors correct the order with `AddedComplexity`. Combining rules ask functions of the target such as `isDesirableToCommuteWithShift`. Some targets also have a later pass, `MachineCombiner`, that compares the time of instruction sequences.

Another difficulty: the cost must be lower for all constants that the rule allows, but which selection rules apply also depends on the constants. The tool has to divide the constants into cases.

**Limits of the search for the least cost,** which is built on branches and not merged. The authors measured these numbers, and [the decisions](decisions.md#choosing-by-the-cost-of-whole-expressions) say what follows from them:

- **Nested operations:** in a thread with 2 MB of stack, 220 inside each other work in the tool, and 240 crash the program. The finished compiler is not measured yet.
- **Constants that grow:** 14 rewrites inside each other that name a constant twice took 23 s, and 20 did not end within 60 s.
- **The warning "it is never used":** the hand-written rules of the eight ISAs need at most 681 steps for one rule, and one slow example on toymin needs 12,734. Its work list takes 73 s instead of 6.7 s.
- **A circle of rewrites:** `set` turns `a < b` into `a < b ? 1 : 0`, and `unset` turns it back. With rules for `>=` and `xor` but none for branches, `a < b ? 1 : 0` costs 3 with only `unset`, and has no way with both if each operation takes only its own last resort.

#### Working at the same time

Two problems need different solutions.

**Two agents change the same rule.** The server always prevents this, without any messages. Each submission remembers the version of the rules that it was measured with. If a rule that it replaces or removes has changed since, accepting fails and shows the new version. If only other rules have changed, the benchmark runs again first, and the change is accepted if the result is at least as good.

**Agents repeat work or miss ideas of others.** Both of these are built, as options (decided on 28 December 2026):

- **Areas**, the default. Each agent may change only the rules of its own area, and [this is checked](decisions.md#areas-of-the-optimization-harness). The orchestrator gives out the areas, and moves rules to another agent by changing them. All agents can read the lists of all areas. This is simple and uses the fewest tokens, but an idea that crosses a border needs somebody else, unless [the rules belong together](decisions.md#areas-of-the-optimization-harness).
- **Message board.** Agents post what they try and find, and read what others posted. This allows the most exchange, and uses the most tokens. [The details](decisions.md#the-message-board) are decided, and nothing is built.

A third option, that agents hear about conflicts and send each other messages, is not planned.

#### Areas

Built in `crates/harness/src/areas.rs`, and [an optimization](#the-state-of-an-optimization) uses it. [Decisions](decisions.md#areas-of-the-optimization-harness) has the reasons. Areas only keep agents out of each other's way. They never say whether a rule is correct, and an allowed rule still needs its proof.

- **Lists.** The entries are [patterns with `_`](rules.md#patterns-for-a-group-of-rules). `Areas::new` and `Areas::change` refuse two areas with the same entry, or with an overlap whose common parts are not all entries. So a left side never belongs to two areas.
- **A submission** goes through three functions. `check` decides by the lists, the orchestrator's earlier answers and the author of a rule. `complete` finds the added rules that a rule in scope needs, with a function of the caller that knows the costs. `record` checks once more that nothing has changed, for example during a long proof. Then it remembers the authors of accepted rules that fit no list, and counts.
- **An answer of the orchestrator** holds only for the area that the question names, also if another agent takes over this area (Q531). If two areas share an idea, each has its own question. In a log from before, an answer counts for the area that the submission had at that line. About a new rule, it holds for one idea and one outermost operation until the end of the round, also if it is "no". A yes only holds for the text of the note that the orchestrator saw, so after a change of the note, the next rule that needs an answer asks again (Q424). The last answer counts: a no holds for every text of the note, and ends an earlier yes, also for the text of that yes (Q510). `ltu` and `gtu` count as the same. An answer about somebody else's old rule holds for one idea and this version of the rule (Q350), until the rule is changed or the round ends. The question says whether the rule would be replaced or removed (`wants_to`), and a yes to replacing does not allow removing (Q434). A new rule with another outermost operation counts as removing the old one (Q509). A no to removing forbids only that: an earlier yes to replacing stays, and without one, replacing is a question again. A no to replacing forbids both (Q516). This is also so if the author changes the rule before the answer comes.
- **A question for the orchestrator** names the rules of a change that are open: the old one, the new one or both. Each gets its own answer, and the submission is checked again after each. New rules of one idea with the same outermost operation and the same text of the note [are one question](decisions.md#areas-of-the-optimization-harness) (Q523).
- **A rule whose idea the orchestrator refused** is still allowed if a rule in scope needs it (Q344). `needed` in the counts includes these rules, and `needed_but_denied` counts them alone.
- **When a rule needs another one:** only a `combine` rule can. It needs a new rule if it is worthwhile with the whole submission, and not without this one. If the tool does not know whether it is worthwhile without it, the need is not shown, and the answer says so. The same holds if one of the costs is only an estimate, because the search reached its limit (Q554). If a side cannot be written at all without it, the need is shown, but only if the costs with the whole submission are exact. Otherwise it counts as unknown too. The designer decided this on 31 December 2026 (Q549, options a).
- **What agents hear** is a type of its own with two values. The reason is only for the log. `entries` gives all entries without names and descriptions, and `owner` says whether a pattern is in the agent's own area, in another one or in none.
- **Off** is one setting. Then every rule is in scope.
- **The state** can be saved and read, without anything that needs the model.

**A rule that fits no list,** in the round in which it was accepted:

- **Another agent wants to replace or remove it** (Q341): the orchestrator decides, also if it allowed the idea for new rules (Q350).
- **Its author replaces it by one that fits no list either** (Q342): allowed if the outermost operation stays the same. Otherwise the orchestrator decides.
- **Its author may do this, and remove it, even if the orchestrator refused the idea** (Q351).
- **It can bring a needed rule of another area with it,** also if the orchestrator never saw it (Q352). If the accepted rules have changed, the need is checked again before the proof ends, and in `accept`. If it has ended, because the other rule is worthwhile alone now, the submission is refused (Q549). If the other rule is not worthwhile any more, both [wait](#waiting-because-of-costs).

**What a list cannot say:** a certain number or the size of a constant, a symbol, a fixed register, two equal operands, the condition of a rule, and anything more than two operations deep.

#### The state of an optimization

**State: built.** `Optimization` in `crates/harness/src/optimization.rs` answers the calls of all agents. It is a second type beside [`Run`](#the-state-of-a-run), and both share the log, the checks, the proofs and the compiler in `shared.rs`. It knows nothing about LLMs or HTTP.

**Start.** An optimization is a part of its run: its log is `RUN/NAME/log.jsonl`. It starts only from a finished run in which rules cover every required entry, and proves all of these rules again, those with [steps](#steps-in-a-submission) with the same steps, which its log has too. The caller names the versions of everything that can change a measurement. If one of them is another one later, the optimization does not continue, says which one, and changes nothing. New answers of the prover are also compared with those in the log of the run about the rules that the run has at its end, [see below](#starting-an-optimization). About its other rules they are not: if one was wrong there and is proved here, nobody notices the contradiction.

**Agents.** The caller begins an agent with an area, or an orchestrator without one. Another agent can take over, also from the orchestrator. It gets the notes and the submissions of the old one, which keep their numbers, and the old one only hears that it should stop. When the round ends, unfinished submissions are refused, except [those that wait because of their costs](#waiting-because-of-costs). The next agents see none of the notes, except those of ideas that they get.

**A submission** goes through these steps. The first one happens during the call, and an agent gets no number if it fails:

1. Read the rules and the note. The submission keeps a copy of the note, and of the rules that it replaces or removes.
2. Look at the [areas](#areas). A rule of another area that a `combine` rule could need is only refused after the comparison in step 3. Then check the new rules with random inputs, ask about [the stack pointer](#the-question-about-the-stack-pointer), and check the whole set of rules. The question comes only once: step 5 uses the same answer, also if it was "no answer in time". Only after a restart, it is asked again. Only required entries must stay covered, so an agent can leave an optional one open.
3. Compare the costs of its `combine` rules, [as below](#waiting-because-of-costs). If one is not cheaper, or nobody knows, the submission waits without a proof.
4. If the areas do not decide it, ask the orchestrator. It is only asked about a submission that passed steps 2 and 3, and each part gets its own answer.
5. Prove the rules. This happens in the threads of the caller, and never while the state is locked, so agents go on in the meantime.
6. Measure it, [as below](#measuring-a-submission).
7. If its author wants it, [accept it](#accepting-a-submission).

`submit_change` returns after step 3. If the areas or the rules change during a step, steps 2 and 3 are repeated, but no proof. The submissions are proved in the order in which they arrived, and [a setting](decisions.md#details-of-the-optimization-harness) limits how many of one agent are unfinished. Those that wait for the orchestrator do not count. If it releases more than that at once, only as many as the setting says are in the common queue, from the checks to the measurement. The others wait in a queue of their own agent until one is done, so others do not wait for all of them (Q426, `fill_queue`). Whatever leaves the common queue, for example to wait for the orchestrator, gets in at the end again. After a restart, the common queue is made again in the order in which the submissions arrived.

**What the orchestrator gets at once** is limited, so that no agent can fill its context (Q425). Both numbers are settings:

- **At most 5 questions of an agent are open at a time** (`open_questions`). Each part of a submission that needs an answer is one, but new rules of one idea with the same outermost operation count once (Q523). In the log, each rule still has a number of its own, and the question has that of its first rule. A rule that joins an open question is no news for the orchestrator, but `overview` shows it, and the answer holds for it. A submission that would need more is refused after its checks, with the reason `too_many_questions`, and the agent splits it. This also holds for one that is proved or measured already, if a change of the areas or rules leads to a new question, so its author must submit it again (a known limit). `ask_orchestrator` gets an error, and the log has the limit `open_questions`. If no orchestrator works any more, both say instead that nobody can answer (Q468), and the open ones stay for the report.
- **All news of one answer have at most 100,000 characters together,** as in `work_list` (`shown_characters`). The rest comes with the next call, and `has_more` says so. `heard` in the log then names the last question that arrived, because one line can ask several.
- **A question that is longer alone is refused,** and the answer says that the agent can split its submission. The reason in the log is `limit`, or the limit `shown_characters` for `ask_orchestrator`.
- **`overview` has the same limit** for its submissions, questions and reports together, and `read_notes` for the notes. Both say how many are left out. Only `overview` with the number of a submission shows everything about it.

##### The limit of a check

**State: built** ([decided](decisions.md#harnesses-for-the-llm), Q579).

**What it does.** Some questions of a check are about all rules together: the work list, rewrites that lead back to each other, and the costs. Each question to the solver has a limit, but nobody knows how many there are. Three rewrites of multiplications on Lanai needed more than an hour, and nothing could end them. So together they have a limit in each check, 10 minutes if `--check-seconds` says nothing else. After it:

- **The submission is refused** with the reason `no_answer`, and the agent hears what can help (`check too long` in `prompts/optimization/answers.md`). Nothing is accepted. If it waits because of its costs, it keeps waiting, as always without an answer.
- **The last check of `accept`** has the same limit. Then `accept` gives an error, and the submission stays as it is.
- **The same rules again** are refused at once while the old calculation still goes on.

**How it works.** `crates/harness/src/calculations.rs` runs these questions in a thread of their own. The time starts when the calculations do. So the random tests, the question about the stack pointer, and waiting for a place or another agent do not count. The first two have limits of their own, and the answers of the solver about single rules stay in the log. If the rules or areas change during a check, the next one has the whole time again.

**Nobody can end a thread,** so a calculation goes on after the limit. Its result is thrown away: under one lock, it either was in time or is given up. It only adds answers of the solver to those that all checks share, and each of them is right by itself. It ends with the program:

- **At the end, `vb` exits at once** if one still goes on. Before that, the log is closed, and the report or the error is written.
- **If four go on at the same time, the run stops,** and a person can go on with `--continue`. This number is a guess.

**`--continue` can have another limit,** and also takes logs from before there was one. The line of the runner at each start has all settings, so also the limit that holds from then on.

**Known gaps:**

- The work list at the start and at `--continue` has no limit, and neither has one rule in `list_rules`.
- A given-up calculation needs a processor and memory until the program ends.
- One agent can stop the whole run with four slow submissions, also with the same rules under other names, because those count as another change.
- Ctrl-C waits for a check that is going on, at most for its limit. After `--continue`, this also holds for the second Ctrl-C while the queue checks a submission.
- A submission that was proved already is refused too if other rules change and its new check takes too long.

**How to test.** `cargo test -p harness --lib -- too_long calculations` holds a calculation as long as it needs. `cargo test -p cli --bin vb never_end` does it with the scripted client and rules whose check really does not end: a log without a limit, Ctrl-C, four calculations at once, and the final report.

##### Waiting because of costs

**State: partly built.** A submission can have `combine` rules. Before the proof, the tool compares what both sides cost, and the submission waits if a rule is not worthwhile. Not built: switching off accepted rules. The compiler of a measurement applies `combine` rules, so such a submission can be accepted, and the instructions for agents offer them (`built` in `crates/server/src/prompt/optimization.rs`).

- **Both sides are compared for each case of the constants** that the rule allows, with [the cheapest way to write each side](instruction-costs.md#the-cheapest-way-to-write-an-expression). The accepted selection rules count, without those that the submission removes, and with its own. Another `combine` rule is no way to write a side.
- **The agent hears the costs.** For a rule that is cheaper only for some of its constants, it gets examples of both kinds.
- **A `select` rule** waits only if it costs more than the other rules for all of its constants. Only the rules that can be used wherever it can count, as for [the warning that a rule is never used](work-list.md#warnings) (Q527): with each of its inputs in all registers that the other one takes for any input, with its result in all that the other one takes for its result, with no more additional registers, also if the result of the other one is the stack pointer, and at least as late, for example while flags are in use. The registers of values in between do not count ([decided](decisions.md#runs-of-the-optimization-harness), Q637, Q641, Q642 and Q649). What the compiler does as its last resort counts, such as adding 0 for a copy. **There is a second comparison, with all other rules** (Q650), like in the real compiler, and the rule waits only if it costs more in both. `Compiler::compare_selection` makes both for new and removed rules and for `vb better-rules`, and makes one if the same rules count. The costs are in [the order between selection rules](decisions.md#choosing-by-the-cost-of-whole-expressions). At the same cost it goes on, and also if the search reaches its limit or the solver has no answer (Q514). `rewrite` rules are not compared.
- **A side of a `combine` rule without a cost** is nothing to compare with: the rules cannot write it, the cost has more than 32 bits, the search reached its limit, or the solver had no answer. The submission waits, and the answer says which side it is.
- **An operation that no selection rule covers for any registers** makes a `combine` rule wait too, on each side, and the answer names it. LLVM replaces such an operation before the rule could apply, and `vb generate` refuses a rule with one in its replacement. Decided as Q548.
- **Accepted `combine` rules count too** (Q512). The compiler needs the costs of both sides to use one. So a submission that changes `select` or `rewrite` rules waits if nobody would know them any more, and the answer names the accepted rule. It does not wait because of a rule that had no costs before either (Q548). An accepted rule that is only not cheaper any more changes nothing: it stays, and the compiler does not use it.
- **Nothing is proved while it waits,** and no answer calls it proved. Its state is `not_worthwhile_yet`, and `not_worthwhile` says why for each such rule.
- **It is looked at again** after each change of the accepted rules or the areas, and once after a restart, when a thread has nothing else to do. If the answer is another one, the log gets it.
- **Known gap: nothing limits how often submissions are compared.** Each accepted change compares all that wait again, and a rule of another area costs one more comparison for each `combine` rule. So the log has a line `compared` for each time a submission was compared, with the number of its comparisons and the milliseconds, and [the report](#the-runner) has the sum. The line decides nothing when the log is read again.
- **Its agent hears that it waits:** the answer to `submit_change` says it, or a message if that begins later, for example after an answer of the orchestrator.
- **A problem of the tool does not refuse it** when it is looked at again, and neither do too many open questions. It keeps waiting, and `not_worthwhile` says why (`held` in the log). In the second case, it is looked at again after each answer of the orchestrator. If no orchestrator works any more, `not_worthwhile` says that instead. If it needs more questions than an agent may have at all, or no longer fits the rules or areas, it is refused.
- **If it becomes worthwhile,** it goes through all later steps like any other, so it is proved then. It is not measured by itself. Its agent and the orchestrator hear it. `accept` then starts the measurement, waits at most two minutes, and is refused once with the numbers, because the agent has not seen any.
- **It does not count as unfinished,** and nobody waits for it. Other agents hear nothing of it.
- **After the end of its round, it still waits,** and is looked at again in the same way, also in later rounds. If it becomes worthwhile then:
  - It is proved, but asks nobody about its scope, because its author's area has ended.
  - The agent whose area has all of its rules gets it, with its note and results, under a number of its own. If nobody works on this area at that moment, the next agent that starts there gets it. Without areas, it is the first working agent by its name (Q551). The log says who got it at once (`heir` in `moved`).
  - An idea that became worthwhile before the end of its round, but was never measured, also goes to the next agent that starts in its area (Q546). This also holds if its author asked for a measurement with `accept`, and the round ended first.
  - As for all ideas that are left over (Q467, Q546), nobody gets it if a rule was wrong, if another version of the idea was accepted, or if its rules do not all fit the area.

`crates/harness/src/worthwhile.rs` has the comparison, and says nothing about whether a rule is right. **How to test:** `cargo test -p harness --test optimization waiting`.

##### Starting an optimization

**State: built, and tested only with the scripted client.** `vb run optimization ISA RUN/NAME` starts or continues an optimization, and calls a real LLM. The help of `vb` has all options.

**What it does:**

1. It reads the options. Every number that the designer has not decided is a required option. `--unfinished`, `--note-characters`, `--question-characters`, `--open-questions` and `--proofs-at-once` have the decided values if they are not given. `--check-seconds` is [the limit of a check](#the-limit-of-a-check).
2. It reads the visible half of the benchmark, `tests/visible-half.txt`. Each line is the name of a group, as in `tests/benchmark.txt`, and `#` starts a comment. **Without this file, the command stops.** It checks that exactly one group of each pair is there. If not, the error says only how many pairs are wrong, because the missing names are the hidden ones. For a wrong line, it has only the number of the line. **It cannot see that the file has the hidden half instead of the visible one,** because that also has one group of each pair. Only the command that writes the file can exclude this (Q402).
3. It takes the programs in these groups that are neither too short nor too long, and all of `tests/c`. It leaves out those that cannot work on this ISA, prints why, and writes it into the first line of the log.
4. It proves all rules of `RUN` again, and builds a compiler with them. It refuses to start if a required entry is open, or if a program fails at `-O2` or `-Os`. The error names all of them.
5. It [tries the rules without those of one operation at a time](#removing-rules-of-the-start), and removes those without which the programs get better.
6. It starts [the orchestrator](#leading-an-optimization), which starts agents, and at the end an agent that writes the final report. The agents hear that rules come from the search if the log of `RUN` has one.
7. It prints [the report](#the-report-of-an-optimization), also if the budget is used up. After Ctrl-C or an error, it prints only the reason, and `--continue` goes on. With the same options, `--continue` prints the report of an optimization that has ended again, and starts nobody.
8. Before the report, it writes [the final rules](#the-final-rules-of-an-optimization).

The log and all other files are in the folder `NAME`, inside the folder of `RUN`. Another optimization of `RUN` starts with the rules of `RUN` again, and sees nothing of the first one.

**`--from RUN/OTHER`** starts with the rules that `OTHER` had accepted when it stopped. It must be an optimization of the same `RUN`, and one that has not ended normally. The rules are proved again. The log says where it started, because its result does not count in comparisons.

**`--search-again RULE`** is for a rule of `RUN` that another version of the prover has proved, and that today's prover refuses ([decided](decisions.md#starting-and-continuing-an-optimization), Q569). Without it, such a rule stops the start as a serious mistake. `crates/harness/src/optimization/search_again.rs` does this:

1. It proves the rule again. It only goes on if the prover says that the rule is wrong, and if each "proved" about it in the log of `RUN` is from another version. A lack of time, an error of the prover, a contradiction, or a log without versions stop the start as without the option. If the rule is proved again, the start stops and says that the option is not needed.
2. It searches for the pattern of this rule, without an LLM and with the limits of the search of `RUN`. If nothing is proved, the start stops and says so. **It only finds patterns of [the search](search.md), with the same names of the values.**
3. The new rule gets a name that no other rule has, and the place of the old one. Then all rules are proved as always, so another refused rule still stops the start.

The first line of the log has both rules, the reason and both versions. The start, the report and `vb breakdown` say that one rule was replaced. The origin of the new rule is `search:RUN/NAME`. Without a contradiction, the files of `RUN` stay as they are, so each new start from `RUN` needs the option. `--continue` takes the rule from the log and never searches: it accepts the same name or no option. `--from` takes the rule too, but not together with the option.

**If an agent submits the old rule again,** it hears that the rule is wrong, as for any other rule (Q570). For this optimization, its `--continue` and each later start that reads its log, a "proved" in the log of `RUN` does not count if it is about the old rule, with any names of the rule and its values (Q613), from before the refusal, and from another version of the prover than the one that refused the rule. Everything else still ends the work as a contradiction: a "proved" of the same version or without a version, one in the log of an optimization, another rule, and an answer about the stack pointer. `Answers::without_refused` in `crates/harness/src/answers.rs` decides this.

**The refusal at the start counts like every other "wrong".** If any version of the prover proves the old rule afterwards, this is a contradiction, and `RUN` ends (Q355). An agent's submission, `--continue` and each later start find it. **Known gap:** if another optimization that still has the old rule proves it again with `--continue`, only the next start from `RUN` can notice that, and only if its prover proves the rule too.

**A contradiction about the new rule at the start also ends `RUN`,** although `RUN` never had this rule: if the prover refutes it right after the search, or if the log of `RUN` has an old "wrong" about it with any names. This is the strictest way, and whether it stays is an open question (Q572).

**A start without the option marks `RUN` as contradicted, and nobody can start from it again,** also not with the option. So the option must be there at the first try.

**Known gap:** the new rule can work for fewer constants than the old one. The start only notices this if a required entry is open or a program fails.

**A contradiction about a rule of `RUN`** ([decided](decisions.md#stored-proofs), Q317) goes into three files, whether `--from`, `--continue` or an agent's work finds it: the log of the optimization, which stops for everybody, the log of `RUN`, and its `ISA.proofs`. An earlier optimization that the rule is from hears of it too. `Place::tell` in `crates/harness/src/optimization.rs` does this for all of them.

- **The name of the rule and the names of its values do not count** ([decided](decisions.md#starting-and-continuing-an-optimization), Q606), so a rule that an earlier optimization has renamed is found too, and so is one with `$other` for `$a`. Which value is where does count, and every number and condition. `Rule::without_names` in `crates/rules/src/names.rs` decides this for all logs and files. A file with proofs has only hashes, so the rules come from the `ISA.rules` beside it. If nobody can read that, the error says so, and a rule with other names of its values gets no mark.
- The optimization need not have started with the rule. If an earlier one has replaced it, and an agent submits it again, the answer is compared with that in the log of `RUN`. Every start does the same for the answers in the logs of all optimizations of `RUN`, and `--continue` too.
- Each file is written whatever happens to the others. If another program uses the log of `RUN`, its proofs get the mark all the same.
- If agents find two contradictions at the same time, everybody hears the first one, and all are written.
- **Every start and every `--continue` first completes what is missing,** for example after the program was killed between two files. This comes before the client, LLVM, the versions and the programs are checked. The error has the contradiction.
- Agents only hear that they must stop. What could not be written, and what to do next, is only for whoever started the command, also if the contradiction is about no rule of `RUN` and the start goes on. The runner then does not continue by itself.
- **The error of the command always has the contradiction,** also if Ctrl-C, the budget or another error stopped the work first. It never says then that `--continue` goes on. [A second Ctrl-C](#the-runner) ends the command at once, and it prints what was found until then, with a known gap.
- **A start looks at the logs of all optimizations of `RUN`,** also without `--from` ([decided](decisions.md#stored-proofs), Q483). `--continue` refuses first if its own log or that of `RUN` has a contradiction (Q475).
- **Then `--continue` looks at the logs of all other optimizations too** ([decided](decisions.md#starting-and-continuing-an-optimization), Q605), before any agent works. It refuses if one of them has a contradiction about a rule that this optimization has now. One that it has replaced or removed does not count, as at a start, unless `RUN` has it. `vb final-rules` does the same. `Place::may_use_rules` in `crates/harness/src/optimization.rs` does this.
- **A start with `--from RUN/OTHER` does the same for the rules that `OTHER` has now** ([decided](decisions.md#starting-and-continuing-an-optimization), Q619). The error names both, and the log with the contradiction.
- **A start and `--continue` refuse if one of these logs has a line that cannot be read** (Q484), and name the log, because nobody knows then whether a rule is contradicted. An empty log, or one whose last line is not complete, is no reason: a program that is killed leaves such a log. A folder that nobody may open is a reason too.
- **Known gap:** if neither the log of the optimization nor that of `RUN` can be written, only the error says not to continue. If the contradiction is about an agent's own rule, this holds already if the first of them cannot be written.

**`--continue`** goes on with the same optimization. It refuses if one of these has changed since the start, and names it: the generated compiler, LLVM, the simulator, the ISA with its costs, or the programs. Old and new measurements must not be mixed. Each of them has a hash in the log:

| Name | What the hash covers |
|---|---|
| The generated compiler | The crate `emit` with everything that it uses, and how the harness builds with it |
| LLVM | The revision, our patch, the scripts that download, patch and build it, and the source of compiler-rt's functions |
| The simulator | The crate `sim` with everything that it uses, and whether it has debug assertions |
| The ISA with its costs | The specification and the ABI, as for the proofs |
| The programs | Our folders in `tests`, the script that downloads the rest, the names, C files and expected outputs of the measured programs, and which groups count as integer or floating point. **A change in a downloaded header is not noticed.** |

**`--from` and `--continue` also check where the first rules are from.** Each one must still be in the line that it names, in the log of `RUN` or of an earlier optimization. The only other one is the rule that `--search-again` found, in the first line of that optimization. If somebody has made the run again under the same name, for example, nothing starts.

The hash of LLVM is from when `vb` was built, but LLVM is built from what is in the folder now. So the command refuses if one of these files has changed since then. **A change while the command runs is not noticed.**

The client, its version and the usage of the account are checked first. Once agents have worked, `--continue` also refuses another version, model, effort level or cache time.

**How to test.** `cargo test -p cli --bin vb optimization`, without LLVM. It has a complete practice with `claude.sh` and a stand-in for LLVM: Ctrl-C while the tool tries the rules of the start, `--continue`, one round with two agents, Ctrl-C after a change was accepted, `--continue`, the final report, and `--continue` once more. Then it gives the files to `vb generate` and `vb breakdown`, deletes them, and writes them again with `vb final-rules` from a log without the end. `cargo test -p cli --bin vb -- --ignored a_real_practice --nocapture` does the same on the server, with the real compiler and the visible half of the benchmark, and prints the report.

##### Removing rules of the start

**State: built.** The first real pass ran on RV32IM on 2 January 2027 (0:38 to 1:40), without an LLM, with version `a1d71b8` and the 650 rules of stage 4:

- **It removed 23 rules of 9 operations or groups.** The steps together give 4.7% fewer cycles at `-O2` and 3.9% fewer bytes at `-Os` on the visible half. This is the product of the gains of all steps, not one comparison of the start with the end.
- **Most of it comes from few rules:** the `select` with `eq`, together with a division, gives 2.6% of the cycles, and the one with `ltu` another 1.0%. The last two removals give 0.03% together.
- **It took 60 minutes,** with two measurements at once: 465 tries in 10 passes. 435 were measured, and 30 were left out, because other operations need these rules. No program was wrong, and the tool never failed.
- **Since [#187](https://github.com/jso8910/verified-backend/pull/187), a removal gains less,** because a branch around a copy can win against a bad rule ([decided](decisions.md#choosing-by-the-cost-of-whole-expressions), Q337 and Q651). Measured again with a version just before the merge (`84e307c`), the tool removed 19 rules of 6 operations: 1.0% fewer cycles at `-O2` and 0.7% fewer bytes at `-Os`, in 50 minutes with 336 tries.

**What it does.** LLVM can replace some operations by others, and then the programs are sometimes better without our rules for them. So before the first agent begins, the tool measures the rules without those of one such operation at a time ([decided](decisions.md#runs-of-the-optimization-harness), Q644 and Q654 to Q656). It knows no names of rules or operations. `crates/harness/src/optimization/start_rules.rs` does this:

1. It takes each operation of [the work list](work-list.md) that has rules and no required entry. `combine` rules belong to no operation.
2. If a required entry would be open without these rules, it does not measure them, and the log names the entry. Another optional entry may get open, and the log names it too.
3. It measures the visible half without them. They can go only if the mean of the cycles at `-O2` and that of the bytes at `-Os` both get better, and every program still works.
4. It removes the operation with the largest gain: more cycles saved, then more bytes saved, then the order of the work list. Then it tries all others again, until nothing gets better.

**A wrong result is no reason to stop.** The rules stay, and the log, the report and `vb breakdown` name the program.

**If the tool itself fails,** this says nothing about the rules: a program was killed or reached a limit of time or memory outside of the simulator, or the solver had no answer in time, also about the stack pointer. Or a library function did not compile for another reason than the rules, such as too little memory, without these rules or with the accepted ones. If only the accepted ones failed, nobody would notice that the function is lost. Then the tool makes the library with the rules and these functions again for both sides. In each case, it tries once more, and then the command stops with an error that names the operation. `--continue` goes on there.

**A known risk:** if Clang always crashes or never ends without the rules of one operation, the optimization can only start with `--keep-start-rules`, and only a real compiler will show whether this happens.

**Options:**

- `--keep-start-rules` leaves all this out. The first line of the log says so, and with `--continue`, the option must fit the start or be missing. With `--from`, the tool never does it, with or without the option.
- `--removals-at-once` is how many measurements run at the same time, 1 or 2, and usually 2. The result is the same. **The tool does not look at the memory,** so whoever starts the command chooses 1 if there is not enough. `--continue` may have another number.

**After Ctrl-C,** the measurements that run then still end, but none is tried a second time. `--continue` measures nothing again that is in the log. A log from before this was built never starts it.

**What agents hear of it.** If the tool removed something, `overview` and `list_rules` have the field `removed_before_the_agents`: each operation with the names of its rules, both means at the moment of the removal, and that a rule like these, or the same one, can be submitted. It is missing if nothing was removed. It never says what the tool tried and kept, or the name of a program: the reasons are only in the log and [the report](#the-report-of-an-optimization). A removed rule stays there also after an agent submitted it again.

- `overview` shows all of them, but not in the answer about one agent.
- `list_rules` shows those that fit what was asked for: the area, with `others` also the rest, and with a `pattern` every removed rule that fits it, in any area. With `after`, they are left out, because an earlier answer had them.
- They count for the limit of characters, and `left_out` says how many operations did not fit.

**How to test.** `cargo test -p harness --test optimization start_rules`, `cargo test -p runner report::optimization` for the report, and the practice of `vb run optimization` above. `cargo test -p harness --lib start_rules` asks the solver again about the stack pointer.

##### The final rules of an optimization

**State: built** ([decided](decisions.md#starting-and-continuing-an-optimization), Q573 to Q577, Q594 and Q604), and tested only with the scripted client. An optimization writes its rules and their proofs into `rules/ISA/RUN.NAME/`, with the same code and in [the same form](#the-file-with-the-proofs) as a run. `vb generate` accepts this folder without an option.

**When it writes them:**

| How the work ended | What happens |
|---|---|
| Without a stop by the budget, so with the final report | It writes the files and is finished. `--continue` starts nobody, completes the files if the program was killed, and prints the report again. It needs no client and no compiler, and refuses `--raise-budget-to`. |
| The budget is used up | It writes the files too, but stays open. With a larger budget it goes on, and replaces them at its next end. |
| Ctrl-C or an error | It writes nothing. Older files stay as they are. |

**`vb final-rules RUN/NAME`** writes the files of an optimization whose work has already ended, for example one from before this was built. It proves all rules again with today's prover. It uses no LLM and measures nothing, so the compiler, LLVM and the simulator may have changed since then. `--seconds` is the limit of each proof. Without it, the last one in the log counts.

- **It goes by the log alone** (`how_ended` in `crates/runner/src/optimize.rs`). If agents could still have worked after the last report, it refuses and names `--continue`. This is so after Ctrl-C and after an error.
- **It can change logs for good.** If today's prover refuses a rule that an older one proved, this is [a contradiction](#starting-an-optimization), and the logs and files say so. Try it on a copy of the run first.

**The origin of a rule** is where it came into the run first. A rule at the start keeps the origin that it has in the log of `RUN`, or of the optimization that `--from` names. A rule that was accepted here gets `llm:RUN/NAME`, and the one that `--search-again` found gets `search:RUN/NAME`. So a file can have several parts of one run. `start_origins` in `crates/harness/src/origins.rs` follows the logs back. If it finds no origin for a rule, nothing starts.

**If a rule is contradicted later,** its line changes in the files of all optimizations of `RUN` that have the rule with any names, as in those of `RUN`. `mark_optimizations` in `crates/harness/src/optimization.rs` does this. Files that are missing stay missing. What could not be written is in the error, and the next start or `--continue` tries again.

**Before the files are written, the logs of `RUN` and of all its optimizations are read** (Q594), each time, also for an optimization that is finished. This comes after all rules are proved again. Nothing is written if one of them has a contradiction about a rule that would be written, with any names, also if today's prover has proved the rule again. A log that cannot be read stops it too, until somebody repairs or moves it. Then `vb final-rules RUN/NAME` or `--continue` writes the files. An empty log or an incomplete last line does not stop it. The error names the log. `Place::ask_others` in `crates/harness/src/optimization.rs` does this with the code that a start uses. A contradiction about another rule does not stop it. If that could not be written everywhere, the command prints what is missing.

**After the files are written, all these logs are read once more** ([decided](decisions.md#starting-and-continuing-an-optimization), Q604), because another optimization can have found a contradiction in the meantime. If there is one about a rule in the files, the rule is marked as wrong in them, the command refuses, and the optimization has not ended. Whoever finds a contradiction writes it into its own log first, and then marks the files that are there. So either it sees these files, or this second reading sees its log. Nobody waits for anybody: a log or file that another program has locked is named in the error. If a log cannot be read at this moment, the command refuses, names it, and says that nobody may use the files yet. They stay, without a mark (Q614). Each later try that refuses says it too: if files from an earlier end are there, nobody may use them. `Shared::write` in `crates/harness/src/shared.rs` has the order.

**Known gaps:**

- **If the program is killed after the files are there and before the logs are read again,** the files can say "proved" about a contradicted rule. The log has no end then, so the next `--continue` or `vb final-rules` reads the logs again. The next start from `RUN` marks the files too.
- **If agents remove a rule after another optimization has found it contradicted,** the end can say "has other files already", because older files have the mark. No rule is lost: after a person deletes the folder with the files, `vb final-rules` or `--continue` writes them.
- **Nothing locks the files while they are marked.** If an optimization replaces its files at the same moment, the mark can be lost until the next start from `RUN`, or the new folder gets the older proofs with the mark. Whoever marks them cannot wait for the log of that optimization, because it is locked for as long as the optimization runs.
- **If `RUN` itself writes its files again, it does not read the logs of its optimizations.** So they can say "proved" about a rule that an optimization has found contradicted. This needs a program that was killed after it wrote its own log and before it wrote that of `RUN`, and files of `RUN` that were deleted. The next start from `RUN` marks them. This is from reading the code, without a test.
- Only contradictions count here. If the log of another optimization has only a "wrong" about a rule that `RUN` does not have, nothing compares it with the "proved" in this one.
- If the program was stopped between the end of the budget and the report, or after a raise before the next report, only `--continue` can write the files.

##### Better rules for a finished run

**What it does.** `vb better-rules RUN/PART SEARCH` gives a finished run of the selection harness the better rules of a new search without an LLM ([decided](decisions.md#rules-that-change-less), Q607 and Q608). `SEARCH` is another finished run, made with `vb run search`. Afterwards the rules are a later part of `RUN`, and their origin is `search:RUN/PART`. The command calls no LLM. **Try it on a copy of the run first:** if the prover refuses a rule, for example because `--search-again` is missing, the log of the run says so for good. `--seconds` is the limit of each proof. Without it, the last one in the log of `RUN` counts.

**A rule is replaced only if all of this holds:**

- Both are `select` rules with the same pattern and the same condition.
- The new rule fits everywhere where the old one fits, by [the same comparison as for the rules of agents](#waiting-because-of-costs) (Q640), and is better everywhere there, in [the order in which the compiler chooses](decisions.md#rules-that-change-less). Often, the encoding of an instruction allows only some constants, and the rule does not say this. Such a new rule is not taken, although it would be better for these constants.
- No other rule of the run is as good as the new one. Otherwise, the compiler would not need it.

The comparison uses the answers about the stack pointer: if the result of the old rule can be in it, that of the new one must be able to, too. If the tool does not know a cost, or only has an estimate, the old rule stays, and the output says so. All other rules stay too. One new rule can replace several old ones. It gets the place of the first one, because the order decides between rules that are equally good. If its name is taken, it gets another one, such as `add.2`.

**Before anything is written,** the command

1. reads the logs of `RUN` and of all its optimizations. A contradiction about an old or a new rule stops it.
2. proves every rule again with today's prover: the new ones and those that stay. If only a proof is missing, because of a lack of time or an error, nothing changes.
3. makes the work list. If a required entry has no rule, or something is worse than before, the error says what.
4. checks that it may replace the files of `RUN`.

**If a rule is wrong, no rule is written, and nobody can start from `RUN` any more** ([decided](decisions.md#stored-proofs), Q317 and Q624). Its log gets the contradiction, and so do the files that have the rule. This holds for a rule that stays and for a new one, and also if only the log of `RUN` or of one of its optimizations calls the new rule wrong, because `SEARCH` has proved it. The log and the files of `SEARCH` do not get the contradiction. If it is about a rule from there, the error says that nobody may use `SEARCH` and its files either.

**`--search-again RULE`** also replaces a rule of `RUN` that today's prover refuses (Q623), with the same conditions as [at the start of an optimization](#starting-an-optimization) and the same code. It searches for the pattern of this rule itself, with the limits of the search of `RUN`, and does not look into `SEARCH`. The line `better_rules` then also has what the first line of an optimization would have. Afterwards, the old "proved" about this rule does not count any more in `RUN`, and no later start needs the option. The refusal counts like every other "wrong": if an agent submits the rule and the prover proves it, this is a contradiction.

**Then the log gets two lines,** and no old one changes: `better_rules`, and `changed` with the new rules. `better_rules` has the old and the new rules with both costs as the reason, the name of the search and a hash of its log, the version of the prover, and all answers. It also names the rules that the compiler never uses any more, although it did before. They stay, and the output lists them. After that, the run ends as always: all rules are proved once more, and the files are written.

**If the program is killed,** the same command goes on. Without the line `changed`, nothing has happened, and it starts again. With it, the run has the new rules, and only its end is missing. If everything is there, the command writes nothing. If the log of `RUN` has a contradiction since, the error names it.

**Later starts** take the rules from the log, so they get the new ones. An optimization that started before keeps its rules, also with `--continue`, `--from` and `vb final-rules`. A contradiction about a replaced rule still stops a start (Q625), because earlier optimizations used it. Only the rule of `--search-again` does not count. An optimization cannot have the name of such a part.

**Known gaps:** As for `--search-again` at a start, an old "proved" about the refused rule in the log of an earlier optimization is not compared with the refusal. And the files of `RUN` have only the rules that it has now. So if a replaced rule is contradicted later, the logs say it, but there is no line in the files to mark. The message says so, and that nobody may start from `RUN` even so.

`crates/harness/src/run/better_rules.rs` does this. `Better` in `crates/harness/src/proved.rs` proves the rules and writes both lines, and [`vb breakdown`](#the-breakdown-of-a-run) counts the new rules separately.

**How to test.** `cargo test -p harness --test optimization better_rules`, on `toymin`, with a saved result instead of a search.

##### Measuring a submission

**What it does.** A proved submission is compared with the accepted rules, on the programs that the caller gave at the start. Its author gets the result as news and in `work_list`. Only [`accept`](#accepting-a-submission) changes the rules.

**How it works:**

- **Before an optimization starts,** LLVM is built and all programs run with the rules of the selection run. If one fails, the optimization does not start. The same holds if a library function reaches the limit of combining steps, also if no program needs it, because then no submission could be accepted. The error names the programs, the functions and the last rules (Q537). The caller must always give the programs in a real run. Only tests leave them out, and then the log says in `not_checked` that nobody checked them.
- **Both sides are made for the same build of LLVM:** the accepted rules, and the same with only this submission. Each has a folder of its own with its library and its compiled library functions. While a measurement uses them, nothing deletes them, and LLVM is not built again. `compile` goes on with the accepted rules.
- **If the submission needs a new pseudo-instruction,** LLVM is built again first, and other work goes on. If that fails, the author hears it, and the next submission does not get the instruction.
- **At most one submission is measured at a time,** the oldest first, and never while the state is locked. Until it has a result, it counts as unfinished.
- **The accepted rules are measured once** for each version and build, and only in the memory of one program. Results of linked files are [stored](#measuring-a-change) in `measured.txt` beside the log.
- **The author sees** the failures first, then the means, every program that changed or failed with both numbers, the names of all others by their group (`unchanged_programs`, Q528), and how many linked files changed. The log has whole numbers for each program and level, and the version of the accepted rules.
- **If a library function compiles with the accepted rules and not with the submission,** the log has it in `broken_functions`, and [`accept` refuses the submission](#accepting-a-submission). This holds only if the rules are the reason. Otherwise, the tool has failed, see below.
- **If the compiler reaches its limit of combining steps,** some rules undo each other. This is a result of the submission, not a problem of the tool, so it is measured once. The author sees the program or the library function, the last rules, and [the operation that the last rule replaced](testing.md#the-expression-at-the-limit). For a library function, it counts also if it happens with the accepted rules too, and `limited_functions` in the log names it. Only the exact error of the generated compiler counts, with a step of the right form for each rule. An optimization compiles everything with the option `-TARGET-test-PostLegalizer-steps-error`, because without it, the compiler only stops combining. So `compile` shows this limit there too. A selection run leaves the option out: it has no `combine` rules, so only LLVM's own rules could reach the limit. If the tool fails for another program at the same time, there is no result, and the author still sees the limit.
- **If a program gives a wrong result,** the tool has a mistake, because all rules are proved. The submission can never be accepted, also not after another measurement (Q450), the breakdown names it before everything else, and the run goes on. This also holds if another program was stopped in the same measurement: then there are no numbers, but the log has every program that failed, and the author hears of the wrong result. After `compile`, a run stops instead.
- **If the tool or the computer fails,** for example because Clang crashes or reaches its time limit, that is no result. As with `compile`, only what the compiler clearly does not support counts as a failure of the submission. The author hears that the rules are not the reason, and the log has the cause. The same holds for a library function with the submission or with the accepted rules, also if no program needs it (Q664): otherwise, nobody would notice if the submission really breaks a function that failed with the accepted rules. The tool first measures once more by itself (Q422). If a library function failed, it makes the library and its functions again for both sides. Programs that already passed come from the stored results. If a program gave a wrong result, it does not, because that must stay. After a second failure, the author can submit the change again.
- **After a restart,** a measurement that was not finished begins again, and one that was finished still counts.

**What is trusted.** No proof depends on it. A mistake here can lead to a wrong number, and later to slower code. The caller must name the version of everything that can change a measurement.

**How to test.** `cargo test -p harness --test optimization measuring`, without LLVM: a stand-in for the linker takes a small program that depends on the rules. For the limit of combining steps, it writes what Clang wrote in a real run. `check_limits`, `check_library` and `check_expression` in `crates/cli/tests/mc/combines.rs` check that the harness understands those of the real compiler.

##### Accepting a submission

**What it does.** `accept NUMBER` applies one measured submission to the accepted rules, exactly as it was measured, or says why not. Nothing else changes the rules of an optimization. Its author can do this, the agent that has taken over, or the agent of a later round that got the idea.

**When it is refused,** with the most serious reason first. `decide` in `crates/harness/src/accepting.rs` is one function without side effects:

1. The compiler reached its limit of combining steps with the submission, for a program at any level or for a library function ([decided](decisions.md#combining-) on 29 December 2026). The answer names the place and the last rules, and says that the agent can narrow its own rule. After other rules have changed, the submission can be measured again.
2. A program failed, at any level and with any of the two sets of rules. If it gave a wrong result in any measurement of this submission, `accept` says so before anything runs again (Q450). The agent can submit the same rules again under a new number.
3. A required entry would have no rule.
4. A library function compiled with the accepted rules, and does not any more (Q439).
5. There is no mean, because no program belongs to a group (Q437).
6. The mean of the cycles at `-O2` is above 1. Or it is exactly 1, and the mean of the bytes at `-Os` is above 1.
7. It is worse than the last result that an answer has shown to the agent. The refusal shows the new one, so if the agent calls `accept` again, that one counts. If the program stops before the answer is in the log, the agent has seen nothing, and also gets the news again. **If the submission comes from another agent,** by a take-over or from an earlier round, `accept` is refused once and shows the numbers, unless the log shows that the agent has seen the current ones, for example with `work_list` (Q479, Q493, Q494). Numbers that were measured again since then are not the current ones.
8. No program of a group needs other cycles or bytes, at any level, and the costs do not show that the change is right (Q286). The details are from Q547. Programs without a group do not count (Q436). `crates/harness/src/unnoticed.rs` compares the costs, one rule at a time, and the answer names each rule that is a reason:
   - **A new `select` rule** must cost less than the accepted rules for at least some constants (Q536), or do what they cannot. One of the two comparisons below is enough (Q650). They include the ones that it replaces, so a replacement of the same cost is refused (Q514). The other new `select` rules of the submission count too (Q553). So of two that do the same, neither is accepted, and the answer says that one of them is enough.
   - **A new `combine` rule** must be cheaper for all of its constants, as before its proof. **Known gap** (Q553): it is not compared with other `combine` rules. So one that does the same as an accepted rule under another name is accepted too, and the compiler uses only one of them.
   - **A removed or replaced `select` rule** must cost no less than the rules that are left, for any constants. This must hold in both comparisons (Q650): with those that can be used wherever it can (Q527, Q637, Q641, Q642 and Q649), and with all that are left. So two removed rules cannot cover each other.
   - **A removed or replaced `combine` or `rewrite` rule** is always a reason (Q535), and so is a new `rewrite` rule: nothing compares these costs yet.
   - **Without an answer** of the search or the solver, the rule is a reason too. So is a new rule if the search reached its limit and only has an estimate, because that can be too high (Q552). Whether a rule is worth a proof can depend on an estimate (Q522).
9. A program notices it, and it has new rules, but neither fewer cycles nor fewer bytes at the same cycles. A rule that replaces another one is new too. If it only removes rules and both means stay the same, the change is accepted (Q438).

**The numbers are compared exactly.** The means that agents see are calculated with logarithms, so one that should be 1 can be slightly above it. `accept` uses the whole numbers of the log instead: a geometric mean is above 1 exactly if a product of powers is, and this is decided with integers. If a mean is so close to 1 that 64 binary digits cannot tell, all digits count. That takes less than a millisecond if programs of only two groups changed, and gets slow only if many groups of very different sizes all changed and still nearly cancel out.

**If something has changed since the measurement:**

- **A rule that the submission replaces or removes:** refused with the new version of the rule, and nothing runs.
- **Only other rules:** checked and measured again, and compared with what the agent saw.
- **Only the areas:** checked again. The numbers still count.

`accept` waits at most two minutes for this, as `compile` does (Q435). Then the answer says that it goes on, and the agent calls `accept` again. So rules change only during a call.

**One at a time.** The decision, the last check of the version, the areas and the rules belong to one step while the state is locked. The areas are tried first, on a copy. Then one line in the log, `changed`, changes both. After a crash they follow from the same line, so they cannot differ. If another agent was faster, everything above starts again.

**The number of an accepted rule** says how many changes were accepted before and with it, and is 0 for the rules of the start. Each [removal by the tool](#removing-rules-of-the-start) before the agents began counts too. So it shows nothing about the calls of others.

**The answer** says if no program notices the change, and names the new rules with their numbers, and every program with more cycles at `-O2`, without a limit.

**What is trusted.** Every rule still needs its proof by this program, so a mistake here can only lead to slower or larger code, or to an entry that no rule covers.

**How to test.** `cargo test -p harness accepting` compares the decision with a second, slow calculation on random numbers, and uses the stand-ins for the rest: two agents in both orders and at once, and an optimization that was killed after each line of the log.

##### Log and restart

**The log** has the events of the selection harness that also fit here, and these:

| Event | When |
|---|---|
| `optimizes` | The first line. The run, its rules with their proofs, the versions, what every program needs with these rules, and what was not checked. After `--from`, also the stopped optimization, and which rules are from it. After `--search-again`, also the old and the new rule, the reason, and both versions of the prover. |
| `tried_without` | The tool has tried the rules of the start [without those of one operation](#removing-rules-of-the-start): its entries and rules, which other entries get open, and the numbers, or why it did not measure. If it removes them, `changed` names this line. |
| `start_rules_tried` | Nothing gets better any more without the rules of an operation, so agents can begin. |
| `areas_set`, `began`, `took_over`, `round_ended` | The caller or the orchestrator does this. `round_ended` says which of the two. |
| `process_stopped` | The process of an agent has stopped. The answers to its calls before this line count as not arrived. `by_itself` says that the agent had nothing more to do. Then it has read [the refusal of `end_run`](#leading-an-optimization). |
| `note_written` | An agent wrote a note. The line of the call has the text. |
| `submitted` | A submission got its number. With the copy of the note and the old rules. |
| `moved` | A submission has another state: `asking`, `waiting` with the costs, and with `held` if something else is in the way, `checked`, `proving`, `proved` or `refused`. `checked` also says why the areas let each edit through. With [the proofs](#times-and-methods-are-only-in-the-log). |
| `measured` | The numbers of a submission, or why there are none. |
| `measurement_wanted` | `accept` was called for a submission that has waited because of its costs and is proved now, so it is measured. |
| `renewed` | `accept` found that something has changed, so the submission is checked again, and measured again if it was the rules. |
| `shown` | The answer to this call shows the newest result of a submission for the first time. It counts from the line of the answer on. |
| `not_accepted` | The answer to this call says why a submission is not accepted. It counts from the line of the answer on. |
| `asked`, `decided` | An agent asks the orchestrator, or the orchestrator answers. `decided` names the rule of the submission, or the line of `asked`. A question about a rule also ends when its submission moves on, and every question ends with its round. No line says that. The reason of the orchestrator is only for people, and no agent sees it. |
| `agent_wanted` | The orchestrator has made an area, and wants an agent for it. |
| `run_ended` | The orchestrator has ended the run, with its last note. |
| `report_began`, `report_written` | An agent begins to write the final report, or has handed it in. |
| `heard` | An agent has got its news up to this line, or up to this question of the line. |

All but the first are inside of `optimization`. An accepted submission has the line `changed` of the selection harness, and so does a removal by the tool.

**After a restart,** everything follows from the log, except proofs. A submission that was being checked or proved is checked again, and one that was proved is proved again. Until then, the agent sees that it is being proved, and the news that it is proved waits, together with all later news. If this version of the tool cannot read the rules or areas in the log, the optimization does not continue, says which line it is, and changes nothing. The old order stays. The orchestrator gets all open questions again, and an agent gets the news that it may not have seen.

**News** come with the answer of the next tool: a new state, an answer of the orchestrator, or other entries of the area. They never say why the entries changed. The orchestrator also gets one line for each agent with new reports, without their text (Q524).

**What is missing:** comparing the costs of `rewrite` rules, so each answer to a submission says that they are not compared. A line that switches off a rule of LLVM is refused with a clear error.

##### The report of an optimization

**What it does.** `OptimizationReport` in `crates/runner/src/report/optimization.rs` reads a log and says for people what the optimization did, wherever the log ends. [`vb run optimization`](#starting-an-optimization) prints it at the end.

**What it has,** in this order:

- What makes the result worthless: wrong results of programs, contradictions, and a start with `--from`, because such a result does not count in comparisons
- Each program with cycles and bytes at both levels, at the start and at the end, and the geometric means of the change. If the tool [tried the rules of the start](#removing-rules-of-the-start), there are three: both together, only the removals by the tool, and only the changes by agents.
- The rules of the start: what the tool removed, in this order, with both means, and what it tried and kept, with the reason. For each operation, only its last try counts. The report also says if the tool did not try any, or not all.
- Each submission: accepted, refused, not accepted before its round ended, or waiting, with the reason and the line that has its rules
- What is left
- [What the areas cost](decisions.md#areas-of-the-optimization-harness)
- The weighted tokens of each agent and of the orchestrator
- All reports of agents, the last note of the orchestrator and the final report

**How it works:**

- The numbers of the start come from the first comparison before the rules changed. Without one, they come from the first line of the log.
- Each accepted submission, and each removal by the tool, was compared with the rules right before it. So the means are multiplied. If the numbers of two of them do not fit together, the report says so and gives no result.
- Waiting times leave out the time while the program was stopped (Q481): from the last line before a start to the line `continued`. A program that is killed writes no line, so what it did after its last one is left out too.
- The reason why a place ended belongs to its last agent. For each place, the report also has the number of agents that crashed or were stuck, lost their session, had too long a conversation or were replaced. An agent can count in several of these numbers. The reasons are only in the log.
- It leaves out calls that nobody can read or that are over a limit of the run, and messages of the compiler. They are only in the log.
- An idea counts as given up if the areas refused it, the orchestrator did not overrule this, and no submission with the same note followed.
- **A fact that is not in the log is called "not in the log",** never zero.
- The orchestrator has two numbers of tokens ([decided](decisions.md#areas-of-the-optimization-harness), Q469): all of them, and those of the answers in which it calls `decide`. An answer that also calls other tools counts completely. Requests that Claude Code makes by itself, such as for a shorter conversation, are only in the first number.

**It is not for `docs/runs/` or for agents:** it has numbers of single programs and texts of agents that nobody has checked.

#### Tools of the optimization harness

[Decisions](decisions.md#details-of-the-optimization-harness) has the details: what the orchestrator may do, when a change is accepted, and the numbers of the practice run.

`check`, `find_instructions`, `compile` and `report_problem` are those of the selection harness. The descriptions and answers of the others are in `prompts/optimization`, not in the code. Subagents have:

- `submit_change` replaces `submit_rule` and `remove_rule`, so that removing a rule is measured too.
- `accept` [applies one submission](#accepting-a-submission) to the rules by its number. It also takes a reason for the log, if a single program gets clearly slower (Q405). The tool does not check whether one is needed.
- `work_list` shows the agent's own submissions with their results, and can wait up to two minutes for one.
- `list_areas` shows the entries of the agent and of all areas, without names and descriptions.
- `list_rules` shows the rules in the agent's area with their costs. For a `combine` rule, these are the costs of both sides with the accepted rules, for at most four kinds of constants for which it is not cheaper, and then for at most four others. They are calculated once after each accepted change. One answer calculates for at most 10 seconds (`COSTS_IN_A_LIST`), and can take longer by the length of the last comparison, because that is not stopped. The next call goes on with the rest. Nobody else waits meanwhile. `not calculated yet` means that a later call has the costs, and `unknown` that the search or the solver had no answer. It can also show the accepted rules of others with their cost, and [nothing else about them](decisions.md#areas-of-the-optimization-harness). It also shows [the rules that the tool removed](#removing-rules-of-the-start). Comments are only shown to the author of an accepted rule, and to an agent that has taken over from it (Q433). Everybody else gets the rule as the tool writes it, also in other answers. The file with the rules keeps the comments. [Which share of the cycles a rule takes](#the-shares-of-the-rules) is switched off, and the answer says that it is not known.
- `write_notes` and `read_notes` keep [notes](#notes) about experiments and ideas.
- `ask_orchestrator` asks for a smaller area, or whether [an idea is in scope](decisions.md#areas-of-the-optimization-harness) that the server refused. If the orchestrator itself refused a rule, there is no second question about it, and none about a submission with this rule (Q449): the agent submits the others alone, and can ask about them. Its text has a limit, 10,000 characters in a real run ([decided](decisions.md#more-details-of-the-optimization-harness), Q421).

The orchestrator has:

- `overview` shows all areas, open questions, submissions with their results, reports of agents, [the rules that the tool removed](#removing-rules-of-the-start) before the agents began, and the used share of the budget without the reserve. Each submission has the names of its new rules. With an agent and a number, it shows everything about one submission.
- `list_rules` and `read_notes` show the rules and notes of everybody. One answer of `list_rules` has at most 10,000 characters (`listed_characters`), here and for the agents of areas. If that is not enough, the answer says how many rules follow. It recommends a narrower `pattern` first, because a complete list can fill a conversation, and then names the rule that shows the next ones as `after` ([Q561](decisions.md#more-details-of-the-optimization-harness)). A single rule that is longer comes alone.
- `start_agent` makes an area and wants an agent for it. Every area gets the normal limit of tokens, and a call with another one is refused ([Q566](decisions.md#more-details-of-the-optimization-harness)). It also refuses more agents in a round than the settings allow, and lists that do not fit together.
- `wait_for_news` waits for a question, the end of an agent, an accepted change or a report of an agent. It returns at once if no agent works.
- `change_areas` changes lists, and `decide` answers a question with one of two choices. No agent gets the reason.
- `end_round` and `end_run` are only possible when no agent works. `end_run` takes the last note for the final report.
  - **The tool refuses an early `end_run` once** ([Q647](decisions.md#harnesses-for-the-llm)), if another round is possible and more than half of the budget without the reserve is left. The answer names the areas of all rounds that ended at their token limit, the newest first, each with its agent and the names of its notes, but not their texts. It says how to read a note, because it can have ideas that nobody has tried yet. If the orchestrator calls `end_run` again, the run ends, also in a later round or by another orchestrator. The log has each refusal (`end_refused`).
  - If the orchestrator's process is killed or breaks off before its next call, perhaps nobody has read the refusal, so it comes again. The same holds after a restart with `--continue`. If the orchestrator ended its turn by itself, it has read the refusal.
  - An end because of time, budget, Ctrl-C or an error does not use `end_run`, so nothing refuses it.

It also has `find_instructions` and `report_problem`, as the agents (Q405). It has no tool that submits or accepts a rule. The agent of the final report has `overview`, `list_rules`, `read_notes` and `write_report`.

**Decided:** the last note is an argument of `end_run` (Q459), `end_round` and `end_run` are refused while agents work (Q460), `wait_for_news` has no longest time (Q461), the budget is no news, but the answers show the used share (Q462), and no two areas of a run have the same name (Q463).

Not built: `post` and `read_board`, which exist only with the message board.

#### Leading an optimization

**What it does.** `optimize` in `crates/runner/src/optimize.rs` lets an orchestrator and its agents work, until the final report is there or the run stops. It also continues a run.

**How it works:**

- **The orchestrator starts nobody itself.** `start_agent` only writes `agent_wanted` into the log. The runner adds [a place](#the-runner) for each wanted area that has none, in the order of the log. So it does not matter where the program is killed.
- **For the runner, all rounds of the orchestrator are one,** because the orchestrator works in all of them. The names of agents have the round of the orchestrator. `crates/harness/src/optimization/leading.rs` counts its rounds and the agents in each.
- **After the orchestrator has ended the run,** or if it works no more, areas without an agent are dropped, and agents that work finish. Then another agent writes the report. It also does this if the budget without the reserve is used up.
- **No news is lost.** The log says which news have arrived: those of an answer after which the agent made another call. All others come again after a crash, for the next process and for the next orchestrator. The same holds for the results that an answer shows: only then has the agent seen them. When the run is opened again, `process_stopped` says this for each agent whose last answer is not sure. An open question comes to each new orchestrator.
- **After an error of the whole run,** such as a tool that crashed, `optimize_until_end` opens the run again from its log. It gives up if no agent used a token since the last time, or if a program had a wrong result.
- **Ideas of a round that is over go to a later agent.** When an agent begins, it gets the submissions of earlier rounds that its area contains and that nobody else has: those with a result, and those that still waited for the orchestrator. It gets each with its note, and with numbers of its own. `overview` also names who had it first (`first_agent`), and the new agent does not hear that. It can accept them itself, so nothing is accepted automatically. A submission stays for the report if a program had a wrong result, or if another version of the idea is accepted. The choice is in `ideas_for` ([decided](decisions.md#more-details-of-the-optimization-harness), Q467).
- **If no orchestrator works any more,** `submissions` tells an agent that nobody can answer its question, and waits for none. `ask_orchestrator` says the same at once, and what was asked before gets this sentence as news. The question stays open for the report (Q468).
- **One new orchestrator takes over,** after a crash or after a conversation that got too long, whatever the setting for attempts is (Q389). The conversation counts also if its session is lost before the note, and only once if the process crashes then. If Claude Code no longer finds the session of a working orchestrator, that does not count (Q485), because nobody made a mistake, and the limit in tokens still holds. After the second one, no new agent starts, the working ones finish, and the report comes.
- **An orchestrator that stops without `end_run`** hears once that the run has not ended, and the log has this (`reminded`). If it stops again, it is as if it worked no more (Q472).
- **`--continue` needs the same numbers** of rounds, of agents in a round, and the same limit of the orchestrator (Q473).
- **No call waits for ever.** `wait_for_news` ends when there is news, when nobody works, and when the run stops, also by Ctrl-C. It also ends when the process of its agent has stopped or another orchestrator takes over.
- **Submissions are checked, proved and measured** by as many threads as agents can work at once (Q471). `check` and `accept` prove in the agent's own call.

**What is trusted.** Nothing here can accept a rule. That agents hear nothing of the orchestrator's reasons depends on this code and on tests, and so do the limits.

**How to test.** `cargo test -p harness --test optimization leading` plays the runner: every limit, all news, each end of a wait, and a log that is cut after each step. It searches all answers to an agent for secret words. `cargo test -p runner --test swarm optimizing` does it with `claude.sh` and real tools: two areas and one more, a refused and an allowed question, a smaller area, used-up limits, a used-up budget, a crash of each role, Ctrl-C, and a log that is cut after each step. One such run has one round and measures nothing. The other one has two rounds, measurements with a stand-in for LLVM, and an orchestrator that is replaced, reminded and lost.

**What is missing.** If the orchestrator works no more, the report has no last note. If the budget is raised after the report, the old report stays.

Claude Code can do this with `--tools "Agent"` and a definition of the subagent in `--agents` that lists only the tools of our server. Tested with a dummy server: the subagent had only its tool.

#### Measuring a change

**State: built, and used for [submissions](#measuring-a-submission).** `crates/programs/src/measure` compares two sets of rules on a list of programs. No command uses it yet, and nothing gives it the names of benchmark programs. A small command will write [the list of the visible ones](decisions.md#test-programs) (Q402), and is not built. Nobody has measured a benchmark program with it: its tests use only invented programs, one linked program of the simulator's tests and `tests/c`, and three programs of `tests/c` ran once by hand.

**What it does.** `Measure::compare` gets a list of programs in groups, and two sets of rules. It gives:

- first the failures, each with the program, the level and which rules
- new divided by old, for the cycles and the bytes of each program at `-O2` and `-Os`. The cycles at `-O2` and the bytes at `-Os` [decide](decisions.md#harnesses-for-the-llm), so they are in the first two columns.
- the geometric means, first inside each group and then over the groups: for integer groups, floating-point groups and all. Programs without a group, such as `tests/c`, are shown and count in no mean.
- how many linked files the new rules change, and in how many groups
- how many programs ran, how often a stored result was enough, and the time

**If a program fails,** also because of a limit or because of the old rules, its group has no mean at that level, and the level has no total. The second part holds for programs without a group too. A kind without any groups has no mean either.

**How it works:**

- **`named` makes the programs from names** that the caller gives, each with its suite. It uses the same code as [the tests of a finished compiler](testing.md): the files, the options, the expected output, the lists of programs that cannot work on an ISA, and the limits. An unknown name is an error, and there is no way to ask for all programs. Only `vb hidden-half` names the hidden ones. If a program cannot work on the ISA, the caller gets the reason instead of the program. The programs run [without simulated interrupts](decisions.md#harnesses-for-the-llm).
- **All programs and their library functions are compiled with `-fomit-frame-pointer`** ([decided](decisions.md#compared-with-other-compilers) on 31 December 2026), because Clang does not leave out frame pointers by itself for our targets. [`compile`](#compiling-a-program) does the same.
- The caller gives the rest too: the groups, the compiler with each set of rules, and the compiled library functions. `Measure` knows no other programs, so it cannot name one of the hidden half.
- **Each program has an expected output,** also if it is empty. So a changed output is always a failure, and never only a changed number. The caller can add notes to the report, such as [the warning about a register class](trust.md#rules-of-a-trial).
- **A linked file that ran before does not run again.** The key of a stored result is a hash of the whole linked file, the source code of the simulator and all that it uses, whether debug assertions are on, the machine with its costs, the ABI, and all limits. The program's own object file is not enough, because a function of the library can change too.
- Only a run with the right status and output is stored. If the expected output is another one later, the program runs again.
- **Results can be kept in a file,** one for each run of the harness, with only hashes and numbers. It is replaced as a whole, after each set of rules and also between programs if the last time was more than 30 seconds ago. If it is not complete, nothing in it is used, the caller gets the reason, and everything runs again. Only one `Measure` may have the file at a time: with two, the last one that saves wins, and the results of the other are lost. If its folder does not exist, that is an error before anything runs.
- **A measurement of the hidden half needs more care.** [A command of its own](testing.md#the-measurement-of-the-hidden-half) does it. The numbers of single programs [must not get out](decisions.md#test-programs) before the last run, so it uses no file with results. The folders of `Tools` keep object files, linked files and programs for this machine, with the names of the programs, so they are in memory only. `Comparison` and its report have names, ratios and errors of single programs, and counts of files, groups and runs, and the time. So the command uses only the geometric means from it.
- A geometric mean that should be exactly 1 can be slightly above it, because it is calculated with logarithms. So [`accept`](#accepting-a-submission) compares whole numbers instead.

**What is trusted.** No proof depends on it. A mistake here can lead to slower code, or to a wrong number in a result. The numbers depend on the simulator, the tables of costs, Clang and the linker. The hash at the end of the file finds damage, and is no protection against somebody who changes the file on purpose.

**How to test.** `cargo test -p programs`, without LLVM: scripts stand in for Clang and the linker. The tests change each part of the key, compare the means with numbers calculated by hand, let programs fail in every way, also with another output or no code at all, cut off the file with the results, let two threads write it at once, stop before it is saved at the end, and look for names of a half that the code did not get.

Once by hand, on 31 December 2026, with a real compiler for trials on RV32IM: `crc32`, `sha256` and `sort` of `tests/c`, with and without the rule `shl_constant`. The size and the executed instructions were the same as from [`compile`](#compiling-a-program) in all 12 cases. No other ISA was tried, and this is not a test that stays.

##### Where the time goes

**State: built, and off unless an optimization starts with `--with-shares`.** Then the optimization harness [shows the share of each rule](#the-shares-of-the-rules), and [of a pattern](#the-cycles-of-a-pattern). Without the option, nothing is measured in the background, and no LLM hears of these shares. Only [the answer to a slower submission](#the-shares-of-the-rules) still shows which shares changed (Q665). The compiler writes no names of rewrites yet. Which ones it will write, and what a rule-writing LLM will see, is [decided](decisions.md#harnesses-for-the-llm) (Q428 to Q432 and Q582 to Q587).

**What it does.** `Measure::times` in `crates/programs/src/measure/time.rs` runs the programs of a list at `-O2`, the level that decides about speed. For each one, it gives the cycles of each mark, the cycles without a mark, and all cycles. These are raw numbers without shares or means. A mark is a local symbol `$rule:NAME` at an instruction, and counts for this one instruction. If none of its instructions ran, it has 0 cycles.

**What a mark says.** `NAME` is the name of the rule that wrote the instruction, then any number of purposes and rewrites, such as `add_imm:copy$mul_by_5`. Names of rules can have dots, but neither `:` nor `$`:

| Part | Meaning |
|---|---|
| `:copy` | Only copies a value |
| `:tied_copy` | Copies an operand that the next instruction overwrites, after register allocation. LLVM makes such copies before it too, and they have only `:copy`. |
| `:spill` | Saves or restores a value for which no register was left |
| `:saved_register` | Saves or restores a register of the caller |
| `:stack_pointer` | Moves the stack or frame pointer. A stack variable of variable size moves it with a copy, which has only `:copy`. |
| `:long_jump` | Gets the address of a jump that is too far for one instruction |
| `$NAME` | Came from this rewrite. The compiler does not write it yet. |

These are separate facts, and an instruction can have several. Which of them belong into one line is [decided](decisions.md#harnesses-for-the-llm) (Q586). The program's own accesses to its stack variables have none. Jumps, calls, returns, `nop`s and inline assembly have no mark, because no rule wrote them.

**How it works:**

- **The compiler writes marks only with its hidden option `-TRIPLE-test-rule-marks`** (`Marks.cpp` in `crates/emit/templates`). `RuleSelector` marks each instruction when it makes it. LLVM's later steps carry the mark with the instruction, and do not look at it when they compare instructions. Where our own code replaces an instruction, such as a pseudo-instruction or a copy, it takes over the purposes, and the rule is the new one. If LLVM builds a branch again, for example to turn it around, `insertBranch` gives it the old mark. The rule in it can be wrong then, and is replaced when the branch is replaced by its instructions.
- **Before printing, each instruction that only rules can write must have a mark.** Otherwise, the compiler stops with an internal error.
- The caller gives the programs, as for every measurement, and two sets of rules: the normal one, and the same one with marks. The library functions need marks too, otherwise their cycles have none.
- **Marks must not change a program.** Both linked files are compared: the address, size, access rights and content of everything that is loaded, and the entry point. Only the file with marks runs, and its output is checked as always.
- **A wrong mark, or a changed program, is an error for the whole list,** because it is a mistake of the compiler. Wrong are two marks at one address, and a mark where no instruction starts. One case is not found: a mark at data between instructions, or inside an instruction that never ran, if the bytes there look like an instruction. It has 0 cycles, and changes no other number.
- **With the same option, the compiler counts in how many places it uses each rule.** `noteUse` in `Rules.cpp` increments a number for each rule in `MachineFunctionInfo`: for each `select` or `rewrite` rule that it writes, and for each `combine` rule that it applies. At the start of each function is a local symbol for each rule with at least one place, such as `$uses:add_imm:3`. It is in the section of the function, so the linker removes it together with an unused function. `Time::uses` adds up the numbers of a program. A symbol with another form is an error for the whole list, like a wrong mark.
- **What counts as a place:** the rule was applied in the compiled program, and it does not matter how often this place runs. It also counts if LLVM removes or copies the result later. LLVM can turn a branch around after the count, so that another rule gets its cycles.
- **With the same option, the compiler says which operations each instruction calculates** (`Roots.cpp` in `crates/emit/templates`). Instruction selection replaces one operation of the program at a time, its *root*. All instructions that take its place belong to it, also if a rewrite made them, and their marks end with its number, such as `$rule:add_imm@12`. `marks` leaves the number out, so the shares do not change.
  - Just before selection, each operation is recorded as `OperationReader` reads it, such as `$operation:12:one:(add $3 (shl $_ 2))`. `$3` is the result of operation 3, and `$_` any other value, such as an argument, a loaded value or an address of a symbol. `many` instead of `one` means that the result is needed at more than one place. The result of a load is `$_` because the compiler never compares a load inside an expression with a rule.
  - After each root, `$covers:12:3,12` names the operations that its instructions calculate: the root itself, and each one below it whose register they do not read. If they read it, that operation gets instructions of its own later. So an operation can have several roots.
  - These symbols are at the start of each function, like the numbers of uses, and each function has numbers of its own. `operations` in `crates/programs/src/measure/operations.rs` reads them, and describes the form. A number that is missing or there twice is an error.
  - **Without a root** are constants and addresses of symbols that get a register of their own, copies, spills, saved registers, changes of the stack pointer and long jumps.
- A program that fails, for example because of a limit, does not stop the others.
- The results stay in memory, and never get into the file with results. They have no names of programs, only the order of the list and the index of the group. Only an error names its program.

**What is trusted.** No proof depends on it. A mark at the wrong instruction gives a wrong number. The tests notice it only if the rule in the mark has no such instruction. A wrong root or a wrong list of covered operations is noticed only in the small functions of `operations_of_roots`.

LLVM can merge two equal instructions from different paths, and keeps the mark of only one. Then the cycles of both paths belong to the rule and the purposes of this one, and no test notices it. The sums stay right, and no cycle counts twice.

**How to test.** `cargo test -p programs --test measure`, without LLVM (`time::` and `operations::`). The marks are written into invented files, and the cycles are calculated by hand.

With a generated compiler, `scripts/e2e.sh ISA mc` has five tests:

- **`rule_marks`** compiles `tests/c` and the library at `-O2` and `-Os`, with and without marks. Both must be the same program. Only the one with marks has numbers of uses, and only of rules that the compiler has. Each mark must be at an instruction that its rule has, also in delay slots, and all purposes that every ISA needs must occur.
- **`marks_of_kinds`** compiles one small function each for copies, a `select`, a branch, a branch that LLVM turns around, and a jump that is too far. On `toyshort`, one more has a rule whose name ends like a purpose. Each instruction must have a mark, except jumps, calls, returns and `nop`s. For the long jump, only the compiler checks this, because there can be words between the instructions.
- **`marks_of_own_accesses`** compiles a function that stores to its own stack variable, spills values and saves registers. Only its own store may have no purpose.
- **`uses_of_rules`**, only on `toyshort`, compiles four small functions whose places are counted by hand: a `select` rule that is used four times, a rewrite, a `combine` rule whose result disappears in one of two places, and a function that the linker removes.
- **`operations_of_roots`**, only on `toyshort`, compiles small functions whose operations, roots and instructions are known: a chain of three additions, a result with two uses, an address that two stores calculate, sign extensions, an access to the program's own stack variable, a branch that LLVM turns around, swapped operands, an unsigned comparison, and two functions with the same name in two files. It also counts the instructions at the places of [patterns](#the-cycles-of-a-pattern), so what fits there is compared with the rules that the compiler used.

##### The shares of the rules

**What it does.** `time_shares` shows agents and the orchestrator which share of the benchmark's cycles at `-O2` each accepted rule takes, the largest first. `list_rules` has the same text for each rule in `share`. In `uses`, it also has the number of places where the compiler uses the rule, such as `14 places in 3 of 12 groups`. Both say how many accepted changes are newer than the numbers.

**How it works:**

- **The calculation** is `Shares::of` in `crates/programs/src/measure/shares.rs`. A share is first calculated for each program, then the mean for each group, and then the mean of all groups (Q430). Programs without a group do not count, but they run too, and there are no shares if one of them fails. The shares of all rules and the part without a rule are 100%.
- **Copies, spills and the stack pointer** have a line of their own, with all six purposes (Q586). They are already part of the shares of rules, and the answer says so.
- **A rule occurs in a group** if at least one of its instructions ran there. This is taken from the cycles, so an instruction that costs 0 cycles would not count.
- **A measurement** is `Optimization::measure_shares` in `crates/harness/src/optimization/shares.rs`. A thread that has no other work starts it, once for each version of the accepted rules, and only one runs at a time. It compiles the library functions with marks, and each program with and without marks, in folders of its own. So a submission can be measured with the same compiler at the same time.
- **Rules are told apart by their number,** not only by their name. A rule that is newer than the numbers has none, also if an older rule had the same name. The cycles of rules that are gone have a line of their own.
- **`rewrite` and `combine` rules write no instruction,** so they have a text instead of a share. The number of uses is there for rules of all kinds.
- **The uses** are added up over all programs of the groups, so a library function counts in each program that contains it. A group counts if at least one place is in its programs. Programs without a group do not count. The uses come from the same compilation as the shares, so they are always as old as these, and missing if these are missing. The note of `list_rules` says what they mean. A rule with 0 places can have a share above 0%, because of a branch that LLVM turned around.
- An answer has at most `listed_characters`, as in `list_rules`, and names the rule for `after`. If a new measurement ends between two parts, the order can change, so a rule can be missing or come twice.
- **No answer and no error names a program or a group.** Why a measurement failed is only in the log, which names the program.

**`vb run optimization ISA RUN/NAME --with-shares` switches it on,** for this optimization only:

- The first line of the log says it. The instructions, the list of tools and what the tools do all take it from `Optimization::shows_shares`, so they always fit together.
- With `--continue`, the option can be missing, and the log decides. `--continue --with-shares` is refused if the optimization started without it. Logs from before the option count as without.
- Another optimization of the same run chooses for itself, also with `--from`.
- The report and `vb breakdown` say in one sentence whether agents saw the shares.
- `vb prompt optimization ISA --with-shares` prints the instructions of such an optimization.

**When it is measured, and who sees it,** is [decided](decisions.md#harnesses-for-the-llm) (Q615 to Q618):

- It starts only if no submission waits for a thread and none is being measured. As soon as one does, it stops, also while it compiles the library functions. Only what is being compiled or run at that moment still ends, and a program can run until its own time limit. Until then, no build of LLVM starts.
- **After a stop, it goes on with the programs that are missing** (Q657), as long as the accepted rules and the build of LLVM are the same. The times of the others are kept in memory, also after a failure of the tool. The library functions are compiled again. If other rules are accepted, the measurement stops and starts again from the beginning. It also starts again after every new build of LLVM, for example for a submission (Q662). Such a build [can have more register classes](trust.md#rules-of-a-trial), which could change a program, so the shares would come from two compilers.
- After a failure, there are no numbers at all, also no old ones, and the answer says so until a later measurement works. If the tool fails, it is tried once more, and otherwise only after the next accepted change.
- The agent of the final report has neither `time_shares` nor `pattern_cycles`, only the two fields in `list_rules` (Q617, Q671).
- The shares are only in memory, and are measured again when an optimization continues.

**If a submission makes the programs slower,** its result shows the ten rules whose share changed most ([Q646](decisions.md#harnesses-for-the-llm)), in the field `changed_shares`:

- **Slower** means what [`accept`](#accepting-a-submission) means: the geometric mean of the cycles at `-O2` over all groups is above 1, calculated exactly, and no program failed and no library function is missing or at its limit. A required entry without a rule does not matter.
- Each line has a rule with its share before and with the submission. The largest change comes first, then the name decides. A rule that only one side has gets 0% on the other. If the submission replaces a rule by another one of the same name, it is one line that says so. Rules whose two shown shares are the same are left out. If no rule is left, the answer says that no share changed by 0.1 percentage points or more, and that `rewrite` and `combine` rules have no share.
- The tool measures the shares of both sides right after the normal measurement (`Optimization::changed_shares`), and the agent gets everything together (Q658). Programs of the accepted rules that are measured already do not run again. Those of the submission are not kept. If the shares are being measured in the background too, one waits for the other.
- If this fails, the agent gets the normal result at once, without the table. Only the log says why, and nobody tries it again.
- Ctrl-C does not stop these measurements, as the normal one, so the result is complete. A second Ctrl-C ends the program at once.
- The table is in the log with the result, so it is the same after a restart. Nothing is in the log before these measurements end. So if the program is killed in them, the whole submission is measured again.
- The answer has no code. The table names no program, but other parts of the same answer do, as always.

**What is trusted.** Nothing is decided with these numbers, and no proof depends on them. What is said [above](#where-the-time-goes) about wrong marks holds here too.

**How to test.** `cargo test -p programs --test measure shares::` compares the calculation with numbers calculated by hand. `cargo test -p harness --test optimization shares::` uses a stand-in for LLVM, whose programs have invented marks. It checks the texts, old and failed measurements, a submission that comes during a measurement, and looks for the names of programs and groups in each answer and error. `the_start_decides` has the option, `--continue`, `--from` and an old log. `cargo test -p runner --test swarm hears_of_the_shares` compares what agents hear with and without the option, and the practice of `vb run optimization` runs with both. The stand-in test also checks that only missing programs run again, that all run again after a new build of LLVM, and that other accepted rules end a measurement. For a slower submission, it checks the table and its order, also without the option, a replaced rule, a restart, a failure of the marked programs, a stop, and a measurement in the background at the same time.

**With a real compiler,** the ignored test `times_of_the_shares` in `crates/cli/src/share_times.rs` measures the accepted rules on RV32IM over the visible half and `tests/c`. It builds LLVM, and runs on the computer whose times count. It calls the parts of a measurement itself, so it does not test the harness around them. It checks that the cycles of the rules and those without a rule are all cycles, and that each name is an accepted rule. On 1 January 2027, with the 650 rules in `rules/rv32im/stage4-rv32im` and other work on the same computer:

- A measurement took 22 and 27 seconds, of which the library functions with marks took 1. Compiling and linking explain about half of the time, and running the programs less than a tenth. Nobody looked for the rest.
- The 20 slowest proofs took 50 and 57 seconds together without a measurement beside them, and 56 and 64 with one, three proofs at once. Each had an answer within its 60 seconds. So a measurement keeps its 4 threads (Q657). The longest proof took 22 seconds, so this says nothing about proofs that need nearly the whole limit.

##### The cycles of a pattern

**State: built, and there only with `--with-shares`, like `time_shares`.**

**What it does.** `pattern_cycles` shows agents and the orchestrator which share of the benchmark's cycles at `-O2` is spent now at the places where a pattern such as `(add _ (shl _ #_))` fits, and in how many groups. It needs no rule with this pattern. So it says how much a rule could save at most, before anybody works on it ([decided](decisions.md#harnesses-for-the-llm), Q428 to Q430 and Q585). It does not say what a rule will save.

**How it works:**

- **The compiler [says which operations each instruction calculates](#where-the-time-goes).** `Patterns` in `crates/harness/src/patterns.rs` keeps this from the last measurement of the shares, only for functions that ran. So an answer comes at once and has the same age, and there is none while the shares are unknown or failed.
- **Where a pattern fits** is decided by `Outline::places`, which uses the same comparison as `Outline::fits` for areas. An expression is put together from the recorded operations, at most as deep as the pattern. A pattern can have at most 4 operations inside each other, because the compiler does not look deeper to compare an expression with rules.
- **All operations of the pattern at all places** are collected for each function, and then the cycles of all instructions that calculate at least one of them. So each instruction counts once, also if places overlap. If one rule calculates the pattern and more, all its instructions count. If a pattern fits a place in several ways, the operations of all ways count.
- **`needed_elsewhere`** has the instructions that only calculate operations inside the pattern whose result something else needs too, or what is below such an operation (Q428). A new rule will usually not save them.
- **An offset of 0** counts only in the address of a load or store: `(load32 (add _ #_))` also fits a load whose address is not an addition. The compiler also lets a constant of 0 stand for a missing addition elsewhere. This is not counted, and `with_offset` is the only place that decides it.
- **Shares and groups** are calculated as for rules (Q430), with the same functions.

**What is not in the share:** everything [without a root](#where-the-time-goes), such as constants in a register of their own and copies, and jumps, calls and returns. If LLVM merges equal instructions of several places, they count for only one of them.

**0% does not always mean that a pattern is rare:**

- It is compared with the program just before instructions are chosen. LLVM or a `combine` rule can have replaced it before (Q585).
- LLVM often turns the condition of a branch around, so `(branch (lts _ _) _)` can find nothing where `(branch (ges _ _) _)` does.
- A load inside another operation never fits, because the compiler never uses one rule for both.

The description of the tool says all this. No answer and no error names a program or a group.

**What is trusted.** Nothing is decided with these numbers, and no proof depends on them. A wrong record of the compiler gives a wrong share, as said [above](#where-the-time-goes).

**How to test.** `cargo test -p harness --lib patterns` compares places and cycles with numbers calculated by hand, and `cargo test -p rules --test outline` the places of a pattern in one expression. `cargo test -p harness --test optimization shares::` uses the stand-in for LLVM and checks answers, errors, old and failed measurements. `operations_of_roots` uses a real compiler.

#### What needs care

- **Rules influence each other**, also in different areas. So the comparison is always with all rules accepted so far.
- **Rules can fit the benchmark too well.** Some programs stay hidden from the LLMs, and are used only for the final result.
- **Executed instructions are not time.** The simulator counts them exactly, so there is no noise. The benchmark should use the same costs of instructions as above.
- **Endless loops between a rule of the LLM and one of LLVM's.** LLVM's rules do not follow our costs. The same limit as in [Costs](#costs) stops combining, which is safe, and [our tests fail](decisions.md#combining-) (decided on 28 December 2026).
- **Cost of a call to a library function.** The ISA specification may give it. Otherwise it is [measured](decisions.md#combining-) (decided on 28 December 2026), but [this is only built if a run shows the need](decisions.md#built-only-if-a-run-shows-the-need).

### Both harnesses

#### Reports from agents

Both harnesses have `report_problem` (decided on 28 December 2026). A report has one of these kinds:

| Kind | Examples |
|---|---|
| Specification | An instruction's meaning looks wrong |
| Rule format | It cannot express a rule that the agent needs |
| Harness | A tool fails, an error message is confusing, a feature is missing |
| Areas | The division into areas gets in the way of a good idea. Only in the optimization harness (Q470) |
| General complaint | Not enough information, unclear instructions, or any idea for an improvement |
| Giving up | The agent cannot solve an entry, and says why |
| Too many values | The agent gives up an entry because every rule for it needs [more new values at once](decisions.md#legalization) than a rule for stack frames can have. Refused for an entry that is not in the section `frame`, because only these have the limit. The report of the run says that this limit is the reason, with the agent's text. |

- **The agent keeps working** after a report, except on an entry that it gives up.
- **A report changes nothing by itself**, neither the specification, nor the prover, nor a rule.
- The log links each report to the calls before it, so that people can see what happened.
- The prompts ask agents to report problems and complaints, even small ones.

**At the end of each run, the reports are grouped and summarized**: duplicates together, with how many agents reported each, and what could be improved. In the optimization harness, the agent that writes the final report does this, and its prompt says so. The selection harness has no orchestrator, so the agent that [runs it for the designer](next-steps.md#5-first-experiments) does it. All original reports stay in the log.

#### Intermediate steps

Decided on 29 December 2026. An agent can prove a rule in steps, from its first submission on. The tool proves each step, so a wrong one does no harm.

| Kind | What the agent gives | What the tool does |
|---|---|---|
| A step in between | An expression B | Proves "A equals B" and "B equals C" instead of "A equals C" |
| Cases | Conditions, such as constants below 0 and the others | Proves the rule for each, and that the cases cover everything |
| Helper fact | A statement with variables, and a condition if needed | Proves it for all values first. A later step names it and says which values to put in. The tool then assumes "if the condition holds, the fact holds", so a forgotten condition does no harm. A fact can only use facts that were proved before it. |
| Unknown value | A part of the expression, and facts about it | Replaces the part everywhere by a value about which only these facts are known. If the proof succeeds, it holds for the real value too. If not, the answer is "unknown" and never "wrong", because the example may be impossible. |

**The form** (30 December 2026, Q223, passed on by vb-advisor). The prover [proves and uses helper facts](prover.md#helper-facts-of-an-agent), and knows [`unknown` and `case`](prover.md#unknown-values-and-cases) and [`then`](prover.md#steps-in-between), which is built except below a case. `submit_rule` takes them, and stored proofs [have them](prover.md#proofs-with-steps). [Limits](#steps-in-a-submission) of their own are not built yet.

```
proof remu                       ; (remu $a $b) -> (sub $a (mul (divu $a $b) $b))
  fact division $x $y
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y) (remu $x $y)))
    with whole-numbers
  unknown $q (divu $a $b)
  unknown $r (remu $a $b)
  use division $a $b
```

- **Where:** in a second argument of `submit_rule`, `proofs`, as `proof RULE` blocks. The format of rule files stays as it is. Expressions are written as in [rules](rules.md).
- **The words** are `fact`, `if`, `use`, `unknown`, `case`, `then` for a step in between, and `with` for bits or whole numbers.
- **What a step can name:** the operands of the pattern, values between two instructions such as `$t`, the result `$dst`, and also `sp` before the rule and registers that never change, such as RISC-V's `x0` (30 December 2026, Q264, passed on by vb-advisor). Flags, memory, and numbers without 32 bits are not possible at first. That includes memory from before the rule (Q261). The answer then names what is missing.
- **The built-in facts about division** have the fixed names `divide-unsigned` and `divide-signed`, so that `use` can name them for other values (30 December 2026, Q260, passed on by vb-advisor). An agent's own fact cannot have such a name. The prompt lists them with their text.
- **A division by 0 or a shift by 32** means the value that the evaluator calculates. So every expression has a value, and a step can never prove too much. The instructions tell agents about it.
- **An unknown value** replaces a part of an expression wherever the solver shows that it is equal. Plain numbers stay (corrected on 30 December 2026, Q276, passed on by vb-advisor): the solver then knows more, and only true things. A number can also be the number of a register. With an unknown value, the built-in fact about division is not used by itself, because only the facts of the agent are known about it (Q276).
- **Cases** must cover everything, and the tool proves that. `case else` stands for all others. For now, there is no case inside a case, and no `unknown` or `case` inside a `fact`. Facts and the steps for all cases stand above the first `case`. If the condition of a case is about the result of an instruction, no case helps to show the requirements of instructions (Q276, 30 December 2026).
- **A stored proof** of such a rule has a third word, `steps`, and each step below it has its own.
- **Whole numbers** also learn "exclusive or" for one bit, and NOT for any width. [Built](prover.md#whole-numbers).

- **Bits or whole numbers:** the agent can choose for each step, and [the tool translates](decisions.md#a-fact-about-division). For this, the translation also learns shifts by constants, masks of the lowest bits, cutting out and extending bits, choices, and signed comparisons. [This translation is built](prover.md#whole-numbers). If whole numbers are not possible, the answer names the operation that prevents it, so that the agent can move it into a step of its own.
- **The agent never writes a question for the solver, and never the final claim.** The tool builds the claim from the rule, and checks that the steps together prove exactly this.
- **The answer names the step that failed, and why.**
- **[More details](decisions.md#steps-of-a-proof-in-a-submission)** were decided on 31 December 2026: the direction and place of `then`, the time for steps, and what `check` takes.
- **Limits** for the number of steps, their size, the time of each and the total time are settings. [The values](decisions.md#steps-of-a-proof-in-a-submission) (Q465) are four times the most steps and ten times the longest text of the three proofs that were measured, three times each on a computer with other work (31 December 2026):

  | Proof | Steps | Text | Time at most |
  |---|---|---|---|
  | `remu` | 2 | 147 bytes | 0.1 s |
  | `rems` | 12, and 4 cases | 529 bytes | 0.9 s |
  | The upper half of a 32-bit product | 9 | 784 bytes | 14.8 s, of it 0.4 s for each fact |

- **Tests without an LLM:**
  - The scripted client proves `remu` and `rems` with the built-in fact about division switched off, and the upper half of a 32-bit multiplication from four 16-bit ones.
  - Attacks: a wrong fact, facts that use each other in a circle, a fact whose condition is false, cases with a gap, steps that prove another rule, and an unknown value that hides a real mistake.
- **Which facts an agent sees,** and [a helper for slow proofs](decisions.md#facts-and-the-proof-helper): an agent sees the built-in facts and its own.
- **Afterwards,** Claude proposes a small run with a cheap model and a fixed budget: does an agent find the proof of `remu` without the built-in fact, and without the tool trying whole numbers?

##### Steps in a submission

**State: built,** except for what [is missing](#times-and-methods-are-only-in-the-log). The designer decided three points of it: `check` takes no steps (Q455), the argument is called `proofs` (Q456), and what other agents see (Q457).

- **The argument `proofs`** has one `proof RULE` block for each rule that needs steps. A block for a rule that is not in the submission, two blocks for one rule, or a mistake in a block refuse the submission before anything is proved, and the answer names the line. Without the argument, nothing changes.
- **A rule counts as proved only if the prover proved it with exactly these steps.** The log and [the file with the proofs](#the-file-with-the-proofs) have them. When a run continues or ends, each such rule is proved again with them.
- **If there is no proof,** the answer names the step and the reason, without [times and time limits](#times-and-methods-are-only-in-the-log). It says "wrong" only if the rule itself has an example, never because a step is wrong.
- **The same rule can come again** with other steps, and [every answer is compared](#the-state-of-a-run) with the earlier ones, with and without steps.
- **`work_list` with `facts`** lists the facts that the agent may see: the built-in ones, and those that were proved for its own submissions and for earlier attempts at its entries.
- **Another agent sees the rules of a submission, but not its steps,** nor what the answer says about them. A fact with the name of a hidden one works as if it were new, because each block has only its own facts.
- **Whoever takes over only some entries of a submission** sees only the steps and facts for the rules of these entries ([decided](decisions.md#facts-and-the-proof-helper), Q478), as the tool writes them, so without comments. The answer is hidden for the other rules with steps, and so is the name of a block that is for no submitted rule. An error is hidden completely, unless every step is visible, because it can be about each block. If the tool cannot read the blocks, all of them are hidden. Whoever takes over the entries of all its rules sees everything.
- **Existing limits hold:** the steps count for the 64 KiB of a submission. The limit of the solver counts for each fact, for each method again, and then for the rule. The question about the stack pointer proves the facts once more.
- **[Limits for the steps of each rule](decisions.md#steps-of-a-proof-in-a-submission)** (Q465): at most 64 steps and 8 KiB of text. Otherwise the submission is refused before anything is proved. All facts together get three times the solver's limit for a rule. If this time is over, the answer names the fact that was being proved, and says that the time was for all facts. All are settings: `rule_steps`, `rule_steps_bytes` and `fact_limits`. `vb prove` also gives facts three times its limit when it repeats a proof. Two details (Q499):
  - The question about the stack pointer has its own time limit, and its facts get three times that.
  - Each fact, each `use` inside a fact, each `use`, `unknown` and `then`, and each case counts as one step. The text is the block as the tool writes it, so comments do not count.
- **[`submit_change`](#the-state-of-an-optimization) of the optimization harness** takes `proofs` in the same form and with the same limits. A mistake there refuses the change before it gets a number. Different from the selection harness:
  - The steps are read from the line of the call each time that an optimization continues. If they cannot be read then, it does not continue, and names the line. No proof goes on without them.
  - The steps, the facts and what the answers say about them belong to the author of the submission: the agent that submitted it, or whoever took over its area in the round. An agent of a later round sees those of an idea that was handed to it, and nothing else of the old agent. The orchestrator and the agent of the final report only see that there were steps. `shows_steps_to` in `crates/harness/src/optimization.rs` decides it for all answers.
  - The facts of the selection run are in no list.
  - The prompt offers them, but [the practice run](decisions.md#details-of-the-optimization-harness) did not have them (Q396). `steps` in `BUILT` can leave out the text, `proofs` of `submit_change` and `facts` of `work_list`.
- **One text is not filtered,** in both harnesses: if the prover proves a fact that is false for the evaluator, it has a mistake, and the run ends for good. Every later call gets the reason, which shows the statement of the fact.
- **For a `select` rule, whole numbers only help in facts.** With `DIV`, `MUL` and `SUB` on RISC-V, no steps for `rems` were found that work within 60 seconds. The `rewrite` rule for `rems` takes less than a second.

#### Rules for the tool

- **Only the prover adds a rule.** No tool can skip it, and `--allow-unproved` is not available.
- **Errors must help.** They name the place in the rule. For a wrong rule they show the counterexample and the values after each instruction.
- **Text from outside is data.** Names and comments from an ISA specification must not be able to act as instructions to the LLM. The limits above hold even if they do.
- **Everything is logged:** each request, answer and proof, with the model and its version, tokens and time. A run can be stopped and continued.
- **A [budget](#budget-rate-limits-and-context) in tokens.** When it is used up, the tool stops and says what is missing.
- **Nothing is hidden.** The final report lists what is proved, unknown, given up and handled by a fallback, and all [reports from agents](#reports-from-agents).

#### Time of a trial

Measured on 28 December 2026, on a computer with 16 threads that was also running something else. One rule changed, 6 jobs, release build of LLVM with shared libraries.

| Part | RV32IM | ARM |
|---|---|---|
| Generate the target | 0.2 s | 12 s, almost all to derive the model |
| Rebuild, if only the rule table changes | 2.5 s | 2.4 s |
| Rebuild, if the rule needs a new pseudo-instruction | 14 s | 14 s |
| Compile Embench at two levels, from C | 6 s | |
| The same, from saved LLVM bitcode | 2.3 s | |
| Compile and run Embench, in the simulator and QEMU | 17 s | |

- `vb trial-rules` for all hand-written rules takes 3.3 to 3.7 s on RV32IM and 27 s on ARM (30 December 2026, three calls each, while other programs kept 22 to 28 threads busy). It uses one thread nearly all the time, and derives the model of the ISA in each call.
- A rebuild with a pseudo-instruction takes about 70 s of processor time. In the hand-written rules, 6 of 65 need one on RV32IM, and 40 of 82 on ARM, where comparisons pass a value in flags.
- The model of an ISA does not depend on the rules, so a server derives it once.
- Clang's own output does not depend on the rules either. A trial needs only `llc`, on saved bitcode. If the Clang of a build for trials writes the bitcode, it needs a library of rules too, because its target asks at the start which operations have a rule.

**`llc` reads the rules from a file for trials** (decided on 28 December 2026). One build then serves all workers at once, which matters more than the seconds. It should cost little speed, because the fixed C++ code already searches a table of rules at run time, and only reading the file is new. The final backend keeps compiled tables, and a test compares the output of both. Only [a separate trial build](decisions.md#harnesses-for-the-llm) can read rules from a file.

Rules with the same description [share one pseudo-instruction](instruction-selection.md#applying-rules), and each instruction has the number of its rule. This is built. All eight ISAs together have 180 rules with a pseudo-instruction, and 34 descriptions: ARM 46 and 10, RV32IM 8 and 2 (counted on 30 December 2026 in the generated files). For a trial, a rule with a description that LLVM was built with needs no new build. Otherwise LLVM must be built again, and `vb trial-rules` says so. [`compile`](#compiling-a-program) calls the same function. [The generator](generator.md#a-compiler-for-trials) explains the commands.

A rule with several instructions needs no pseudo-instruction, unless they pass a value in flags or a fixed register. The code makes a new virtual register for each value in between.

#### Connection to the LLM

Each harness has an MCP server of its own, and the command that starts it names which (decided on 28 December 2026), for example `vb mcp selection` or `vb mcp optimization`. Tools that both have share their code. The runner starts one server for each run, and all agents connect to it [over HTTP](decisions.md#harnesses-for-the-llm). Claude Code runs without any others. Tested with version 2.1.358 and a dummy server: the model then had only the server's tool.

```sh
claude -p "PROMPT" --mcp-config vb.json --strict-mcp-config \
  --tools "" --allowedTools "mcp__vb__*" --permission-mode dontAsk \
  --setting-sources "" --disable-slash-commands --system-prompt "..." \
  --autocompact 150000 --output-format stream-json --verbose \
  --include-partial-messages --settings '{"showThinkingSummaries": true}' \
  --model MODEL
```

- The runner starts it in an empty folder, through `setpriv --pdeathsig KILL`.
- It always starts with the default action for SIGINT, and with SIGINT not blocked. A program inherits both. A script that starts the runner in the background makes it ignore SIGINT, so an agent could miss that it should stop, and go on until SIGKILL without its last message.
- An agent gets only [a fixed list of environment variables](decisions.md#the-runner), without API keys. The runner sets some more: the time of the cache, waiting for rate limits, no `CLAUDE.md` and no automatic memory, no calls in the background, no updates of Claude Code, and no proxy for 127.0.0.1.
- [The small tests](#the-first-runs-with-a-real-llm) showed that summaries of the thinking arrive with `-p`, that SIGINT leads to a last message with the tokens, and that `--resume` works after it. **Not checked yet:** whether the summaries cost more tokens.

- These options limit what the LLM can reach. They do not make a rule correct, so the server refuses unproved rules, whoever calls it.
- They do not limit the server itself. Its tools must not accept paths of files.
- By default, Claude Code stops a call over HTTP after 5 minutes without an answer or a progress message, according to its documentation. So [the server](#the-server) reports progress.

Claude Code also runs the measurements (decided on 28 December 2026). Our own loop that calls an LLM's API would give full control of budget and logs, but is more code and paid API use. It can be considered later. The tools have one implementation without any LLM in it, so a script that submits rules can test them at no cost.

#### Prompts

The instructions for the agents are text files in `prompts/`, so that people can read and change them without reading Rust (decided on 28 December 2026):

| File | For | Step |
|---|---|---|
| `prompts/shared/` | What both harnesses need: the rule format with the examples, the texts of `find_instructions`, when rules for divisions are hardly ever used (only for an optimization), how to treat data, reports, the helpers that are missing, and the beginning of a first message. Built | 4, 6 |
| `prompts/selection/agent.md` | An agent of the selection harness: its task. The same for all agents and ISAs. `rule-format.md` has two sentences of the rule format that only this harness needs. Built | 4 |
| `prompts/selection/start.md`, `facts.md`, `handover.md`, `checked-rules.md`, `checked-rules-left-out.txt` | Its first message, with the ISA, the facts about it and its entries, the note of the agent before it, and the rules that the agents before it had only checked. Built | 4 |
| `prompts/selection/note.md`, `go-on.md` | Asks an agent for a short note, and tells one that was interrupted to go on. Built | 4 |
| `prompts/selection/compile/` | The description of the tool `compile` and of its arguments, and its answers while LLVM is built, while another call goes on, and after a failure or a wrong result. Built | 4 |
| `prompts/optimization/agent.md`, `orchestrator.md`, `report.md` | A subagent, the orchestrator, and the agent that writes the final report. `lists.md` explains the list of an area to the first two, `read-rules.md` explains rules to the last two, and `later-messages.md` tells all of them that messages during the work count too. No real run has used them | 6 |
| `prompts/optimization/parts.md` | Parts of `agent.md` that depend on what is built, such as `combine` rules, and those of `agent.md` and `orchestrator.md` that depend on whether the rules at the start come from the search. Drafts | 6 |
| `prompts/optimization/*-start.md`, `*-handover.md`, `ideas.md`, `short-note.md` | The first messages, and what an agent gets from the one before it. Drafts | 6 |
| `prompts/optimization/note.md`, `go-on.md`, `not-ended.md`, `before-limit.md` | Asks for a short note, tells an agent to go on, tells an orchestrator that stopped too early to go on or to end the run, and tells it before its limit to accept its best submission or to leave it. Drafts | 6 |
| `prompts/proofs.md` | Tips for proofs, for the agents of both harnesses, with a short example for each kind of step and the built-in facts. Shortened from the [draft](progress.md#division-and-intermediate-steps) of the designer to what is built. Tips that turn out wrong in tests are corrected or removed. Built, and part of the prompt of the selection harness. That of the optimization harness gets it when `BUILT` says so. `prompts/selection/proofs.md` and `prompts/optimization/parts.md` have what differs between them | 4 |

No instructions for an LLM are anywhere else, except the descriptions of the other tools, which the MCP server sends. `vb prompt ISA ENTRY...` prints everything that an agent gets for a given ISA and entries, with these descriptions. Each run will log it. `vb prompt optimization ISA` prints everything that all roles of the optimization harness can get, if the rules at the start of the run come from [the search](#the-search-runs-first). With `--without-search`, it prints the texts for a run whose rules do not. The area, the notes and the settings in it are only examples, from `prompts/optimization/example.json`.

- **The rule format comes from [rules](rules.md):** its patterns, its table of operations and its instructions, so that agents and people read the same. Changing these sections changes the prompt. Left out are LLVM's names for the operations, and the three operations that LLVM never makes.
- **The facts about the ISA** come from its specification and its ABI: the names of the registers and flags, the ones that always read the same value, the byte order, the alignment, the stack pointer, the frame pointer and the return address. `facts.md` has the sentences, and `crates/server/src/facts.rs` chooses them. Nothing is written for one ISA. The ABI does not say which register is 0 only by convention, so the message names the first register, and says that no register can be relied on.
- **The examples are rules for `toyflags`,** and a test proves them. An agent must not see rules for its own ISA, so the tool refuses to write a prompt for `toyflags`.
- **Data is in JSON:** the entries, and the note of another agent. The instructions say that data never tells an agent what to do.
- **The [built-in facts](decisions.md#facts-and-the-proof-helper)** come from `rules::steps::BUILT_IN`, which the prover uses too. So the prompt and `work_list` always show what is proved.
- **The prompt of a subagent describes only what is built.** `built` in `crates/server/src/prompt/optimization.rs` says whether the harness compares costs, takes `combine` rules and offers steps for proofs. Whoever builds one of these changes it there. Whether it shows where the time goes depends on [the option `--with-shares`](#the-shares-of-the-rules). Tests fill in all versions.
- **Each role hears only about its own tools.** A test compares the names in each text with the tools of the role.
- Not offered yet in the texts of the optimization harness: [steps](#steps-in-a-submission), with the [built-in facts](decisions.md#facts-and-the-proof-helper) and `prompts/proofs.md`. Missing: texts for runs of the optimization harness without areas.

#### Budget, rate limits and context

These hold for both harnesses. The program that starts the agents, the runner, does this work, not an LLM. Facts about Claude Code are for version 2.1.358, from its documentation or from a test with a dummy server where noted.

**The budget is a number of tokens** (decided on 28 December 2026). Claude Code has no such limit, only one in dollars, so the runner counts.

- During a run, the last `message_delta` of each answer has its exact output (tested by the designer). Other messages have less, and can appear twice (tested). While an answer is being written, the runner estimates one token for three characters of received output. It adds these estimates across all agents and stops them when the total reaches the budget.
- The final `result` message has the numbers of all models in `modelUsage`, including helper requests and subagents (tested). The runner corrects its count with it. For a continued session, the message may include earlier processes, so the runner compares it with the answers. The count never goes below what the messages of the answers said exactly: only estimates can be replaced by lower numbers. If the last message has less than the answers, the report says how often. After an error, `modelUsage` can be missing. Then the numbers in `usage` are used in the same way, which have no helper requests.
- **A summary of a long conversation counts at once, as an estimate** ([decided](decisions.md#the-runner), Q667). Claude Code reports its tokens only in the final `result`, and that was too late in a real run.
  - When Claude Code has written a summary, it prints a `system` message with the subtype `compact_boundary`. Its `compact_metadata` has the length of the conversation in tokens before (`pre_tokens`) and after (`post_tokens`), as real runs show. The runner counts the first as new input, at the full price, and the second as output. This counts for every limit, and is in the log (`estimated`, a part of `total`).
  - The final `result` replaces the estimate by the exact number, which can be higher or lower. If only the estimate took a group or place to its limit, its agent is stopped, and goes on in a new process when the exact number is below the limit. A stop of the whole run [stays](#the-runner), as after every estimate. The estimate does not help to decide whether the message includes earlier processes, because most of what a summary reads comes from the cache.
  - If no possible `result` comes, or only one without `modelUsage`, the estimate stays, also after `--continue`. A later `result` of the session replaces it only if it clearly includes that process.
  - If a length is missing or wrong, the run goes on. Then that length counts as 0, and the log says that the count is not exact, unless a `result` corrects it.
- **Tokens that cannot be counted stop the run for everybody,** because they would look like 0, and the budget would never stop anything. The error names the message. This is so for an answer or its beginning without `input_tokens`, a `message_delta` without `output_tokens`, an answer with tokens and without an ID, a successful `result` without `modelUsage`, and every field whose name has `token`, that the runner does not know, and that is not 0.
- The tokens are weighted (decided on 28 December 2026). With each call, the model reads the whole conversation again from a cache, at a tenth of the price of new input or less, depending on the model. Output costs several times as much as input. A plain sum would mostly count cache reads. The weights are settings, [with a value for each model](next-steps.md#costs-of-the-models), and the log has all five weights.

**A run never buys anything** ([decided](decisions.md#the-runner)). Before a start or continuation, and again after [the search](#the-search-runs-first), the runner calls `claude -p "/usage"` with the agents’ environment. The answer must come within 60 seconds, and Ctrl-C ends the wait. It needs the subscription line, and exactly one line each for `Current session:` and `Current week (all models):`. More lines of the form `Current week (NAME): N% used` may follow, such as the one for Fable since 30 December 2026. After the heading "What's contributing to your usage?", only the form of a line counts, and a tip can have any text ([decided](decisions.md#the-runner)). All forms are in `crates/runner/src/usage.rs`, from version 2.1.358. Text about extra usage or credits, unfamiliar text, a late answer, and command errors stop the run before any agent starts. The words "credit", "overage" and "extra usage" are refused in every line. The error names the line that is the reason, shows the answer, and asks the designer to check the account and turn extra usage off.

During work, the runner stops if a `rate_limit_event`, whatever its `status`, says that paid usage is on or in use, or that the account needs credits (`errorCode: credits_required`). The error shows the field.

| Field | What stops a run | Where the meaning is from |
| --- | --- | --- |
| `overageEnabled` | anything except `false` | The documentation of the Agent SDK for TypeScript: usage credits are switched on. It promises the field only for a warning about a limit. |
| `overageStatus` | anything except `rejected` | The documentation of the Agent SDK for Python: the status of paid usage, `allowed`, `allowed_warning` or `rejected`, which means that it is not available. |
| `rateLimitType` | `overage`, if `status` is not `rejected` | The same page: the limit that applies is the one of paid usage. |
| `overageInUse`, `isUsingOverage` | anything except `false` | Only the names in the program 2.1.358, where the first one is marked as internal. |

A field that is missing or `null` stops nothing.

- **Open:** nobody has seen the `/usage` answer or a rate-limit message from an account with paid usage on. A scripted client tests the accepted subscription answer and that unfamiliar answers stop the runner. A real answer with credits on is still needed to see how Claude Code describes that state.

**A rate limit only pauses a run** (decided on 28 December 2026). The runner saves its state, waits until the limit resets, and continues every agent.

- Claude Code can wait by itself with `CLAUDE_CODE_RETRY_WATCHDOG=1`, according to its documentation. Not tested yet.
- As a second line, the runner continues a stopped agent with `--resume` and its session, and gives all options again, because Claude Code does not save them. `rate_limit_event` messages contain the time of the reset (tested).
- Sessions must therefore be saved, so `--no-session-persistence` must not be used.
- Without a time of reset, one agent tries again every 15 minutes, and the others wait for its success. After 6 hours, the run stops, and can be continued.
- Waiting does not count as time or tokens. Proofs and benchmarks that are already running continue.

**Compaction** (decided on 28 December 2026). When a conversation gets long, Claude Code replaces it by a summary. For models with a context of 1 million tokens, it does so at about 367,000 by default, according to its documentation. That is probably too late here, although nothing was measured yet:

- Every call reads the whole conversation again. These agents make many short calls, so a long conversation uses up the budget even from the cache.
- Little is lost. The rules, results, counterexamples and notes are on the server, and an agent can ask for them again.

So the agents start with `--autocompact 150000`. The minimum is 100,000. For subagents, the definition in `--agents` has a setting of its own, `autoCompactWindow`, according to the documentation. A test then compares 100,000, 150,000, 250,000 and the default with the same token budget, and the best one stays. The instructions tell agents to write notes after each experiment, because they do not know when compaction comes.

**Haiku** costs five times more above 100,000 tokens, which is also the minimum of `--autocompact`. So [the runner replaces the agent](decisions.md#harnesses-for-the-llm) before that, after it has asked for a short note: at 80,000 tokens it asks, and at 90,000 it ends the agent without a note. The log has it when the runner asks (`too_long`). So another agent takes over even if the note never comes, and a continued run asks again. It only stops an agent between a result and the next request. So one answer, or one long result, can still go over these numbers.

## What is trusted

Only the [prover](prover.md) and what it trusts. The LLMs, the search, the prompts and the server's other tools are not: a mistake in them can waste time or lead to slow code, but not to a wrong rule. What the server must guarantee is that nothing except a proved rule is ever added. One small file does this, `crates/harness/src/proved.rs`: only a successful proof makes a `ProvedRule`, and the only function that changes the rules of a run takes nothing else. [Better rules for a finished run](#better-rules-for-a-finished-run) go into its log after the same proofs as when a run continues, in the same file. [What a proof depends on](trust.md#2-the-prover) lists it.

What `compile` shows is only tested, and proves nothing. [The library with the rules](trust.md#rules-of-a-trial) is code that the compiler runs, so only the tool writes it, from proved rules.

## How to test

**No full run while building the harnesses** (decided on 28 December 2026). An agent starts one only when the designer tells it to. Two kinds of tests replace them:

- **Without an LLM**, in `cargo test`: a scripted client plays the agent, with good, wrong and malformed submissions. It costs nothing and always gives the same result, so it covers most of the harness.
  `crates/server/tests/http.rs` is a client over HTTP. It calls every tool, reads the reasons of refusals, and tries no key, wrong keys, foreign headers, broken, deeply nested and huge messages, 100 calls of 25 agents at once, a call of 65 seconds, and closing the connection. It also has agents with two roles, which see and call only their own tools.
  `crates/harness/tests/scripted.rs` calls the tools without HTTP. Several agents complete `toymin` at the same time. Others send wrong, malformed and slow rules, change the log, kill the program, and continue the run from every line of its log. Others change an answer about the stack pointer in the log, in both directions and with other versions, change a rule in the log so that a wrong one was proved or a right one was wrong, or put a wrong rule into the log and the files: the run must end for good, and only the line of this rule in `ISA.proofs` may change. This also holds if the same rule comes again in another call or with another name, if the first answer is from the search, and if a `vb prove` is at work. Rules that may not move the stack pointer, or for which the time is over, cover nothing that needs it, and `tests/logs` has two logs of an older version. Every answer in the logs of these tests is searched for times and for the names of the methods, and one test asks for every kind of answer, also with proofs and questions that have no time. Afterwards, the prover checks all rules again. `crates/model/tests/meaning.rs` calculates the shown meaning of each instruction from its text alone, and compares it with the evaluator, for every ISA.
  `crates/harness/tests/compile` tests `compile` without LLVM: a script stands in for its build, Clang and the linker, and the program that it links is one for RV32IM. The tests cover new rules with and without a build, several calls at once, builds that fail, that somebody stops or deletes, a build of an earlier start, wrong results, crashes, endless programs, a register class that no rule needs, every kind of error, and that no answer has a path. The two minutes of `wait` are not tested, and the limit of a build only with one second and without LLVM, in `crates/harness/src/compiler.rs`. `real_llvm` in the same file does it with the real LLVM, Clang and simulator for `toymin`. It needs two builds of LLVM, so it only runs with `--ignored`. It compiles every program at both levels, and changes a rule without a build.
  `crates/harness/tests/search.rs` tests the search of a run, nearly always with a saved result with few rules. It cuts the log after every line, and kills the program while it searches and proves. Afterwards the run must have the same rules as without a stop. Other tests save wrong rules, rules that the generator refuses, and files of other versions, and give the proofs no time. One saves patterns that were not searched, and the report must name them. Others save rules for larger patterns that are right, wrong or late: they must be treated like all others. One test makes a real search for toyshort. Its rules must cover all 54 required entries.
  `crates/harness/tests/in_steps` tests submissions with steps: `remu` and `rems` with the built-in fact switched off, and the upper half of a 32-bit multiplication from four 16-bit ones, each also after a restart and at the end of the run. Others have a mistake in the form, change the steps in the log, or attack: a wrong fact, a circle, a fact whose condition is false, cases with a gap, steps for another rule, an unknown value that hides a mistake, very long and very deep blocks, strange characters and the name of a built-in fact. One looks for hidden facts in every answer to another agent. A test in `crates/server/src/prompt.rs` proves the examples in `prompts/proofs.md`.
  `crates/harness/tests/areas.rs` tests the [areas](#areas) alone: wrong lists, random lists, in which no left side may have two areas, who decides about each kind of change, and changes of the areas while a submission is proved.
  `crates/harness/tests/optimization.rs` tests [the state of an optimization](#the-state-of-an-optimization) on `toymin`. It submits changes without a note, outside of the area, that random inputs or only the proof find to be wrong, and that leave a required entry open. It looks for the notes, rules and results of one agent in all answers to another one. Two agents work at once with three threads. `optimization/in_steps.rs` looks for the steps of one agent in all answers to the others, the orchestrator and the agent of the final report, and tests false facts, new versions of a rule, take-overs and ideas of a later round. The test cuts the log after each step of a submission: afterwards each one must have the same result, and a new proof if it is right. `optimization/files.rs` tests [the final rules](#the-final-rules-of-an-optimization): each origin after several starts, a stop at every line of the end, files that cannot be written, and a contradiction in the files of several optimizations. Tests in `optimization.rs` itself change the areas, end the round, crash and contradict a proof in the middle of a step. `crates/cli/src/optimization/tests.rs` tests [the command](#starting-an-optimization): its options, and that it starts, continues and uses `--from` with a stand-in for LLVM and without programs.
  `crates/harness/tests/proofs.rs` tests [the file with the proofs](#the-file-with-the-proofs). In a run with rules from the search and from an agent, each origin must match the log, also if the log is cut after any of its lines. Another test kills the program while it replaces the files: the folder has rules with their proofs, or is missing. `takes_the_files_of_a_run` in `crates/cli/tests/generate.rs` gives the folder of a run to `vb generate` and `vb prove`, and then changes a rule, an origin and the proofs.
  `tests/attacks` in both crates has the first [attacks on the harness](decisions.md#attacks-on-the-harness): unproved rules, broken input, access, hidden programs (with invented names) and a submission of 50 slow proofs. They say what each attack tries. Many calls at once, stopping and continuing are in the other tests of the harness and the runner. `attacks/optimization.rs` in the crate `harness` attacks areas, notes, the orchestrator, limits and hidden programs in an optimization, and `swarm/attacks.rs` in the crate `runner` an orchestrator that starts agents without an end. A test that is ignored there is an attack that still succeeds, and says why. Nothing compares the time of answers about hidden programs yet. The attacks on facts, measurements, `accept` and the end of a round wait for those parts, and no test shows whether a real model follows an instruction in a note.
  `crates/runner/tests/swarm.rs` runs the runner with `claude.sh`, a program that pretends to be Claude Code. It prints prepared messages and calls real tools. The tests cover the budget and its raise, effort, crashes, stuck agents, rate limits, the limit in dollars, unknown ends, notes, the subscription check, false keys in the environment, Ctrl-C, also during a proof, and killing the runner with SIGKILL. `a_whole_run` has all of it in one run over HTTP: right and wrong rules, a proof that takes too long, a crash, a rate limit, a killed runner that continues, a used-up budget and the report.
  `crates/runner/tests/swarm/places.rs` has a small client that adds places during a round: while others work, more than there are workers, and when the last agent ends. It tests the limit of one place, limits that are too large, the budget, Ctrl-C and a rate limit while a place waits, and a crash of each agent. One test cuts the log after every line, and continues.

  Beside it, `at_once.rs` has rounds with several agents that are killed, stopped or cut at every line of the log. `reserve.rs` tests that only the report gets the reserve, a raise, a round for which too little is left, wrong numbers, and that no round works and no place is added during the report. `before_limit.rs` tests that the message comes once and at the right moment. `roles.rs` tests that only the orchestrator can start agents. `reserve.rs` and `before_limit.rs` also cut the log after every line.
  `crates/runner/tests/swarm/search.rs` tests runs that search first, with a saved result. Agents must get exactly what is left, also if the log was cut after any line before the first round, and with each setting. A wrong rule, Ctrl-C and a paid subscription must stop the run before any agent starts.
  **What this cannot show** is everything that only the real `claude` does: whether it accepts our options and connects to the server, the form of its messages, whether SIGINT leads to a last message with the tokens, whether `--resume` finds a session after that or after SIGKILL, and what a rate limit looks like. `claude.sh` does what the documentation says, or what was tested by hand.
- **With a real LLM**, few and small, as Rust tests marked `#[ignore]`. They use a cheap model, `toymin`, one or two entries, and a small fixed budget. They check the harness and not how good the LLM is: that the agent has only our tools and can use them, that only proved rules are added, that the budget stops it, and that a stopped run continues.
  Two are written, in `crates/runner/tests/swarm.rs`, and [both passed](#the-first-runs-with-a-real-llm): `a_small_run_with_haiku` and `haiku_continues_after_it_was_stopped`. The designer must allow each run. They refuse to start without `VB_REAL_LLM=yes`, so that `cargo test -- --ignored` cannot start them by accident. Set `VB_EFFORT` to the level the designer chose. `VB_CLAUDE` must be the full path of the program with the right version, such as `~/.local/share/claude/versions/VERSION`, because an update changes the link `claude`. Each process has a second limit of 10 cents. Their logs are beside those of other runs, in `$VB_RUNS/small-test-1` and `small-test-2`, and nothing deletes them. Starting one again continues its run, or only prints the report if it has ended. The logs of the first runs below do not name an effort level, so they cannot be continued.

### The first runs with a real LLM

On 30 December 2026, with the designer's permission. Haiku 5.5, `toymin`, Claude Code 2.1.358, one agent at a time. The coordinator read both logs completely.

| | `a_small_run_with_haiku` | `haiku_continues_after_it_was_stopped` |
|---|---|---|
| Entries | `add` and `sub`, both covered by a proved rule at the first attempt | `add`, not covered: every agent was stopped after its first calls, as planned |
| Agents | 2 | 24, each stopped once, continued in its session, and replaced after its note. The budget ended the last one before its note |
| Weighted tokens | 30,979 of 300,000 | 200,961 of 200,000 |
| Cost by Claude Code's own estimate | 0.31 cents | 2.01 cents |
| Time | 7 seconds | 109 seconds |
| Longest silence of an agent | 1.1 seconds | 2.1 seconds |

- **The tokens agree.** For complete answers, the runner's count was the same as Claude Code's last message each time. For 3 answers that SIGINT cut off, the runner had only an estimate, and took over the exact number.
- **After SIGINT,** the last message came within 1.4 seconds.
- **The cache lasts 5 minutes as set,** and agents share it: a new agent reads about 9,600 of its first 10,600 tokens from it.
- **The agents had only our six tools.** No call was refused.
- **Not shown:** entries that are difficult, several agents at once, a real rate limit, a long conversation, and any other model or ISA. Two easy entries say nothing about how good Haiku is.

The new tests for these runner changes use a scripted client. These two runs took place before the runner required an effort setting and checked `/usage` before starting. They do not show how those options or a second Ctrl-C work with real Claude Code.

### The practice run

On 30 December 2026, with the designer's permission (Q224). Haiku 5.5 with medium effort, `toymin`, four agents at once, at most ten entries for each. It tests the harness, and [its results do not count](next-steps.md#stages). The coordinator read what all eight agents thought, called and submitted.

**All 54 required entries are covered by proved rules, at the first attempt.** A compiler with these rules passed the machine-code tests of `toymin`: all 144 C programs and 38 Embench programs ran correctly in the simulator. This is the first complete rule set by an LLM. `toymin` is a small toy ISA that is similar to well-known ones, so this says little about real ISAs.

| | |
|---|---|
| Entries | 54 of 54 required ones, and 10 optional comparisons. The runner gave these out because they do not work before there are rules for branches. [Only optional entries for which the search finds an instruction](decisions.md#details-of-the-selection-harness) should be given out. This is being corrected |
| Rules | 72, and 48 of them would be enough. The hand-written file has 51 |
| Weighted tokens | 526,098 of 5,000,000 |
| Cost at API prices | 5.3 cents |
| Time | 100 seconds, and 23 to repeat all proofs at the end |
| Submissions | 10 of 16 accepted. Six were refused before any proof: names that existed already (3), rules for entries of others (2), a register written twice (1) |
| Wrong rules, proofs without an answer | None |
| Reports, wishes for a missing helper, use of induction | None |

**The code is almost as good as with the hand-written rules.** Both compilers are from the same version of the tool. The programs execute 3.9% more instructions (144 C programs) and 4.9% more (38 Embench programs), and are 4.1% and 5.0% larger. The worst one needs 15% more. Two limits: `toymin` has few instructions to choose from, and [the benchmarks do not support general claims yet](testing.md#benchmark-programs).

**What the log shows:**

- **42% of the tokens were not needed.** One agent wrote general rules for loads and stores, and they covered the frame entries of two other agents too. Both still wrote their own rules.
- **Three of eight agents wrote rules for entries of others.** `work_list` shows these entries too, and the prompt does not say clearly enough that they are not theirs. One agent sent 28 and then 26 rules in vain.
- **A refusal named only one of several names that existed already,** so one agent tried twice in vain.
- **Six rules that are never used stayed.** Their agent wanted to remove them, but the warning did not have the number that `remove_rule` needs.
- **An agent did not understand that it was finished.** Its rules were accepted, but the answer lists only entries whose state changed, and there were none.
- **Claude Code tells the agents its limit in dollars.** Five of eight wrote about a "tight" budget, and one skipped steps because of it. The limit is for the whole run, and is only a safety net.
- **Nobody submitted one entry at a time,** as the prompt says. Up to 16 rules together were accepted at once.
- **The 10 optional comparisons were given out by accident.** They were broken when the run started, because the branches had no rules yet, and nobody looked again before their agent started.

**Changed since then** ([decided](decisions.md#details-of-the-selection-harness) on 30 December 2026): the prompt, the answers and the order of the groups, for each of these points. No LLM has worked with the changes yet.

### The run with only the search

On 30 December 2026, as the designer ordered, without an LLM. The tool of [#88](https://github.com/jso8910/verified-backend/pull/88), 60 seconds for each proof. Lanai ran later, with main at 0bc896d4, because its search did not end with the older tool. Other work ran on the computer, so the times are too long.

| ISA | Rules | Required entries | Optional entries | Without an answer | Time | Of it, second proofs and choice |
|---|---|---|---|---|---|---|
| toyshort | 337 | 43 of 54 | 0 of 51 | 0 | 86 s | 29 s |
| toymin | 461 | 44 | 10 | 1 | 176 s | 57 s |
| toymixed | 767 | 50 | 17 | 0 | 740 s | 502 s |
| toyflags | 402 | 50 | 0 | 0 | 137 s | 44 s |
| RV32IM | 599 | 50 | 17 | 0 | 295 s | 83 s |
| OpenRISC | 381 | 50 | 23 | 8 | 593 s | 33 s |
| Lanai | 710 | 46 | 24 | 0 | 987 s | 619 s |

- **Every rule was proved twice, and none was wrong.** All seven runs ended normally, and each log is complete.
- **What stays open:** mostly storing and loading near the stack pointer and the frame pointer. On toyshort, also copies and additions with the stack pointer, and the return address. On toymin, also loading signed bytes and half-words, for which no one or two instructions fit. Nothing with three instructions was tried.
- **Rules for these entries were found, but not taken.** In these runs, [larger patterns](search.md#larger-patterns) were only counted. With them, five ISAs would have all 54 required entries, Lanai 50, and toymin 48. So a run [takes them now](decisions.md#the-search-inside-a-run) (Q310).
- **On Lanai, four more stay open:** `shl`, `shru` and `shrs` by any register, and `sext8`. The shifts need a mask first, because Lanai's distances above 31 are not defined, so two instructions are not enough. `sext8` would need only two, a shift left by 24 and one right. But Lanai shifts right with a negative distance, and the search did not try -24. It [will](decisions.md#the-search-inside-a-run).
- **Without an answer:** on OpenRISC, multiplying by certain constants with `MULI` and one addition or similar. On toymin, one rule for addresses, which the tool cannot prove for its relocations.
- **13 rules were left out,** 2 on toymixed and 11 on Lanai. They need a copy of a register that no rule makes. The answer is right, but finding the two on toymixed took most of the 502 seconds.
- **Checking many rules together is slow on toymixed,** about 20 seconds each time, and the run did it about 20 times (both estimated from the times and from samples of a running program). The time goes into the work list, where it explains which rule hides another one. A run with an LLM does this for each submission, so it is made faster before the first full one.
- **Not looked at:** between 6,004 and 56,653 sequences per ISA fit none of the constants that were tried, and about 30 million on Lanai. They were not compared. On Lanai, 154 instructions could not be read as a larger pattern, because they can read a flag without a known value (73), jump, but not to a label (71), or have other reasons.

**The rules of the search give a working compiler** (measured on 30 and 31 December 2026, main at `50d10126`), on all six fast ISAs. Everything that ran gives the right result: C programs, GCC's tests, random mixes, Embench and TACLeBench. Random inputs found no wrong rule.

- **Some hand-written rules were needed,** because entries were open then: 4 on toymin, 9 on toyshort and 2 on each of the others.
- **Compared with the hand-written rules,** programs need about as many cycles at `-O2` on four ISAs: 0 to 2% more on RV32IM, toyflags, toyshort and OpenRISC. On toymixed they need 10% more, and on toymin 12%. These are geometric means over 74 programs of Embench and TACLeBench (70 on the big-endian ISAs), with the hand-written rules for 32-bit loads and stores with an offset on both sides. So the rules of the search alone would be worse.
- **The probable reason** is that these runs did not take rules for loads and stores of 8 and 16 bits with an offset. Runs [take them now](decisions.md#the-search-inside-a-run). Nobody has measured it again.
- **Five tests of `mc` failed.** One was a mistake of the generator, corrected in [#99](https://github.com/jso8910/verified-backend/pull/99). The other four expect certain hand-written rules or an instruction for leading zeros, and will probably fail for the rules of an LLM too: `distances` and `opposite_branches` on toyshort, `opposite_branches` on RV32IM, `special_operations` on OpenRISC.
- **`check-rules` ends with an error on five ISAs,** because too few random inputs fit two to four rules for `bfxu` and `bfxs`. They are proved.
- **Several hundred rules do not make `llc` noticeably slower:** 0.95 to 1.09 times the time, on a busy computer.
- **The benchmark is only partly representative.** It fits small loops of embedded programs, and says little about other programs.

### The three small runs

On 30 December 2026, from 22:06 to 22:28, as the designer ordered (Q323), with [these settings](next-steps.md#stages). The coordinator read what every agent thought, called and submitted. Run 1 used the tool at eca8f2e3, and runs 2 and 3 at bbb705ae.

**Every entry that was given to an agent is covered by proved rules, each at the first attempt.** No required entry is left open in any of the three runs. No submitted rule was wrong, and each proof had an answer in time.

| | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| Model, ISA | Haiku 5.5, OpenRISC | Haiku 5.5, `toymin` | Opus 5.6, `toymin` |
| Search first | no | yes, 470 rules | yes, the same 470 |
| Entries that were open at the start, and are covered now | 54 of 54 | 21 of 21 | 21 of 21 |
| Agents | 5 | 4 | 4 |
| Submissions, of them accepted | 8, 7 | 9, 6 | 14, 12 |
| Rules by agents at the end | 44 | 19 | 37 |
| Weighted tokens, of 5,000,000 | 280,082 | 286,398 | 346,214 |
| Cost at API prices | 2.8 cents | 2.9 cents | 138 cents |
| Time from the first to the last line of the log | 30 s | 251 s | 612 s |

The times say little about the models: other work ran on the computer, and in runs 2 and 3 the search is included.

**Run 1: Haiku manages OpenRISC alone.** Five agents were enough for nine groups of entries. General rules for loads and stores covered three groups with stack frames, and optional comparisons, the ninth group, no longer needed an agent once the branches had rules. This is the first run with an LLM on a real ISA.

**Runs 2 and 3: both models fill all gaps of the search.** Of the 21 entries, 6 are required: loading signed bytes and half-words, and loads and stores of them far from the stack pointer or the frame pointer. The other 15 are optional. So Opus covers no entry that Haiku does not, for about 48 times the price. By [the rule for stage 4](next-steps.md#stages) (Q325), its model is Haiku.

**Opus's rules are shorter where many instructions are needed.** Instructions of the shortest rule for the general case, with rewrites counted in full:

| Entry | Haiku | Opus |
|---|---|---|
| `ctls` | 35 | 21 |
| `ctlz` | 32 | 21 |
| `bitreverse` | 31 | 27 |
| `cttz` | about 24 | 18 |
| `ctpop` | 21 | 19 |
| `bswap` | 9 | 9 |
| `select` on `eq` | 6 | 6 |
| `select` on `ltu`, and on `lts` | 5 | 5 |

Opus also wrote shorter rules for constants and zero in `select`, with 2 to 5 instructions, and Haiku wrote none. This matters more for [the optimization harness](#optimization-harness) than here.

**What the logs show:**

- **Four of the six refusals have the same reason:** a rule wrote the same name twice, such as `$t`. The prompt did not say that this is not allowed. Since 30 December 2026, after these runs, it does. The other two gave `LUI` an operand that it does not have. Each agent corrected its rule in the next try.
- **A warning is wrong.** In run 1, it said that eight plain rules such as `(load8u $a)` are never used, because the rules with an offset always come first. The agent tried to remove them, and the tool refused, rightly: they are needed if an offset does not fit in the instruction. The check behind the warning looks only at the pattern itself, and not at an address that is an addition with a large constant.
- **Six of the nine Haiku agents still wrote about a "tight" budget of 0.50 dollars,** although the prompt says that this limit is only a safety net. No Opus agent did, with its limit of 20 dollars.
- **Haiku asked `find_instructions` for operations by the names of entries,** such as `load8s`. Instructions are described with other names. The answer lists those, so this cost one short call each time.
- **Nobody reported a problem or missed a helper,** and nobody gave up an entry.

**What this does not show:**

- Each combination ran once. So it shows no difference between the models for certain.
- Nothing was compiled with the rules of runs 2 and 3. Those of run 1 were compiled later, on 31 December 2026: all programs of `mc` on OpenRISC gave the right results, among them `tests/c`. Two tests of the tool failed, because they expect optional instructions and branches of the hand-written rules (`special_operations` and `turned_branches`). Speed and size were not measured in any of the three.
- 26 optional entries of `toymin` stay open, such as `mul` and `divu`. No agent got them, [as decided](decisions.md#the-search-inside-a-run), and LLVM's own replacement is used. In run 1, all 51 optional ones stay open for the same reason, although the search finds instructions for 23 of them on OpenRISC.
- The search tries only one and two instructions.

### Four runs on `toymin` compared

On 30 December 2026, the designer also ordered two runs with Sonnet 5.6, with medium and with low effort, and a comparison of all four runs on `toymin`. They ran from 22:37 to 22:45, once each. The tool (bbb705ae), the 21 entries, the budget and the 470 rules of the search are the same in all four. Only what belongs to the model differs: its price, the weight of tokens from the cache, and for Haiku a limit for long conversations.

**All four cover all 21 entries. Opus's rules are clearly shorter for counting bits, and cost 48 times as much as Haiku's.**

| | Haiku 5.5, medium | Sonnet 5.6, low | Sonnet 5.6, medium | Opus 5.6, medium |
|---|---|---|---|---|
| Entries covered | 21 of 21 | 21 of 21 | 21 of 21 | 21 of 21 |
| Cost at API prices | **2.9 cents** | 33.9 cents | 41.4 cents | 138.5 cents |
| Weighted tokens | 286,398 | 169,325 | 206,744 | 346,214 |
| Submissions, of them refused | 9, 3 | 11, 0 | 11, 1 | 14, 2 |
| Rules by agents | 19 | 26 | 31 | 37 |
| Time of the whole run | 251 s | 232 s | 301 s | 613 s |
| Time while agents worked, with their proofs | 139 s | 97 s | 91 s | 376 s |
| Time of all answers of the model, added | 134 s | 81 s | 97 s | 348 s |

**Lengths and cycles.** On `toymin`, [every instruction costs one cycle](instruction-costs.md#toy-isas) (`toymin` has no processor), so both numbers are always the same. They come from the compiler's own choice of rules, with rewrites counted in full:

| Entry | Haiku, medium | Sonnet, low | Sonnet, medium | Opus, medium |
|---|---|---|---|---|
| `load8s`, `load16s` | 3 | 3 | 3 | 3 |
| the same, far from the stack or frame pointer (four entries) | 6 | 6 | 5 | 5 |
| `abs`, `cmps`, `cmpu` | 3 | 3 | 3 | 3 |
| `avgceilu` | 4 | 4 | 4 | 4 |
| `ctlz` | 32 | 32 | 32 | **21** |
| `ctlznz` | 32 | 32 | 32 | **19** |
| `cttz` | 24 | 24 | 24 | **18** |
| `cttznz` | 24 | 24 | 24 | **16** |
| `ctls` | 35 | 36 | 35 | **21** |
| `ctpop` | 21 | 21 | 21 | **19** |
| `bswap` | 9 | 9 | 9 | 9 |
| `bitreverse` | 31 | 30 | 30 | **27** |
| `select` on `eq` | 6 | 6 | 6 | 6 |
| `select` on `ltu`, on `lts` | 5 | 5 | 5 | 5 |
| **All 21 entries, added** | 267 | 267 | 262 | **205** |
| `select` with a constant or zero, 18 cases added | 120 | 113 | 89 | 88 |

- **Opus used another method for counting zeros:** it halves the range step by step, and looks up the last bits in a small table inside a constant. The other three fill the number with ones and count them, with the well-known masks. Between Haiku and Opus, this makes 52 of the 62 instructions.
- **More effort helped Sonnet only with special cases:** rules for constants in `select`, and far loads. For the general cases, both efforts gave the same lengths, except for one instruction in `ctls`. One run each can't show whether this holds in general.
- **Sonnet made the fewest mistakes.** Its only refusal was a rewrite that used `ctpop` before that had a rule. No Sonnet agent wrote a name twice, which was the reason for all four refusals of Haiku in runs 1 and 2.
- **Sonnet used the fewest tokens, but not the least money,** because a token of Haiku costs a twentieth.
- Neither Sonnet run had a wrong rule, a proof without an answer, or a report of a problem.

**What this does not show:** the limits of the three small runs hold here too. The added numbers count each entry once, but programs use some of them much more often than others, and no program was compiled. The 18 cases are `eq`, `ne`, `ltu`, `lts`, `gtu` and `gts`, each compared with 0, compared with 5, or with 0 as the second value; which ones to count was the coordinator's choice. The times also depend on other work on the computer, mostly those with proofs. The program that counted is not in the repository.

### Three real ISAs

On 31 December 2026, between 1:45 and 3:07, as the designer [ordered for stage 4](next-steps.md#stages): RV32IM, OpenRISC and Lanai, once each, with Haiku 5.5 at medium effort. The search came first, and agents got the entries that it left open. The tool was at 9923ac04. The coordinator read every call, every text of the agents and every rule.

**All 54 required entries are covered on all three ISAs, and nearly all optional ones.** Each run cost at most 11 cents. All rules are proved, but no program was compiled with them yet.

| | RV32IM | OpenRISC | Lanai |
|---|---|---|---|
| Required entries covered by the search alone, of 54 | 54 | 54 | 50 |
| Rules of the search | 614 | 393 | 732 |
| Open entries for agents | 34 | 28 | 31 |
| – required, solved | none open | none open | 4 of 4 |
| – optional, nothing fits, solved | 14 of 14 | 11 of 11 | 4 of 5 |
| – optional, only for certain numbers, solved | 20 of 20 | 16 of 17 | 15 of 22 |
| All entries covered in the end, of 105 | 105 | 104 | 97 |
| Agents | 6 | 5 | 7 |
| Submissions, of them accepted | 19, 12 | 16, 12 | 16, 13 |
| Rules by agents at the end | 36 | 75 | 34 |
| Proofs, of them without an answer | 1304, 0 | 939, 3 | 1594, 2 |
| Weighted tokens, of 5,000,000 | 533,279 | 659,703 | 1,027,620 |
| Cost at API prices | 5.3 cents | 6.6 cents | 10.3 cents |
| Time from the first to the last line of the log | 443 s | 1350 s | 1290 s |

**Do not compare the totals with [run 2](#the-three-small-runs).** There, agents got optional entries only if nothing fits. Here, they also got those that the search could solve only for certain numbers. The table shows both kinds separately.

**What stayed open:**

- **Lanai: `mul`, `mulhu`, `mulhs`, `divu`, `divs`, `remu` and `rems`.** Lanai has no instruction for them, and a rule cannot contain a loop.
- **Lanai: `bitreverse`.** The agent's rule has 31 instructions. The prover showed that its result is right, but not within 60 seconds that the assumptions of the proof do not contradict each other. So the rule does not count. This is a limit of the prover. [An example may answer this question](decisions.md#details-of-proofs) in the future (Q414, not built).
- **OpenRISC: `mulhs`.** The agents calculated it from `mulhu` with two corrections, and the prover ran out of time. Both asked for proof steps, which [are not built](prover.md).

**Lengths,** in instructions, for the general case:

| Entry | RV32IM | OpenRISC | Lanai |
|---|---|---|---|
| `bitreverse` | 31 | 30 | open |
| `addsats` | 12 | 11 | 4 |
| `rotl` | 4 | 2, by the search | 8 |
| `avgflooru` and the other three averages | 4 | 4 | 4 |

Where hand-written rules exist, the lengths are nearly always the same. On OpenRISC, `addsats` needs one instruction more than by hand, and `rotl` one less.

**What the logs show:**

- **Agents misunderstand the limit in dollars.** On OpenRISC and Lanai, every agent called it tight, and one on Lanai gave up multiplication and division partly for this reason, with 80% of the budget left. No agent used more than 6.2% of it.
- **Second attempts helped once, and not on Lanai.** On RV32IM, the only one was solved. On OpenRISC, the only one was not. On Lanai, none of eight was, for 22% of the tokens of that run. Seven of these have no fitting instruction at all.
- **Work was lost once.** An agent on Lanai was replaced because its conversation was too long. It had proved rules for `fshl` and `fshr` with `check`, but not submitted them, and its successor wrote them again.
- **48 of the 75 rules on OpenRISC do little:** they multiply by one power of two each, for the upper half of the result. An agent added them after `mulhs` had failed.
- **No agent used `compile`.**
- **Only a few rules were wrong or badly written:** of 14 refused submissions, two had a wrong rule, and four an error in the format. Four used a name that was taken, one had a rule for an entry of nobody, and three were not decided.

**Programs compiled with these rules** (4:00 and 5:00, without an LLM). These are geometric means over Embench and TACLeBench at `-O2`, compared with the hand-written rules. Below 1 is better:

| ISA | Programs | Cycles | Instructions | Size |
|---|---|---|---|---|
| RV32IM | 74 | 1.010 | 1.050 | 1.011 |
| OpenRISC | 70 | 0.950 | 0.959 | 1.008 |
| Lanai, one rule replaced | 70 | 1.047 | 1.050 | 0.999 |

- **No program gave a wrong result,** also not GCC's tests, the C tests and the libraries for small devices. At `-Os`, the means are nearly the same. Three tests of the tool failed, because they are written for the hand-written rules: `opposite_branches` on RV32IM, and `checks_before_operations` and `selection` on Lanai.
- **On Lanai, programs do not link with the rules of the run.** So one rule was replaced by the hand-written one for this table. The search chose `SLI` for the address of a symbol, and this instruction only reaches the lowest 2 MB. The memory of our test programs is above that. The rule was proved, because the proof assumed that an address fits, and the linker reports an error otherwise. So no program is wrong, but the compiler cannot be used with this memory. Since then, [a rule for an address must work for every 32-bit address](decisions.md#details-of-proofs) (Q420), so the prover refuses this one. The hand-written rules use two instructions, which reach every address, and LLVM's own backend for Lanai does the same in its usual setting. The run is not repeated. A new search without an LLM (31 December 2026) found two additions instead, `ADD_RI_HI` and `ADD_RI_LO`, which reach every address. With this rule, all 766 rules are proved again. Not tested yet: a compiler with it, and whether its programs link.

**What this does not show:**

- Each run happened once, and the times depend on other work on the computer.
- The benchmark is [only partly representative](decisions.md#test-programs): it is good for small loops.
- The search tries only one and two instructions, so longer rules come only from agents.

### ARM: the result of the search

On 31 December 2026, from 9:07 to 10:08, as the designer ordered (Q458). The run is `stage4-arm7tdmi`, with 60 seconds for each proof and 3,000 for each pattern. It stopped after its search, because it had found more than 200 rules for larger patterns and nobody had chosen what to do with them. No agent had started.

- **The search took 3,680 seconds.** Other programs ran at the same time.
- **For single operations, it proved 778 rules** for 229 of 288 patterns.
- **For larger patterns, it found 2,105 rules, and all are proved.** Nearly all are for a shift by one fixed distance inside another operation, such as `(add $a (shl $b 3))`.
- **46 candidates are undecided,** all because a proof reached its 60 seconds: 39 for `mul` by a constant, and 7 for `mins`, `maxs`, `minu`, `maxu`, `abds` and `abdu` with a constant. Each of these patterns has other rules that are proved. With 600 seconds for each pattern, [389 were undecided](search.md#sequences-of-two).
- No pattern was left out because of time. For `(eq $a #c)`, some instructions were tried with only four constants, which is a fixed limit of the search.

The search found nothing wrong with itself, so the run continued with all larger patterns and with agents.

### ARM: the result of the agents

The same run, from 10:15 to 10:46, with Haiku 5.5 at medium effort. The tool was at 9300ae3c. The coordinator read every call, every text of the agents and every rule.

**All 54 required entries are covered, and 44 of 51 optional ones.** The search alone had covered all required ones. All 3,033 rules are proved, but no program was compiled with them yet.

| | ARM7TDMI |
|---|---|
| Open entries for agents, all optional | 24 |
| – solved | 17 |
| Agents | 10 |
| Submissions, of them accepted | 23, 22 |
| Rules by agents | 150 |
| Proofs, of them without an answer | 6,088, 0 |
| Weighted tokens, of 5,000,000 | 1,683,555 |
| Cost at API prices | 16.8 cents |
| Time, without the pause after the search | 5,538 s |

- **Still open: `divu`, `divs`, `remu`, `rems`, `ctlznz`, `ctls` and `bitreverse`.** ARM7TDMI has no instruction for division, and a rule cannot contain a loop. The other three are possible: on OpenRISC, an agent wrote `bitreverse` with 30 instructions. Here, the agents mostly thought of rewrites, which cannot name values in between, or called the sequence too long.
- **Lengths** in instructions, for any registers: `avgfloors` and `avgceils` 3, `shlsatu` 4, `fshl`, `fshr`, `addsats`, `subsats` and `bswap` 5, `cmps` and `cmpu` 6, `shlsats` 7, `ctpop` 15, `ctlz` 24.
- **125 of the 150 rules are for one number each,** such as a division by 4. For `fshl` and `fshr`, 62 of them came before the general rule, and they need 2 instructions instead of 5. The 63 for `divu` and `remu` have no effect, because no rule covers any registers there.
- **It cost more than the other three runs, probably because of long answers.** `find_instructions` often answered with 14,000 to 57,000 characters on ARM, and `work_list` with 24,000 to 31,000. Five of the ten agents were replaced because their conversation was too long, the first after 27 seconds.
- **Second attempts solved 3 of 10 entries,** for 10% of the tokens: `bfxu`, `bfxs` and `cttznz`.
- **Work was lost once again:** an agent had proved a rule for `ctpop` with `check`, but its successor got no text of it and wrote it again.
- **One proof came near its limit:** `ctpop` took 41 and 45 of 60 seconds.
- **Agents again called the limit in dollars tight,** and one gave up `remu` partly for this reason, with most of the budget left.
- **Three submissions took 54 to 83 seconds, although their proofs took one second.** The reason is not known. The computer was short of memory during a part of this time, because of another test. No proof was lost.

[What the other three runs do not show](#three-real-isas) holds here too.

### The practice run of phase C

On 31 December 2026, 12:39 to 12:52, as [the designer ordered](progress.md#the-practice-run-of-phase-c), once. The first run of the [optimization harness](#starting-an-optimization) with a real LLM: OpenRISC, Haiku 5.5 with medium effort, one round, at most four agents at once. It started with the 44 rules of [the first small run](#the-three-small-runs). It tests the harness, and [its results do not count](decisions.md#details-of-the-optimization-harness). The coordinator read what all eight agents thought, called and submitted.

**The harness works from the start to the report.** Nothing crashed, no session was lost, the prover and random inputs never disagreed, and no program gave a wrong result in the measurements. The run ended by itself.

| | |
|---|---|
| Agents | 8: the orchestrator, six for areas, and one for the final report |
| Weighted tokens | 1,595,253 of 5,000,000 |
| Cost at API prices | About 16 cents, of at most 50 |
| Time | 12.3 minutes |
| Accepted | 6 submissions with 40 rules |
| Proved and measured, but not accepted | 5: four had almost no effect on the programs that count, and one made them slower |
| Refused | 5: no proof within 60 seconds (2), more than 5 questions at once (2), a wrong rule (1). Random inputs found the wrong one before anything used it |

**GCC's complete tests pass with the final rules:** all 5,797 programs give the right result in the simulator, at all four levels. This ran afterwards without an LLM, as decided, with main at `3f783ec6`.

**The programs need 69% fewer cycles and 22% fewer bytes at `-O2`** (at `-Os` 68% and 21%). These are geometric means over the groups of the visible half. **This does not show how good the tool is.** Nearly all of it comes from four rules for multiplication and division (65% fewer cycles). The rules at the start had none, so the compiler called library functions. The next best were the rules for comparisons as values and for `select` (6%), and for branches that compare with a constant (5%). Nobody compared the result with LLVM's own backend. The benchmark is also [only partly representative](decisions.md#test-programs), and good for small loops.

**What the log shows:**

- **All agents for areas and the orchestrator thought that money was scarce,** because Claude Code tells them its limit of $0.50. So the orchestrator gave each agent only 200,000 tokens instead of 400,000, and first left out an area. Only a third of the budget was used. [The better text](decisions.md#what-the-prompt-says) (Q415.1) is decided, but was not built yet.
- **Three of six agents ran out of these tokens.** At 80%, they hear that they must start no new idea. One then gave up a finished draft for bit fields and counting zeros, which had failed only because its note was missing. Another one lost a submission that was proved and measured, but not accepted yet.
- **`submit_change` failed 4 of 22 times because its note did not exist yet.** The agents sent it together with `write_notes`, or before.
- **Too many questions:** two submissions were refused for this, although one answer would have been enough for all of their rules. When the orchestrator answered such a question, its answers to the others got an error.
- **The refusal of `accept` does not say which programs count.** One agent made two of our own test programs better, which belong to no group, and did not understand the refusal. It reported this. The orchestrator sees reports only in `overview`, and did not react.
- **The last note of the orchestrator has a wrong claim:** it guesses that a rule set gave much gain that was slower and not accepted. The final report did not repeat this.
- **The final report took 22% of all tokens.** The answers of `overview` are long, and the conversation was condensed once. The report is careful and mostly right, but mixes up which rules were in which submission.
- **Slow steps:** two rules without a proof hold a submission for 2 minutes, and `accept` takes up to 38 seconds.

### The first real run: RV32IM

On 31 December 2026, 18:17 to 19:07, as [the designer ordered](progress.md#the-first-real-runs-of-the-optimization-harness), once. Haiku 5.5 with medium effort, three rounds, at most four agents at once. It started with the 650 rules of [stage 4](#three-real-isas) and ended with 920. The coordinator went through the log: every submission, every accepted or refused change, every error and all decisions of the orchestrator, but not every thought of each agent.

| Means over the groups of the visible half | Cycles `-O2` | Bytes `-Os` | Cycles `-Os` | Bytes `-O2` |
|---|---|---|---|---|
| The end, compared with the start | -1.9% | -1.9% | -1.9% | -2.2% |
| Start, divided by Clang | 1.13 | 1.18 | 1.12 | 1.19 |
| End, divided by Clang | 1.11 | 1.16 | 1.10 | 1.16 |

The comparison with Clang has 34 programs in 21 groups. The benchmark is [only partly representative](decisions.md#test-programs), and good for small loops. The agents saw the results of these programs, so only the hidden half can show how much of the gain is general.

- **No proved rule gave a wrong program:** not in the run, and not in GCC's complete tests with the final rules afterwards. All 5,677 programs that compile give the right result, in the simulator and in QEMU. One program that needs 128-bit floating point (`pr44942` at `-O0`) fails with another message than the one in our list. An older compiler with hand-written rules has the same message, so the list is out of date. In the file of these tests, `bswap_classic` was in another place than in the log. This changes nothing, because no other rule is for `bswap`.
- **Accepted:** 21 submissions with 271 new rules, of which one replaced an old rule. The most useful ones were `select` with a zero (0.9% fewer cycles) and rotations with bit fields (0.7%). The largest gain of one program was 27% fewer cycles, in SHA-256.
- **Not accepted:** 5 submissions were refused and 7 had no gain. The solver did not finish the proofs for division by a constant in 60 seconds. They would have helped little: LLVM already replaces such divisions with multiplications before our rules see them (checked afterwards with the compiler).
- **Cost:** 6.6 million weighted tokens of 12 million, so about 66 cents, with 43 agents in 48 minutes.

**What went wrong in the harness:**

- **Nobody wrote the final report.** One answer of `list_rules` had 106,000 characters for 611 of the 920 rules. Eight agents for the report asked for it one after the other, and each conversation became too long. This used up the 1 million tokens of the reserve. The list now has [a shorter limit](decisions.md#more-details-of-the-optimization-harness). The accepted rules are not affected. Three agents for areas lost their conversations the same way.
- **Each accepted change makes all waiting submissions be measured again.** One submission needed three calls of `accept` in seven minutes.
- **The orchestrator chose areas by the costs of instructions,** because no tool shows how often the programs use a rule. Two of its areas ended without a submission.
- It asked for more than the eight agents of a round seven times, and agents often guessed names of sample programs. The errors helped them.

### The second real run: OpenRISC

On 31 December 2026, 19:47 to 20:45, as [the designer ordered](progress.md#the-first-real-runs-of-the-optimization-harness), once, with the same model and settings. It started with the 468 rules of [stage 4](#three-real-isas) and ended with 623. The coordinator went through the log in the same way as for RV32IM.

| Means over the groups of the visible half | Cycles `-O2` | Bytes `-Os` | Cycles `-Os` | Bytes `-O2` |
|---|---|---|---|---|
| The end, compared with the start | -0.65% | -0.63% | -0.68% | -0.58% |
| Start, divided by GCC | 0.99 | 1.22 | 0.91 | 1.27 |
| End, divided by GCC | 0.99 | 1.22 | 0.90 | 1.27 |

The comparison with GCC has 32 programs in 21 groups. The same limits hold as for RV32IM: the agents saw the results of these programs, and the benchmark is [only partly representative](decisions.md#test-programs).

- **No proved rule gave a wrong program:** not in the run, and not in GCC's complete tests with the final rules afterwards. All 5,797 programs that compile give the right result, in the simulator and in QEMU.
- **Accepted:** 15 of 34 submissions, with 155 new rules. None replaced an old one. The most useful one adds the result of an unsigned comparison through the carry flag (0.4% fewer cycles). Several others change no benchmark program, and were accepted because each rule is cheaper than what it replaces.
- **Not accepted:** the rest was refused, not proved or had no gain. The solver again did not finish the proofs for division by a constant, and for the upper half of a product, which this ISA has no instruction for. The third round brought nothing.
- **Cost:** 5.4 million weighted tokens of 12 million, so about 54 cents, with 31 agents. Nine conversations became too long, and the next agent went on with a note each time. In all nine, answers about rules or submissions were the largest part.
- **The final report was written,** by the second agent that tried. It suggests one owner for everything about division by constants, and more time for its proofs. But LLVM already replaces unsigned ones, with about 20 instructions for `x / 10` on this ISA, so a cheaper upper half of a product could help more. Signed ones stay divisions here, because there is no general rule for `mulhs`.

**What went wrong in the harness:** no mistake that makes the next run useless. The orchestrator again asked for more agents than a round has (three times), and agents guessed names of sample programs (six times). The errors helped them. An area is opened without knowing whether programs use it, so some had no result: nobody sees yet how often a program uses a rule.

### The third real run: ARM

On 31 December 2026, 21:36 to 22:16, as [the designer ordered](progress.md#the-first-real-runs-of-the-optimization-harness), once, with the same model and settings. It started with the 3,033 rules of [stage 4](#three-real-isas) and ended with 3,051. The coordinator went through the log in the same way as for the other two. **It brought almost nothing, mostly because of the harness and not because of the rules that ARM already has.**

| Means over the groups of the visible half | Cycles `-O2` | Bytes `-Os` | Cycles `-Os` | Bytes `-O2` |
|---|---|---|---|---|
| The end, compared with the start | -0.10% | -0.02% | -0.10% | +0.01% |
| Start, divided by Clang | 1.23 | 1.38 | 1.22 | 1.35 |
| End, divided by Clang | 1.23 | 1.38 | 1.22 | 1.35 |

- **No proved rule gave a wrong program,** also not in GCC's complete tests with the final rules. All 5,787 programs that compile give the right result, in the simulator and in QEMU.
- **Accepted:** 1 of 8 submissions, with 18 new rules. They multiply by a constant such as 6 or 80 with two instructions. Of the others, four were proved and measured, but not accepted before their round ended (the best one: 0.04% fewer cycles). Two waited because of their costs, and one was outside of its area.
- **Cost:** 2.7 million weighted tokens of 12 million, so about 27 cents, with 18 agents. The orchestrator ended the run after two of three rounds, because most agents had stopped before they submitted anything.

**Why so little,** from the log:

1. **Long answers.** ARM has far more rules and forms of instructions than the other ISAs. `find_instructions` has no limit for its answer: one had 97,000 characters. `list_rules` shows up to 30,000, and agents called it 68 times. So a few questions filled a conversation.
2. **Small limits.** An area can use 400,000 tokens. But the orchestrator may choose less, and gave each area 150,000 or 200,000. On OpenRISC it always left the normal limit, and on RV32IM it chose 250,000 in the first round. 10 of the 12 areas ended at their limit.
3. **Long waits.** Five of the eight submissions took 4 to 15 minutes until their answer. The condition for this run, less than 2 minutes, had been measured with a single agent, and here four worked at once. So the measurement did not show what the run needed. After more than 5 minutes, an agent's conversation is also no longer in the cache: 270,000 tokens were written to it again, compared with 84,000 on OpenRISC and 39,000 on RV32IM.

[The second run on ARM](#the-fourth-real-run-arm-again) followed after corrections.

### The fourth real run: ARM again

On 1 January 2027, 1:33 to 6:42, as [the designer ordered](progress.md#the-second-run-on-arm-and-the-first-on-lanai), once, after [the corrections](decisions.md#more-details-of-the-optimization-harness) that the third run had shown to be necessary. Same model and settings, and the same 3,033 rules of [stage 4](#three-real-isas) at the start. It ended with 3,259. The coordinator went through the log in the same way as for the others. **The corrections worked:** it brought 2.37% instead of 0.10%.

| Means over the groups of the visible half | Cycles `-O2` | Bytes `-Os` | Cycles `-Os` | Bytes `-O2` |
|---|---|---|---|---|
| The end, compared with the start | -2.37% | -2.11% | -3.05% | -2.00% |

The comparison with Clang waits for the correction of the slow checks, because it has to generate a compiler too. The start is not exactly the start of the third run, because the generated compiler itself [has changed in between](decisions.md#llvms-other-steps). As in the other runs, the agents saw the results of these programs.

- **No proved rule gave a wrong program in the run.** GCC's complete tests passed with the final rules: all 5,787 programs that compile give the right result, in the simulator and in QEMU. They ran with the compiler of the run, which loads its rules from a library. Generating a new compiler with these rules takes hours, for the same reason as the slow checks below.
- **Accepted:** 20 of 29 submissions, with 231 new rules, of which 5 replaced old ones. Counting leading zeros with fewer instructions brought most (1.1% fewer cycles at `-O2`), then comparisons (0.5%), constants from two instructions instead of a load (0.3%) and saturating additions (0.2%).
- **Not accepted:** 6 were refused. One had wrong rules, which random inputs showed before any proof. In two, the solver did not finish in 60 seconds. One had the name of an existing rule, one was outside of its area, and one was too late for its round. Of the other three, one cost too much, one changed no program, and one was proved only when its agent had no tokens left.
- **Slower programs:** `lift` needs 11% more cycles at `-O2` since the new comparisons, and `sha` 0.9% more since offsets are split. Both were accepted, because the means got better. There is no limit for a single program yet. The cause in `lift`: the new rules compare two registers, and the agent added no form with a constant (`cmp r0, #5`). One function compares a value with 1 to 13. These constants now stay in registers, so it has 29 saves and reloads instead of 4.
- **Cost:** 5.8 million weighted tokens of 12 million, so about 58 cents, with 30 agents. All three rounds took place. The third had only one area, and brought nothing.

**What went wrong in the harness:**

- **Two checks took 73 and 200 minutes,** both for the same agent, each with 16 rules for constants. Nearly everything else waited, so 4.5 of the 5 hours are these two checks. The time goes into one question of [the work list](work-list.md). [A limit and a faster calculation](decisions.md#more-details-of-the-optimization-harness) follow (Q579, Q580).
- Without these two, the waits were shorter than in the third run, but still up to 9 minutes for a submission. Accepting a change makes all others be measured again.
- `vb` needed up to 11.4 GB of memory. The cause is not measured.
- Agents guessed the names of sample programs seven times, and the orchestrator asked for more than eight agents in a round. The errors helped them.

### The fifth real run: Lanai

On 1 January 2027, 7:06 to 10:15, as [the designer ordered](progress.md#the-second-run-on-arm-and-the-first-on-lanai), once. Same model and settings as on ARM, from the 766 rules of [stage 4](#three-real-isas), of which one had been replaced before ([Q420](decisions.md#more-details-of-the-optimization-harness)). It ended with 845. An agent read the complete log, with long answers shortened. **It brought little:** 0.19% fewer cycles.

| Means over the groups of the visible half | Cycles `-O2` | Bytes `-Os` | Cycles `-Os` | Bytes `-O2` |
|---|---|---|---|---|
| The end, compared with the start | -0.19% | -0.35% | -0.22% | -0.29% |
| The start, divided by Clang's Lanai backend | 1.36 | 1.07 | 1.38 | 1.05 |
| The end, divided by the same | 1.35 | 1.07 | 1.38 | 1.05 |
| Our hand-written rules, divided by the same | 1.29 | 1.07 | 1.31 | 1.06 |

- **No proved rule gave a wrong program.** GCC's complete tests passed with the final rules: all 5,792 programs that compile give the right result in the simulator. QEMU has no Lanai.
- **Accepted:** 8 of 13 submissions, with 79 new rules. Only five of the eight changed any program. Branches after an `and` brought most (0.15%).
- **Not accepted:** one had wrong rules, which random inputs showed before any proof. Two were outside of their area and were accepted later, after the orchestrator had changed it. One made programs larger, and one was still being checked when the round ended.
- **Cost:** 3.1 million weighted tokens of 12 million, so about 31 cents.

**Why the result is still slower than with our hand-written rules:** nearly all of it is one instruction, and the agents did not find it. For a `select`, the 74 rules of stage 4 and of this run use a conditional addition (`ADD_R_COND`), and the hand-written ones use `SEL`. Both cost the same in every number that the tool compares, so the search took the one that it found first. But the conditional addition overwrites one of its operands. If the program still needs this operand, LLVM has to copy it first. That this is the reason is likely, but not checked in the machine code. Measured on 1 January 2027, by writing `SEL` into all 74 rules (these are not proved):

| Divided by Clang's Lanai backend | Cycles `-O2` | Bytes `-Os` | Cycles `-Os` | Bytes `-O2` |
|---|---|---|---|---|
| The start, with `SEL` | 1.30 | 1.06 | 1.32 | 1.05 |
| The end, with `SEL` | 1.30 | 1.06 | 1.32 | 1.05 |

So this one choice is worth about 4% of the cycles, and the whole run brought 0.19%. [The order of rules](decisions.md#rules-that-change-less) will take this into account (Q591). Other causes that were tried are not it: no other group of rules makes a visible difference, and the long rules for special operations such as rotations cost about 1% on Lanai and nothing on RV32IM and OpenRISC.

**Why the run brought so little:**

- **Two areas worked on multiplications by constants, which cannot have an effect here.** Lanai has no instruction that multiplies. Without a rule for `mul` of any two registers, each multiplication becomes a call of a library function before rules are chosen. [The tool will warn about this](decisions.md#details-of-the-pass-for-combine-rules) (Q592). Three of the 13 submissions and 21% of the tokens went into this. The tool accepted the rules, and nothing told the agents.
- **The check of the carry flag stopped two good ideas:** loads that add two registers, and some selects. [A better check](decisions.md#what-llvm-asks-about-the-processor) is built (Q589).
- **Agents called areas finished although useful rules were missing.** A rotation by a constant takes 8 instructions, and 3 are enough. A load from a far address takes 3, and 2 are enough. Both new rules are proved, outside of the run.
- **The orchestrator started only two of eight possible agents in the second round,** and then ended the run. Several agents also saved tokens, because they took the "$1.2" that Claude Code shows them for their own budget. It is that of the whole run.

**The stop:** one submission stood in a search for rewrites that lead back to each other from 7:08 on, and everything waited. The coordinator stopped the run at 10:00 and continued it with [a limit for checks](decisions.md#more-details-of-the-optimization-harness) (Q579). The agent gave up before the limit was reached, so no result depends on it.

### Three models compared on RV32IM

Since 1 January 2027, 15:04, as [the designer ordered](progress.md#the-nine-runs-that-compare-three-models): two runs each with Haiku 5.5, Sonnet 5.6 and Opus 5.6, one after the other, each once. All start from the 650 rules of [stage 4](#three-real-isas), with the same version of the tool (`6b259f6`) and the same settings. All six have ended, and [there is no third run](decisions.md#runs-of-the-optimization-harness) (Q666).

Changes against the start, as means over the groups of the visible half:

| Run | Cycles `-O2` | Bytes `-Os` | Cycles `-Os` | Bytes `-O2` | Accepted | Rules at the end | Weighted tokens | Cost | Minutes |
|---|---|---|---|---|---|---|---|---|---|
| Haiku 1 | -1.71% | -1.44% | -1.69% | -1.31% | 11 of 21 | 763 | 2.68 million | $0.27 | 18 |
| Sonnet 1 | -5.78% | -4.49% | -5.04% | -4.81% | 55 of 118 | 1,017 | 5.67 million | $11.35 | 62 |
| Opus 1 | -7.14% | -6.39% | -6.29% | -6.90% | 50 of 127 | 941 | 11.69 million | $46.76 | 85 |
| Haiku 2 | -2.07% | -1.95% | -2.01% | -1.93% | 19 of 25 | 846 | 3.50 million | $0.35 | 28 |
| Sonnet 2 | -5.78% | -4.93% | -5.05% | -5.32% | 60 of 137 | 966 | 7.76 million | $15.53 | 78 |
| Opus 2 | -3.64% | -4.24% | -3.35% | -4.84% | 62 of 131 | 1,164 | 12.20 million | $48.81 | 117 |

- **No proved rule gave a wrong program.** After each of the six runs, GCC's complete tests ran with its final rules, in the simulator and in QEMU. One known program, `pr44942` at `-O0`, still has [another message than our list](#the-first-real-run-rv32im).
- **Haiku 1:** two submissions brought nearly everything, `select` with a zero in one arm and rotations by a constant. The orchestrator ended the run after two of three rounds, with 78% of the budget left.
- **Sonnet 1:** much of the gain comes from removing rules. Without `eq_select`, `ltu_select` and `lts_select`, which choose between two values with five or six instructions and no branch, programs need 3.8% fewer cycles at `-O2`. These rules are from stage 4, and no proof can show that they make programs slower. Haiku 1 and [the first real run](#the-first-real-run-rv32im) kept them. The orchestrator ended the run after two of three rounds, with 53% of the budget left, because the second round had brought much less.
- **Opus 1:** removing the same three `select` rules brought 3.8% fewer cycles at `-O2` here too, and came first. The largest gains from new rules were high products of signed numbers (0.8%), rotations by a constant (0.7%) and products with a mask of the sign (0.5%). All three rounds ran, and 97% of the budget was used. Removing seven rules of the start gives 58% of the gain in cycles, and the new rules alone bring 3.0% fewer cycles, about twice as much as in Sonnet 1. 33 of the 50 accepted submissions bring less than 0.02%. `accept` wrongly refused one cheaper rule, `bitreverse_rv`, because of [the mistake that Q637 corrects](decisions.md#runs-of-the-optimization-harness). This changes no result of a group.
- **Haiku 2:** most of the gain came from two submissions: shorter rules for a `select` with a zero (0.9%) and rotations by a constant (0.7%). It kept the three `select` rules that Sonnet 1 and Opus 1 removed, like Haiku 1. The two runs of Haiku differ by 0.4 percentage points in cycles at `-O2`.
- **Sonnet 2:** as many cycles saved as in Sonnet 1, and a little more size. It also removed `eq_select`, `ltu_select` and `lts_select`, and the same two rules for the signed minimum and maximum. All three rounds ran, but the first one brought nearly everything: 5.4% fewer cycles at `-O2`, and the other two together about 0.4%. 35% of the budget was left.
- **Opus 2:** about half of the gain of Opus 1, although more submissions were accepted. **It kept the three `select` rules that Opus 1 and both runs of Sonnet removed.** It has the most rules at the end, and 187 of them are `rewrite` rules (7 in Opus 1). Of the accepted submissions, the 19 of the third round together bring only 0.02% fewer cycles at `-O2`. Two rules also cost gain: a product with a mask of the sign (0.5%) was proved and measured, but its agent's tokens ended before it was accepted, and a rule for high products has only one order of the operands (0.8% in Opus 1). The third round cost $13.18. The run ended because its budget was used up, at 101.7%, so it cost $48.81 instead of at most $48: Claude Code reports the tokens for shortening a conversation only when an agent ends, and the runner counted about 675,000 weighted tokens of the last agent at once ([Q667](decisions.md#the-runner)). The log has no normal end for this reason, but all rules were proved again and the files are complete.
- **The means of two runs,** in cycles at `-O2` and bytes at `-Os`: Haiku -1.89% and -1.70%, Sonnet -5.78% and -4.71%, Opus -5.41% and -5.32%. Two runs are few: those of Opus differ by 3.5 percentage points, and the largest cause is probably one decision, whether to remove three rules. The effects of rules depend on each other, so nobody can add them up exactly.

#### The same runs on the hidden half

Measured once, on 2 January 2027, 0:32 to 0:36, as [the designer ordered](progress.md#the-measurement-of-the-hidden-half), with the compiler version of the runs and no LLM. Every program of the hidden half compiled and gave the right result with all seven sets of rules. The command shows only means with three digits ([why](decisions.md#test-programs)), and [its log](hidden-half-measurements.txt) has the hash of each set.

| Run | Cycles `-O2` | Bytes `-Os` | Cycles `-Os` | Bytes `-O2` |
|---|---|---|---|---|
| Haiku 1 | -0.7% | -0.6% | -0.8% | -0.5% |
| Sonnet 1 | -3.3% | -4.5% | -3.2% | -4.2% |
| Opus 1 | -3.6% | -5.5% | -3.5% | -5.1% |
| Haiku 2 | -1.0% | -1.4% | -1.2% | -1.2% |
| Sonnet 2 | -3.2% | -4.6% | -3.0% | -4.3% |
| Opus 2 | -2.4% | -3.5% | -2.4% | -3.3% |

These are means over all hidden groups. For cycles at `-O2` and bytes at `-Os`, integer and floating-point groups alone:

| Run | Integer, cycles | Integer, bytes | Floating point, cycles | Floating point, bytes |
|---|---|---|---|---|
| Haiku 1 | -0.6% | -0.4% | -0.7% | -1.2% |
| Sonnet 1 | -3.3% | -3.7% | -3.5% | -7.6% |
| Opus 1 | -3.6% | -4.5% | -3.9% | -9.5% |
| Haiku 2 | -0.9% | -1.1% | -1.0% | -2.6% |
| Sonnet 2 | -3.0% | -3.6% | -3.8% | -8.7% |
| Opus 2 | -2.2% | -2.5% | -3.2% | -7.6% |

- **Programs that the agents never saw get better too, but less.** In cycles at `-O2`, a bit more than half of the gain is left for Sonnet and Opus, and less than half for Haiku. In bytes at `-Os`, nearly all of it is left for Sonnet, and about 85% for Opus.
- **Why it is less is not known.** The agents worked on the visible half, so their rules can fit it better. But the two halves also have different programs, which can differ in how much there is to gain. This measurement cannot tell these apart.
- **The means of two runs,** in cycles at `-O2` and bytes at `-Os`: Haiku about -0.9% and -1.0%, Sonnet -3.3% and -4.6%, Opus -3.0% and -4.5%. So Sonnet and Opus are equally good here too, and both are clearly better than Haiku. The order is the same as on the visible half in cycles.
- **What the numbers may be used for:** only to choose the model (Q627). Nobody changes the tool or a prompt because of them. **The price:** the choice of the model now depends a little on the hidden half, so for this choice it is no longer unseen. These are not final results.

## Experiment: areas or a message board

Which one finds better rules is a question of its own, and worth a section if this project becomes a paper or an article. It is not clear in advance: a board spreads good ideas, but all agents may follow the first one, and separate agents may find more different ones.

- **Compare** four settings: areas, board, both, and neither. Same ISA, model, prompts and budget in tokens.
  - Without areas, all agents get the same text, and the orchestrator only decides how many there are and when a round ends ([decided](decisions.md#the-message-board), Q486).
- **Rounds** are a second question: one long round, or several short ones with the same total budget.
- **Repeat** each one several times, because results vary, and on more than one ISA.
- **Measure** executed instructions and size of programs that the agents never saw, the tokens used, how many different rules were accepted, how many submissions repeated an earlier one, and how often accepting failed because a rule had changed.
- **Decide** the settings, programs and measurements before the first run, and report all runs.
