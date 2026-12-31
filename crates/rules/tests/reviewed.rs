//! Rules from a review of the prover, most of them wrong for few inputs. Each is
//! listed in `reviewed/` with the right answer.
mod common;

use std::mem::discriminant;

use prover::solve;
use rules::{Action, Node, Place, RuleSet, test::About};

use common::{LIMIT, Target, listed::check, solve_with_then};

/// A step in between that names the result itself says nothing new, so every answer stays,
/// for both questions about a `select` rule. A wrong one is never proved because a question
/// is left out as soon as there are steps.
fn check_with_steps(target: impl Target, text: &str) {
    let mut mistakes = vec![];
    let mut asked = 0;
    target.with(|model| {
        for text in text.trim().split("\n\n") {
            // Those that the reader refuses are listed too.
            let Ok(set) = RuleSet::parse(model, text) else {
                continue;
            };
            let rule = &set.rules[0];
            let has_value = match &rule.pattern {
                Node::Operation(operation, _) => operation.has_value(),
                _ => true,
            };
            // A step cannot name a result in a fixed register.
            let has_name = matches!(rule.result(), Place::Virtual(_));
            if !has_value || !has_name || !matches!(rule.action, Action::Select(_)) {
                continue;
            }
            for about in [About::Rule, About::StackPointer] {
                let expected = solve(model, rule, about, LIMIT);
                let answer = solve_with_then(model, rule, about, "$dst");
                let is_same = match (&expected, &answer) {
                    (Ok(expected), Ok(answer)) => discriminant(expected) == discriminant(answer),
                    (expected, answer) => expected == answer,
                };
                if !is_same {
                    mistakes.push(format!(
                        "{about:?}: {answer:?} instead of {expected:?}\n{text}"
                    ));
                }
                asked += 1;
            }
        }
    });
    println!("{asked} questions");
    assert!(mistakes.is_empty(), "{}", mistakes.join("\n\n"));
    assert!(asked > 0 || !text.contains("$dst"), "no question");
}

macro_rules! isas {
    ($($name:ident: $target:expr;)*) => {
    $(
        #[test]
        fn $name() {
            check($target, include_str!(concat!("reviewed/", stringify!($name), ".rules")), false);
        }
    )*

    mod with_a_step_in_between {
        use super::*;
        $(
            #[test]
            fn $name() {
                let rules = include_str!(concat!("reviewed/", stringify!($name), ".rules"));
                check_with_steps($target, rules);
            }
        )*
    }
    };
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
