//! What a rule may do with the stack pointer.
//!
//! An interrupt can come after every instruction, and overwrites the memory below
//! the stack pointer. So after each instruction it must be between its first and
//! its last value, and aligned as [`is_safe`] says. If it is too high, an interrupt destroys data that
//! is still in use. If it is far too low, an interrupt writes outside the stack.
//!
//! A rule that names the stack pointer as its result is wrong otherwise. If the
//! result is `$dst`, the rule stays, but [`Rule::moves_sp`] tells the compiler never
//! to put it there. The random tester and the prover use the same definition from
//! here.
use isa_spec::instruction_semantics::{Expr, add, constant, equal, signed_less_than, sub};
use model::{
    TargetModel, Write,
    conditions::{all, both, either, negate},
    places::is_multiple,
};

use crate::{
    Operand, Place, Rule, Step,
    registers::{Registers, replaced},
};

/// Whether the compiler may put the result of a rule in the stack pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackPointer {
    May,
    /// That would be wrong, or its result cannot be there.
    MustNot,
    /// There is no answer, for example because the time ran out. The compiler treats it
    /// like [`Self::MustNot`]. People and LLMs must see the difference, because more time
    /// or an easier proof can change it.
    Unknown,
}

/// Whether each value of the stack pointer is safe, from the one before the rule to
/// the one after it. The first and the last one must be aligned already, or this
/// says nothing about the others. If the ISA's calls push the return address, each
/// of the two can also be that far below an aligned address.
///
/// "Between" means the signed distance from the first value. That is exact if the
/// first and the last value are less than 2 GB apart. Comparing addresses instead
/// would go wrong where an addition passes the end of the address space.
pub fn is_safe(model: &TargetModel, values: &[Expr]) -> Expr {
    let [first, steps @ .., last] = values else {
        return all([]);
    };
    let distance = |value: &Expr| sub(value.clone(), first.clone());
    let zero = || constant(0, 32);
    let not_above = |a: Expr, b: Expr| negate(signed_less_than(b, a));
    let is_between = |value: &Expr| {
        let (own, end) = (distance(value), distance(last));
        either(
            both(
                not_above(zero(), own.clone()),
                not_above(own.clone(), end.clone()),
            ),
            both(not_above(end, own.clone()), not_above(own, zero())),
        )
    };
    let safe = steps.iter().map(|value| {
        both(
            is_between(value),
            is_aligned_step(model, first, value, last),
        )
    });
    let safe = both(all(safe), keeps_size_of_push(model, values));
    let is_usable = both(can_be_end(model, first), can_be_end(model, last));
    either(negate(is_usable), safe)
}

/// A step between two aligned values is aligned. Only if one of the two is not,
/// because of a push, the step may be like it.
fn is_aligned_step(model: &TargetModel, first: &Expr, step: &Expr, last: &Expr) -> Expr {
    let after_push = |value| is_aligned_after_push(model, value);
    either(
        is_aligned(model, step),
        both(
            after_push(step),
            either(after_push(first), after_push(last)),
        ),
    )
}

/// Whether no step goes from one value that is only aligned before a push to another
/// one. The simulator refuses that too.
///
/// If the first and the last value are both like that, the whole distance is wrong,
/// and not a step. Then this says nothing, as for a rule with a single step, because
/// some constants do that in every rule that adds one. The compiler never asks for it,
/// and the simulator checks that.
fn keeps_size_of_push(model: &TargetModel, values: &[Expr]) -> Expr {
    let are_after_push = |from: &Expr, to: &Expr| {
        both(
            is_aligned_after_push(model, from),
            is_aligned_after_push(model, to),
        )
    };
    let [first, .., last] = values else {
        return all([]);
    };
    let pairs = values.iter().zip(&values[1..]);
    let is_kept = pairs.map(|(from, to)| {
        either(
            equal(from.clone(), to.clone()),
            negate(are_after_push(from, to)),
        )
    });
    either(are_after_push(first, last), all(is_kept))
}

/// Whether the stack pointer can have the value before and after a rule.
pub fn can_be_end(model: &TargetModel, value: &Expr) -> Expr {
    either(
        is_aligned(model, value),
        is_aligned_after_push(model, value),
    )
}

fn is_aligned(model: &TargetModel, value: &Expr) -> Expr {
    is_multiple(value.clone(), model.abi.stack_alignment)
}

/// Whether the value is not aligned, but was before a call pushed the return address,
/// as on Lanai. Never true if the ISA's calls push nothing.
fn is_aligned_after_push(model: &TargetModel, value: &Expr) -> Expr {
    let pushed = model.abi.registers.return_address.pushed_bytes();
    let before = add(value.clone(), constant(pushed.into(), 32));
    both(negate(is_aligned(model, value)), is_aligned(model, &before))
}

/// Whether only a test or a proof can say if the result may be in the stack pointer:
/// it can be there, and gets there in more than one step. If [`Rule::moves_sp`] has
/// the answer already, this follows it.
pub fn is_open(model: &TargetModel, rule: &Rule) -> Result<bool, String> {
    let sp = model.abi.registers.stack_pointer;
    Ok(!is_in_one_step(model, rule)
        && match rule.into {
            Some(register) => register == sp,
            None => Registers::new(model, rule)?.result_can_be(sp),
        })
}

/// Whether the stack pointer never has another value than its first and its last one,
/// if the result is there. Then the compiler may put it there, and nobody has to ask.
pub fn is_in_one_step(model: &TargetModel, rule: &Rule) -> bool {
    writes(model, rule) <= 1
}

/// How often the stack pointer gets a value if the result is there: from the
/// instructions, and from the copies that the compiler inserts before them. With
/// only one, it never has another value than its first and its last one.
pub fn writes(model: &TargetModel, rule: &Rule) -> usize {
    let sp = model.abi.registers.stack_pointer;
    let places = replaced(rule, rule.result());
    let is_there = |place: &Place| places.contains(place) || *place == Place::Fixed(sp);
    let outputs = |step: &Step| {
        let operands = step.operands.clone().into_iter();
        operands.filter_map(|operand| match operand {
            Operand::Register {
                input,
                output: Some(output),
            } => Some((input, output)),
            _ => None,
        })
    };
    let steps = rule.steps().iter();
    let written: Vec<_> = steps.clone().flat_map(outputs).map(|(_, o)| o).collect();
    let writes = steps.clone().filter(|step| {
        let mut implicit = model.instructions[step.form].implicit.iter();
        outputs(step).any(|(_, output)| is_there(&output))
            || implicit.any(|(r, access)| *r == sp && access.write != Write::Never)
    });
    // If an instruction of the rule calculates the old value, it can do so in the
    // same register, and it is counted already.
    let copies = steps.flat_map(outputs).filter(|(input, output)| {
        let is_copied = |input: &Place| *input != Place::Fixed(sp) && !written.contains(input);
        is_there(output) && input.as_ref().is_some_and(|i| i != output && is_copied(i))
    });
    writes.count() + copies.count()
}
