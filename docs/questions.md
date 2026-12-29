# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

[Q37](#before-the-search-of-phase-b) waits too.

### Q64. Helping the solver with remainders

OpenRISC's `remu` and `rems` stay unknown. The solver would have to find out by itself that `a = (a / b) * b + a % b`. [Splitting into cases](decisions.md#proof-timeouts-) probably does not help much here.

- **a. Give the prover this fact for each division, after proving it once by itself, for 32 bits (recommended).** Nothing new is trusted. If the solver cannot prove the fact either, we ask again.
- **b. Trust the fact without a proof.** It is true in mathematics, but a mistake in how we write it down would give false proofs.
- **c. Leave both rules unproved.** Then a real OpenRISC backend cannot use them, and calls a library function for remainders if no other proved rule exists.

Blocks only the proofs of these two rules. Nobody has tried yet whether the fact is enough.

### Q65. The step limit for TACLeBench

The simulator stops a program after 500 million instructions. `ammunition` needs more at `-O0`, on RV32IM and OpenRISC, and passes in QEMU, which has no such limit. ISAs without a multiplication may have more such programs.

- **a. A higher limit only for TACLeBench (recommended).** The limit only exists to stop endless loops. The number of instructions is being measured, and then we propose a limit.
- **b. List such runs as left out in the simulator.** They still run in QEMU, where it supports the ISA.
- **c. Smaller inputs.** That changes the programs.

Blocks only these runs.

### Q66. C features that stop the compiler

110 small C files on RV32IM and OpenRISC showed which features end in LLVM's fatal error with a stack dump. For traps, fences, rare intrinsics and 128-bit floating point, [a clear error is decided](decisions.md#applying-rules-) and is being built. Vectors, prefetching and too much alignment are part of the known crashes. The rest is not decided:

| Feature | When a program reaches it | Recommended |
|---|---|---|
| `modf` and `modff` | **In every normal program that calls them,** at every level | A call to the library function, as `pow` does today |
| Other mathematics functions, such as `sin`, `exp`, `log` and `lround` | Only with `-ffast-math` or `-fno-math-errno` | The same |
| `__builtin_powi`, `__builtin_frexp`, `fminimum`, `fmaximum`, `canonicalize` | Only with the builtin | The same where a library function exists, otherwise a clear error |
| `_BitInt` with more than 64 bits: division, and conversion from and to floating point | Rare | A clear error. compiler-rt has no functions for this on 32-bit ISAs. |
| `__fp16` | Rare | A clear error |
| `__builtin_return_address`, `__builtin_frame_address` | Debugging, `-finstrument-functions`, six of GCC's tests | A clear error for now |
| `-fstack-protector`, `__clear_cache`, `__builtin_eh_return` | An option, or system code | A clear error for now |
| Inline assembly with text, `musttail` | Already [an error](llvm-differences.md#what-is-missing), but with a stack dump | A clear error |

- **a. As in the table (recommended).**
- **b. A clear error for all of them.** Less work, but normal programs that call `modf`, or use `-ffast-math`, would not compile.
- **c. Change some rows.** Say which.

Blocks the fix of `modf`. The list only has what somebody thought of, so there may be more.

### Q68. The stack pointer as an ordinary result

The second review of the prover found a gap in the check that a rule writes the stack pointer only once. It sees only rules that name the stack pointer. But the compiler can also choose it as the register for `$dst`, above all when it moves the stack pointer at the start and end of a function.

- **It really happens, with a rule made for it.** An ARM rule adds 1024 first and then subtracts more. The prover accepts it. In a function with an array of 523,248 bytes, the compiler used it at `-O0` and `-O2`. After the first step, the stack pointer was 1024 bytes too high, so an interrupt would have overwritten the caller's data.
- **The hand-written rules are safe.** Of all 581, only ARM's `add_late` could do this by the prover's rules, and the compiler never uses it that way, because of another restriction.
- Without interrupts, the results are right.

[The exact check](decisions.md#the-stack-pointer-inside-a-rule) must therefore look at every register that the compiler can choose. What happens to a rule that is only wrong if its result is in the stack pointer?

- **a. The rule stays, and the compiler never puts its result in the stack pointer (recommended, also by the reviewer).** `vb generate` gets this from the prover. The code for stack frames then uses another rule or another register. The C++ that obeys this is trusted, and the test with interrupts covers it.
- **b. The rule is refused.** Simpler, with nothing new to trust. Of the hand-written rules, only `add_late` would go. But an LLM would lose correct rules for ordinary values.

When should the exact check be built?

- **c. Directly after the merge of the prover, and the gap is documented until then (recommended).** Only a new rule could use the gap, and no LLM writes rules before phase B.
- **d. Before the merge.** Then everything that waits for the prover waits longer.

Blocks the exact check, and with d also the merge of the prover.

### Q69. Calculations with vectors in C

[Decided](decisions.md#version-1): version 1 has no vectors. Normal C still needs to copy them, because LLVM makes such copies by itself, and that is being fixed with the known crashes. GCC's vector extension can also calculate with them, as in `a + b` for two vectors of four `int`. 23 of GCC's test programs use vectors, and `pr23135`, which used up the memory, is one of them. It is not counted yet how many of them calculate.

- **a. Integer calculations are done element by element, with the rules for normal integers (recommended).** It needs no vector instructions, no patch and no new rules, only about one line in the compiler for each group of operations. Comparisons and floating point with vectors stay clear errors.
- **b. Everything, also comparisons and floating point.** More work, and more to test.
- **c. All calculations stay a clear error.** The programs that need them stay on the list of known failures.

Blocks only these test programs.

## Before the search of phase B

### Q37. Costs of instructions

[The proposed tables](instruction-costs.md) give each kind of instruction a cost, with the place in a manual. Until you approve them, every instruction costs 1, as decided, so nothing here is provisional.

1. **Are the processors right?** Ibex for RV32IM, ARM7TDMI for ARM, OR1200 for OpenRISC, and LLVM's own timings for Lanai, which has no public ones.
2. **ARM's multiplications depend on the size of a factor.** Recommended: count them as for a factor of 16 bits, so `mul` costs 3. The alternative is the slowest case, 5, which would replace more multiplications with shifts and additions.
3. **May an instruction have a second cost, for when its condition is false?** A branch that is not taken costs 1 on Ibex and ARM, and a taken one 3. On ARM, a skipped conditional instruction costs 1.
   - **a. Yes (recommended).** The simulator knows whether the condition was true, so the numbers of the benchmark become more exact. Comparing two sides of a rule uses the higher cost, because nobody knows the condition there.
   - **b. No, one number for each instruction.** Simpler, but a loop's last branch and every skipped instruction count too much.

Blocks the search and the costs in phase B. Phase A does not need it.
