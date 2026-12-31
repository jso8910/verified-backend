Answers of the tools of the optimization harness. `crates/harness/src/optimization.rs` takes the text below each heading, and fills in what is in braces. This text and the headings are not sent.

### no agent

This agent does not take part in the optimization

### replaced

another agent has taken over your work. Stop here

### round ended

the round has ended. Stop here

### no note

there is no note named `{name}`. Write one with `write_notes` first. It explains the idea of the submission

### no such note

you have no note named `{name}`

### note name

a note needs a name of at most 60 letters, digits, `-` and `_`

### nothing submitted

the submission has no rules to add, and none to remove

### switch off

switching off a rule of LLVM is not built yet. Submit the change without it

### too many

{count} of your submissions are still being checked or proved, and at most {most} can be at the same time. Wait until one is ready

### name taken

there is already an accepted rule named `{name}`. If yours is a new version of it, name the old one in `replaces`. Otherwise, give yours another name

### replaced twice

`replaces` names the rule `{name}` twice

### no rule

there is no accepted rule named `{name}`

### outdated

the rule `{name}` has changed. It has the number {number} now:
{text}

### outside

outside of your area: {rules}

### wrong

random inputs show that not every rule is right

### stack pointer

the tool cannot say whether every rule may move the stack pointer

### not proved

not every rule is proved

### crashed

the tool crashed while it worked on this submission. Please report this problem

### shorter note

Say it in fewer words

### no question

there is no open question {number}

### change areas first

this is still outside of the agent's area: {rules}. First change the areas so that they include it

### no costs

The costs of the rules are not compared yet

### no uses

The tool cannot yet show how often the benchmark uses a rule

### no submission

you have no submission {number}

### not refused

submission {number} was not refused as outside of your area

### asked before

you have already asked about this idea

### decided already

the orchestrator has already decided about the rules of submission {number}

### asked about area

you have already asked about the size of your area. The answer comes later

### needs submission

a question about a refused idea needs the number of the submission

### stopped

the tool stopped before it could answer. The change is submission {number}, and the tool goes on with it

### stopped note

the tool stopped before it could answer. The note was written

### stopped question

the tool stopped before it could answer. The question was asked

### news proved

submission {number} is proved

### news refused

submission {number} is refused

### news in scope

submission {number}: {rules} is in scope

### news outside

submission {number}: {rules} is outside of your area

### news appeal

submission {number}: it is in scope now. Submit it again

### news no appeal

submission {number} stays outside of your area

### news area stays

your area stays as it is

### news area

the entries of your area have changed. `list_areas` shows them
