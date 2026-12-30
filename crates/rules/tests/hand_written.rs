//! Compares the random tester with the prover for each hand-written rule, and says how
//! many inputs counted.
mod common;

use rules::{RuleSet, test::Failure};

use common::{Both, LIMIT, RUNS, Target, both, few, print_few};

/// Fails if the two contradict each other. Prints how many inputs each rule skipped,
/// and all rules that are proved and hardly tested.
fn compare(target: impl Target, text: &str) {
    target.with(|model| {
        let mut hardly = vec![];
        for rule in RuleSet::parse(model, text).unwrap().rules {
            let both = both(model, &rule, RUNS, LIMIT);
            let both = both.unwrap_or_else(|contradiction| {
                panic!("stop and tell the designer, see docs/prover.md:\n{contradiction}")
            });
            let Both { tested, proved, .. } = &both;
            let inputs = tested.as_ref().map_or_else(Failure::inputs, Some);
            let inputs = inputs.unwrap_or_else(|| panic!("{}: {tested:?}", rule.name));
            println!("{}\t{inputs}\t{proved:?}", rule.name);
            hardly.extend(few(&both.counted).map(|few| format!("{}: {few}", rule.name)));
        }
        print_few(&hardly);
    });
}

macro_rules! isas {
    ($($(#[$ignore:meta])? $name:ident: $target:expr;)*) => {$(
        #[test]
        $(#[$ignore])?
        fn $name() {
            compare($target, include_str!(concat!(
                "../../../tests/unproved-rules/", stringify!($name), ".rules"
            )));
        }
    )*};
}

isas! {
    toymin: common::toymin();
    toyflags: common::toyflags();
    toyshort: common::toyshort();
    #[ignore = "takes minutes, see docs/prover.md"]
    toymixed: (toy_isas::toymixed::machine(), toy_isas::toymixed::abi());
    #[ignore = "takes minutes, see docs/prover.md"]
    rv32im: (isa_riscv::machine(), isa_riscv::abi::ilp32());
    #[ignore = "takes minutes, see docs/prover.md"]
    lanai: (isa_lanai::machine(), isa_lanai::abi::abi());
    #[ignore = "takes minutes, see docs/prover.md"]
    or1k: (isa_or1k::machine(), isa_or1k::abi::abi());
    #[ignore = "takes minutes, see docs/prover.md"]
    arm7tdmi: (isa_arm::machine(), isa_arm::abi::aapcs32());
}
