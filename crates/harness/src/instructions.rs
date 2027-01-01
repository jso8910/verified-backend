//! Finds instructions, and shows what they do.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Display,
    sync::OnceLock,
};

use isa_spec::syntax::OperandKind;
use model::{
    TargetModel, Write,
    meaning::{Meaning, NOTATION, meanings},
};
use rules::{
    operation::{Binary, Comparison, Operation, Unary},
    work_list::Instruction,
};

use crate::{
    costs::Costs,
    shared::{first_part, seen, shown_length},
    texts::{fill_known, find_instructions as text},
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
            let show = |meaning: Result<_, String>| {
                meaning.unwrap_or_else(|error| Meaning {
                    missing: vec![format!("everything: {error}")],
                    ..Meaning::default()
                })
            };
            meanings(self.model).into_iter().map(show).collect()
        })
    }

    /// The instructions that fit, the first ones with everything about them: at most `count`,
    /// and with at most this many characters, but at least one. The names of all count first,
    /// because nobody can ask for an instruction without its name. `notes` are the ones of the
    /// work list.
    pub fn find(
        &self,
        wanted: &FindInstructionsArguments,
        notes: &[Instruction],
        (count, characters): (usize, usize),
    ) -> Result<FoundInstructions, String> {
        let meanings = self.meanings();
        let operation = wanted.operation.as_deref();
        let words = operation.map(|name| self.words(name)).transpose()?;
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
            let own = syntax.operands.iter().map(|o| kind(&o.operand.kind));
            syntax.form.name.to_uppercase().contains(&part)
                && words.as_ref().is_none_or(|words| {
                    let mut words = words.iter();
                    words.any(|word| meanings[*form].operations.contains(word))
                })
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
        let fits_any = !found.is_empty();
        let names = found.iter().map(|form| &**self.name(*form));
        let seen = seen(wanted.after.as_deref(), names)
            .map_err(|name| fill_known(text("no instruction to go on"), &[("name", &name)]))?;
        found.drain(..seen);
        let mut others: Vec<_> = found.iter().map(|form| self.name(*form).clone()).collect();
        // The conditions count like the names, also if only instructions that do not fit need them.
        let conditions = |forms: &[usize]| -> Vec<String> {
            let all = forms.iter().flat_map(|form| &meanings[*form].conditions);
            // A name stands for the same condition in all forms.
            let all: BTreeMap<_, _> = all.collect();
            let explained = all.into_iter().map(|(name, condition)| {
                let values: [(&str, &dyn Display); 2] = [("name", name), ("condition", condition)];
                fill_known(text("named condition"), &values)
            });
            explained.collect()
        };
        found.truncate(count);
        let used = match conditions(&found) {
            all if all.is_empty() => 0,
            all => shown_length(&all),
        };
        let left = characters.saturating_sub(shown_length(&others) + used);
        let instructions = first_part(found.iter().copied().map(details), left);
        let conditions = conditions(&found[..instructions.len()]);
        others.drain(..instructions.len());
        let last = instructions.last().filter(|_| !others.is_empty());
        let note = last.map(|last| {
            let values: [(&str, &dyn Display); 2] =
                [("count", &others.len()), ("name", &last.name)];
            fill_known(text("more instructions"), &values)
        });
        let other_words = operation.zip(words.as_ref());
        let other_words = other_words.filter(|(name, words)| !words.contains(name));
        Ok(FoundInstructions {
            words: other_words.map(|(name, words)| {
                let words: Vec<_> = words.iter().map(|word| format!("`{word}`")).collect();
                format!(
                    "The effects have no word `{name}`, so these are the instructions with {}. \
                     Check in the effects which of them does what you need.",
                    words.join(" or ")
                )
            }),
            notation: match fits_any {
                true => NOTATION,
                false => NOTHING,
            },
            conditions,
            instructions,
            others,
            note,
        })
    }

    /// The words of the effects on this ISA for an operation, which can be one of them itself or
    /// an operation of rules.
    fn words<'a>(&self, name: &'a str) -> Result<Vec<&'a str>, String> {
        let all = self.meanings().iter().flat_map(|m| &m.operations);
        let all: BTreeSet<_> = all.copied().collect();
        if all.contains(name) {
            return Ok(vec![name]);
        }
        let operation = Operation::named(name);
        let mut words = operation.map_or(vec![], |operation| words(operation).to_vec());
        words.retain(|word| all.contains(word));
        if !words.is_empty() {
            return Ok(words);
        }
        let all = all.into_iter().collect::<Vec<_>>().join(", ");
        Err(match operation {
            Some(_) => format!(
                "the effects of the instructions have no word for `{name}`. An instruction can \
                 still do it, described with other words, so also search by name. The words are: \
                 {all}"
            ),
            None => format!("no instruction has the operation {name}. There are: {all}"),
        })
    }

    fn name(&self, form: usize) -> &String {
        &self.model.syntax.forms[form].form.name
    }
}

/// How [`meaning`] can write an operation of rules. Several operations share a word, such as
/// both shifts to the right, where the operands show the difference.
fn words(operation: Operation) -> &'static [&'static str] {
    use Binary::*;
    match operation {
        Operation::Binary(operation) => match operation {
            Add => &["+"],
            Sub => &["-"],
            Mul | MulHighUnsigned | MulHighSigned => &["*"],
            DivUnsigned | DivSigned => &["divu"],
            RemUnsigned | RemSigned => &["remu"],
            And => &["&"],
            Or => &["|"],
            Xor => &["^"],
            ShiftLeft => &["<<"],
            ShiftRightLogical | ShiftRightArithmetic => &[">>"],
            RotateLeft | RotateRight => &["rotr"],
            _ => &[],
        },
        Operation::Compare(Comparison::Eq | Comparison::Ne) => &["==", "!="],
        Operation::Compare(_) => &["<", ">="],
        Operation::Unary(Unary::CountOnes) => &["ctpop"],
        Operation::SignExtend(_) => &["sext"],
        Operation::Select => &["select"],
        Operation::Load { bits: 8, .. } => &["load8"],
        Operation::Load { bits: 16, .. } => &["load16"],
        Operation::Load { .. } => &["load32"],
        Operation::Store(8) => &["store8"],
        Operation::Store(16) => &["store16"],
        Operation::Store(_) => &["store32"],
        Operation::Branch => &["jump"],
        Operation::Value | Operation::Copy | Operation::Unary(_) | Operation::Ternary(_) => &[],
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

#[cfg(test)]
mod tests {
    use super::*;

    /// On ARM, the conditions and the names of shifts were half of the characters (Q566).
    #[test]
    fn explains_a_long_condition_once() {
        let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let catalog = Catalog::new(&model);
        let find = |name: &str, most| {
            let wanted = FindInstructionsArguments {
                name: Some(name.into()),
                ..FindInstructionsArguments::default()
            };
            catalog.find(&wanted, &[], most).unwrap()
        };
        let most = 10_000;
        let found = find("ADD", (1_000, most));
        let uses = |found: &FoundInstructions| {
            let effects = found.instructions.iter().flat_map(|one| &one.effects);
            effects
                .filter(|effect| effect.starts_with("if cond"))
                .count()
        };
        assert!(uses(&found) > 1);
        let [condition] = &found.conditions[..] else {
            panic!("{:?}", found.conditions);
        };
        assert!(condition.contains("`cond`") && condition.contains("`select(cond == 0, cpsr_z,"));
        let meanings = shown_length(&found.instructions);
        let text = serde_json::to_string(&found.instructions).unwrap();
        assert!(!text.contains("select(cond"));
        // The limit counts the condition too, but not the brackets and commas of the list.
        let punctuation = found.instructions.len() + 1;
        let all_names: Vec<_> = {
            let shown = found.instructions.iter().map(|one| &one.name);
            shown.chain(&found.others).collect()
        };
        let used = shown_length(&all_names) + shown_length(&found.conditions) + meanings;
        assert!(used - punctuation <= most, "{used}");

        // Nobody reads about a condition that no shown instruction has.
        let found = find("ADD_R", (1, most));
        assert_eq!((uses(&found), &found.conditions), (0, &vec![]));
        assert!(
            serde_json::to_value(&found)
                .unwrap()
                .get("conditions")
                .is_none()
        );
    }
}
