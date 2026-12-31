//! Rules from a review of the prover, most of them wrong for few inputs. Each is
//! listed in `reviewed/` with the right answer.
mod common;

use common::listed::check;

macro_rules! isas {
    ($($name:ident: $target:expr;)*) => {$(
        #[test]
        fn $name() {
            check($target, include_str!(concat!("reviewed/", stringify!($name), ".rules")), false);
        }
    )*};
}

isas! {
    arm7tdmi: (isa_arm::machine(), isa_arm::abi::aapcs32());
    lanai: (isa_lanai::machine(), isa_lanai::abi::abi());
    or1k: (isa_or1k::machine(), isa_or1k::abi::abi());
    rv32im: (isa_riscv::machine(), isa_riscv::abi::ilp32());
    toyflags: common::toyflags();
    toymin: common::toymin();
    toymixed: (toy_isas::toymixed::machine(), toy_isas::toymixed::abi());
    toyshort: common::toyshort();
    toyshort_with_implicit_r3: common::toyshort_with_implicit_r3();
}
