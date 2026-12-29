> **⚠ MicroBlaze is our unseen test ISA. If you develop the tool, stop here. Reading this makes the test worthless.** Only the author and the reviewer of its specification may continue, and later whoever analyses the runs. The rules: [The ISA that nobody used](../decisions.md#the-isa-that-nobody-used) in docs/decisions.md of verified-backend.

# Details of the exceptions

This page has the details that [the log of exceptions](../decisions.md#log-of-exceptions) leaves out. Nothing here is checked against the manual.

- **28 December 2026, the coordinator's choice.** Named from its training: a prefix instruction for large constants, and delay slots. The generator already supported delay slots.
- **29 December 2026, 1:20, the coordinator.** Said that the multiplier, the divider and the barrel shifter are optional. "Such as whether it has a multiplier" was an example in the decisions until the afternoon.
- **29 December 2026, the adviser chat.** Its reason for building "read memory and throw the value away" first was that MicroBlaze has a register that is always 0.
- **29 December 2026, optional instructions.** A few hours before the designer decided on [optional instructions](../next-steps.md#after-version-1) because of the OR1200, the coordinator had said the sentence above about optional parts.
- **29 December 2026, 14:50 to 15:00, the agents.** They may have seen the sentence about the register that is always 0, and a reviewer saw that some parts are optional.
