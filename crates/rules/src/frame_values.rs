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
    /// Whether the count has one more for the register that a store reads. The values are
    /// then in use after its last read.
    pub has_stored: bool,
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
///
/// `stored` is the register of the program that a store reads. The scavenger can give it
/// to a new value of a later access. It then saves it as early as possible, which is right
/// after its last read here. From there on, one place on the stack is taken. A value
/// that is in use across this point cannot have the register, and a later one can have
/// another, so all of them count and this register too.
pub(crate) fn count(instructions: &[Inserted], stored: Option<Register>) -> AtOnce {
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
    let reads_it =
        |instruction: &Inserted| stored.is_some_and(|stored| instruction.reads.contains(&stored));
    let last = instructions.iter().rposition(reads_it);
    let after = last.map(|last| 2 * (last + 1));
    let mut most = AtOnce::default();
    // The number grows only where a value starts, and after the last read.
    let starts = values.values().map(|value| value.start);
    let mut times: Vec<_> = starts.chain(after).collect();
    times.sort_unstable();
    for time in times {
        let here = values
            .values()
            .filter(|value| value.start <= time && time <= value.end);
        let mut here: Vec<_> = here.map(|value| (value.start, value.rule)).collect();
        let has_stored = !here.is_empty() && after.is_some_and(|after| after <= time);
        let count = here.len() + usize::from(has_stored);
        if count <= most.count {
            continue;
        }
        here.push((time, instructions[time / 2].rule));
        here.sort_unstable();
        let mut rules = vec![];
        for (_, rule) in here {
            if !rules.contains(&rule) {
                rules.push(rule);
            }
        }
        most = AtOnce {
            count,
            has_stored,
            rules,
        };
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
        assert_eq!(
            super::count(instructions, None),
            AtOnce {
                count,
                has_stored: false,
                rules
            }
        );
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
    fn a_stored_register_counts_while_values_are_needed_after_its_last_read() {
        let stored = Register::Physical(ArchitecturalRegister {
            identifier: 3,
            identifier_width: 4,
            width: 32,
        });
        let reading = |mut instruction: Inserted| {
            instruction.reads.push(stored);
            instruction
        };
        let make = |id| instruction(0, &[], &[(id, false)]);
        let check = |last: &[Inserted], count, has_stored| {
            let instructions = [&[make(1), make(2)], last].concat();
            let most = super::count(&instructions, Some(stored));
            assert_eq!((most.count, most.has_stored), (count, has_stored));
        };
        let both = instruction(0, &[1, 2], &[]);
        // In the last instruction, nothing is needed afterwards.
        check(&[reading(both.clone())], 2, false);
        check(&[reading(instruction(0, &[], &[])), both.clone()], 3, true);
        // Only the last read counts.
        let last = reading(both.clone());
        check(&[reading(instruction(0, &[], &[])), last], 2, false);
        // A value that the instruction changes is needed before and afterwards.
        let change = reading(instruction(0, &[1], &[(1, false)]));
        check(&[change, both], 3, true);
        // One that ends there is not needed afterwards.
        let end = reading(instruction(0, &[1], &[]));
        check(&[end, instruction(0, &[2], &[])], 2, false);
        // Values that start with this instruction or later count as well.
        let use_all = instruction(0, &[1, 2, 3], &[]);
        let start = reading(instruction(0, &[], &[(3, false)]));
        check(&[start, use_all.clone()], 4, true);
        let read = reading(instruction(0, &[], &[]));
        check(&[read, make(3), use_all], 4, true);
        // A result of the last instruction that nobody reads is not needed afterwards.
        check(&[reading(instruction(0, &[1, 2], &[(3, true)]))], 3, false);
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
