//! Which registers the generated compiler's own jumps, calls and returns use.
use isa_spec::{isa_specification::ArchitecturalRegister, syntax::OperandKind};
use model::{Idiom, IdiomOperand, TargetModel, Write};

use crate::sequence::Sequence;

/// The register that an operand of an idiom names, if it names one.
pub fn register(
    model: &TargetModel,
    idiom: &Idiom,
    operand: usize,
) -> Result<Option<ArchitecturalRegister>, String> {
    let form = &model.syntax.forms[idiom.form];
    let IdiomOperand::Value(value) = idiom.operands[operand] else {
        return Ok(None);
    };
    if form.operands[operand].operand.kind != OperandKind::Register {
        return Ok(None);
    }
    let mut registers = model.instructions[idiom.form].operands[operand]
        .registers
        .iter();
    let register = registers.find(|(number, _)| *number == value);
    let register = register.ok_or_else(|| format!("{}: no register {value}", form.form.name))?;
    Ok(Some(register.1))
}

/// What the steps of an idiom do with registers that LLVM does not choose.
pub fn sequence(model: &TargetModel, steps: &[Idiom]) -> Result<Sequence, String> {
    let mut sequence = Sequence::default();
    for idiom in steps {
        let (mut reads, mut writes) = (vec![], vec![]);
        for (index, facts) in model.instructions[idiom.form].operands.iter().enumerate() {
            let register = register(model, idiom, index)?;
            reads.extend(register.filter(|_| facts.access.needs_old_value()));
            writes.extend(register.filter(|_| facts.access.write != Write::Never));
        }
        let implicit = &model.instructions[idiom.form].implicit;
        sequence.add(model, implicit, reads, writes);
    }
    Ok(sequence)
}

/// The registers that can have the address of a jump or call through a register, in
/// the ABI's order.
pub fn address_registers(
    model: &TargetModel,
    steps: &[Idiom],
) -> Result<Vec<ArchitecturalRegister>, String> {
    // Those that an instruction of the idiom changes may be needed later.
    let changed = sequence(model, steps)?.defs;
    let roles = model.abi.registers.roles.iter().map(|role| role.register);
    let mut possible: Vec<_> = roles
        .filter(|register| model.is_allocatable(*register) && !changed.contains(register))
        .collect();
    for idiom in steps {
        let mut operands = idiom.operands.iter();
        let Some(index) = operands.position(|o| *o == IdiomOperand::Argument) else {
            continue;
        };
        let named = &model.instructions[idiom.form].operands[index].registers;
        possible.retain(|register| named.iter().any(|(_, r)| r == register));
        for pair in &model.syntax.forms[idiom.form].distinct {
            let other = match *pair {
                [a, b] if a == index => b,
                [a, b] if b == index => a,
                _ => continue,
            };
            let other = self::register(model, idiom, other)?;
            possible.retain(|register| Some(*register) != other);
        }
    }
    if possible.is_empty() {
        return Err("no allocatable register can have the address".into());
    }
    Ok(possible)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A call changes the register of the return address, which LLVM allocates on some
    /// ISAs. So the address must be in another one.
    #[test]
    fn a_call_keeps_the_address_out_of_what_it_changes() {
        let mut found = 0;
        for (machine, abi) in toy_isas::all() {
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let Some(call) = &model.idioms.call_register else {
                continue;
            };
            let changed = sequence(&model, call).unwrap().defs;
            let possible = address_registers(&model, call).unwrap();
            assert!(!possible.is_empty());
            for register in changed {
                found += usize::from(model.is_allocatable(register));
                assert!(!possible.contains(&register), "{}", machine.name);
            }
        }
        assert!(found > 0, "no call changes a register that LLVM allocates");
    }
}
