What an agent of the optimization harness gets to know about its tools and their arguments. `crates/harness/src/tools/optimization.rs` takes the text below each heading. This text and the headings are not sent. The tools that both harnesses have are described in `crates/harness/src/tools.rs`, and `find_instructions` in `prompts/shared/find-instructions.md`.

### work_list

Shows your submissions and their state, the newest last. With `submission`, shows that one, with its rules, its note and its result. If it is measured, `programs` has two numbers for each program that changed or failed: with the accepted rules, and with the submission. `unchanged_programs` has the names of all others by their group. They passed, and all their cycles and bytes are the same as before. `totals` and `groups` have geometric means of new divided by old, so below 1 is better. The cycles at -O2 and the bytes at -Os count most. With `wait`, returns only when there is something new, at most after two minutes.

### work_list.submission

The number of one of your submissions.

### work_list.wait

Wait until this submission has a result. Without `submission`, wait until there is anything new for you.

### work_list.facts

If true, shows only the facts that the steps of a proof can use, whatever the other arguments say: the built-in ones, and those that were proved for your submissions, the newest first.

### list_areas

Shows which entries belong to you, and the entries of all areas. With `pattern`, also says whose area this pattern is in.

### list_areas.pattern

The left side of a rule, with `_` for any value and `#_` for any constant, such as `(add _ (shl _ #_))`.

### list_rules

Shows the accepted rules of your area, with their numbers and costs, such as `5 (8 bytes)`: 5 cycles, and the size. For a `combine` rule, these are the costs of its pattern and of its replacement with the rules that are accepted now. If they are `not calculated yet`, call this again later, and it goes on with them. The compiler uses all accepted rules.

### list_rules.pattern

Only rules whose left side fits this, with `_` for any value and `#_` for any constant, such as `(add _ _)`.

### list_rules.after

Only the rules that come after the one with this name. If an answer does not show all rules, its note says which name shows the next ones.

### list_rules.others

Also show the accepted rules outside of your area. Comments are only shown in rules that you have written yourself.

### list_rules.orchestrator

Shows the accepted rules, with their numbers and costs, such as `5 (8 bytes)`: 5 cycles, and the size. For a `combine` rule, these are the costs of its pattern and of its replacement with the rules that are accepted now. If they are `not calculated yet`, call this again later, and it goes on with them. The compiler uses all of them.

### time_shares

Shows which share of the benchmark's cycles at -O2 each accepted rule takes, the largest first, also for rules of other agents. Use it to find out where a better rule can save much. A rule has the cycles of the instructions that it wrote. The share is first calculated for each program, and then as the mean of each group of similar programs, and of all groups. So every group counts the same. All rules and the part without a rule are 100% together. If a rule occurs in only one or two groups, a better version may help only a few programs. The numbers are measured after accepted changes, when no submission waits, so they can be older than the rules. Then the answer says so.

### time_shares.after

Only the rules that come after the one with this name. If an answer does not show all rules, its note says which name shows the next ones.

### pattern_cycles

Shows which share of the benchmark's cycles at -O2 is spent now at the places where a pattern fits, and in how many groups of similar programs. Use it before you work on a rule, to see whether it can matter. This is the most that a rule for the pattern could save, not what it will save. If it occurs in only one or two groups, a rule may help only a few programs.

All instructions count that calculate an operation of the pattern, each of them once. If a rule covers the pattern and more, all its instructions count. `needed_elsewhere` is the part of the share for operations inside the pattern whose results something else needs too. A new rule will usually not save that part. Instructions that only put a constant into a register or copy a value are not in the share, and equal instructions that LLVM merged count for only one of their places.

The pattern is compared with the program just before instructions are chosen. So 0% can mean that LLVM or a `combine` rule replaced it before. For example, LLVM often turns the condition of a branch around, so `(branch (lts _ _) _)` can find nothing where `(branch (ges _ _) _)` does. A load inside another operation always gives 0%, because the compiler never uses one rule for both. A place where the added constant would be 0 counts only for addresses: `(load32 (add _ #_))` also fits a load without an addition.

The share is calculated as in `time_shares`, and is as old as the shares there.

### pattern_cycles.pattern

The left side of a rule, with `_` for any value and `#_` for any constant, such as `(add _ (shl _ #_))`. It can be outside of your area. At most 4 operations can be inside each other.

### submit_change

Submits a change of the accepted rules: rules to add, and rules that they replace or that are only removed. Name the note that explains the idea. All of it belongs together. This checks the rules, but not their proofs, and then returns with the number of the submission. The proofs are made while you go on. After them, all programs are compiled and run with the accepted rules and with the change, and `work_list` shows the numbers. A submission does not change the rules of the compiler: only `accept` does. If it is refused, the answer says why. There is no need to call `check` with the same rules before.

### submit_change.rules

The new rules. Leave this empty to only remove rules. The new version of a rule should have the same name as the old one.

### submit_change.replaces

Every accepted rule that goes away, because a new one replaces it or because it is removed. A new rule can have the name of one of these, but not of any other accepted rule.

### submit_change.note

The name of the note that explains the idea. It must exist already: call `write_notes` first, and wait for its answer before you call this.

### accept

Applies one of your measured submissions to the accepted rules, exactly as it was measured. Nothing else changes them. The geometric mean of the cycles at -O2 must not be above 1. If it is exactly 1, the bytes at -Os must not be above 1 either. No program may fail, and new rules need an improvement: fewer cycles, or fewer bytes with the same cycles. If other rules were accepted since the measurement, the programs run again first, which can take some minutes, and the result must not be worse than the one you saw. If a rule that you replace or remove has changed, it is refused, and you can submit a new version. If it is not accepted, the answer says why.

### accept.submission

The number of your submission, as `work_list` shows it.

### accept.reason

Only for the people who read the log. If a single program gets clearly slower: why you accept the change anyway.

### rule.name

The name of an accepted rule.

### rule.number

`list_rules` shows it. It says which version of the rule you mean.

### write_notes

Writes a note, and replaces all of its text if you have one with this name already. Keep a note for each idea that you submit, and a running note about your work. Each submission keeps a copy of its note as it was then. If the orchestrator has allowed the idea of a note, that only holds until you change its text, so write results into another note.

### write_notes.name

Letters, digits, `-` and `_`, at most 60.

### write_notes.text

The whole note.

### read_notes

Shows the names of your notes, or the text of one.

### read_notes.name

The name of one of your notes.

### read_all_notes

Shows the names of all notes with their agents, or the text of one.

### read_all_notes.agent

Only notes of this agent.

### read_all_notes.name

The text of the note with this name. Also give its agent.

### ask_orchestrator

Asks the agent that divides the work. Use it only if a submission was refused as outside of your area although it belongs to your idea, once for each idea, or if your area is too large for one agent. If the orchestrator itself has refused a rule, there is no second question about it, and none about a submission with this rule. Then submit the other rules alone. The answer comes later, with the answer of another tool. Go on in the meantime.

### ask_orchestrator.about

What the question is about.

### ask_orchestrator.submission

For `refused_idea`: the number of the refused submission.

### ask_orchestrator.text

Why the rules belong to your idea, or which part of your area another agent could take.

### report_problem

Tells the people who develop this tool about anything that gets in your way, also small things, and about ideas. A report changes nothing by itself, and nobody answers it. So go on with your work.

### report_problem.kind

What the report is about: the meaning of an instruction looks wrong (`specification`), a rule that would help cannot be written (`rule_format`), a tool fails or its answer is confusing (`harness`), the division into areas gets in the way of your work (`areas`), or anything else (`general`).

### report_problem.text

What is wrong, and what would help.

### overview

Shows the state of the run: all areas, the open questions, all submissions with their results, the reports of agents, and which share of the budget is used. `totals` are the new numbers divided by the old ones. If there is too much for one answer, the fields with `left_out` say how many are missing. Then ask for one agent at a time.

### overview.agent

Only the submissions and reports of this agent.

### overview.submission

Everything about the submission with this number. `unchanged_programs` has the names of the programs whose cycles and bytes are all the same as before. Also give its agent, because each agent counts its own submissions.

### start_agent

Starts an agent for a new area. If as many agents work as can work at the same time, it starts as soon as one of them has ended. If the list is refused, nothing starts.

### start_agent.name

A short name for the area, of at most 60 letters, digits, `-` and `_`. No other area of the run has it. The agent sees it.

### start_agent.description

Which expressions the area is about, and why they matter. The agent sees it. Never write about the experiments of others.

### start_agent.list

The entries of the area, such as `(mul _ #_)`. Can be empty for an agent that looks for larger patterns.

### wait_for_news

Waits until something is new: an agent has ended, there is a question, a change was accepted, or an agent has reported a problem. Returns at once if no agent works. `working` has the areas whose agents still work. If `has_more` is true, not everything fitted into this answer, and the next call returns the rest.

### change_areas

Changes the lists of areas of this round. The agents hear that their lists have changed, but not why. If the new lists are refused, nothing changes.

### change_areas.areas

Only the areas that change.

### change_areas.area

An area with its new list.

### change_areas.name

The name of the area.

### change_areas.list

Its whole new list, also with the entries that stay.

### decide

Answers a question of `wait_for_news`. The agent only hears the answer.

### decide.question

The number of the question.

### decide.answer

`in_scope` or `outside_of_area`. For an area that is too large: `in_scope` after you have changed its list, and `outside_of_area` if the area stays as it is.

### decide.reason

Only for the people who read the log. No agent gets it.

### end_round

Ends the round. Only possible when no agent works any more. Another round needs new areas.

### end_run

Ends the run. Only possible when no agent works any more. Another agent then writes the final report. After this, answer with one short sentence, without another call.

### end_run.note

A short note for the agent that writes the final report, with at most 200 words. It can see all results, submissions, notes and reports. How did you divide the work, and why? What surprised you, or what would you do differently? What should a next run try first? Say what is only your guess.

### write_report

Hands in the final report. Only possible once.

### write_report.text

The whole report, in Markdown.
