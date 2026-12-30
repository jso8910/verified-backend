//! Which registers instructions use besides those that LLVM chooses.
use isa_spec::isa_specification::ArchitecturalRegister;
use model::{TargetModel, Write};

use crate::{Node, Operand, Place, Rule, operation::Operation};

/// What instructions in a row do with registers that LLVM does not choose.
/// Registers with a hard-wired value don't count.
#[derive(Default)]
pub struct Sequence {
    /// Read, unless an earlier instruction wrote them.
    pub uses: Vec<ArchitecturalRegister>,
    pub defs: Vec<ArchitecturalRegister>,
    /// Whether an instruction reads what an earlier one wrote.
    pub passes_value: bool,
}

impl Sequence {
    /// Adds an instruction of a form whose operands name `reads` and `writes`.
    pub fn add(
        &mut self,
        model: &TargetModel,
        form: usize,
        reads: impl IntoIterator<Item = ArchitecturalRegister>,
        writes: impl IntoIterator<Item = ArchitecturalRegister>,
    ) {
        let implicit = &model.instructions[form].implicit;
        let is_variable = |r: &ArchitecturalRegister| model.abi.registers.constant(*r).is_none();
        let read = implicit.iter().filter(|(_, a)| a.needs_old_value());
        for register in reads.into_iter().chain(read.map(|(r, _)| *r)) {
            if self.defs.contains(&register) {
                self.passes_value = true;
            } else if is_variable(&register) && !self.uses.contains(&register) {
                self.uses.push(register);
            }
        }
        let written = implicit.iter().filter(|(_, a)| a.write != Write::Never);
        for register in writes.into_iter().chain(written.map(|(r, _)| *r)) {
            if is_variable(&register) && !self.defs.contains(&register) {
                self.defs.push(register);
            }
        }
    }
}

impl Rule {
    /// What its instructions do with the registers that it fixes.
    pub fn sequence(&self, model: &TargetModel) -> Sequence {
        let mut sequence = Sequence::default();
        for step in self.steps() {
            let (mut reads, mut writes) = (vec![], vec![]);
            for operand in &step.operands {
                if let Operand::Register { input, output } = operand {
                    for (place, registers) in [(input, &mut reads), (output, &mut writes)] {
                        if let Some(Place::Fixed(register)) = place {
                            registers.push(*register);
                        }
                    }
                }
            }
            sequence.add(model, step.form, reads, writes);
        }
        sequence
    }

    /// The fixed registers that it changes besides its result, such as flags.
    pub fn changes(&self, model: &TargetModel) -> Vec<ArchitecturalRegister> {
        let mut changed = self.sequence(model).defs;
        changed.retain(|register| self.into != Some(*register));
        changed
    }

    /// Whether its instructions stay one pseudo-instruction until registers are
    /// allocated: if they pass a value in a fixed register or in flags, and for
    /// each branch, because later passes reverse and move whole branches.
    pub fn is_pseudo(&self, model: &TargetModel) -> bool {
        matches!(self.pattern, Node::Operation(Operation::Branch, _))
            || self.sequence(model).passes_value
    }
}
