# sim

Runs linked 32-bit ELF executables using only an `isa_spec::machine::Machine`
and an `isa_abi::Abi`, with no ISA-specific code.

## Usage

```rust
let program = sim::Program::load(&machine, &abi, &elf_bytes)?;
let exit = program.run(max_steps)?;
let call = program.call("add", &[2, 3], max_steps)?;
```

- `Program::load` validates the ELF class (32-bit), byte order
  (`machine.data_endianness`), machine number (`abi.elf.machine`), file type
  (`ET_EXEC`), non-overlapping `PT_LOAD` segments, and required symbols. It
  zero-fills bytes between `p_filesz` and `p_memsz`.
- `Program::run` starts at `e_entry` with the stack pointer set to
  `vb_stack_top`, and runs until a 4-byte store hits `vb_exit`, a fault occurs,
  or `max_steps` is reached.
- `Program::call` places `arguments` in the ABI's argument registers, sets the
  return address (register or stack slot) to an unmapped sentinel address, runs
  until the PC reaches it, and verifies that callee-saved registers, the stack
  pointer, and memory above the initial stack pointer are unchanged.

## Devices and stack

The linker script provides three symbols outside all `PT_LOAD` segments:

| Symbol | Purpose |
|---|---|
| `vb_output` | 1-byte write-only output; each stored byte is appended to `output`. |
| `vb_exit` | 4-byte write-only exit port; storing a word ends `run` with that status. |
| `vb_stack_top` | Initial stack pointer; 1 MiB below it is mapped as writable stack. |

Loads from a device, stores of any other size, and missing or overlapping
symbols are errors.

## Initial state

Registers (including `abi.registers.constants` and condition flags) and stack memory
start with reproducible pseudo-random bytes so programs cannot silently rely on
zero-initialization. Only the PC, stack pointer, and (for `call`) arguments and
return address are set explicitly.
