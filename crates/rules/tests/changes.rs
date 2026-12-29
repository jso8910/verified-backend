//! Changes correct rules in simple ways. Almost every result is wrong, so a rule
//! that is still proved shows either a harmless change or a hole in the prover.
mod common;

use std::{collections::BTreeMap, time::Duration};

use isa_spec::syntax::ResolvedForm;
use model::TargetModel;
use prover::{Answer, prove};
use rules::{
    Action, Node, Operand, Place, PoolValue, RESULT, Rule, RuleSet, check,
    number::{Number, NumberOperator},
    operation::{OPERATIONS, Operation},
    test::test,
};

use common::{Target, toyflags, toymin, toyshort};

/// Other instructions to try for each one of a rule.
const FORMS: usize = 6;
/// Random inputs for each changed rule.
const RUNS: usize = 300;
/// For each proof. Few changes need more, and those stay unknown.
const LIMIT: Duration = Duration::from_secs(5);

/// Every rule that differs from this one in a single place, with what differs.
fn changed(model: &TargetModel, rule: &Rule) -> Vec<(String, Rule)> {
    let mut all = vec![];
    let mut add = |what: String, change: &dyn Fn(&mut Rule)| {
        let mut other = rule.clone();
        change(&mut other);
        if other != *rule {
            all.push((what, other));
        }
    };
    if rule.condition.is_some() {
        add("no condition".into(), &|rule| rule.condition = None);
    }
    match &rule.action {
        Action::Select(steps) => {
            let mut names = vec![];
            rule.pattern.visit(&mut |node| {
                if let Node::Register(name) = node
                    && !names.contains(name)
                {
                    names.push(name.clone());
                }
            });
            for (index, step) in steps.iter().enumerate() {
                let form = &model.syntax.forms[step.form];
                let at = |what: &str| format!("{index} {}: {what}", form.form.name);
                let step_of = |rule: &mut Rule, change: &dyn Fn(&mut rules::Step)| {
                    let Action::Select(steps) = &mut rule.action else {
                        unreachable!("the action has the same kind");
                    };
                    change(&mut steps[index]);
                };
                add(at("left out"), &|rule| {
                    if let Action::Select(steps) = &mut rule.action {
                        steps.remove(index);
                    }
                });
                let others = model.syntax.forms.iter().enumerate();
                let others = others.filter(|(_, other)| has_same_shape(form, other));
                for (other, name) in others.filter(|(i, _)| *i != step.form).take(FORMS) {
                    add(at(&name.form.name), &|rule| {
                        step_of(rule, &|step| step.form = other);
                    });
                }
                for (position, operand) in step.operands.iter().enumerate() {
                    let operand_name = &form.operands[position].operand.name;
                    let changes = other_operands(operand, &names);
                    for (what, operand) in changes {
                        add(at(&format!("{operand_name} {what}")), &|rule| {
                            step_of(rule, &|step| step.operands[position] = operand.clone());
                        });
                    }
                }
                for operand in &step.operands {
                    if let Operand::Register {
                        output: Some(Place::Virtual(name)),
                        ..
                    } = operand
                        && name != RESULT
                        && !names.contains(name)
                    {
                        names.push(name.clone());
                    }
                }
            }
        }
        Action::Rewrite(replacement) => {
            for (what, other) in other_nodes(replacement) {
                add(what, &|rule| rule.action = Action::Rewrite(other.clone()));
            }
        }
    }
    all
}

/// Whether both have operands with the same names and kinds, so that one can
/// stand in for the other.
fn has_same_shape(a: &ResolvedForm, b: &ResolvedForm) -> bool {
    let shape = |form: &ResolvedForm| -> Vec<_> {
        let operands = form.operands.iter();
        operands
            .map(|o| (o.operand.name.clone(), o.operand.kind.clone(), o.bits.len()))
            .collect()
    };
    shape(a) == shape(b)
}

fn beside(number: &Number) -> [(&'static str, Number); 2] {
    let add = |difference| {
        let number = Box::new(number.clone());
        Number::Binary(
            NumberOperator::Add,
            number,
            Box::new(Number::Literal(difference)),
        )
    };
    [("+ 1", add(1)), ("- 1", add(-1))]
}

fn other_operands(operand: &Operand, names: &[String]) -> Vec<(String, Operand)> {
    let numbers = |number: &Number, wrap: &dyn Fn(Number) -> Operand| -> Vec<_> {
        let beside = beside(number).into_iter();
        beside.map(|(what, n)| (what.to_owned(), wrap(n))).collect()
    };
    match operand {
        Operand::Register {
            input: Some(input),
            output,
        } => {
            let others = names.iter().map(|name| Place::Virtual(name.clone()));
            let others = others.filter(|other| other != input);
            others
                .map(|other| {
                    let what = format!("{other:?}");
                    let input = Some(other);
                    let output = output.clone();
                    (what, Operand::Register { input, output })
                })
                .collect()
        }
        Operand::Number(number) => numbers(number, &Operand::Number),
        Operand::Named(number) => numbers(number, &Operand::Named),
        Operand::Pool(PoolValue::Number(number)) => {
            numbers(number, &|number| Operand::Pool(PoolValue::Number(number)))
        }
        _ => vec![],
    }
}

/// Other operations and numbers, and swapped operands, anywhere in the tree.
fn other_nodes(node: &Node) -> Vec<(String, Node)> {
    let mut all = vec![];
    match node {
        Node::Number(number) => {
            let beside = beside(number).into_iter();
            all.extend(beside.map(|(what, n)| (format!("{number:?} {what}"), Node::Number(n))));
        }
        Node::Operation(operation, operands) => {
            let same_operands = OPERATIONS.iter().filter(|(_, other, _)| {
                other.operands() == operands.len()
                    && std::mem::discriminant(other) == std::mem::discriminant(operation)
            });
            for (name, other, _) in same_operands {
                let what = format!("{} to {name}", operation.name());
                all.push((what, Node::Operation(*other, operands.clone())));
            }
            if operands.len() > 1 && !matches!(operation, Operation::Branch) {
                let mut swapped = operands.clone();
                swapped.swap(0, 1);
                let what = format!("{} with swapped operands", operation.name());
                all.push((what, Node::Operation(*operation, swapped)));
            }
            for (index, operand) in operands.iter().enumerate() {
                for (what, other) in other_nodes(operand) {
                    let mut operands = operands.clone();
                    operands[index] = other;
                    all.push((what, Node::Operation(*operation, operands)));
                }
            }
        }
        _ => {}
    }
    all.retain(|(_, other)| other != node);
    all
}

/// The changed rules that are still proved, of every `step`th change. Whatever is
/// proved must pass the random tester.
fn still_proved(target: impl Target, text: &str, step: usize) -> Vec<String> {
    target.with(|model| {
        let set = RuleSet::parse(model, text).unwrap();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        let mut proved = vec![];
        let changes = set.rules.iter().flat_map(|rule| {
            let changes = changed(model, rule).into_iter();
            changes.map(|(what, changed)| (format!("{}: {what}", rule.name), changed))
        });
        for (what, changed) in changes.step_by(step) {
            let kind = if check(model, &changed).is_err() {
                "refused before the proof"
            } else {
                let tested = test(model, &changed, RUNS);
                match prove(model, &changed, LIMIT) {
                    Ok(Answer::Proved) => {
                        assert_eq!(tested, Ok(()), "{what} is proved");
                        proved.push(what);
                        "still proved"
                    }
                    Ok(Answer::Wrong(_)) if tested.is_ok() => "wrong, but not for the tester",
                    Ok(Answer::Wrong(_)) => "wrong",
                    Ok(Answer::Unknown(_)) => "unknown",
                    Ok(Answer::Unsupported(_)) => "unsupported",
                    Err(error) => {
                        assert_eq!(error, "it can never apply", "{what}");
                        "never applies"
                    }
                }
            };
            *counts.entry(kind).or_default() += 1;
        }
        println!("{}: {counts:?}", model.machine.name);
        proved
    })
}

macro_rules! rules_of {
    ($name:literal) => {
        include_str!(concat!("../../../tests/unproved-rules/", $name, ".rules"))
    };
}

/// Shifting to the left and back does the same as rotating first.
const EXTENSIONS: [&str; 3] = [
    "sext8: shl to rotl",
    "sext16: shl to rotl",
    "sext16: shl to rotr",
];

#[test]
fn changed_rules_of_toymin() {
    let proved = still_proved(toymin(), rules_of!("toymin"), 1);
    let harmless = [
        // The operand holds only these constants anyway.
        "constant_small: no condition",
        // The other operand is 0.
        "constant_small: 1 ADDI: XORI",
        EXTENSIONS[0],
        EXTENSIONS[1],
        EXTENSIONS[2],
        // Only 0 is at most 0.
        "eq: eq to leu",
        "eq: eq with swapped operands",
        // All of these are 0 exactly if the operands are equal.
        "eq: xor to sub",
        "eq: xor to abds",
        "eq: xor to abdu",
        "eq: xor to subsats",
        "eq: xor to cmps",
        "eq: xor to cmpu",
        "eq: xor with swapped operands",
        // The sign is extended afterwards, so the load may do it already.
        "load8s: load8u to load8s",
        "load16s: load16u to load16s",
    ];
    assert_eq!(proved, harmless);
}

#[test]
fn changed_rules_of_toyshort() {
    let proved = still_proved(toyshort(), rules_of!("toyshort"), 1);
    let harmless = [
        // The comparison is only there to change the flags. Without it, this is
        // the rule `symbol`.
        "symbol_with_flags: 1 CMP: left out",
        EXTENSIONS[0],
        EXTENSIONS[1],
        EXTENSIONS[2],
    ];
    assert_eq!(proved, harmless);
}

#[test]
fn changed_rules_of_toyflags() {
    let proved = still_proved(toyflags(), rules_of!("toyflags"), 1);
    assert_eq!(proved, EXTENSIONS);
}

/// These have more changes than anyone wants to wait for in every test run.
macro_rules! samples {
    ($($name:ident: $target:expr, $file:literal;)*) => {
        $(mod $name {
            use super::*;

            #[test]
            fn some_changed_rules() {
                still_proved($target, rules_of!($file), 50);
            }

            /// Prints what is still proved, so that it can be checked by hand.
            #[test]
            #[ignore = "takes up to an hour"]
            fn all_changed_rules() {
                for rule in still_proved($target, rules_of!($file), 1) {
                    println!("{rule}");
                }
            }
        })*
    };
}

samples! {
    toymixed: (toy_isas::toymixed::machine(), toy_isas::toymixed::abi()), "toymixed";
    rv32im: (isa_riscv::machine(), isa_riscv::abi::ilp32()), "rv32im";
    lanai: (isa_lanai::machine(), isa_lanai::abi::abi()), "lanai";
    or1k: (isa_or1k::machine(), isa_or1k::abi::abi()), "or1k";
    arm7tdmi: (isa_arm::machine(), isa_arm::abi::aapcs32()), "arm7tdmi";
}
