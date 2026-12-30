# Simulator

**State: built**, in `crates/sim`.

## What it does

It runs linked 32-bit ELF programs, using only the ISA specification (`isa_spec::machine::Machine`) and the ABI (`isa_abi::Abi`). It has no code for a particular ISA. Tests use it to run compiled code, and it counts the executed instructions and their [cycles](instruction-costs.md).

```rust
let simulator = sim::Simulator::new(&machine, &abi)?;
let program = simulator.load(&elf_bytes)?;
let exit = program.run(max_steps)?;
let call = program.call("add", &[2, 3], max_steps)?;
```

## How it works

- **`Simulator::new`** checks the machine and the ABI once, for all programs. For ARM, this takes as long as 100,000 instructions of a program or more. `Program::load` does both steps for a single program. `Simulator::with_syntax` takes the assembly syntax from a caller that has it already. Nothing checks that it is the syntax of this machine. A wrong one only makes the assembly in messages about failures wrong or missing.
- **`Simulator::load`** checks the ELF file: 32 bits, the byte order of `machine.data_endianness`, the machine number of `abi.elf.machine`, type `ET_EXEC`, no overlapping `PT_LOAD` segments, and the symbols below. Bytes between `p_filesz` and `p_memsz` are 0.
- **`Program::run`** starts at `e_entry` with the stack pointer as after a call, so that the entry point can be a compiled function: at `vb_stack_top`, or below it by the return address if the ABI passes that on the stack. It runs until a 4-byte store to `vb_exit`, a fault, or `max_steps`. `Program::run_with` can also limit the time, and collect the addresses of all instructions that ran.
- **Undefined cases.** Both stop with an error at an instruction that the ISA's manual does not define for these values, such as a division by 0 on OpenRISC. The specification calculates something there, but the hardware may do something else.
- **`Program::call`** puts the arguments in the ABI's argument registers, and an unmapped address as the return address in its register or stack slot. It runs until the program counter has that address. Then it checks that the callee-saved registers, the stack pointer and the memory above the first stack pointer are unchanged. The result lists the address and size of every load and store, in order, so that tests can check `volatile` accesses.

### Devices and stack

The linker script defines three symbols outside all `PT_LOAD` segments:

| Symbol | Purpose |
|---|---|
| `vb_output` | A 1-byte store here appends the byte to `output`. |
| `vb_exit` | A 4-byte store here ends `run` with that status. |
| `vb_stack_top` | The end of the stack, which has 1 MiB. |

Loads from a device, stores of another size, and missing or overlapping symbols are errors.

### First state

Registers and stack memory start with random bytes, which are the same in every run. They are made once when a program is loaded, and each run or call gets a copy. That includes condition flags and `abi.registers.constants`. So a program cannot rely on zeros without a test noticing. Only the program counter, the stack pointer and, for `call`, the arguments and the return address have chosen values.

### Cycles

`cycles` is the sum of the [costs](instruction-costs.md) of all instructions that ran, for the default processor of the ISA. A branch that is not taken has its lower cost, and ARM's multiplications the cost for their real factors. The toy ISAs have no processor, so there it equals `steps`. It is an estimate, and never a measurement of real hardware.

## What is trusted

The simulator, the evaluator of `isa-spec` and the ISA specification. The generator uses the same specification, so the simulator finds mistakes in the generator, but not in the specification. QEMU can find both, for the ISAs that it has. For Lanai, [programs from Google's backend](testing.md#lanai-programs-from-another-backend) can find some in the specification.

## How to test

`cargo test -p sim` runs a linked RISC-V program and compares its output with that of the same program on the host. It also runs toy programs, and checks faults, wrong files, and calls that break the ABI. `scripts/sim-fixture.sh` builds the RISC-V program again.
