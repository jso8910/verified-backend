# Working on verified-backend

## MOST IMPORTANT: design decisions belong to the designer

**This rule comes before all others in this file. Breaking it is worse than leaving work unfinished.** Read [docs/decisions.md](docs/decisions.md) before you start. Only the designer's explicit approval allows an exception to these:

1. **NEVER settle an open question.** A proposal in any document, such as [docs/harnesses.md](docs/harnesses.md) or [docs/prover.md](docs/prover.md), is an open question too, until the designer approves it.
2. **ALWAYS treat a new design decision as an open question.** If the work needs a decision that [docs/decisions.md](docs/decisions.md) does not cover, it is an open question, even if nobody listed it. So rule 1 applies: ask, and do not decide it yourself.
3. **NEVER change an existing design decision**, not even a small part of one, and not even if it is marked as chosen by Claude or open to change.

Instead, stop that part of the work, and ask. Say what the question is, what the options are and which one you recommend. Continue with work that does not depend on the answer. No answer is not approval, and neither is approval from another agent.

If you are not sure whether something is a design decision, it is one. This holds for every agent and subagent, so repeat it in the instructions of each subagent. A subagent asks the agent that started it, which asks the designer.

After the designer decides, record the decision in docs/decisions.md with its date, in the same change as the code.

### One exception: small details

The designer allowed this on 30 December 2026. The coordinator may settle a small detail itself if all of these hold:

1. It is easy to change later: one small change, no LLM run has to be repeated, and nothing is lost.
2. It does not affect what counts as proved, which rules or programs are accepted, or what we claim or publish.
3. It does not affect budgets, LLM runs, their prompts, the benchmark, the unseen ISA, the hidden half, or the limits of the computers.
4. It does not change or loosen an existing decision.
5. The coordinator and the agent that raised it recommend the same option.

**If in doubt, the coordinator asks the designer.** Subagents still ask the coordinator, and never settle anything themselves. Each such detail goes in docs/decisions.md, marked as "chosen by Claude" with its date, and once a day the designer gets a list with one line for each. The designer can change any of them.

**More for the optimization harness,** allowed by the designer on 31 December 2026 until they say otherwise. The coordinator may also settle names of tools, texts for agents, error cases, and limits that are settings, if the coordinator, the author and the reviewer recommend the same option. This does not hold for what counts as proved, what is accepted, total budgets, the hidden half, the unseen ISA, or anything that makes a check weaker. These go in the daily list too. The designer sees the complete final prompts before the first run.

## MicroBlaze is off limits

**⚠ MicroBlaze is our unseen test ISA. If you develop the tool, stop here. Reading this makes the test worthless.** Only the author and the reviewer of its specification may continue, and later whoever analyses the runs.

This holds for every agent and subagent, so repeat it in the instructions of each one:

- Do not read, search for or ask about its manual, specification, tests, results or other backends, and do not use what you know about it from your training. Do not open its folders.
- **Every search must leave out `docs/unseen-isa`,** with every tool, until the tool does this by itself:
  - `grep -r --exclude-dir=unseen-isa`
  - `git grep PATTERN -- ':!docs/unseen-isa'`, and the same for `git log -p`, `git diff` and `git show`
  - `find . -path ./docs/unseen-isa -prune -o ...`, and no `cat docs/**/*.md`
  - `rg` leaves it out by itself, but not with `--no-ignore` or `-uu`
- The author and the reviewer of the specification do not work on the tool, before or afterwards.
- No details about it in commit messages, pull requests, [the progress log](docs/progress.md) or messages to other agents. Link to the file with the warning instead.
- If you see something by accident, stop reading and report it at once. It goes in [the log of exceptions](docs/decisions.md#log-of-exceptions), and the designer hears about it.

[The rules](docs/decisions.md#the-isa-that-nobody-used) have no details, so everybody may read them.

## The hidden half of the benchmark is off limits

**Do not open, search for or ask about `~/.local/share/verified-backend-hidden-half`,** and do not change its permissions. Never run the example `hidden-half` of the crate `cli`: it chooses this half once, for good. This holds for every agent and subagent, until [the last run](docs/decisions.md#test-programs). If you see something by accident, stop reading and report it at once.

## Rules

- **Speed of work is a high priority, together with correctness and quality.** Never weaken a proof, a check or a needed test to be faster. But do nothing that neither the task, a merge nor a decision needs: no test that passed on the same code, no complete test where the affected ones are enough, no extra measurement, no polishing. Do not wait idle: hand over, or go on with an independent part. If a rule or a step costs much time and protects little, say so.
- The rule-writing LLM submits data through the tool: rules, instruction sequences and choices from fixed lists. It never writes C++, TableGen or Rust, and never edits files. This limit does not apply to agents developing the tool itself.
- Never start a full run of an LLM harness unless the designer tells you to start that run. Then run it yourself, and analyse all of its output. Otherwise, test with the scripted client, and with [small runs](docs/harnesses.md#how-to-test) that have a small fixed budget.
- Keep the instructions for rule-writing LLMs in `prompts/`, never in Rust code. Keep [the overview of what an LLM does](docs/deterministic-or-llm.md) current.
- Nothing the rule-writing LLM submits is used until its proof succeeds. A timeout is not a proof.
- Keep the checker, generators and templates independent of any one ISA. Take register names, widths and conventions from the ISA specification and ABI.
- Say exactly what is proved, what is only tested and what is trusted. Never describe the whole backend as verified. Keep failed proofs and unsupported cases visible.
- Test the checker with rules that are deliberately wrong, not only with correct ones.
- Keep the codebase clean. Do not copy code, or write a second function that does nearly what an existing one does. Search for an existing helper first, then extend it, or move the shared part to one place. This applies to generated C++ templates, test helpers and scripts too. Near-duplicates are almost always fixable, so treat them as a defect in review.
- Write the tool in Rust. Pin `isa-spec` and LLVM to exact revisions.
- Comment non-obvious logic, invariants and correctness assumptions. Keep documentation clear, concise and current, in the same change as the behavior.
- Every part of the project has a document in docs/, listed in [docs/architecture.md](docs/architecture.md), with the sections "What it does", "How it works", "What is trusted" and "How to test". Add or update it in the same change as the code. When a planned part is built, describe what exists, and update its state.
- Keep [docs/attribution.md](docs/attribution.md) current for every new source, idea, dependency or borrowed code. Never invent missing credits.
- Run `cargo fmt --check` and [the tests that the change can affect](docs/decisions.md#order-of-the-work-and-long-tests) before handing off, and report what actually ran.
