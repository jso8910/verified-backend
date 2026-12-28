//! ARM has no syntax table yet, so this builds a plain one from the encodings.
//! It has conditions, register lists, the PC as an operand and effects that
//! many forms share, which the other targets lack.
mod common;

use common::{Checker, form};
use isa_spec::{
    bit::BitPattern,
    isa_specification::{ISA, InstructionField},
    machine::{Endianness, Machine},
    syntax::{AsmForm, Gap, Operand, OperandKind, Syntax},
};
use model::{TargetModel, Write};

/// Conditions with a form of their own: always and equal, and for branches also
/// not equal.
fn conditions(instruction: &str) -> &'static [&'static str] {
    match instruction {
        "branch_ops_b" => &["1110", "0000", "0001"],
        _ => &["1110", "0000"],
    }
}

fn operand(field: &InstructionField, all: &[InstructionField]) -> Option<Operand> {
    let name = field.name.as_deref()?;
    let has = |other: &str| all.iter().any(|f| f.name.as_deref() == Some(other));
    Some(match name {
        "block_reglist" => Operand::new(name, OperandKind::RegisterList, [name]),
        "branch_offset" => {
            Operand::new(name, OperandKind::PcRelative { offset: 8 }, [name]).low_zeros(2)
        }
        "imm12" => Operand::new(name, OperandKind::SignMagnitude, ["is_up_offset", name]),
        "imm8" if has("imm_ror_amt") => Operand::new(
            name,
            OperandKind::Rotated { step: 2 },
            ["imm_ror_amt", name],
        ),
        "imm8_high" => Operand::immediate("imm8", false, ["imm8_high", "imm8_low"]),
        "op2_imm_shift_amt" => Operand::immediate(name, false, [name]),
        _ if field.is_register_read || field.is_register_write => Operand::register(name),
        _ => return None,
    })
}

/// A form for each value of the fields that are not operands.
fn syntax(isa: &ISA) -> Syntax {
    let mut syntax = Syntax {
        comment: "@".into(),
        ..Default::default()
    };
    for instruction in &isa.instructions {
        let conditions = conditions(&instruction.name);
        for form in &instruction.forms {
            let fields = &form.fields;
            let operands: Vec<_> = fields.iter().filter_map(|f| operand(f, fields)).collect();
            let used: Vec<_> = operands.iter().flat_map(|o| &o.fields).cloned().collect();
            let mut choices: Vec<Vec<(String, String)>> = vec![vec![]];
            let mut start = 0;
            for field in fields {
                let (width, position) = (field.width(), start);
                start += width;
                let Some(name) = field.name.as_ref().filter(|n| !used.contains(n)) else {
                    continue;
                };
                let allowed = |value: &String| {
                    let value = BitPattern::parse(value);
                    !form
                        .constrain_variable_bits(&value, position, name)
                        .is_empty()
                };
                let values: Vec<String> = match name.as_str() {
                    "cond" => conditions.iter().map(|c| c.to_string()).collect(),
                    _ => (0..1 << width).map(|v| format!("{v:0width$b}")).collect(),
                };
                let values: Vec<_> = values.into_iter().filter(allowed).collect();
                choices = choices
                    .iter()
                    .flat_map(|choice| {
                        let extend =
                            |v: &String| [&choice[..], &[(name.clone(), v.clone())]].concat();
                        values.iter().map(extend)
                    })
                    .collect();
            }
            for choice in choices {
                let suffix = choice.iter().map(|(_, value)| format!("_{value}"));
                let name = format!("{}_{}", instruction.name, form.name);
                let name = name + suffix.collect::<String>().as_str();
                let text = operands.iter().map(|o| format!("${}", o.name));
                let text = format!("{name} {}", text.collect::<Vec<_>>().join(", "));
                let ids = (instruction.name.as_str(), form.name.as_str());
                let named = AsmForm::new(name.to_uppercase(), ids, text, operands.clone());
                let fix = |form: AsmForm, (name, value): &(String, String)| form.fix(name, value);
                syntax.forms.push(choice.iter().fold(named, fix));
            }
            let others = (0..15).map(|c| format!("{c:04b}"));
            for condition in others.filter(|c| !conditions.contains(&c.as_str())) {
                syntax.gaps.push(Gap {
                    instruction: instruction.name.clone(),
                    form: form.name.clone(),
                    fixed: vec![("cond".into(), BitPattern::parse(&condition))],
                    reason: "keeps this test short".into(),
                });
            }
        }
    }
    syntax
}

#[test]
fn arm() {
    let isa = isa_arm::definitions::isa();
    let machine = Machine {
        name: "armv4t".into(),
        syntax: syntax(&isa),
        isa,
        data_endianness: Endianness::Little,
        instruction_endianness: Endianness::Little,
        instruction_alignment: 4,
        pc_read_offset: 8,
        delay_slots: 0,
        delay_slot_exceptions: vec![],
        strict_alignment: false,
    };
    let abi = isa_arm::abi::aapcs32();
    let model = TargetModel::derive(&machine, &abi).unwrap_or_else(|e| panic!("{e}"));
    let count = model.instructions.len();
    assert!(count > 1500, "{count}");
    let mut checker = Checker::new(&model);
    // Every seventh form, to keep this short.
    for form in (0..count).step_by(7) {
        checker.check_form(form, 200);
    }
    checker.check_idioms();

    let inverse = |name: &str| form(&model, name).transfer.as_ref().unwrap().inverse;
    let name = |index: usize| model.syntax.forms[index].form.name.as_str();
    let equal = inverse("BRANCH_OPS_B_BASE_0000_0");
    assert_eq!(equal.map(name), Some("BRANCH_OPS_B_BASE_0001_0"));
    // It also stores a return address, on the same condition.
    let call = inverse("BRANCH_OPS_B_BASE_0000_1");
    assert_eq!(call, None);
    // ARMv4T needs two instructions for this.
    assert_eq!(model.idioms.call_register, None);
    // The conditions read flags.
    let implicit = |name| form(&model, name).implicit.len();
    assert_eq!(implicit("BRANCH_OPS_B_BASE_1110_0"), 0);
    assert_eq!(implicit("BRANCH_OPS_B_BASE_0000_0"), 1);

    // A load of several registers, which can include the PC.
    let load = form(&model, "BRANCH_OPS_BLOCK_TFR_BASE_1110_1_1_0");
    let [base, list] = &load.operands[..] else {
        panic!("a base and a list");
    };
    assert_eq!((base.access.read, base.access.write), (true, Write::Never));
    assert_eq!(
        (list.access.read, list.access.write),
        (false, Write::Always)
    );
    assert_eq!(list.registers.len(), 16);
    assert_eq!(load.memory.len(), 16);
}
