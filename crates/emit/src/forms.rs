//! The table of assembly forms that the encoder, disassembler, assembly printer
//! and assembly parser read. `templates/MCTargetDesc/Forms.h` describes it.
use std::fmt::Write;

use isa_spec::{
    bit::{Bit, BitPattern},
    syntax::{AliasOperand, NEGATIVE_ZERO, OperandKind, ResolvedOperand, Token},
};
use model::{OperandModel, TargetModel};

use crate::{Files, names, operands::layout, template::template};

pub fn emit(model: &TargetModel) -> Result<Files, String> {
    let mut files = Files::new();
    let id = &*model.names.id;
    template!("MCTargetDesc/Forms.h").fill(&mut files, &[("ID", id)]);
    let syntax = model.syntax.syntax;
    template!("MCTargetDesc/Forms.cpp").fill(
        &mut files,
        &[
            ("ID", id),
            ("COMMENT", &names::string(&syntax.comment)),
            ("REGISTER_PREFIX", &names::string(&syntax.register_prefix)),
            ("IMMEDIATE_PREFIX", &names::string(&syntax.immediate_prefix)),
        ],
    );
    files.insert("MCTargetDesc/Forms.inc".into(), table(model)?);
    Ok(files)
}

/// C++ arrays that the table points to. Equal ones are written once.
#[derive(Default)]
struct Arrays {
    definitions: String,
    names: std::collections::HashMap<String, String>,
}

impl Arrays {
    /// An expression for the array of `elements`.
    fn add(&mut self, element_type: &str, elements: impl IntoIterator<Item = String>) -> String {
        let elements: Vec<_> = elements.into_iter().collect();
        if elements.is_empty() {
            return "{}".into();
        }
        let contents = format!("{element_type} {{{}}}", elements.join(", "));
        let next = format!("Array{}", self.names.len());
        let name = self.names.entry(contents).or_insert_with(|| {
            let elements = elements.join(", ");
            writeln!(
                self.definitions,
                "constexpr {element_type} {next}[] = {{{elements}}};"
            )
            .expect("writing to a string");
            next
        });
        name.clone()
    }
}

fn table(model: &TargetModel) -> Result<String, String> {
    let mut arrays = Arrays::default();
    let mut forms = String::new();
    for (index, form) in model.syntax.forms.iter().enumerate() {
        let layout = layout(model, index);
        let facts = &model.instructions[index].operands;
        let mut operands = vec![];
        for (i, (operand, facts)) in form.operands.iter().zip(facts).enumerate() {
            let operand = self::operand(&mut arrays, model, operand, facts, layout.positions(i));
            operands.push(operand.map_err(|e| format!("{}: {e}", form.form.name))?);
        }
        let operands = arrays.add("FormOperand", operands);
        let text = tokens(&mut arrays, &form.text);
        let encodings = form.encodings.iter().map(|encoding| {
            let mask = bits(encoding, |bit| bit.is_concrete());
            format!(
                "{{{mask:#x}, {:#x}}}",
                bits(encoding, |bit| *bit == Bit::High)
            )
        });
        let encodings = arrays.add("FormPattern", encodings);
        writeln!(
            forms,
            "    {{{}, {}, {}, {:#x}, {operands}, {text}, {encodings}}},",
            names::opcode(form.form),
            names::string(&form.form.name),
            model.instructions[index].size,
            bits(&form.pattern, |bit| *bit == Bit::High),
        )
        .expect("writing to a string");
    }

    let mut aliases = String::new();
    for alias in &model.syntax.aliases {
        // Operands with one name must be equal. The table points to the first.
        let mut seen = vec![];
        let operands = alias.alias.operands.iter().enumerate().map(|(i, operand)| {
            let (kind, value) = match operand {
                AliasOperand::Value(value) => ("Value", *value),
                AliasOperand::Named(name) | AliasOperand::Several(name) => {
                    let first = seen.iter().find(|(seen, _)| *seen == name);
                    let first = first.map_or(i, |(_, index)| *index);
                    seen.push((name, first));
                    let kind = match operand {
                        AliasOperand::Several(_) => "Several",
                        _ => "SameAs",
                    };
                    (kind, first as i64)
                }
            };
            format!("{{AliasOperand::{kind}, {}}}", integer(value))
        });
        let operands: Vec<_> = operands.collect();
        let operands = arrays.add("AliasOperand", operands);
        let text = tokens(&mut arrays, &alias.text);
        let (target, preferred) = (alias.target, alias.alias.preferred);
        writeln!(
            aliases,
            "    {{{target}, {preferred}, {operands}, {text}}},"
        )
        .expect("writing to a string");
    }
    let aliases = match &*aliases {
        "" => "constexpr ArrayRef<FormAlias> AliasTable;\n".into(),
        _ => format!("constexpr FormAlias AliasTable[] = {{\n{aliases}}};\n"),
    };
    Ok(format!(
        "{}\nconstexpr Form FormTable[] = {{\n{forms}}};\n\n{aliases}",
        arrays.definitions
    ))
}

/// The bits of `pattern` that `is_set` selects, as an instruction word.
fn bits(pattern: &BitPattern, is_set: impl Fn(&Bit) -> bool) -> u64 {
    let bits = pattern.bits.iter();
    bits.fold(0, |word, bit| word << 1 | u64::from(is_set(bit)))
}

/// C++ has no literal for the smallest number, which stands for `-0`.
fn integer(value: i64) -> String {
    match value {
        NEGATIVE_ZERO => "NegativeZero".into(),
        _ => value.to_string(),
    }
}

fn tokens(arrays: &mut Arrays, text: &[Token]) -> String {
    let tokens = text.iter().map(|token| match token {
        Token::Literal(text) => format!("{{{}, -1}}", names::string(text)),
        Token::Operand(index) => format!("{{nullptr, {index}}}"),
    });
    arrays.add("FormToken", tokens)
}

fn operand(
    arrays: &mut Arrays,
    model: &TargetModel,
    operand: &ResolvedOperand,
    facts: &OperandModel,
    (result, input): (Option<usize>, Option<usize>),
) -> Result<String, String> {
    // The kind, whether numbers are signed, and `FormOperand::Parameter`.
    let (kind, signed, parameter) = match operand.operand.kind {
        OperandKind::Register => ("Register", false, 0),
        OperandKind::Immediate { signed } => ("Immediate", signed, 0),
        OperandKind::PcRelative { offset } => ("PCRelative", true, offset),
        OperandKind::SignMagnitude => ("SignMagnitude", true, 0),
        OperandKind::Rotated { step, signed } => ("Rotated", signed, step.into()),
        OperandKind::ExplicitRotation { step } => ("ExplicitRotation", false, step.into()),
        OperandKind::RegisterList => ("RegisterList", false, 0),
        OperandKind::Names(_) => ("Names", false, 0),
    };
    let bits = arrays.add("uint8_t", operand.bits.iter().map(ToString::to_string));
    let mut registers = vec![];
    if operand.operand.kind == OperandKind::RegisterList {
        // Bit N is register N, as the syntax table defines.
        for number in 0..operand.bits.len() {
            let mut roles = model.abi.registers.roles.iter();
            let role = roles.find(|role| {
                usize::from(role.register.identifier) == number && role.register.width == 32
            });
            let role = role.ok_or_else(|| format!("register {number} of a list has no name"))?;
            registers.push(format!("{{{number}, {}}}", names::register(role)));
        }
    }
    for &(value, register) in &facts.registers {
        let name = names::register_of(model, register)?;
        registers.push(format!("{{{value}, {name}}}"));
    }
    let registers = arrays.add("FormRegister", registers);
    let texts: &[_] = match &operand.operand.kind {
        OperandKind::Names(names) => names,
        _ => &[],
    };
    let texts = texts.iter();
    let texts = texts.map(|(value, text)| format!("{{{value}, {}}}", names::string(text)));
    let texts = arrays.add("FormName", texts);
    let relocations = arrays.add("uint8_t", facts.relocations.iter().map(ToString::to_string));
    let position = |position: Option<usize>| position.map_or("-1".into(), |p| p.to_string());
    Ok(format!(
        "{{{}, FormOperand::{kind}, {signed}, {}, {}, {parameter}, {}, {}, \
         {bits}, {registers}, {texts}, {relocations}}}",
        names::string(&operand.operand.name),
        operand.operand.low_zeros,
        operand.first_width,
        position(result),
        position(input),
    ))
}
