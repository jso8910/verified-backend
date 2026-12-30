//! How many new values the instructions for an access to the stack frame need at the
//! same time.
//!
//! LLVM chooses the registers of these instructions after all others, with its register
//! scavenger. If the program needs every register there, each new value takes one from
//! it for a moment. The scavenger goes through the instructions from the last to the
//! first, so a value can have the register of an earlier one that nobody needs any more.
use std::collections::BTreeMap;

use crate::compiler::Register;

/// How many places on the stack `FrameLowering.cpp` keeps for registers that it takes
/// from the program for a moment. An access can need this many new values at once.
pub const MAX_FRAME_VALUES: usize = 3;

/// An instruction that the compiler inserts, or a pseudo-instruction for a whole rule.
#[derive(Clone, Debug)]
pub(crate) struct Inserted {
    /// The rule that it belongs to.
    pub rule: usize,
    pub reads: Vec<Register>,
    pub writes: Vec<Written>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Written {
    pub register: Register,
    /// Whether it must differ from all that the instruction reads.
    pub is_early: bool,
}

/// The most new values at once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AtOnce {
    pub count: usize,
    /// The rules that these values belong to, and the one that needs them together, in
    /// the order of their instructions.
    pub rules: Vec<usize>,
}

/// When a new value needs its register. Instruction `i` reads at `2 * i` and writes at
/// `2 * i + 1`, so a result can be in the register of an operand that nobody needs
/// afterwards.
struct Value {
    start: usize,
    end: usize,
    rule: usize,
}

/// Counts the new values. The registers of the program do not count, and constants inside
/// an instruction need none. A new value counts even while it could be in the register of
/// the access's own result, which LLVM allows for loads.
pub(crate) fn count(instructions: &[Inserted]) -> AtOnce {
    let mut values: BTreeMap<u32, Value> = BTreeMap::new();
    for (
        index,
        Inserted {
            rule,
            reads,
            writes,
        },
    ) in instructions.iter().enumerate()
    {
        let (read, written) = (2 * index, 2 * index + 1);
        let reads = reads.iter().map(|register| (*register, read, read));
        // A result that nobody reads still needs a register after the instruction.
        let writes = writes.iter().map(|result| {
            let start = if result.is_early { read } else { written };
            (result.register, start, written)
        });
        for (register, start, end) in reads.chain(writes) {
            let Register::Virtual(id) = register else {
                continue;
            };
            let new = Value {
                start,
                end,
                rule: *rule,
            };
            let value = values.entry(id).or_insert(new);
            value.end = value.end.max(end);
        }
    }
    let mut most = AtOnce::default();
    // The number grows only where a value starts.
    let mut starts: Vec<_> = values.values().map(|value| value.start).collect();
    starts.sort_unstable();
    for time in starts {
        let here = values
            .values()
            .filter(|value| value.start <= time && time <= value.end);
        let mut here: Vec<_> = here.map(|value| (value.start, value.rule)).collect();
        if here.len() <= most.count {
            continue;
        }
        most.count = here.len();
        here.push((time, instructions[time / 2].rule));
        here.sort_unstable();
        most.rules.clear();
        for (_, rule) in here {
            if !most.rules.contains(&rule) {
                most.rules.push(rule);
            }
        }
    }
    most
}

#[cfg(test)]
mod tests {
    use isa_spec::isa_specification::ArchitecturalRegister;

    use super::*;

    fn instruction(rule: usize, reads: &[u32], writes: &[(u32, bool)]) -> Inserted {
        let writes = writes.iter().map(|(id, is_early)| Written {
            register: Register::Virtual(*id),
            is_early: *is_early,
        });
        Inserted {
            rule,
            reads: reads.iter().map(|id| Register::Virtual(*id)).collect(),
            writes: writes.collect(),
        }
    }

    #[track_caller]
    fn check(instructions: &[Inserted], count: usize, rules: &[usize]) {
        let rules = rules.to_vec();
        assert_eq!(super::count(instructions), AtOnce { count, rules });
    }

    #[test]
    fn counts_values_that_are_needed_together() {
        check(&[], 0, &[]);
        let make = |rule, id| instruction(rule, &[], &[(id, false)]);
        // The result can take the place of an operand.
        let next = instruction(1, &[1], &[(2, false)]);
        let last = instruction(1, &[2], &[]);
        check(&[make(0, 1), next, last.clone()], 1, &[0]);
        // Not if the instruction does not allow it, or something still needs the operand.
        let early = instruction(1, &[1], &[(2, true)]);
        check(&[make(0, 1), early, last], 2, &[0, 1]);
        let next = instruction(1, &[1], &[(2, false)]);
        let both = instruction(2, &[1, 2], &[]);
        check(&[make(0, 1), next, both], 2, &[0, 1]);
        // Only what is needed at the same time counts, and not the sum.
        let one = [make(0, 1), instruction(0, &[1], &[])];
        let two = [make(1, 2), instruction(1, &[2], &[])];
        check(&[one, two].concat(), 1, &[0]);
    }

    #[test]
    fn counts_results_that_nobody_reads() {
        check(&[instruction(0, &[], &[(1, false), (2, false)])], 2, &[0]);
        let unread = instruction(1, &[], &[(2, false)]);
        let first = instruction(0, &[], &[(1, false)]);
        check(&[first, unread, instruction(2, &[1], &[])], 2, &[0, 1]);
    }

    #[test]
    fn a_changed_value_stays_one_value() {
        let make = instruction(0, &[], &[(1, false)]);
        let change = instruction(0, &[1], &[(1, false)]);
        check(&[make, change.clone(), change], 1, &[0]);
    }

    #[test]
    fn registers_of_the_program_do_not_count() {
        let register = Register::Physical(ArchitecturalRegister {
            identifier: 3,
            identifier_width: 4,
            width: 32,
        });
        let mut both = [
            instruction(0, &[], &[(1, false)]),
            instruction(0, &[1], &[]),
        ];
        for instruction in &mut both {
            instruction.reads.push(register);
        }
        check(&both, 1, &[0]);
    }
}
