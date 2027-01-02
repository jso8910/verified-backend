# Code generation tests

`scripts/e2e.sh ISA mc` runs `llc` on these files, and on machine code that
[codegen.rs](../../crates/cli/tests/mc/codegen.rs) writes for each target.

- `unreachable.ll`: an empty function, from LLVM IR to assembly and an object file.
- `unused.ll`: 64-bit values without a use.
- `jumps.ll`: jumps through a register, which may be limited to some registers.
- `combining.ll`: operations that LLVM's combining rules replace.
- `checks.ll`: loops that check an operand before they use it. The simulator runs the result, and
  stops at an instruction that the manual does not define.
- `undefined.ll`: functions that use undefined or frozen values, and still have a defined result.
- `limits.ll`: operations on undefined values whose result has a limit.
- `checks.mir`: the same loop as machine code, for two passes of LLVM and every instruction.
- `constants.ll`: constants and an address in the stack frame that two calls or a loop need. LLVM can keep them in a register, or calculate them again.
- `constant_argument.ll`: a constant between the other arguments of a call. It runs in the simulator.
- `unread.ll`: an addition that LLVM must move out of a loop, also if it writes flags, and a comparison whose result is a number.
- `regbankselect.mir`: register banks of generic instructions.
- `stack_pointer.c`: C functions that keep copies of the stack pointer in registers, also with every register in use. They run in the simulator, for each optimization level and register allocator.
