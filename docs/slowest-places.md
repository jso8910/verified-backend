# Where our RV32IM code is slower than Clang's, and why

Measured on 1 January 2027 without an LLM run, by an agent with Opus 5.6. The scripts, the examples and the changes for measuring are in the branch `slowest-spots`, in `spots/`. This is a measurement and no plan: nothing here is decided.

**With the best rules so far, our code needs 2% more cycles than Clang's** on [the visible half of the benchmark](decisions.md#test-programs). 25 functions have 87% of what we lose, and other functions, where we are faster, win about half of it back.

- **The largest loss in the benchmark programs is missing `combine` rules** (24.5%). Agents can write these.
- **The next are steps that no rule can do:** the order of instructions (14.0%) and the form of loops (12.7%).
- **Peephole steps are no reason in any of the 25 places.** This agrees with [the measurement of LLVM's own rules](llvm-combine-rules.md).

## What was measured

- **Ours:** main of 7b970226, rules of `stage4-rv32im.opus-1`. **Today's prover has not proved these rules again.** They ran with "allow unproved", which is only for measuring.
- **Other side:** Clang 23.1.7, `-march=rv32im -mabi=ilp32`. Both with `-O2 -fomit-frame-pointer`, for the library functions too.
- **Programs:** `tests/c` and the 23 groups of `tests/visible-half.txt`, nothing else. 75 programs have cycles for both.
- **Cycles** come from the cost table (load 2, `mul` 3, taken branch 3, and so on), not from hardware.
- **Additional cycles** are the cycles that a function costs more with our compiler than with Clang. A function that Clang inlines counts fully, and the larger caller of Clang is not subtracted.

| | Ours | Clang | Ratio |
|---|---:|---:|---:|
| Geometric mean, visible groups, cycles at -O2 | | | 1.02 |
| Sum of cycles, 75 programs | 159,880,458 | 157,213,306 | 1.017 |
| Sum over functions where ours costs more | +4,829,784 | | |
| The same, without our own tests (`tests/c`) | +3,701,418 | | |
| Sum over functions where ours costs less | −2,162,632 | | |

So the losses below are partly balanced by wins, the largest in `md5_transform` (−488,448), `__addsf3` of cubic (−289,083), `check` of memory_functions (−251,664) and `uECC_vli_mult` (−203,941).

## How the reasons were checked

For each place, both versions of the machine code were read side by side with cycles per instruction. Variants of the compilers then showed which step matters:
- **ours-sched:** ours, with LLVM's scheduler before register allocation turned on (`-enable-misched`)
- **clang-nosched, clang-notail:** Clang without this scheduler, or without tail calls
- **clang-gisel:** Clang with GlobalISel, the framework that we use. LLVM calls it incomplete for riscv32. Its mean is 1.03, worse than ours.

## The 25 places

One place is one function, added up over all programs. Together they are 87% of all additional cycles.

| # | Function (program) | Additional | Class | Reason |
|---:|---|---:|---|---|
| 1 | `__udivdi3` (three of our own tests) | 794,495 | library call | Clang divides 64 bits by a constant with multiplications. Ours calls the function. |
| 2 | `benchmark_body` (aha-mont64) | 735,062 | scheduling 362,793; combine 372,269 | Per iteration two copies, and two instructions more to calculate with conditions as 0/1 or masks. |
| 3 | `memset` (8 programs) | 494,077 | loop step | Two additions more per word: ours counts the rest, Clang compares with an end pointer. (In xgboost, 14,592: Clang inlines it.) |
| 4 | `predict` (xgboost) | 364,422 | combine | Sign test of a byte that is used unsigned too: `slli; srai` after `lbu`, Clang `lb; zext.b`. |
| 5 | `memcpy` (littlefs, libcanard, ...) | 175,373 | library call, mixed | Short copies that Clang inlines, and some instructions more per call. |
| 6 | `DepthwiseConvPerChannel` (depthconv) | 170,560 | larger pattern | 64-bit shifts by a variable amount need more branches and masks. |
| 7 | `Short_Term_Analysis_Filter` (gsm_enc) | 167,053 | larger pattern | Saturating 16-bit addition: 11 instructions without a branch. Clang adds and compares twice, which is cheap if nothing saturates. |
| 8 | `__subsf3` (cubic, st) | 162,996 | tail call | It ends with a call of `__addsf3`. Clang jumps and saves nothing. |
| 9 | `quicksort_swapi` | 119,656 | scheduling | One copy more per iteration. ours-sched is equal to Clang. |
| 10 | `md5_final` | 107,520 | combine | Single bytes of a word in memory: ours loads the word and shifts, Clang uses `lhu` or `lbu`. |
| 11 | `Short_Term_Synthesis_Filter` (gsm_dec) | 102,340 | larger pattern | As 7. |
| 12 | `__ltdf2` (quicksort) | 99,487 | mixed | More branches, and constants made twice. Parts not separated. |
| 13 | `__gedf2` (quicksort) | 97,090 | mixed | As 12. |
| 14 | `lfs_bd_read` (littlefs) | 88,504 | registers, mixed | One more saved register and more copies, partly balanced by fewer branches. |
| 15 | `__umoddi3` (library_wide) | 70,012 | library call | As 1, for the remainder. |
| 16 | `qrencode` (qrduino) | 61,578 | combine | `x ? 1 : -1` for a bit: 4 instructions, Clang 2. |
| 17 | `rbtree_it_compute_current_elem` (sglib) | 58,240 | registers | More saved registers, one of them for an address that Clang folds into the offsets. |
| 18 | `anagram_bzero` | 54,664 | tail call | It only calls `memset`. |
| 19 | `memmove` (g723_enc) | 48,523 | library call | 10 bytes: Clang inlines them (34,304). The rest, in memory_functions, was not examined. |
| 20 | `anagram_BuildWord` | 45,112 | registers | As 17. |
| 21 | `vli_mmod_fast_secp192r1` (micro-ecc) | 40,836 | mixed | `slli 31; srai 31` instead of `neg` for a bit, one more saved register, copies. |
| 22 | `powf` (cubic) | 37,118 | constant | Ours loads `float` constants from memory (4 cycles), Clang makes them in 2. |
| 23 | `md5_update` | 36,864 | scheduling | One more saved register. ours-sched is equal to Clang. |
| 24 | `solveCubic` (cubic) | 34,090 | constant | As 22. |
| 25 | `arm_fir_q15` (cmsis-dsp) | 33,320 | mixed | The inner loop costs the same. The rest was not separated. |

## Classes

Place 2 is divided between two classes.

| Class | Places | Additional cycles | Share | Share without our own tests |
|---|---:|---:|---:|---:|
| Library call (constant division, short copies) | 4 | 1,088,403 | 22.5% | 4.5% |
| Missing `combine` rule | 3 + half of 2 | 905,789 | 18.8% | 24.5% |
| Earlier step: scheduling | 2 + half of 2 | 519,313 | 10.8% | 14.0% |
| Earlier step: loops | 1 | 494,077 | 10.2% | 12.7% |
| Missing larger pattern | 3 | 439,953 | 9.1% | 11.9% |
| Mixed, could not be separated | 4 | 270,733 | 5.6% | 7.2% |
| Other: no tail calls (decided: later) | 2 | 217,660 | 4.5% | 5.9% |
| Registers | 3 | 191,856 | 4.0% | 5.2% |
| Shared constant | 2 | 71,208 | 1.5% | 1.9% |
| Peephole step | 0 | 0 | 0% | 0% |
| All smaller places, not classified | | 630,792 | 13.1% | 12.2% |

## The five largest single reasons

Both compilers compiled each example. The instructions were compared; the examples were not run. The numbers of cycles for them are added up by hand from the cost table.

**1. 64-bit division by a constant: 864,507 cycles (18%), nearly all in our own tests.** They print numbers in decimal or divide by 3, 7, 10 and 100. In the benchmark programs it is at most 3,888. Clang's inlined code is not subtracted: in `combining`, its caller costs 5,280 more.
```c
u64 by_constant(u64 a) { return a / 10; }
```
Ours calls `__udivdi3`, which costs 446 to 2,016 cycles on average per call in these programs. Clang needs 25 instructions, about 37 cycles.

**2. No scheduling before register allocation: 519,313 cycles (11%).** An increment comes before the last use of the old value, so a loop needs copies.
```c
void swap_bytes(u8 *a, u8 *b, u8 *end) { do { u8 t = *a; *a++ = *b; *b++ = t; } while (b != end); }
```
Per iteration ours has two copies, Clang one. Two variants confirm it: Clang without its scheduler loses the same in aha-mont64 (+361,370) and `quicksort_swapi` (+119,656). Our compiler with the scheduler needs 650,177 cycles less over all programs (mean 1.01 instead of 1.02), but `DepthwiseConvPerChannel` gets 13,120 slower. The effect on size was not examined.

**3. The loop step chooses a worse loop: 494,077 cycles (10%).**
```c
u32 set_words(u8 *d, u32 v, u32 n) { u32 i = 0; for (; n - i >= 4; i += 4) *(u32 *)(d + i) = v; return i; }
```
Per word ours needs 8 cycles (`sw; addi; addi; add; bltu`), Clang 6 (`sw; addi; bne`). LLVM's loop strength reduction gets the same loop in both compilers, but keeps another counter in ours, so that the next step (loop-term-fold) cannot remove it. Why it chooses differently was not found: both prefer the fewest instructions. The same loop that counts `n` down has no loss.

**4. Conditions as 0/1 or masks: 433,847 cycles (9%)** in aha-mont64 and qrduino, and a part of place 21.
```c
int both_64(u64 a) { return a < 64; }                    /* ours 5 instructions, Clang 4 */
int plus_or_minus(int x) { return (x & 1) ? 1 : -1; }    /* ours 6 instructions, Clang 4 */
```
In the first, ours has an unnecessary `neg` before an `and` with another 0/1. In the second, it makes the mask with `seqz; slli 31; srai 31` where `addi -1` is enough. The third form, `seqz; addi -1` for the mask of a known 0/1 where Clang has `neg`, needs the loop `bits` in `spots/examples/more.c`.

**5. The sign of a byte that is used unsigned too: 364,422 cycles (8%)**, all in xgboost.
```c
u32 walk(const u8 *p) { u8 c = 0; do { c = p[c]; } while (!(c & 0x80)); return c; }
```
Per iteration ours needs `lbu; slli 24; srai 24; bgez`, Clang `lb; zext.b; bgez`, one cycle less. Clang with GlobalISel has the same loss as ours.

Next are 16-bit saturation (at least 269,393), missing tail calls (217,660), comparisons of `double` in software (196,577) and 64-bit shifts (170,560).

## LLVM's scheduler on all four real ISAs

Measured on 2 January 2027 on `1e6757df` for [Q659](decisions.md#runs-of-the-optimization-harness), without an LLM: our compiler with the scheduler before register allocation, divided by our compiler without it. Means over the 21 visible groups, below 1 is better. No program gave a wrong result.

| Rules | Cycles `-O2` | Bytes `-Os` | Cycles `-Os` | Bytes `-O2` | Largest loss of one program, cycles `-O2` |
|---|---|---|---|---|---|
| RV32IM, stage 4 | 0.996 | 0.997 | 0.995 | 0.998 | 1.2% |
| RV32IM, final rules of opus-1 | 0.996 | 0.998 | 0.996 | 0.999 | 0.1% |
| OpenRISC, stage 4 | 0.996 | 0.998 | 0.995 | 0.998 | 0.2% |
| ARM, stage 4 | 0.998 | 0.999 | 0.997 | 0.999 | 7.1% |
| Lanai, stage 4 with `value_sli.2` replaced | 1.001 | 1.002 | 0.999 | 1.005 | 8.0% |

- **Our simulator never waits for a loaded value,** on any ISA. So the scheduler can only win through fewer copies and spills. On a real processor that waits, the result can be different.
- The table tells LLVM that a load has latency 1, which fits our simulator. With LLVM's default of 4 cycles, the means are nearly the same, or slightly worse.
- `mc` with the scheduler ran only on RV32IM and OpenRISC, with LLVM's default. One test failed on both, because its example no longer spills (`marks_of_own_accesses`).
- Nobody looked for the reasons of the losses on ARM and Lanai.

## What was not checked

- **The benchmark is only partly representative.** It is good for small loops. It says little about large programs, caches or real processors. Reasons 4 and 5 come nearly only from one program each, and reason 1 from our own tests.
- Programs outside the visible half, and other ISAs. Sizes at -Os were only compared as a mean (1.02).
- Not measured: vector_layout (Clang refuses it), TACLeBench ammunition and mpeg2 (too long for the simulator), insertsort and bitonic (too few instructions).
- Places below the 25, such as the 64-bit overflow checks of our test `overflow` (+69,059, ratio 1.06).
- Whether a change would really win the cycles. Only the scheduler, and tail calls for Clang, were switched. No rule was written or tried, and one change can take away the win of another.
- In the cost table a load always costs 2, also if the next instruction needs the value, so the scheduler's other effects do not show.
- Each place has one main reason here. Small parts of other reasons are in the same number.
