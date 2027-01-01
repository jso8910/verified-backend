# Simulator

**State: built**, in `crates/sim`.

## What it does

It runs linked 32-bit ELF programs, using only the ISA specification (`isa_spec::machine::Machine`) and the ABI (`isa_abi::Abi`). It has no code for a particular ISA. Tests use it to run compiled code, and it counts the executed instructions and their [cycles](instruction-costs.md).

```rust
let simulator = sim::Simulator::new(&machine, &abi)?;
let program = simulator.load(&elf_bytes)?;
let exit = program.run(max_steps)?;
let call = program.call("add", &[2, 3], max_steps)?;
let exit = program.run_with_interrupts(max_steps)?;
```

## How it works

- **`Simulator::new`** checks the machine and the ABI once, for all programs. For ARM, this takes as long as 100,000 instructions of a program or more. `Program::load` does both steps for a single program. `Simulator::with_syntax` takes the assembly syntax from a caller that has it already. Nothing checks that it is the syntax of this machine. A wrong one only makes the assembly in messages about failures wrong or missing.
- **`Simulator::load`** checks the ELF file: 32 bits, the byte order of `machine.data_endianness`, the machine number of `abi.elf.machine`, type `ET_EXEC`, no overlapping `PT_LOAD` segments, and the symbols below. Bytes between `p_filesz` and `p_memsz` are 0.
- **`Program::run`** starts at `e_entry` with the stack pointer as after a call, so that the entry point can be a compiled function: at `vb_stack_top`, or below it by the return address if the ABI passes that on the stack. It runs until a 4-byte store to `vb_exit`, a fault, or `max_steps`. `Program::run_with` can also limit the time, and collect the addresses of all instructions that ran, each with its cycles. Together these are exactly the cycles of the run.
- **Undefined cases.** Both stop with an error at an instruction that the ISA's manual does not define for these values, such as a division by 0 on OpenRISC. The specification calculates something there, but the hardware may do something else.
- **Unknown values.** Some of Lanai's instructions leave a flag with [a value that nobody knows](target-model.md#values-that-an-instruction-leaves-unknown). It gets a random one, and another each time that this happens. They are the same in every run. So a program that relies on such a flag is likely to give a wrong result in a test.
- **`Program::call`** puts the arguments in the ABI's argument registers, and an unmapped address as the return address in its register or stack slot. It runs until the program counter has that address. Then it checks that the callee-saved registers, the stack pointer and the memory above the first stack pointer are unchanged. The result lists the address and size of every load and store, in order, so that tests can check `volatile` accesses.

### Two versions

`isa-spec`'s evaluator runs any instruction, but needs about 3,000 instructions of the computer for each. So the simulator has a second, fast version, which needs about 400 to 600. It gives exactly the same results, cycles and errors.

- **Translation** (`translate.rs`): the first time that an instruction runs, it becomes a flat list of steps with 64-bit numbers. What the address and the encoding decide is calculated then.
- **The loop** (`fast.rs`) runs these steps. Stores, registers and the program counter only change after all steps have worked.
- **All unusual cases go to `isa-spec`** (`engine.rs`), from an unchanged state: errors, cases that the manual does not define, [unknown values](target-model.md#values-that-an-instruction-leaves-unknown), stores to a device, and instructions that need more than 64 bits. In a delay slot, `isa-spec` also gets the jump that waits for it. So every error message comes from there.
- **Code that the program can change** also goes to `isa-spec`, which reads it again at every step.

`Program::run_both` runs both versions side by side, and compares registers, loads, stores, output and cycles after every instruction. If they differ, `isa-spec` counts. The error has the instruction and the registers before it.

### The stack pointer

After every instruction, the stack pointer must be aligned to the number of the ABI (`stack_alignment`). Anything else is an error, in all three ways to run a program. This also finds a step in between, for example if a large frame is made in two parts.

On an ISA whose calls push the return address, such as Lanai, it can also be exactly the pushed bytes below an aligned address, because every function starts there. But it may never change from one such address to another. So a frame is still an error if its wrong size leads from one unaligned value to another. A change between an aligned and an unaligned value is accepted from every instruction, because the simulator does not know which one makes or removes a frame. A wrong size is then found only if the program fails later, for example because the stack pointer is not the same after a call.

### Interrupts

An interrupt of a real system can come after every instruction, and uses the stack below the stack pointer. A program that keeps data there works in every other test. `run_with_interrupts`, and `caller().with_interrupts()` for single functions, act like that:

- **When:** after every instruction that changes the stack pointer, and at random after 1 to 199 others. The moments are the same in every run.
- **What:** random bytes overwrite 256 bytes below the stack pointer. If the ABI protects an area there (`call.red_zone`), they come below that area. Only OpenRISC has one, of 128 bytes.
- **An error** if the stack pointer leaves the stack.

A correct program does exactly the same as without interrupts. The numbers are guesses. All C programs that our own compilers made run this way in the simulator. [Google's compiler for Lanai](testing.md#lanai-programs-from-another-backend) reads below the stack pointer, so its programs run without interrupts. A program of ours that fails runs again without interrupts, and the message says if that works.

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

The simulator, the evaluator of `isa-spec` and the ISA specification. The fast version is only tested against the evaluator, not proved, so a mistake in the translation is possible. The generator uses the same specification, so the simulator finds mistakes in the generator, but not in the specification. QEMU can find both, for the ISAs that it has. For Lanai, [programs from Google's backend](testing.md#lanai-programs-from-another-backend) can find some in the specification.

## How to test

`cargo test -p sim` runs a linked RISC-V program and compares its output with that of the same program on the host. It also runs toy programs, and checks faults, wrong files, unaligned stack pointers, and calls that break the ABI. These tests compare the two versions, and take a few seconds:

- each operation, with all numbers of up to 4 bits and special ones of 32 and 64 bits
- random instructions of every form of all eight ISAs, in random states
- random jumps with random instructions in their delay slots, also with errors, undefined cases and the limit there
- one loop on each ISA, another with a device and interrupts in delay slots, and the RISC-V program

`scripts/e2e.sh ISA mc` compares them for all of our own C programs too. With `VB_COMPARE_VERSIONS=1`, it does so for all programs, which takes about ten times as long. If a large program reaches its limit of time that way, the test says how far it was compared, and runs it again as usual.

`scripts/sim-fixture.sh` builds the RISC-V program again.
