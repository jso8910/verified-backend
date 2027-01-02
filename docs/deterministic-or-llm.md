# What is deterministic, and what an LLM does

This page is the overview. [Decisions](decisions.md) has the reasons, [architecture](architecture.md) describes the parts, and [next steps](next-steps.md) says what to build next. Change this page whenever a part moves from one side to the other.

- **Deterministic:** Rust code or a fixed template. The same input gives the same result.
- **LLM:** an LLM writes data, such as a rule. The tool checks it before use.
- **LLVM:** LLVM's own code, unchanged except for [one fixed patch](../llvm/README.md).

**The short version:** LLMs only write rules, notes and reports, and decide what to try next. Everything that decides whether a rule is correct, or that turns rules into a backend, is deterministic.

## Inputs, written by people

The ISA specification and the ABI, in [isa-spec](https://github.com/jso8910/isa-spec). They are trusted.

## Making the backend

| Part | Who | Built |
|---|---|---|
| Facts about each instruction (`crates/model`) | Deterministic | Yes |
| Registers, instructions and calling convention | Deterministic | Yes |
| Assembler, disassembler, object files and linker support | Deterministic | Yes |
| Clang support | Deterministic | Yes |
| Calls, returns, jumps and branches | Deterministic | Yes |
| Stack frames, long branches, constants near the code, delay slots | Deterministic, using the rules | Yes |
| The code that applies the rules (`Rules.cpp`) | Deterministic | Yes |
| IR translation, legalizer, register allocation, general combining rules | LLVM | Yes |

## Writing the rules

Until the parts below exist, tests use [hand-written rules](../tests/unproved-rules). A real backend [never does](decisions.md#a-run-uses-only-its-own-rules).

| Part | Who | Built | [Step](next-steps.md) |
|---|---|---|---|
| Which registers must differ | Deterministic, from the ISA specification | Yes | 1 |
| Proof of every rule | Deterministic, with Z3 | No | 2 |
| Intermediate steps for a proof | **LLM**. Each step is proved. [A second LLM](decisions.md#facts-and-the-proof-helper) can help with slow proofs, but never changes the rule. | Partly: agents give [steps](harnesses.md#steps-in-a-submission), the second LLM is missing | 2, 4 |
| Which rules are missing | Deterministic, with Z3 | Yes | 3 |
| [Which operations an ISA can do](search.md) in one instruction | Deterministic, with Z3 | Yes | 3 |
| Search for simple rules, and for larger patterns that one instruction does, before any LLM starts | Deterministic, with Z3 | Yes, for the selection harness | 4 |
| Selection rules that the search does not find, including those for constants, spills and copies | **LLM** | No | 4 |
| Which agent works on which missing rule | Deterministic, from a fixed table | Yes, for the selection harness | 4 |
| Which optional rules an LLM tries | Deterministic, from the [result of the search](harnesses.md#the-runner), or named by whoever starts the run | Yes, for the selection harness | 4 |
| When a group of missing rules is given out, and whether it still needs an agent | Deterministic, from the work list | Yes, for the selection harness | 4 |
| The costs of instructions and rules that agents see | Deterministic, from the tables of the ISA specification. The agent decides what to do with them. | Yes, for the selection harness | 4 |
| Whether an agent has covered all of its entries | Deterministic, from the work list. The answers of `submit_rule`, `remove_rule` and `work_list` say it. | Yes, for the selection harness | 4 |
| Whether a submitted rule is added | Deterministic. It must be proved. | Yes, for the selection harness | 4 |
| What the first message says about the registers, byte order and alignment of an ISA | Deterministic, from the specification and the ABI | Yes, for the selection harness | 4 |
| Which agent makes a call, and who may call at all | Deterministic, from the connection. Nothing that an LLM writes counts. | Yes, for the selection harness | 4 |
| How long a submission or a report can be, and how many calls an agent can make at once | Deterministic, settings of a run | Yes, for the selection harness | 4 |
| How many instructions a rule can have, and how long its name can be | Deterministic, [fixed](rules.md) | Yes | 4 |
| [What the compiler makes of a sample program](harnesses.md#compiling-a-program) with the rules of the run | Deterministic, with LLVM and the simulator. An agent chooses the program. | Yes, for the selection harness | 4 |
| Budget, rate limits, restarts and logs | Deterministic. [The runner](harnesses.md#the-runner) counts tokens and starts, stops and replaces agents. | Yes, for the selection harness | 4 |
| [The breakdown of a run](harnesses.md#the-breakdown-of-a-run) | Deterministic, from the log | Yes, for the selection harness | 4 |
| Larger patterns that the search does not find | **LLM** | No | 6 |
| `combine` rules for one ISA | **LLM** | Built and tested, used by `vb run optimization`. The harness [compares their costs](harnesses.md#waiting-because-of-costs), and [the compiler applies them](instruction-selection.md#combine-rules). No LLM has written one yet. | 6 |
| [Which rules of the start are removed](harnesses.md#removing-rules-of-the-start) before the agents of an optimization begin | Deterministic, from measurements. Agents hear which ones, and decide whether to submit one again. | Built and tested with a stand-in for LLVM, used by `vb run optimization` | 6 |
| Areas for the agents, and when to stop early | **LLM**, the orchestrator, within fixed limits. The tool refuses an early end once. | [Built and tested](harnesses.md#leading-an-optimization), used by `vb run optimization` | 6 |
| Whether a rule is in its agent's [area](decisions.md#areas-of-the-optimization-harness) | Deterministic if it fits a list, otherwise **LLM**, the orchestrator | [Both parts](harnesses.md#areas), used by `vb run optimization` | 6 |
| Reports of problems and complaints, and their summary | **LLM**. A report changes nothing by itself. | The tool that takes them, for the selection harness. Not the summary. | 4, 6 |
| Costs, benchmarks and conflicts between agents | Deterministic | No | 6 |
| [Which share of the cycles each rule takes](harnesses.md#the-shares-of-the-rules) | Deterministic, from the cycles of the marked instructions, also how a slower submission changes them. In how many places each rule is used is counted by the compiler. Agents and the orchestrator decide what to do with it. | Built and tested with a stand-in for LLVM. All shares only with `--with-shares`, the changes of a slower submission always | 6 |
| [Which share of the cycles is at places where a pattern fits](harnesses.md#the-cycles-of-a-pattern) | Deterministic, from the operations that the compiler records, also without a rule for the pattern. An agent or the orchestrator chooses the pattern, and decides whether a rule is worth the work. | Built and tested with a stand-in for LLVM, and the places on small functions with a real compiler. Only with `--with-shares` | 6 |
| The final report of an optimization | **LLM**, a new agent | [Built and tested](harnesses.md#leading-an-optimization), used by `vb run optimization` | 6 |
| [The final rules of an optimization](harnesses.md#the-final-rules-of-an-optimization), and where each one is from | Deterministic, from the log and the proofs | Built and tested, used by `vb run optimization` and `vb final-rules` | 6 |
| [Better rules of a new search for a finished run](harnesses.md#better-rules-for-a-finished-run) | Deterministic: it compares the costs, and proves all rules again | Built and tested as `vb better-rules`, not used yet | 6 |
| Which measured submission to accept | **LLM**. Only proved ones can be accepted. | No | 6 |

Steps 1 to 3 use no LLM at all.

## What an LLM can never do

- Write C++, TableGen or Rust of a backend, or change a file
- Add a rule without a proof
- Change the ISA specification, the ABI, the meanings of operations or the prover

These limits are for the LLMs that write rules. LLMs also help to develop this tool, see [attribution](attribution.md).
