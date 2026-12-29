# Code generation tests

`scripts/e2e.sh ISA mc` runs `llc` on these files, and on machine code that
[codegen.rs](../../crates/cli/tests/mc/codegen.rs) writes for each target.

- `unreachable.ll`: an empty function, from LLVM IR to assembly and an object file.
- `unused.ll`: 64-bit values without a use.
- `combining.ll`: operations that LLVM's combining rules replace.
- `checks.ll`: loops that check an operand before they use it. The simulator runs the result, and
  stops if LLVM moved an instruction to where the manual does not define it.
- `checks.mir`: the same loop as machine code, for one pass of LLVM and every instruction.
- `regbankselect.mir`: register banks of generic instructions.
- `stack_pointer.c`: C functions that keep copies of the stack pointer in registers, also with every register in use. They run in the simulator, for each optimization level and register allocator.
