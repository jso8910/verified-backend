# Open questions

Only the designer answers these. The most urgent come first. Answer in the chat, in any order: "Q2 yes, Q12 b" is enough. An answer moves to [decisions](decisions.md), and the question disappears from here. Numbers are never used again.

Every recommendation is Claude's and not a decision. Work that does not depend on a question continues without the answer.

## Waiting for an answer

### Q85. Lanai's subtraction with carry

Lanai's manual describes `subb` in two ways that differ by one:

- Section RI: "`subb(a,b) == a + ~b + `C''", where the quotation marks only fit if they enclose `C`. Our specification does this.
- The assembler section: "RDEST <- SRC1 - SRC2 + C", which is one more.

[TrueBit's interpreter](https://github.com/TrueBitProject/lanai) has a third version, with the inverted `C`, and gives no source for it. I read both places in the manual.

**Only the version of section RI makes sense for its purpose,** a subtraction of 64 bits in two steps: `sub.f` sets `C` if there is no borrow (section RI: "a + ~b + 1"), and `subb` must then subtract one more exactly if `C` is 0. The other two give wrong results there.

**No program checks this.** LLVM's Lanai backend has patterns for `subb` (`LanaiInstrInfo.td`), but the programs from it never run one. When I compiled a 64-bit subtraction with it, it used `sub.f`, `sult` and three `sub` instead.

No hand-written rule uses `subb`. The search or an LLM could use it for 64-bit subtractions, and nothing else would notice a mistake.

- **a. Keep the version of section RI (recommended).** It is an exact formula, and the only one that fits the purpose. [What a proof depends on](trust.md#how-well-each-isa-is-checked) says that no program checks it.
- **b. Refuse `subb` in rules,** because the manual contradicts itself. 64-bit subtractions then need a comparison instead, which is slower.

Blocks nothing.

### Q86. The alignment of vectors on ARM, after the trial

[You decided](decisions.md#applying-rules-) that ARM aligns vectors to their size, but at most to 8, if a trial shows that it works. It does not work without breaking another condition: normal C must not get errors.

- Today all vectors are aligned like their elements, with the setting `ve` in LLVM's data layout. Clang and LLVM must agree about it (`CodeGenModule.cpp`, line 481). So ARM cannot keep `ve` and also align vectors to their size.
- Without `ve`, LLVM aligns every size of vector without an entry of its own to that size, rounded up to a power of 2 (`DataLayout.cpp`, line 943). There is no entry for all others.
- LLVM turns the copy of a normal structure with a `volatile` member into a local vector with this alignment. I tried it with Clang 23.1.7 for ARMv4T at `-O2`: 9 `int` get an alignment of 64 bytes. Our compilers refuse this, because the stack is only aligned to 8.

Options:

- **a. Keep the alignment of the elements on ARM too, and document the difference from the ABI (recommended for version 1).** Only structures and arrays with vectors can have another layout than with GCC or Clang, and only if code from both shares them. Vectors cannot be passed to functions yet anyway.
- **b. Follow the ABI, with one entry for each size up to 256 bytes.** Copies of larger structures with a `volatile` member then stop with an error, although they are normal C. Not tried.
- **c. Like b, and a pass of ours lowers the alignment that LLVM chose.** It must tell it apart from one that the program asked for. The agent estimates 50 to 80 lines of C++. Not tried.
- **d. Align the stack in functions that need it,** as LLVM's ARM backend does. This would also allow local variables with a larger alignment, such as `_Alignas(16)`, which are an error today. It is the most work, and not estimated.

With a, c or d can come together with passing vectors to functions, after version 1.

**With a, one more small question.** Clang and LLVM then agree about the size of all vectors except those of `_Bool`, which only Clang has. I checked 3 and 5 `int` and 7 `short` on RV32IM. For `_Bool`, the branch has a simple error at the place of the type, also if nothing uses it. You wanted such errors only for vectors that the program uses. That needs 60 to 70 more lines. I recommend the simple error, because normal C never contains such a type.

Does not block the known crashes (#33): they are merged with the alignment of the elements, and the difference is documented.
