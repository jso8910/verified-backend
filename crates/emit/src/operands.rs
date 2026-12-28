//! How an assembly form's operands become those of an LLVM instruction.
//!
//! LLVM lists results first, then inputs. A register that an instruction both
//! reads and writes appears twice, and the two are tied to one register.
use isa_spec::syntax::OperandKind;
use model::{TargetModel, Write};

/// An operand of an `MCInst` or `MachineInstr`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LlvmOperand {
    /// Index of the form's operand.
    pub operand: usize,
    /// For the input half of a register that is also a result, the position of
    /// that result.
    pub tied_to: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// How many of `operands` are results.
    pub results: usize,
    pub operands: Vec<LlvmOperand>,
}

impl Layout {
    /// Positions of a form's operand as a result and as an input.
    pub fn positions(&self, operand: usize) -> (Option<usize>, Option<usize>) {
        let find = |range: std::ops::Range<usize>| {
            let mut range = range;
            range.find(|&i| self.operands[i].operand == operand)
        };
        (
            find(0..self.results),
            find(self.results..self.operands.len()),
        )
    }
}

/// Operands of the LLVM instruction for form number `form`.
///
/// Register lists are inputs that hold a mask. LLVM cannot see which registers
/// such an instruction uses, so only assembly may contain it.
pub fn layout(model: &TargetModel, form: usize) -> Layout {
    let kinds = model.syntax.forms[form]
        .operands
        .iter()
        .map(|o| &o.operand.kind);
    let operands = kinds.zip(&model.instructions[form].operands).enumerate();
    let mut results = vec![];
    let mut inputs = vec![];
    for (operand, (kind, facts)) in operands {
        let is_result = *kind == OperandKind::Register && facts.access.write != Write::Never;
        let tied_to = is_result.then_some(results.len());
        if is_result {
            results.push(LlvmOperand {
                operand,
                tied_to: None,
            });
        }
        // A register that may keep its old value depends on it.
        if !is_result || facts.access.read || facts.access.write == Write::Sometimes {
            inputs.push(LlvmOperand { operand, tied_to });
        }
    }
    Layout {
        results: results.len(),
        operands: [results, inputs].concat(),
    }
}
