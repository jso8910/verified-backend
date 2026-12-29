//! ARMv4T has conditions, register lists, the PC as an operand and effects that
//! many forms share, which the other targets lack.
mod common;

use std::thread;

use common::{Checker, form, inverse};
use model::{Address, Base, Destination, TargetModel, Write};

const THREADS: usize = 4;

#[test]
fn arm() {
    let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
    let model = TargetModel::derive(&machine, &abi).unwrap_or_else(|e| panic!("{e}"));
    thread::scope(|scope| {
        for start in 0..THREADS {
            let model = &model;
            scope.spawn(move || {
                let forms = (start..model.instructions.len()).step_by(THREADS);
                Checker::new(model).check_forms(forms, 200);
            });
        }
    });
    Checker::new(&model).check_idioms();

    for (a, b) in [("BEQ", "BNE"), ("BHI", "BLS"), ("BGT", "BLE")] {
        assert_eq!(inverse(&model, a), Some(b));
        assert_eq!(inverse(&model, b), Some(a));
    }
    // It also stores a return address, on the same condition.
    assert_eq!(inverse(&model, "BL_COND"), None);
    // ARMv4T needs two instructions for this.
    // `mov lr, pc` and a jump. The PC reads as 8 bytes ahead.
    let steps = model.idioms.call_register.as_ref().unwrap().iter();
    let names = steps.map(|step| &*model.syntax.forms[step.form].form.name);
    assert_eq!(Vec::from_iter(names), ["MOV_R", "MOV_R_PC"]);
    // The simplest of the additions and moves that write the PC.
    let jump = model.idioms.jump_register.form;
    assert_eq!(model.syntax.forms[jump].form.name, "MOV_R_PC");
    let implicit = |name| form(&model, name).implicit.len();
    assert_eq!((implicit("B"), implicit("BEQ")), (0, 1));

    // An immediate that the assembly writes as a rotated byte.
    let target = |name| form(&model, name).transfer.clone().unwrap().target;
    let sum = Destination::Register(Address {
        base: Base::Operand(0),
        offset: Some(1),
        constant: 0,
    });
    assert_eq!(target("ADD_I_PC"), sum);
    // The shift can be any amount, so this is no address with a constant.
    assert_eq!(target("ADD_RSI_PC"), Destination::Other);
    // A sign and a magnitude, and the base also changes.
    let load = form(&model, "LDR_I_PRE");
    let address = load.memory[0].address.clone().unwrap();
    assert_eq!((address.base, address.offset), (Base::Operand(1), Some(2)));
    assert_eq!(load.operands[1].access.write, Write::Always);

    // Every register but the PC, whose stored value differs between processors.
    let store = form(&model, "STMDB");
    assert_eq!(store.operands[1].registers.len(), 15);
    assert_eq!(store.memory.len(), 15);
}
