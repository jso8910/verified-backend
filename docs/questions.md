# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q79. An interpreter for Lanai exists after all

[You decided](decisions.md#independent-checks-of-the-isa-specifications) how Lanai is checked because I wrote "No emulator exists". That was wrong. [TrueBit's interpreter](https://github.com/TrueBitProject/lanai) for Google's Lanai is from 2017.

What I checked, by reading `interpreter.cpp` (I have not built or run it):

- It executes calculations, shifts, comparisons, branches, `sel`, and loads and stores of words and bytes. It is by other people than Google and us.
- It does not execute `popc`, `leadz`, `trailz`, and loads and stores of 16 bits.
- It has mistakes of its own. For `sel`, it writes the number of a register instead of its value, and it never sets the carry flag for shifts to the right. So each difference has to be looked up in the manual.
- It has no license, so we cannot copy it into the repository. A script could download it at a fixed revision, and only our recorded results would be in git, as for QEMU.

Not checked: which source its authors used. It could be the same LLVM backend as in the other check.

I also looked at the debugger of Myricom, which designed this processor. Its folder `sim/lanai` only connects to other hardware or programs and executes nothing.

- **a. Use it too, besides the programs from Google's backend (recommended).** Only this compares single instructions, with random values and flags. It is a small addition to the script for QEMU.
- **b. Only the programs, as decided.**

Blocks nothing. The part with the programs continues.

### Q80. Large `_BitInt` division: LLVM can do it itself

[You decided](decisions.md#c-features-that-are-refused) that division and conversion of `_BitInt` with more than 64 bits are a clear error. My reason was that compiler-rt has no functions for this on 32-bit ISAs. That is true (`CRT_HAS_128BIT` in `int_types.h`), but LLVM does not need them for the division: its pass `ExpandIRInsts` turns it into other operations.

What I tested with numbers of 128 bits, the largest that Clang allows for our targets:

- Clang for normal RV32 and ARMv4T compiles the division without a library function for it.
- With LLVM's option for this pass, our compilers get past the division on five ISAs, and then stop because they cannot count the leading zeros of a number with 128 bits.
- Conversions from and to floating point stop in the same place. Clang for ARM still calls functions there that compiler-rt lacks.

Not checked: whether something else is missing after that, and how large the code gets.

- **a. Keep the clear error in version 1, and add it to the list "After version 1" (recommended).** I expect such code to be rare in embedded C, but have not measured it.
- **b. Support the division now.** It needs one setting, and probably a small addition to `LegalizerInfo.cpp`.

Blocks nothing.
