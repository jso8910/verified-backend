Texts of the tool `find_instructions`, which both harnesses have. `crates/harness/src/tools.rs` and `crates/harness/src/instructions.rs` take the text below each heading, and fill in what is in double braces. This text and the headings are not sent.

### find_instructions

Finds instructions of the ISA, and shows exactly what they do. An instruction must fit everything that you give. Shows the first ones with their meaning and their cost in cycles, and only the names of the others: give a name to see its meaning.

### find_instructions.after

Only the instructions that come after the one with this name. If an answer does not show all meanings, its note says which name shows the next ones.

### named condition

After `if`, `{{name}}` does not mean the number of the operand, but this condition: `{{condition}}`

### more instructions

{{count}} more instructions fit, and `others` has only their names, because all meanings can be too long for your conversation. So first look for the names that you need, and call this again with one of them as `name`, or with more filters. Only if that is not enough, call this again with `{{name}}` as `after`, and leave the other arguments as they are: this shows the next meanings

### no instruction to go on

no instruction with the name `{{name}}` fits the other arguments. Leave them as they were in the call before, and use the name of the last instruction that it showed with its meaning, or call this again without `after`
