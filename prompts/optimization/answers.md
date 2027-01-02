Answers of the tools of the optimization harness. `crates/harness/src/optimization.rs` takes the text below each heading, and fills in what is in double braces. This text and the headings are not sent.

### no agent

This agent does not take part in the optimization

### replaced

another agent has taken over your work. Stop here

### round ended

the round has ended. Stop here

### no note

there is no note named `{{name}}`, so nothing was submitted. Write it with `write_notes`, wait for its answer, and then submit the same rules again. The note explains the idea of the submission

### no such note

you have no note named `{{name}}`

### note name

a note needs a name of at most 60 letters, digits, `-` and `_`

### nothing submitted

the submission has no rules to add, and none to remove

### switch off

switching off a rule of LLVM is not built yet. Submit the change without it

### too many

{{count}} of your submissions are still being checked, proved or measured, and at most {{most}} can be at the same time. Wait until one is ready

### too many questions

the orchestrator would have to answer {{new}} questions about this submission, and {{open}} of your questions are still open. At most {{most}} can be open at the same time. Split the submission into smaller ones, or wait for answers and submit it again. New rules of the same idea with the same outermost operation are one question

### ask too many

{{open}} of your questions to the orchestrator are still open, and at most {{most}} can be at the same time. Wait for an answer first

### question too long

with the rules and the note, a question to the orchestrator about this submission would have {{length}} characters, and at most {{most}} are allowed. It has all rules of the idea with the same outermost operation. Split the submission into smaller ones and wait for the answer to the first one, or make the note shorter

### name taken

there is already an accepted rule named `{{name}}`. If yours is a new version of it, name the old one in `replaces`. Otherwise, give yours another name

### replaced twice

`replaces` names the rule `{{name}}` twice

### no rule

there is no accepted rule named `{{name}}`

### outdated

the rule `{{name}}` has changed. It has the number {{number}} now:
{{text}}

### outside

outside of your area: {{rules}}

### unknown need

the tool does not know whether {{by}} needs {{rule}}: {{why}}

### wrong

random inputs show that not every rule is right

### stack pointer

the tool cannot say whether every rule may move the stack pointer

### not proved

not every rule is proved

### crashed

the tool crashed while it worked on this submission. Please report this problem

### check too long

the check took too long, so the tool stopped it. This says nothing about whether the rules are right, and nothing was accepted. Submit fewer rules at once, or rules with fewer different conditions on constants. Rewrites whose result can be rewritten again, many times in a row, can be a reason too

### accept too long

the last check took too long, so the tool stopped it, and nothing was accepted. This says nothing about whether the rules are right. The submission stays as it is, and you can call `accept` again later. If that does not help, submit fewer of its rules at once

### shorter text

Say it in fewer words

### no question

there is no open question {{number}}. `overview` shows the open ones. If you saw this one before, it is answered already, or its submission does not need the answer any more

### change areas first

this is still outside of the agent's area: {{rules}}. First change the areas so that they include it

### change list first

the list of this area is still the same. First take entries out of it with `change_areas`, or answer `outside_of_area` if it stays as it is

### area not ended

the run stopped before this area was finished

### not cheaper

{{rule}} waits without a proof, because it is not cheaper with the accepted rules and the `select` and `rewrite` rules of this submission. {{costs}}

### never applies

{{rule}} waits without a proof, because its condition allows no constants, so it would never apply. Correct the condition and submit it again

### partly cheaper

{{rule}} waits without a proof, because it is cheaper only for some of its constants. Cheaper, for example: {{cheaper}}. Not cheaper, for example: {{others}}. You can submit it again with a condition that allows only constants for which it is cheaper

### no cost

{{rule}} waits without a proof, because the rules cannot write each side for all of its constants, so there is nothing to compare. {{costs}}

### price

{{cycles}} cycles and {{bytes}} bytes

### no price

no way to write it

### both prices

Pattern: {{before}}, replacement: {{after}}

### prices for constants

{{constants}}: {{costs}}

### undecided costs

{{rule}} waits without a proof, because the tool does not know {{side}}: {{why}}

### pattern unknown

the cost of the pattern

### replacement unknown

the cost of the replacement

### constants unknown

for which constants it applies

### no rule for an operation

{{rule}} waits without a proof, because its {{side}} has `{{operation}}`, which no rule covers for any registers. So the compiler could not use it

### accepted without a rule

{{rule}} is an accepted rule, and with this submission, no rule covers `{{operation}}` in its {{side}} for any registers any more. So the submission waits without a proof

### side pattern

pattern

### side replacement

replacement

### accepted undecided

{{rule}} is an accepted rule, and with this submission, the tool does not know {{side}} any more. The compiler needs both costs to use it, so the submission waits without a proof: {{why}}

### accepted without a cost

{{rule}} is an accepted rule, and with this submission, the rules cannot write both of its sides any more. The compiler needs both costs to use it, so the submission waits without a proof. {{costs}}

### dearer select

{{rule}} waits without a proof, because the other rules already do the same for less, for all of its constants. {{costs}}

### prices with a select

Other rules: {{before}}. This rule: {{after}}

### price of a select

{{cycles}} cycles, {{overwritten}} overwritten operands, {{registers}} additional registers, {{bytes}} bytes and {{flags}} changed flags

### held by the tool

It was looked at again, but the tool had a problem, which says nothing about its rules: {{why}}. It is looked at again after the next change of the accepted rules or areas

### held by questions

Its rules do not have to wait because of their costs now, but the orchestrator would have to answer questions about them, and too many of your questions are open. It goes on by itself when fewer are open

### held without answers

Its rules do not have to wait because of their costs now, but the orchestrator would have to answer questions about them first, and no orchestrator works any more. So do not wait for it, and go on with other ideas

### accept not worthwhile

Submission {{number}} waits, so it cannot be accepted. Nothing of it is proved now. `work_list` with this number shows why

### no costs

The tool does not compare the costs of `rewrite` rules yet

### no uses

The tool cannot yet show how often the benchmark uses a rule

### removed before the agents

Before the agents began, the tool measured the programs without the rules for one operation at a time. LLVM can replace these operations by others. Without these rules, both means got better, so the tool removed them. A mean is the new number divided by the old one at that moment, so below 1 is better. This does not say that every rule for such an operation is bad. A better rule, or the same one again, can be submitted like any other new rule, and is then measured with the rules that are accepted now

### more rules

These are not all rules that fit, and a complete list can be too long for your conversation. So first call this again with a `pattern`, or with a narrower one, such as `(add _ #_)`. Only if that is not enough, call this again with `{{name}}` as `after`, and leave the other arguments as they are: this shows the next rules

### shares, unknown

It is not known yet which share of the benchmark's cycles each rule takes, and in how many places it is used. The tool measures this in the background, while no submission waits

### shares, failed

There are no shares and no numbers of uses now, because they could not be measured with the accepted rules. The tool tries again after the next accepted change

### shares, current

Measured with the rules that are accepted now

### shares, one change newer

Measured before the last accepted change

### shares, changes newer

Measured before the last {{count}} accepted changes

### shares, in a list

`time_shares` shows all rules, starting with the largest share

### uses, in a list

`uses` counts the places in the compiled programs at -O2 where the compiler used the rule, and not how often they run. This holds for rules of all kinds. A library function counts in each program that contains it. A place counts when the rule is applied, also if its result disappears or is copied later. LLVM can turn a branch around after that, so a rule with 0 places can still have a share above 0%

### uses

{{places}} places in {{groups}} of {{all}} groups

### uses, one place

1 place in {{groups}} of {{all}} groups

### share

{{share}} of the cycles, in {{groups}} of {{all}} groups

### share, small

less than 0.1%

### share, none

0% of the cycles, because none of its instructions ran in a group

### share, new

not known yet, because the rule is newer than the measurement

### share, rewrite

wrote no instruction itself. The tool cannot show yet how many cycles came from it

### share, combine

not known. It changes the program before instructions are chosen, and the tool cannot show yet how many cycles came from it

### pattern, most

This is the most that a rule for this pattern could save, not what it will save

### pattern, none

No instruction for this pattern ran in a group. This can also mean that LLVM or a `combine` rule replaces the pattern before instructions are chosen, for example a comparison by its opposite. A load inside another operation always has 0%

### pattern, too deep

The pattern has {{levels}} operations inside each other, and at most {{most}} are possible. Write `_` instead of the innermost ones

### shares, old rules

{{share}} of the cycles belonged to rules that were replaced or removed since then

### shares, no rule

{{share}} of the cycles belong to no rule: jumps, calls, returns, `nop`s and code that was written in assembly

### shares, copies

{{share}} of the cycles are for copies, spills, saved registers, the stack pointer and long jumps. They are already part of the shares of rules, so do not add them

### changed shares

The submission makes the programs slower. These are the rules whose share of the benchmark's cycles at -O2 changed most. Each share is a part of all cycles with the same set of rules, so it also changes if other rules take more or fewer cycles. Rules of the kinds `rewrite` and `combine` write no instruction, so this list does not show what they do

### changed shares, none

The submission makes the programs slower, but no rule's share of the benchmark's cycles at -O2 changed by 0.1 percentage points or more. Rules of the kinds `rewrite` and `combine` write no instruction, so this does not show what they do

### changed share

{{rule}}: {{accepted}} with the accepted rules, {{submission}} with the submission

### changed share, replaced

{{rule}}: {{accepted}} with the accepted rules, {{submission}} with the submission, which replaces this rule

### more shares

Call this again with `{{name}}` as `after` for the next rules

### no rule to go on

there is no accepted rule `{{name}}` now. Use the name of the rule that came before it in the list, or call this again without `after`

### no submission

you have no submission {{number}}

### not refused

submission {{number}} was not refused as outside of your area

### asked before

you have already asked about this idea

### decided already

the orchestrator has already decided about the rules of submission {{number}}

### appeal decided

the orchestrator itself has refused these rules of submission {{number}}: {{rules}}. There is no second question about them. Submit the other rules without them. If those are refused too, you can ask about that submission

### asked about area

you have already asked about the size of your area. The answer comes later

### needs submission

a question about a refused idea needs the number of the submission

### stopped

the tool stopped before it could answer. The change is submission {{number}}, and the tool goes on with it

### stopped note

the tool stopped before it could answer. The note was written

### stopped question

the tool stopped before it could answer. The question was asked

### accepted already

submission {{number}} is accepted already

### not measured yet

submission {{number}} is not measured yet. `work_list` shows its state

### no result

submission {{number}} has no measurement, so it cannot be accepted. `work_list` says why

### accept refused

submission {{number}} is refused: {{why}}

### accept goes on

This submission is not accepted yet. It is being checked, proved or measured again, or waits for the orchestrator, because the rules or the areas have changed, or the tool was restarted. Wait for it with `work_list`, look at its result, and call `accept` again

### accept measures first

This submission is not accepted yet. It had waited because of its costs, so it was not measured. Your call has started its first measurement, which is not finished. Wait for it with `work_list`, look at its result, and call `accept` again

### accept failed program

A program failed in the measurement, so this is not accepted

### accept wrong result

A program gave a wrong result in the measurement of submission {{number}}, so it is not accepted, also not later. This is a mistake of the tool, not yours, because all rules are proved. `work_list` shows which program

### accept step limit

Some rules undo each other, so the compiler reached its limit of combining steps, and this is not accepted. Narrow your own rule, so that it does not apply to what another rule makes, or leave it out. It happened here:
{{places}}

### accept missing

Required entries would have no rule, so this is not accepted: {{entries}}

### accept lost function

Programs can call these library functions. They compile with the accepted rules, and not with this submission, so it is not accepted:
{{functions}}

### other error

the compiler failed, and did not say that something is not supported

### accept no mean

There are no means that can be compared exactly, so this is not accepted

### accept slower

The geometric mean of the cycles at -O2 is above 1, so this is not accepted

### accept larger

The cycles at -O2 are the same, and the geometric mean of the bytes at -Os is above 1, so this is not accepted

### accept worse

Other changes were accepted, and with them, the result of this submission is worse than the one you saw. `measured` has the new one. If you still want the change, call `accept` again

### accept not seen

You have not seen the current result of this submission, so nothing is accepted yet. `measured` has it. If you want the change, call `accept` again

### accept not noticed

No program of a group notices this submission, so only the costs can show that it is right, and they do not. {{reasons}}

### unnoticed removal without costs

{{rule}} cannot be removed or replaced then, because the tool cannot compare the costs without a `combine` or `rewrite` rule yet

### unnoticed removal

Without {{rule}}, the rules that are left cost more for some constants, or cannot write its pattern. {{costs}}

### unnoticed without gain

{{rule}} is new, and the accepted rules already do the same for the same cost or for less. {{costs}}

### unnoticed twice

{{rule}} is new, but with the other new rules of this submission, the rules without it already do the same for the same cost or for less. One of them is enough. {{costs}}

### unnoticed combine without gain

With the rules after this submission, {{rule}} is not cheaper for all of its constants. {{costs}}

### unnoticed never applies

{{rule}} is new, and its condition allows no constants, so it never applies

### unnoticed rewrite

{{rule}} is new, and the tool does not compare the costs of `rewrite` rules yet

### unnoticed without an answer

For {{rule}}, the tool does not know whether the other rules cost more or less: {{why}}

### estimated costs

the search for the cheapest instructions reached its limit, so their cost is only an estimate

### accepted unnoticed

No program of a group notices this change. It is accepted because of its costs

### accept not better

New rules need an improvement: fewer cycles at -O2, or fewer bytes at -Os with the same cycles. Only programs with a `group` count for this. The others are only checked for mistakes. This is not accepted

### news proved

submission {{number}} is proved

### news waits

submission {{number}} waits. Nothing of it is proved. {{why}}

### news worthwhile

submission {{number}} waited because of its costs. With the accepted rules now, it does not have to wait any more, and its rules are proved. It is not measured. If you want the change, call `accept`, which measures it first

### news handed

submission {{number}} is an idea that is left from an agent that has stopped. It is yours now, because it belongs to your area. It waited because of its costs. With the accepted rules now, it does not have to wait any more, and its rules are proved. It is not measured. `work_list` with this number shows the rules and the note that explains the idea. You can accept, improve or leave it. `accept` measures it first

### news measured

submission {{number}} is measured. `work_list` shows the result

### news not measured

submission {{number}} is proved, but not measured. `work_list` says why

### news refused

submission {{number}} is refused

### news in scope

submission {{number}}, in scope: {{rules}}

### news outside

submission {{number}}, outside of your area: {{rules}}

### news appeal

submission {{number}}: it is in scope now. Submit it again

### news no appeal

submission {{number}} stays outside of your area

### news area stays

your area stays as it is

### news area

the entries of your area have changed. `list_areas` shows them

### pseudo-instruction not built

The compiler could not be built with the new instructions of this submission, so there is no measurement. The problem is reported already

### not measured

The tool or this computer had a problem during the measurement. Your rules are not the reason, and the problem is reported already. Submit the change again if you want a result

### program failed

{{program}} at {{level}}, {{rules}}: {{problem}}

### with the accepted rules

with the accepted rules, without this submission

### with the submission

with this submission

### program not built

it does not compile or link

### program too long

it was stopped because it ran too long

### program wrong

it gave a wrong result. All rules are proved, so the tool has a mistake, which is reported already

### program at the limit

some rules undo each other, so the compiler reached its limit of combining steps

### step limit

in the function `{{function}}`, after {{limit}} steps. The last ones were: {{steps}}

### last combining step

The last one replaced `{{expression}}`. In it, `%` with a number is a value, `%bb.` with a number is a block, and `_` is anything else.

### library function at the limit

the library function {{function}}, with this submission: some rules undo each other, so the compiler reached its limit of combining steps: {{limit}}

### program without numbers

it has no numbers

### no total

There is no total at a level where a program failed

### no groups

No program belongs to a group, so there are no totals

### without a group

without a group

### nothing changed

No compiled program changed, so this change makes no difference to them

### other registers

The compiler of these measurements has instructions for a set of registers that the final one would not have. So the final cycles may differ

### integer groups

groups with integer arithmetic

### floating-point groups

groups with floating-point arithmetic

### all groups

all groups

### stopped leading

the tool stopped before it could answer. Look with `overview` whether it was done

### stopping

the run stops. Stop here

### news ended

The agent of the area {{area}} has ended: {{reason}}

### news other worthwhile

Submission {{number}} of {{agent}}, in the area {{area}}, waited because of its costs. It does not have to wait any more. Its rules are proved, but not measured

### news accepted

Submission {{number}} of {{agent}}, in the area {{area}}, is accepted

### news reported

The agent {{agent}} of the area {{area}} has reported a problem. `overview` shows it

### run ended

the run has ended already

### end refused

The run has not ended, because more than half of the budget is left, and at least one more round is possible. {{areas}}If you still want to end the run, call `end_run` again

### end refused, areas

These areas ended because their token limit was used up: {{areas}}. A note can have ideas that nobody has tried yet. `read_notes` shows the text of a note if you give its `name` and its `agent`.

### end refused, notes

{{area}}, where the agent `{{agent}}` has the notes {{notes}}

### end refused, no notes

{{area}}, where nobody wrote a note

### end refused, more notes

and {{count}} more

### area name

an area needs a name of at most 60 letters, digits, `-` and `_`

### area name taken

there was an area named {{area}} already. Choose another name

### no area

this round has no area named {{area}}

### area twice

the area {{area}} is there twice

### no limits

nobody has said how many agents can start

### no more rounds

there is no other round. End the run with `end_run`

### budget too small

too little of the budget is left for another round. End the run with `end_run`

### no more agents

at most {{most}} agents can start in one round

### other limit

every area gets the normal limit of {{limit}} tokens, because with less, most agents ended before they had submitted anything. Leave `limit` out

### agents work

agents still work on these areas: {{areas}}. Wait for them with `wait_for_news`

### nothing started

no agent has started in this round

### needs agent

each agent counts its own submissions, so also give the agent

### no such submission

{{agent}} has no submission {{number}}

### report written

the final report is written already

### nobody answers

nobody can answer this question any more, so go on with other ideas
