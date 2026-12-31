What an agent of the optimization harness gets to know about its tools and their arguments. `crates/harness/src/tools/optimization.rs` takes the text below each heading. This text and the headings are not sent. The tools that both harnesses have are described in `crates/harness/src/tools.rs`.

### work_list

Shows your submissions and their state, the newest last. With `submission`, shows that one, with its rules, its note and its result. If it is measured, `programs` has two numbers for each program: with the accepted rules, and with the submission. `totals` and `groups` have geometric means of new divided by old, so below 1 is better. The cycles at -O2 and the bytes at -Os count most. With `wait`, returns only when there is something new, at most after two minutes.

### work_list.submission

The number of one of your submissions.

### work_list.wait

Wait until this submission has a result. Without `submission`, wait until there is anything new for you.

### list_areas

Shows which entries belong to you, and the entries of all areas. With `pattern`, also says whose area this pattern is in.

### list_areas.pattern

The left side of a rule, with `_` for any value and `#_` for any constant, such as `(add _ (shl _ #_))`.

### list_rules

Shows the accepted rules of your area, with their numbers and costs, such as `5 (8 bytes)`: 5 cycles, and the size. The compiler uses all accepted rules.

### list_rules.pattern

Only rules whose left side fits this, with `_` for any value and `#_` for any constant, such as `(add _ _)`.

### list_rules.others

Also show the accepted rules outside of your area.

### list_rules.orchestrator

Shows the accepted rules, with their numbers and costs, such as `5 (8 bytes)`: 5 cycles, and the size. The compiler uses all of them.

### submit_change

Submits a change of the accepted rules: rules to add, and rules that they replace or that are only removed. Name the note that explains the idea. All of it belongs together. This checks the rules, but not their proofs, and then returns with the number of the submission. The proofs are made while you go on. After them, all programs are compiled and run with the accepted rules and with the change, and `work_list` shows the numbers. A submission does not change the rules of the compiler: only `accept` does. If it is refused, the answer says why. There is no need to call `check` with the same rules before.

### submit_change.rules

The new rules. Leave this empty to only remove rules. The new version of a rule should have the same name as the old one.

### submit_change.replaces

Every accepted rule that goes away, because a new one replaces it or because it is removed. A new rule can have the name of one of these, but not of any other accepted rule.

### submit_change.note

The name of the note that explains the idea. Write it before with `write_notes`.

### accept

Applies one of your measured submissions to the accepted rules, exactly as it was measured. Nothing else changes them. The geometric mean of the cycles at -O2 must not be above 1. If it is exactly 1, the bytes at -Os must not be above 1 either. No program may fail, and new rules need an improvement: fewer cycles, or fewer bytes with the same cycles. If other rules were accepted since the measurement, the programs run again first, which can take some minutes, and the result must not be worse than the one you saw. If a rule that you replace or remove has changed, it is refused, and you can submit a new version. If it is not accepted, the answer says why.

### accept.submission

The number of your submission, as `work_list` shows it.

### rule.name

The name of an accepted rule.

### rule.number

`list_rules` shows it. It says which version of the rule you mean.

### write_notes

Writes a note, and replaces all of its text if you have one with this name already. Keep a note for each idea that you submit, and a running note about your work. Each submission keeps a copy of its note as it was then.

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

Asks the agent that divides the work. Use it only if a submission was refused as outside of your area although it belongs to your idea, once for each idea, or if your area is too large for one agent. If the orchestrator itself has refused a rule, there is no second question about it. The answer comes later, with the answer of another tool. Go on in the meantime.

### ask_orchestrator.about

What the question is about.

### ask_orchestrator.submission

For `refused_idea`: the number of the refused submission.

### ask_orchestrator.text

Why the rules belong to your idea, or which part of your area another agent could take.

### report_problem

Tells the people who develop this tool about anything that gets in your way, also small things, and about ideas. A report changes nothing by itself, and nobody answers it. So go on with your work.

### report_problem.kind

What the report is about: the meaning of an instruction looks wrong (`specification`), a rule that would help cannot be written (`rule_format`), a tool fails or its answer is confusing (`harness`), or anything else (`general`).

### report_problem.text

What is wrong, and what would help.
