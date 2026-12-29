//! Rules from a review of the prover, most of them wrong for few inputs. Each is
//! listed in `reviewed/` with the right answer.
mod common;

use model::TargetModel;
use prover::{Answer, prove};
use rules::{RuleSet, test::test};

use common::{LIMIT, RUNS, Target, Toy};

/// Compares every answer. The comment before each rule is the right one, with a
/// part of the reason if the rule is refused or unsupported.
fn check(target: Toy, text: &str) {
    target.with(|model| check_all(model, text));
}

fn check_all(model: &TargetModel, text: &str) {
    let mut mistakes = vec![];
    for text in text.trim().split("\n\n") {
        let (expected, rule) = text.split_once('\n').expect("a comment and a rule");
        let expected = expected.strip_prefix("; ").expect("a comment");
        let (expected, reason) = expected.split_once(": ").unwrap_or((expected, ""));
        let (answer, details) = answer(model, rule);
        if answer != expected || !details.contains(reason) {
            mistakes.push(format!("{answer} instead of {expected}: {details}\n{rule}"));
        }
    }
    assert!(mistakes.is_empty(), "{}", mistakes.join("\n\n"));
}

fn answer(model: &TargetModel, text: &str) -> (&'static str, String) {
    let set = match RuleSet::parse(model, text) {
        Ok(set) => set,
        Err(reason) => return ("refused", reason),
    };
    let [rule] = &set.rules[..] else {
        panic!("one rule at a time: {text}");
    };
    match prove(model, rule, LIMIT) {
        // The random tester can miss a mistake, but it never invents one.
        Ok(Answer::Proved) => match test(model, rule, RUNS) {
            Ok(()) => ("proved", String::new()),
            // It found no inputs, so it says nothing.
            Err(error) if error.contains("applied to none") => ("proved", error),
            Err(mistake) => ("proved by mistake", mistake),
        },
        Ok(Answer::Wrong(example)) => ("wrong", example),
        Ok(Answer::Unknown(reason)) => ("unknown", reason),
        Ok(Answer::Unsupported(reason)) => ("unsupported", reason),
        Err(error) if error.contains("never apply") => ("never applies", error),
        Err(error) => ("error", error),
    }
}

macro_rules! isas {
    ($($name:ident: $target:expr;)*) => {$(
        #[test]
        fn $name() {
            check($target, include_str!(concat!("reviewed/", stringify!($name), ".rules")));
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
}
