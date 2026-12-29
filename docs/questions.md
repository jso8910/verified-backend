# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

[Q37](#before-the-search-of-phase-b) waits too.

### Q59. Which reasons may leave a program of GCC's tests out?

[Decided](decisions.md#test-programs): a list names each program that is left out, with the reason. The first run on RV32IM and OpenRISC found programs for which no agreed reason fits:

1. **The program expects something that only GCC promises:** an optimization of GCC, or its types for bit-fields. Clang on a normal computer fails too.
2. **The program needs something that our compilers do not support yet,** such as `setjmp` (20 programs), `long double` with 128 bits (35) or inline assembly (61, see Q60).
3. **The program only works with one byte order.** This is about TACLeBench: `isqrt`, `rijndael_enc` and `rijndael_dec` fail on OpenRISC, and fail the same way with LLVM's own MIPS compiler if it stores the highest byte first.

- **a. The first and third kinds are left out, with the exact cause for each program, and the third only on ISAs with the other byte order. The second kind goes on a separate list of known failures, with a link to [what is not supported](unsupported.md) (recommended).** So every gap of ours stays visible.
- **b. All kinds are left out with their reason.** Simpler, but our own gaps look like problems of the programs.

Blocks only the final list.

### Q60. Empty inline assembly

[Decided](decisions.md#version-1): inline assembly comes later. 61 programs of GCC's tests use it. 60 of them have only an empty `asm("")`, which stops the compiler from optimizing across it and creates no instruction:

| What the empty `asm` has | Programs |
|---|---|
| Nothing else | 12 |
| Only a "memory" clobber | 14 |
| Operands, in a register, in memory, or in either | 34 |

- **a. Support only empty inline assembly now, with the operands in the table (recommended).** All 60 programs could then be tested, and benchmarks often use it too. Any other text stays a clear error.
- **b. Leave it for later,** together with all inline assembly.

Blocks nothing.

### Q61. The licenses of `susan` and `epic` in TACLeBench

Both allow only some uses. We would only download and compile them, and [not copy them into this repository](decisions.md#test-programs).

- **`susan`:** "for research purposes only", must not be sold, or passed on without its header. It also names a patent.
- **`epic`:** use, copying and changes "for educational and research purposes only and without fee". Anything else, also passing on parts of it, needs permission from M.I.T.

The notes of the other 55 programs that we use have no such limit.

- **a. Use both as tests and in the benchmark.** This fits if the project stays research.
- **b. Leave both out (recommended).** Then nobody has to ask what counts as research if the tool is used commercially one day.

Until there is an answer, neither is compiled. Before the question came up, a test on OpenRISC had already compiled and run both. `susan` gave another result there than on this computer. Nobody knows the reason yet, so it could be a mistake of ours, or the byte order as in Q59. With b, we would not find out.

### Q62. One name for a symbol and a label in a rule

If a rule used the same name for a symbol and a label, the prover took both for one address. A branch that never happens was proved because of that. The author of the prover fixed it (`2bde06c` on the branch `prover`), and had to choose how:

- **a. The rule check refuses one name for both (recommended, and what the branch does now).** Simple, and a reader cannot mix them up either. No hand-written rule is affected.
- **b. Keep two separate lists of names,** so that `value @l` and the label `@l` are different things.

Blocks the merge of the prover, because one of the two is needed.

### Q63. May `vb prove` try random inputs first?

For some wrong rules, the solver finds no example within 60 seconds, but the random tester finds one at once. An example is a wrong rule for ARM's `umlal`. Then the answer is "unknown" instead of "wrong, with this example".

- **a. Yes, run the random tester before the solver (recommended).** It costs little and can only turn an answer into "wrong", never into "proved". An LLM learns more from an example than from "unknown".
- **b. No, keep the two apart,** and leave it to the caller to run both.

Blocks nothing.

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

The second review of the prover found a gap in the check that a rule writes the stack pointer only once. It sees only rules that name the stack pointer. But the compiler can also choose it as the register for `$dst`. In ARM's hand-written rule `add_late`, the first instruction loads a constant into `$dst` and the second one adds to it. If `$dst` is the stack pointer, it holds that constant in between, and an interrupt would write there. Without interrupts, the result is right.

The prover allows this choice of register. Nobody has seen the real compiler make it yet, and the reviewer is trying to.

[The exact check](decisions.md#the-stack-pointer-inside-a-rule) must therefore look at every register that the compiler can choose. What happens to a rule that is only wrong if its result is in the stack pointer?

- **a. The rule stays, and the compiler never puts its result in the stack pointer (recommended).** `vb generate` gets this from the prover. The code for stack frames then uses another rule or another register. The C++ that obeys this is trusted, and the test with interrupts covers it.
- **b. The rule is refused.** Simpler, but it probably refuses most of ARM's rules for `select`, because they write their result in two steps. Nobody ever wants such a result in the stack pointer.

When should the exact check be built?

- **c. Directly after the merge of the prover, and the gap is documented until then (recommended).** The prover is already much stricter than what is on main today, where nothing checks this.
- **d. Before the merge.** Safer for the text of the documentation, but everything that waits for the prover waits longer.

Blocks the exact check, and with d also the merge of the prover.

## Before the search of phase B

### Q37. Costs of instructions

[The proposed tables](instruction-costs.md) give each kind of instruction a cost, with the place in a manual. Until you approve them, every instruction costs 1, as decided, so nothing here is provisional.

1. **Are the processors right?** Ibex for RV32IM, ARM7TDMI for ARM, OR1200 for OpenRISC, and LLVM's own timings for Lanai, which has no public ones.
2. **ARM's multiplications depend on the size of a factor.** Recommended: count them as for a factor of 16 bits, so `mul` costs 3. The alternative is the slowest case, 5, which would replace more multiplications with shifts and additions.
3. **May an instruction have a second cost, for when its condition is false?** A branch that is not taken costs 1 on Ibex and ARM, and a taken one 3. On ARM, a skipped conditional instruction costs 1.
   - **a. Yes (recommended).** The simulator knows whether the condition was true, so the numbers of the benchmark become more exact. Comparing two sides of a rule uses the higher cost, because nobody knows the condition there.
   - **b. No, one number for each instruction.** Simpler, but a loop's last branch and every skipped instruction count too much.

Blocks the search and the costs in phase B. Phase A does not need it.
