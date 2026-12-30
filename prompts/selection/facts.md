The parts of the list of facts in the first message. `crates/server/src/facts.rs` chooses the ones that are true for an ISA and puts the names from its specification and its ABI in. This line and the headings are not in the message.

### registers

- **Registers:** {{registers}}. Another name for the same register is in parentheses. Rules can use both.

### flags

- **Flags:** {{flags}}.

### zero

- **Always 0:** `{{register}}` always reads 0, and a write to it does nothing.

### no zero

- **No register always reads 0,** not even `{{register}}`. Software may keep a register at 0 by convention, but rules cannot rely on it.

### constant

- `{{register}}` always reads {{value}}, and a write to it does nothing.

### big-endian

- **Byte order:** big-endian. The highest byte of a number is at the lowest address.

### little-endian

- **Byte order:** little-endian. The lowest byte of a number is at the lowest address.

### aligned

- **Alignment:** loads and stores must be aligned, so this ISA has `strict_alignment`.

### unaligned

- **Alignment:** loads and stores can have any address, so this ISA does not have `strict_alignment`.

### stack pointer

- **Stack pointer:** `{{register}}`.

### frame pointer

- **Frame pointer:** `{{register}}`, in functions that need one. In the others, it is a register like any other.

### return address in a register

- **Return address:** in `{{register}}` when a function begins.

### return address on the stack

- **Return address:** on the stack and not in a register. When a function begins, it is in memory at `{{register}}` plus {{offset}}.
