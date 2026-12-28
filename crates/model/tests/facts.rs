//! Compares every derived fact with concrete runs of each instruction.
mod common;

use common::{
    Checker, form, relocations,
    toys::{self, SP, Target, gpr, slots2, stack16},
};
use model::{Access, Address, Base, Destination, IdiomOperand, TargetModel, Write};

const RUNS: usize = 1500;

const READ: Access = Access {
    read: true,
    write: Write::Never,
};
const WRITTEN: Access = Access {
    read: false,
    write: Write::Always,
};

fn check(Target { machine, abi }: &Target, look: impl FnOnce(&TargetModel)) {
    let model = TargetModel::derive(machine, abi).unwrap_or_else(|e| panic!("{e}"));
    Checker::new(&model).check_all(RUNS);
    look(&model);
}

fn accesses(model: &TargetModel, name: &str) -> Vec<Access> {
    form(model, name)
        .operands
        .iter()
        .map(|o| o.access)
        .collect()
}

fn inverse<'m>(model: &'m TargetModel, name: &str) -> Option<&'m str> {
    let inverse = form(model, name).transfer.as_ref()?.inverse?;
    Some(&model.syntax.forms[inverse].form.name)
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
    });
}

#[test]
fn return_address_on_the_stack() {
    check(&stack16(), |model| {
        let two_address = Access {
            read: true,
            write: Write::Always,
        };
        assert_eq!(accesses(model, "ADD"), [READ, two_address]);
        assert_eq!(form(model, "ADD").implicit.len(), 2);
        let keeps = Access {
            read: false,
            write: Write::Sometimes,
        };
        assert_eq!(accesses(model, "MOVZ"), [READ, keeps]);
        // A base plus a register is not an address that the model describes.
        assert_eq!(form(model, "LOAD").memory[0].address, None);
        let literal = form(model, "LOAD_LITERAL").memory[0].address.clone();
        let expected = Address {
            base: Base::Fixed(gpr(toys::PC)),
            offset: Some(1),
            constant: -4,
        };
        assert_eq!(literal, Some(expected));
        let push = form(model, "PUSH").memory[0].address.clone().unwrap();
        assert_eq!((push.base, push.constant), (Base::Fixed(gpr(SP)), -4));
        assert_eq!(inverse(model, "BZ"), Some("BNZ"));
        assert_eq!(inverse(model, "BC"), None);
        assert_eq!(inverse(model, "BZC"), None);
        let ret = form(model, "RET").transfer.as_ref().unwrap();
        assert_eq!(ret.target, Destination::Memory(0));
        assert_eq!(form(model, "LOAD_IMMEDIATE").size, 4);

        assert_eq!(relocations(model, "BZ", "target"), ["BRANCH"]);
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
        assert_eq!(inverse(model, "BLT"), Some("BGE"));
        assert_eq!(inverse(model, "BGT"), None);
        // The operand decides when it jumps, so it is its own inverse nowhere.
        assert_eq!(inverse(model, "BRANCH"), None);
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
        for name in ["LOAD_UNSIGNED", "LOAD_ROTATED"] {
            let address = form(model, name).memory[0].address.clone().unwrap();
            assert_eq!((address.offset, address.constant), (Some(2), 0));
        }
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
