# Machine code

**State: built.** The C++ is in `crates/emit/templates`, in `MCTargetDesc`, `AsmParser`, `Disassembler` and `LLD`.

## What it does

It converts between instructions, assembly text and bytes, and writes and links ELF files. It needs no rules.

## How it works

**One table for all four directions.** `Forms.inc` describes every assembly form: its fixed bits, its operands with their fields, and its text. The encoder, the disassembler, the assembly printer and the assembly parser all read this table, so they cannot disagree about an instruction. It comes from the syntax table of the ISA specification. It also lists the pairs of operands that must be different registers. The assembler and the encoder report an error that names them.

| Part | How it works |
|---|---|
| Encoder, `CodeEmitter.cpp` | Puts each operand's bits in its fields. For a symbol, it leaves a note, called a fixup, with the relocation that fills these fields. |
| Disassembler | Looks for the one form that allows the bits, and whose registers differ where they must. ISAs with overlapping encodings are refused earlier. |
| Printer, `InstPrinter.cpp` | Writes the form's text, or that of an alias that can spell the instruction. |
| Parser, `AsmParser.cpp` | Tries the text of every form and alias. It takes the shortest instruction that fits the numbers, or for a symbol the one that reaches furthest. |

**One table for relocations.** `Relocations.inc` says how each relocation calculates its value, which range it allows and which bits it changes. `Relocations.h` applies it, both in the assembler (`AsmBackend.cpp`) and in LLD (`LLD/Target.cpp`). A value that does not fit is an error.

For RISC-V and ARM objects with their real machine number, LLD uses its own code instead. See [machine numbers](../llvm/README.md#machine-numbers).

[Decisions](decisions.md#machine-code-) has the details, such as how low parts of addresses, undefined weak symbols and gaps for alignment are treated.

## What is trusted

The syntax table of the ISA specification, the relocations of the ABI, and all of this C++. A mistake in the syntax table affects all four directions in the same way, so only a comparison with other tools can find it.

## How to test

`scripts/e2e.sh ISA mc` runs these tests, in `crates/cli/tests/mc`:

| Test | What it checks |
|---|---|
| `round_trips` | Random words are disassembled and encoded again. Words with equal registers that must differ are refused. The syntax table gives the expected results. |
| `objects` | Disassembles an object file, whose code ends in the middle of an instruction |
| `fixups` | Links objects with random relocations. `isa-abi` gives the expected bytes. |
| `distances` | Branches and loads close to the limit of their reach |
| `other_assembler` | Hand-written cases in [tests/asm](../tests/asm), and a comparison with an independent assembler, if there is one for the ISA |
