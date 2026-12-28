# Unsupported ISAs

The generator refuses an ISA it cannot handle, with an error that names the reason. A wrong backend is worse than none. Each case below has a test ISA that must be refused.

These are limits of this tool, not of LLVM. Most could be added later.

## Two register banks

Some CPUs split their general registers into groups with different abilities. M68k has data registers for arithmetic and address registers for addressing memory. A value may need a copy from one group to the other before it can be used.

The compiler must then choose a group for every value, and the best choice depends on how the value is used. The generator puts every value in one bank, so it would produce instructions that the CPU does not have.

Condition flags are not a second bank. They are handled as side effects of instructions.

## A stack that grows upwards

On nearly every CPU, pushing data lowers the stack pointer. An upward stack reverses the sign of every frame offset, and changes where arguments and saved registers go. The ABI crate and the frame templates assume a downward stack.

## Overlapping encodings

Two instructions overlap when the same bits could mean either one. The CPU, the disassembler and the simulator might then disagree about what a program does. This is an error in the specification, so there is nothing to support. The error names both instructions and shows a pattern that matches both.

A specification may still define a general instruction and give a special case of it another name, such as `mv` for `addi` with zero. That is an alias, not an overlap.

## Accumulator machines

An accumulator machine has one special register that takes part in almost every calculation. `add x` means "accumulator = accumulator + x". The 6502 and many small microcontrollers work this way.

LLVM's register allocator expects many interchangeable registers. With one, every intermediate result competes for the same place. Two values that are needed at once cannot both have it, so allocation can fail outright instead of only producing slow code.

The usual solution treats some memory locations as registers, then turns each operation into load, operate and store after allocation. That is a separate code generation method, and it is not implemented. The generator requires enough allocatable general registers to hold the operands and result of any instruction, and an address for a spill.

## Register windows

On most CPUs a function saves the registers it needs to memory. With register windows, as on SPARC, the CPU has a large hidden set of registers and shows a function only part of it, the window. A call slides the window along. The caller's "out" registers become the callee's "in" registers, and the callee gets fresh local registers without saving anything.

So the same physical register has different names before and after a call. An argument is written to one name and read from another. The ABI crate gives each argument a single register name, and the frame templates assume that a register keeps its name. The CPU also needs trap handlers that save windows to memory when the hidden registers run out.

## Other limits

| Limit | Reason |
|---|---|
| Registers and pointers must be 32 bits | Version 1 is 32-bit integer code |
| Instructions must be a whole number of bytes, at most 64 bits | LLVM's fixed-width encoding tables work in bytes, and larger encodings use a different interface |
| At most two delay slots | A delay slot is an instruction after a branch that runs even if the branch is taken. Lanai has two after a load into the program counter, and no tested ISA has more. |
| Memory must be one address space | The specification has a single memory |
| A PC-relative load or store must not round the address of the instruction | No relocation in `isa-abi` rounds. The 16-bit ARM instruction set, Thumb, rounds down to a multiple of four when it loads a constant near the code. |
