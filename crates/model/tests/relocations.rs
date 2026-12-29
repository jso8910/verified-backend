//! What a relocation leaves in an operand must be the same for a known value,
//! which the assembler and the linker have, and for an unknown one, which the
//! solver sees.
use isa_abi::elf::ByteOrder;
use isa_spec::{
    bit::BitPattern, evaluator::evaluate, instruction_semantics::constant, machine::word_to_bits,
    semantic_matching::MachineState,
};
use model::{TargetModel, sequence::Semantics};
use rand::{RngExt, SeedableRng, rngs::StdRng};

#[test]
fn relocated_operands_agree_with_the_linker() {
    let mut targets = vec![
        (isa_arm::machine(), isa_arm::abi::aapcs32()),
        (isa_lanai::machine(), isa_lanai::abi::abi()),
        (isa_or1k::machine(), isa_or1k::abi::abi()),
        (isa_riscv::machine(), isa_riscv::abi::ilp32()),
    ];
    targets.extend(toy_isas::all());
    let mut rng = StdRng::seed_from_u64(1);
    for (machine, abi) in targets {
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let semantics = Semantics::new(&model);
        let mut seen = [0; 2];
        for (form, facts) in model.instructions.iter().enumerate() {
            let resolved = &model.syntax.forms[form];
            let operands = facts.operands.iter().enumerate();
            let relocations =
                operands.flat_map(|(index, o)| o.relocations.iter().map(move |r| (index, *r)));
            for (operand, index) in relocations {
                let relocation = &abi.elf.relocations[index];
                let name = (&machine.name, &resolved.form.name, &relocation.name);
                for _ in 0..200 {
                    let mut value = rng.random::<i32>() >> rng.random_range(0..32);
                    if rng.random() {
                        value -= value % relocation.alignment as i32;
                    }
                    let word = rng.random::<u64>() & u64::MAX >> (64 - resolved.pattern.len());
                    let known = apply(&model, form, index, value, word);
                    let unknown = constant((value as u32).into(), 32);
                    let unknown = semantics.relocated(form, operand, index, &unknown).unwrap();
                    let calculate = |expr| evaluate(expr, &MachineState::default()).unwrap();
                    let fits = calculate(&unknown.fits).value == 1;
                    assert_eq!(fits, known.is_some(), "{name:?} {value:#x}");
                    seen[usize::from(fits)] += 1;
                    if let Some(changed) = known {
                        let operand = &resolved.operands[operand];
                        let kept = word & !operand.insert(u64::MAX);
                        let bits = calculate(&unknown.bits).value as u64;
                        assert_eq!(changed, kept | operand.insert(bits), "{name:?} {value:#x}");
                    }
                }
            }
        }
        assert!(seen[1] > 200, "{}: {seen:?}", machine.name);
    }
}

/// The word that the linker makes, or nothing if the value does not fit.
fn apply(model: &TargetModel, form: usize, index: usize, value: i32, word: u64) -> Option<u64> {
    let relocation = &model.abi.elf.relocations[index];
    let order = model.machine.instruction_endianness;
    let width = model.syntax.forms[form].pattern.len();
    let bytes = order.bytes_from_bits(&word_to_bits(word.into(), width));
    let mut bytes = bytes.unwrap();
    let endianness = match relocation.byte_order {
        ByteOrder::Data => model.machine.data_endianness,
        ByteOrder::Instruction => order,
    };
    let signed = relocation.apply(value.into(), endianness, &mut bytes);
    let applied =
        signed.or_else(|_| relocation.apply((value as u32).into(), endianness, &mut bytes));
    applied.ok()?;
    Some(BitPattern::new(order.bits_from_bytes(&bytes)).to_int() as u64)
}
