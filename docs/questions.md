# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## For phase B, the selection harness

### Q26. More test programs

More programs than Embench are needed, [as decided](decisions.md#harnesses-for-the-llm). Which ones? Claude compiled the first two sets below for RV32IM at `-O2` with an existing build of our backend. **Nothing was run yet, and no other ISA was tried.**

| Set | For | Result |
|---|---|---|
| [GCC's torture tests](https://github.com/llvm/llvm-test-suite), LLVM's copy | Correctness. 1514 small programs about difficult parts of C, each of which checks itself. | 1323 compile, and 1259 of them need nothing beyond our small C library. The others mostly use what version 1 leaves out, such as inline assembly, vectors and 128-bit floating point, or extensions that Clang does not have. |
| [TACLeBench](https://github.com/tacle/tacle-bench) | Speed and correctness. 57 programs for embedded systems, such as JPEG, GSM, H.264 and AES. | All 57 compile, and need only `memcpy`. |
| [Csmith](https://github.com/csmith-project/csmith) | Correctness. Generates random C programs, so there is no end of them. | Not tried |

- **a. The first two now, and Csmith as a unit of its own in phase B (recommended).** Embench and TACLeBench together are then the benchmark, about 76 programs, and half of all of them are hidden. A list names each program that is left out, with the reason.
- **b. Only the first two.**
- **c. Others**, such as BEEBS, from which much of Embench comes, or CoreMark, which is a single program.

Like Embench, they are downloaded at a fixed revision and stay outside this repository. TACLeBench has no license for the whole collection. Each program names its own, some of them the GPL.

Blocks the measurements in `compile`, and the choice of hidden programs.

### Q27. Prefetching

`__builtin_prefetch` only suggests that memory will be needed soon. Today it is an error, like [other rare operations](decisions.md#applying-rules-). Six of GCC's tests use it.

- **a. Ignore it (recommended).** The program stays correct.
- **b. Keep the error.**

Blocks nothing.

## For the first runs, step 5

### Q18. Models and repetitions

Put off by the designer on 29 December 2026: "let's worry about those experiments later". Which models write the rules in full runs, how often is each run repeated, and how are tokens weighted?

- Recommended: Sonnet 5.6 for every ISA, three times each, and Opus 5.6 three times on RV32IM to compare.
- Recommended weights, in proportion to prices: input 1, writing to the cache 1.25, reading from it 0.1, output 5. The current prices are checked first.

Blocks only step 5. Asked again with the proposal of the runs.
