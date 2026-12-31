//! Finds instructions, and shows what they do.
use std::{collections::BTreeSet, sync::OnceLock};

use isa_spec::syntax::OperandKind;
use model::{
    TargetModel, Write,
    meaning::{Meaning, NOTATION, meaning},
};
use rules::work_list::Instruction;

use crate::{
    costs::Costs,
    tools::{FindInstructionsArguments, FoundInstructions, InstructionDetails, OperandType},
};

const NOTHING: &str = "No instruction fits everything that you gave. Try again with fewer filters";

/// All instructions of an ISA.
pub struct Catalog<'m> {
    model: &'m TargetModel<'m>,
    /// By form. Only a search needs them, and they never change.
    meanings: OnceLock<Vec<Meaning>>,
    pub costs: Costs<'m>,
}

impl<'m> Catalog<'m> {
    pub fn new(model: &'m TargetModel<'m>) -> Self {
        Self {
            model,
            meanings: OnceLock::new(),
            costs: Costs::new(model),
        }
    }

    fn meanings(&self) -> &[Meaning] {
        self.meanings.get_or_init(|| {
            let forms = 0..self.model.syntax.forms.len();
            let show = |form| {
                meaning(self.model, form).unwrap_or_else(|error| Meaning {
                    missing: vec![format!("everything: {error}")],
                    ..Meaning::default()
                })
            };
            forms.map(show).collect()
        })
    }

    /// The instructions that fit, the first `most` of them with everything about them.
    /// `notes` are the ones of the work list.
    pub fn find(
        &self,
        wanted: &FindInstructionsArguments,
        notes: &[Instruction],
        most: usize,
    ) -> Result<FoundInstructions, String> {
        let meanings = self.meanings();
        if let Some(operation) = &wanted.operation
            && !meanings.iter().any(|m| m.operations.contains(&**operation))
        {
            let all = meanings.iter().flat_map(|m| &m.operations);
            let all: BTreeSet<_> = all.copied().collect();
            let all: Vec<_> = all.into_iter().collect();
            let all = all.join(", ");
            return Err(format!(
                "no instruction has the operation {operation}. There are: {all}"
            ));
        }
        let registers = &self.model.abi.registers;
        let changes = wanted.changes.iter().map(|name| {
            let role = registers.named(name);
            let role = role.ok_or_else(|| format!("no register is called {name}"))?;
            Ok(role.register)
        });
        let changes = changes.collect::<Result<Vec<_>, String>>()?;
        let kinds = wanted.operands.clone().map(sorted);
        let part = wanted.name.as_deref().unwrap_or_default().to_uppercase();

        let fits = |form: &usize| {
            let syntax = &self.model.syntax.forms[*form];
            let facts = &self.model.instructions[*form];
            let is_changed = |wanted| {
                let mut implicit = facts.implicit.iter();
                implicit
                    .any(|(register, access)| register == wanted && access.write != Write::Never)
            };
            let operation = wanted.operation.as_deref();
            let own = syntax.operands.iter().map(|o| kind(&o.operand.kind));
            syntax.form.name.to_uppercase().contains(&part)
                && operation.is_none_or(|wanted| meanings[*form].operations.contains(wanted))
                && kinds
                    .as_ref()
                    .is_none_or(|kinds| *kinds == sorted(own.collect()))
                && changes.iter().all(is_changed)
        };
        let details = |form: usize| {
            let name = self.name(form);
            let note = notes.iter().find(|note| note.name == *name);
            let Meaning {
                operands,
                effects,
                missing,
                ..
            } = meanings[form].clone();
            InstructionDetails {
                is_usable: note.is_none_or(|note| note.is_usable),
                note: note.map(|note| note.reason.clone()),
                name: name.clone(),
                cost: self.costs.of_form(form),
                operands,
                effects,
                missing,
            }
        };
        let forms = 0..self.model.syntax.forms.len();
        let mut found: Vec<_> = forms.filter(fits).collect();
        // The one with exactly this name is first. The sort keeps the order otherwise.
        found.sort_by_cached_key(|form| {
            let name = self.name(*form);
            let mut notes = notes.iter();
            let is_unusable = notes.any(|note| note.name == *name && !note.is_usable);
            (name.to_uppercase() != part, is_unusable)
        });
        let others = found.split_off(most.min(found.len()));
        Ok(FoundInstructions {
            notation: match found.is_empty() {
                true => NOTHING,
                false => NOTATION,
            },
            instructions: found.into_iter().map(details).collect(),
            others: others
                .into_iter()
                .map(|other| self.name(other).clone())
                .collect(),
        })
    }

    fn name(&self, form: usize) -> &String {
        &self.model.syntax.forms[form].form.name
    }
}

fn kind(kind: &OperandKind) -> OperandType {
    match kind {
        OperandKind::Register => OperandType::Register,
        OperandKind::RegisterList => OperandType::RegisterSet,
        OperandKind::PcRelative { .. } => OperandType::Distance,
        OperandKind::Names(_) => OperandType::Choice,
        OperandKind::Immediate { .. }
        | OperandKind::OnesElsewhere
        | OperandKind::SignMagnitude
        | OperandKind::Rotated { .. }
        | OperandKind::ExplicitRotation { .. } => OperandType::Number,
    }
}

fn sorted(mut kinds: Vec<OperandType>) -> Vec<OperandType> {
    kinds.sort();
    kinds
}
