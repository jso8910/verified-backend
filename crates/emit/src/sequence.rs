use isa_spec::isa_specification::ArchitecturalRegister;
use model::{TargetModel, Write};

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
