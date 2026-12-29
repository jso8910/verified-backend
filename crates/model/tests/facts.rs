//! Compares every derived fact with concrete runs of each instruction.
mod common;

use isa_abi::Abi;
use isa_spec::{instruction_semantics::add, machine::Machine};

use common::{
    Checker, form, inverse, relocations,
    toys::{self, PC, SP, Target, fixed, gpr, set, set_fixed, signed, slots2, stack16, toy},
};
use model::{Access, Address, Base, Destination, Idiom, IdiomOperand, TargetModel, Write};

fn derive<'a>(machine: &'a Machine, abi: &'a Abi) -> TargetModel<'a> {
    TargetModel::derive(machine, abi).unwrap_or_else(|e| panic!("{}: {e}", machine.name))
}

const RUNS: usize = 1500;

const READ: Access = Access {
    read: true,
    write: Write::Never,
};
const WRITTEN: Access = Access {
    read: false,
    write: Write::Always,
};

fn check(target: &Target, look: impl FnOnce(&TargetModel)) {
    check_runs(target, RUNS, look);
}

fn check_runs(target: &Target, runs: usize, look: impl FnOnce(&TargetModel)) {
    let model = derive(&target.machine, &target.abi);
    Checker::new(&model).check_all(runs);
    look(&model);
}

fn accesses(model: &TargetModel, name: &str) -> Vec<Access> {
    form(model, name)
        .operands
        .iter()
        .map(|o| o.access)
        .collect()
}

#[test]
fn rv32im() {
    let target = Target {
        machine: isa_riscv::machine(),
        abi: isa_riscv::abi::ilp32(),
    };
    check(&target, |model| {
        // Writes to x0 are guarded, but do not make a write uncertain.
        assert_eq!(accesses(model, "ADD"), [WRITTEN, READ, READ]);
        assert!(form(model, "LW").memory[0].definite);
        for (a, b) in [("BEQ", "BNE"), ("BLT", "BGE"), ("BLTU", "BGEU")] {
            assert_eq!(inverse(model, a), Some(b));
            assert_eq!(inverse(model, b), Some(a));
        }
        assert_eq!(relocations(model, "JAL", "target"), ["R_RISCV_JAL"]);
        // Two instructions, so it belongs to no operand.
        let all = model.instructions.iter().flat_map(|i| &i.operands);
        let call = model.abi.elf.relocations.iter();
        let call = call.clone().position(|r| r.name == "R_RISCV_CALL_PLT");
        assert!(all.clone().all(|o| !o.relocations.contains(&call.unwrap())));
        assert_eq!(model.names.id, "VBRv32im");
        assert_eq!(model.names.triple, "vbrv32im");
        let nop = &model.idioms.nop;
        assert_eq!(model.syntax.forms[nop.form].form.name, "ADDI");
        assert_eq!(nop.operands, [IdiomOperand::Value(0); 3]);
    });
}

#[test]
fn or1k() {
    let target = Target {
        machine: isa_or1k::machine(),
        abi: isa_or1k::abi::abi(),
    };
    check(&target, |model| {
        assert_eq!(inverse(model, "BF"), Some("BNF"));
        assert_eq!(form(model, "BF").delay_slots, 1);
        let link = Some(Base::Fixed(isa_or1k::definitions::gpr(9)));
        let call = form(model, "JALR").transfer.as_ref().unwrap();
        assert_eq!(call.link, link);
        assert_eq!(relocations(model, "JAL", "target"), ["R_OR32_JUMPTARG"]);
        assert_eq!(
            relocations(model, "MOVHI", "imm"),
            ["R_OR32_CONST", "R_OR32_CONSTH"]
        );
        // Split over two fields, and the ABI has no relocation for that.
        assert!(relocations(model, "SW", "offset").is_empty());
        // It is always 0, and `NOP_K` has every other number.
        assert!(relocations(model, "NOP", "imm").is_empty());
        assert!(!relocations(model, "NOP_K", "imm").is_empty());
    });
}

#[test]
fn a_call_in_steps() {
    // The PC reads as 4 bytes ahead.
    let address = |name: &str, opcode: &str| {
        let fields = format!("imm:16 0000 {opcode} %rd:4 0111");
        toy(
            name,
            &fields,
            vec![set("rd", add(fixed(PC), signed("imm", 0)))],
        )
    };
    let mut fenced = address("fenced", "0010");
    fenced.1.side_effects = Some("does something else".into());
    let far = vec![set_fixed(PC, signed("target", 0))];
    let far = toy("jump_absolute", "target:28 1111", far);
    let mut target = stack16();
    let toys = [far, fenced, address("address", "0011")];
    target.replace(&["call", "call_register"], toys);
    check(&target, |model| {
        let far = form(model, "JUMP_ABSOLUTE").transfer.as_ref().unwrap();
        assert_eq!(far.target, Destination::Absolute(0));
        // It reaches further, but only if the program is in the right place.
        assert_eq!(idiom_form(model, &model.idioms.jump), "JUMP");
        // The first register that a call may change and that has no argument.
        let scratch = IdiomOperand::Value(4);
        let expected = |jump| {
            // To the end of all three, which have 4 + 2 + 2 bytes.
            let distance = IdiomOperand::Value(8 - 4);
            [
                ("ADDRESS", vec![distance, scratch]),
                ("PUSH", vec![scratch]),
                (jump, vec![IdiomOperand::Argument]),
            ]
        };
        assert_eq!(steps(model, &model.idioms.call), expected("JUMP"));
        let call_register = model.idioms.call_register.as_ref().unwrap();
        assert_eq!(steps(model, call_register), expected("JUMP_REGISTER"));
    });
}

#[test]
fn lanai() {
    let target = Target {
        machine: isa_lanai::machine(),
        abi: isa_lanai::abi::abi(),
    };
    // It has many forms, and all passed with `RUNS` too.
    check_runs(&target, 300, |model| {
        assert_eq!(inverse(model, "BEQ"), Some("BNE"));
        let branch = form(model, "BEQ").transfer.as_ref().unwrap();
        assert_eq!(branch.target, Destination::Absolute(0));
        // `lo` has no meaning for a number that ends in 16 zeros.
        let [low, high] = ["ADD_RI_LO", "ADD_RI_HI"].map(|name| relocations(model, name, "imm"));
        assert_eq!(low, ["R_LANAI_HI16", "R_LANAI_LO16"]);
        assert_eq!(high, ["R_LANAI_HI16"]);
        // r0 and r1 read as constants, which does not change what a base is.
        let load = form(model, "LD_RM").memory[0].address.clone().unwrap();
        assert_eq!((load.base, load.offset), (Base::Operand(1), Some(0)));
        // The return address is after the delay slot of the jump: 4 * 4 bytes.
        let value = IdiomOperand::Value;
        let expected = [
            ("ADD_RI_LO", vec![value(2), value(16), value(3)]),
            ("ST_RM_PRE", vec![value(3), value(-4), value(4)]),
            ("BT", vec![IdiomOperand::Argument]),
        ];
        assert_eq!(steps(model, &model.idioms.call), expected);
        assert_eq!(model.idioms.call_register.as_ref().unwrap().len(), 3);
        // A load with two delay slots.
        let ret = &model.idioms.ret;
        assert_eq!(idiom_form(model, ret), "LD_RM_POST_PC");
        assert_eq!(model.instructions[ret.form].delay_slots, 2);
    });
}

#[test]
fn return_address_on_the_stack() {
    check(&stack16(), |model| {
        // A base plus a register is not an address that the model describes.
        assert_eq!(form(model, "LOAD").memory[0].address, None);
        let push = form(model, "PUSH").memory[0].address.clone().unwrap();
        assert_eq!((push.base, push.constant), (Base::Fixed(gpr(SP)), -4));
        let ret = form(model, "RET").transfer.as_ref().unwrap();
        assert_eq!(ret.target, Destination::Memory(0));
        assert_eq!(form(model, "LOAD_IMMEDIATE").size, 4);

        assert_eq!(relocations(model, "JUMP", "target"), ["JUMP"]);
        assert_eq!(
            relocations(model, "LOAD_IMMEDIATE", "imm"),
            ["IMMEDIATE", "HALF"]
        );
        let nop = &model.idioms.nop;
        assert_eq!(model.syntax.forms[nop.form].form.name, "MOV");
        assert!(model.idioms.call_register.is_some());
        let jump = &model.syntax.forms[model.idioms.jump.form];
        assert_eq!(jump.form.name, "JUMP");
    });
}

#[test]
fn two_delay_slots() {
    check(&slots2(), |model| {
        assert_eq!(form(model, "BLT").delay_slots, 2);
        assert_eq!(form(model, "CALL_SHORT").delay_slots, 1);
        assert_eq!(form(model, "ADD").delay_slots, 0);
        for name in ["CALL", "CALL_SHORT"] {
            let transfer = form(model, name).transfer.as_ref().unwrap();
            assert_eq!(transfer.link, Some(Base::Fixed(gpr(toys::LINK))));
        }
        // It changes rd in every case, and ra too if they differ.
        let update = accesses(model, "LOAD_UPDATE");
        assert_eq!(update[0], WRITTEN);
        assert_eq!((update[1].read, update[1].write), (true, Write::Always));
        let conditional = &form(model, "LOAD_IF").memory[0];
        assert!(!conditional.definite);
        assert_eq!(conditional.address.as_ref().unwrap().constant, -4);
        let load = form(model, "LOAD").memory[0].address.clone().unwrap();
        assert_eq!((load.base, load.offset), (Base::Operand(1), Some(2)));
        let shaped = form(model, "LOAD_ELSE").memory[0].address.clone().unwrap();
        assert_eq!((shaped.base, shaped.constant), (Base::Operand(1), 8));
        let twice = form(model, "JUMP_TWICE").transfer.as_ref().unwrap();
        assert!(!twice.conditional);
        let rounded = form(model, "JUMP_ROUNDED").transfer.as_ref().unwrap();
        assert_eq!(rounded.target, Destination::Label(0));
        assert_eq!(
            form(model, "COUNT_DOWN").transfer.as_ref().unwrap().link,
            None
        );
        assert!(form(model, "NESTED").implicit.is_empty());
        let unsigned = &form(model, "LOAD_UNSIGNED").memory[0].address;
        assert_eq!(unsigned.as_ref().unwrap().offset, Some(2));
        let jump = form(model, "JUMP_PLAIN").transfer.clone().unwrap();
        let expected = Destination::Register(Address {
            base: Base::Operand(0),
            offset: Some(1),
            constant: 8,
        });
        assert_eq!(jump.target, expected);
        // An offset of -8 cancels the constant.
        let ret = &model.idioms.ret.operands;
        assert_eq!(ret[..], [14, -8].map(IdiomOperand::Value));
        assert_eq!(relocations(model, "CALL", "target"), ["CALL"]);
        assert_eq!(relocations(model, "BLT", "target"), ["BRANCH"]);
    });
}

/// Checks the shared toy ISA with this name.
fn check_shared(name: &str, look: impl FnOnce(&TargetModel)) {
    let mut toys = toy_isas::all().into_iter();
    let (machine, abi) = toys.find(|(m, _)| m.name == name).unwrap();
    check(&Target { machine, abi }, look);
}

fn steps<'m>(model: &'m TargetModel, idioms: &[Idiom]) -> Vec<(&'m str, Vec<IdiomOperand>)> {
    let steps = idioms.iter();
    let steps = steps.map(|step| (idiom_form(model, step), step.operands.clone()));
    steps.collect()
}

fn idiom_form<'m>(model: &'m TargetModel, idiom: &Idiom) -> &'m str {
    &model.syntax.forms[idiom.form].form.name
}

#[test]
fn toymin() {
    check_shared("toymin", |model| {
        assert_eq!(inverse(model, "BLTU"), Some("BGEU"));
        assert_eq!(idiom_form(model, &model.idioms.nop), "NOP");
        assert_eq!(model.idioms.ret.operands, [IdiomOperand::Value(15)]);
    });
}

#[test]
fn toyflags() {
    check_shared("toyflags", |model| {
        assert_eq!(form(model, "ADD").implicit.len(), 4);
        assert!(form(model, "MOV").implicit.is_empty());
        assert_eq!(form(model, "CALL").delay_slots, 1);
        // The address after the slot.
        let call = form(model, "CALL").transfer.as_ref().unwrap();
        assert!(call.link.is_some());
        for (a, b) in [("BEQ", "BNE"), ("BLT", "BGE"), ("BCS", "BCC")] {
            assert_eq!(inverse(model, a), Some(b));
        }
    });
}

#[test]
fn toyshort() {
    check_shared("toyshort", |model| {
        let both = Access {
            read: true,
            write: Write::Always,
        };
        assert_eq!(accesses(model, "ADD"), [both, READ]);
        // The base is the PC as an instruction reads it, 4 after its address.
        let pool = form(model, "LDPC").memory[0].address.clone().unwrap();
        assert_eq!(pool.base, Base::Fixed(model.machine.isa.pc));
        assert_eq!((pool.offset, pool.constant), (Some(1), -4));
        assert_eq!(idiom_form(model, &model.idioms.nop), "NOP");
        assert_eq!(idiom_form(model, &model.idioms.ret), "RET");
    });
}

#[test]
fn toymixed() {
    check_shared("toymixed", |model| {
        let write = accesses(model, "CMOVZ")[0].write;
        assert_eq!(write, Write::Sometimes);
        let sizes = ["CMV", "ADD", "MOVI32"].map(|name| form(model, name).size);
        assert_eq!(sizes, [2, 4, 6]);
    });
    // The shorter instruction wins, whatever their order.
    let (mut machine, abi) = (toy_isas::toymixed::machine(), toy_isas::toymixed::abi());
    for _ in 0..2 {
        machine.syntax.forms.reverse();
        let model = derive(&machine, &abi);
        assert_eq!(idiom_form(&model, &model.idioms.jump_register), "CJR");
        assert_eq!(idiom_form(&model, &model.idioms.ret), "CRET");
    }
}
