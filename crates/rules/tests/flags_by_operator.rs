//! Instructions that read a flag only for some of their operators (Q559 in
//! docs/decisions.md). Lanai's loads and stores can calculate the address from two registers,
//! and only `addc` and `subb` read the carry flag for it.
mod common;

use std::time::Duration;

use common::{LIMIT, RUNS, Toy, fails, passes};
use isa_spec::syntax::OperandKind;
use model::TargetModel;
use prover::{Answer, Method, solve_with};
use rules::{
    RuleSet,
    test::{About, Failure, test_within},
};

/// Sets `Z` and `C`, and clears `N` and `V`.
const SET: &str = "SUBS_R rs1=r0 rs2=r0 rd=r0";
/// Adds 0, so it clears `C`.
const CLEAR: &str = "ADDS_R rs1=r0 rs2=r0 rd=r0";

fn lanai() -> Toy {
    (isa_lanai::machine(), isa_lanai::abi::abi())
}

fn load(address: &str, steps: &[&str]) -> String {
    format!("select load\n (load32 {address})\n {}", steps.join("\n "))
}

fn from_sum(operator: &str) -> String {
    format!("LD_RRM rs1=$a op={operator} rs2=$b rd=$dst")
}

#[test]
fn operators_that_read_no_flag_need_no_setter() {
    for operator in ["add", "sub", "and", "or", "xor"] {
        let address = format!("({operator} $a $b)");
        let quoted = format!("\"{operator}\"");
        passes(lanai(), &load(&address, &[&from_sum(&quoted)]));
        let store = format!("ST_RRM rd=$v rs1=$a op={quoted} rs2=$b");
        let store = format!("select store\n (store32 {address} $v)\n {store}");
        passes(lanai(), &store);
    }
}

#[test]
fn an_operator_that_reads_a_flag_needs_a_setter() {
    let reason = "it reads `sr_c` by itself: `sr_c` has no known value";
    let add = "(add $a $b)";
    for operator in ["\"addc\"", "\"subb\""] {
        let read = from_sum(operator);
        fails(lanai(), &load(add, &[&read]), reason);
        // A setter after it is too late.
        fails(lanai(), &load(add, &[&read, CLEAR]), reason);
        // An operator that reads nothing sets nothing either.
        let other = "LD_RRM rs1=$a op=\"add\" rs2=$b rd=$t";
        fails(lanai(), &load(add, &[other, &read]), reason);
        let store = format!("ST_RRM rd=$v rs1=$a op={operator} rs2=$b");
        let store = format!("select store\n (store32 {add} $v)\n {store}");
        fails(lanai(), &store, reason);
    }
    // After a setter, the value of the flag counts.
    passes(lanai(), &load(add, &[CLEAR, &from_sum("\"addc\"")]));
    passes(
        lanai(),
        &load("(add (add $a $b) 1)", &[SET, &from_sum("\"addc\"")]),
    );
    let one_too_far = load(add, &[SET, &from_sum("\"addc\"")]);
    fails(lanai(), &one_too_far, "misaligned");
}

/// The condition allows only `add`, or only numbers of operators that read nothing. But the
/// rule does not fix the operator, so the instruction counts as one that reads the flag.
#[test]
fn an_operator_from_the_pattern_is_not_fixed() {
    for condition in ["c == 0", "c == 1"] {
        let rule = format!(
            "select load\n (load32 (add (add $a $b) #c))\n if {condition}\n {}",
            from_sum("c")
        );
        fails(lanai(), &rule, "it reads `sr_c` by itself");
    }
}

/// `t` is always true and `f` never, so neither needs a flag. All other conditions do.
const CONDITIONS: [&str; 14] = [
    "ugt", "ule", "ult", "uge", "ne", "eq", "vc", "vs", "pl", "mi", "ge", "lt", "gt", "le",
];

/// The sum if the condition is true, and otherwise `$a`.
fn add_if(condition: &str) -> String {
    let sum = "ADD_R rs1=$a rs2=$b rd=$t";
    let choice = format!("SEL rs1=$t rs2=$a rd=$dst cond=\"{condition}\"");
    format!("select add\n (add $a $b)\n {sum}\n {choice}")
}

#[test]
fn conditions_that_never_change_need_no_setter() {
    passes(lanai(), &add_if("t"));
    fails(lanai(), &add_if("f"), "it gives");
    for condition in CONDITIONS {
        fails(lanai(), &add_if(condition), "by itself");
    }
}

/// Lanai's model with a mistake: no name of an operand reads a flag. So the check does not
/// refuse a rule that needs a setter.
fn without_readers((machine, abi): &Toy) -> TargetModel<'_> {
    let mut wrong = TargetModel::derive(machine, abi).unwrap();
    for (form, facts) in wrong.syntax.forms.iter().zip(&mut wrong.instructions) {
        if let Some((operand, _)) = facts.reads_no_flag.first().copied() {
            let OperandKind::Names(names) = &form.operands[operand].operand.kind else {
                panic!("only operands with names count");
            };
            let all = names.iter().map(|(value, _)| (operand, i64::from(*value)));
            facts.reads_no_flag = all.collect();
        }
    }
    wrong
}

/// The random tester and the prover each still refuse every rule that depends on a flag that
/// nothing has set, because it can have any value for them.
#[test]
fn without_the_check_the_prover_refuses_an_unknown_flag() {
    let toy = lanai();
    let model = TargetModel::derive(&toy.0, &toy.1).unwrap();
    let wrong = without_readers(&toy);
    let loads = ["\"addc\"", "\"subb\""].map(|operator| {
        let operation = if operator.contains("add") {
            "add"
        } else {
            "sub"
        };
        load(&format!("({operation} $a $b)"), &[&from_sum(operator)])
    });
    for text in loads.into_iter().chain(CONDITIONS.map(add_if)) {
        assert!(RuleSet::parse(&model, &text).is_err(), "{text}");
        let set = RuleSet::parse(&wrong, &text).unwrap();
        let rule = &set.rules[0];
        let tested = test_within(&wrong, rule, About::Rule, RUNS, Duration::MAX);
        assert!(
            matches!(tested, Err(Failure::Example(_))),
            "{text}: {tested:?}"
        );
        let answer = solve_with(&wrong, rule, About::Rule, Some(Method::Bits), LIMIT);
        let answer = answer.unwrap().0;
        assert!(matches!(answer, Answer::Wrong(_)), "{text}: {answer:?}");
    }
}

/// If an instruction of the rule sets the flag, the prover relies on the list. With the wrong
/// one, nothing keeps the two instructions together, and the prover does not notice it. So a
/// mistake in `reads_no_flag` is noticed only by the random tester, which also runs the
/// instructions in other orders.
#[test]
fn without_the_check_the_tester_refuses_a_flag_that_is_not_kept() {
    let toy = lanai();
    let wrong = without_readers(&toy);
    let read = from_sum("\"addc\"");
    for text in [
        load("(add (add $a $b) 1)", &[SET, &read]),
        load("(add $a $b)", &[CLEAR, &read]),
        "select eq\n (eq $a $b)\n SUBS_R rs1=$a rs2=$b rd=r0\n SCC rd=$dst cond=\"eq\"".into(),
    ] {
        passes(lanai(), &text);
        let set = RuleSet::parse(&wrong, &text).unwrap();
        let rule = &set.rules[0];
        assert!(!rule.is_pseudo(&wrong), "{text}");
        let tested = test_within(&wrong, rule, About::Rule, RUNS, Duration::MAX);
        let Err(Failure::Example(example)) = tested else {
            panic!("{text}: {tested:?}");
        };
        let example = format!("{example:?}");
        assert!(example.contains("in the order 2 1"), "{text}: {example}");
    }
}

/// Flags that an operator needs are never marked as dead, and only uses that it does not need
/// are marked as undefined.
#[test]
fn marks_for_the_compiler_follow_the_operator() {
    let (machine, abi) = lanai();
    let model = TargetModel::derive(&machine, &abi).unwrap();
    let marks_of = |text: &str| {
        let set = RuleSet::parse(&model, text).unwrap();
        let rule = &set.rules[0];
        let names = |registers: &[_]| {
            let names = registers.iter().map(|register| {
                let role = model.abi.registers.get(*register);
                role.unwrap().name.to_string()
            });
            names.collect::<Vec<_>>().join(" ")
        };
        let unread = rule.unread_writes(&model);
        let never_read = rule.steps().iter().map(|step| step.never_read(&model));
        let never_read: Vec<_> = never_read.map(|registers| names(&registers)).collect();
        (names(&unread[0]), never_read, rule.is_pseudo(&model))
    };
    let marks = |operator: &str| {
        let setter = "ADDS_R rs1=$a rs2=$b rd=$t";
        marks_of(&load("(add $a $b)", &[setter, &from_sum(operator)]))
    };
    for operator in ["\"addc\"", "\"subb\""] {
        let (unread, never_read, is_pseudo) = marks(operator);
        assert!(!unread.split(' ').any(|name| name == "sr_c"), "{unread}");
        assert_eq!(unread.split(' ').count(), 3, "{unread}");
        assert_eq!(never_read, ["", ""]);
        assert!(is_pseudo, "the flag is passed on");
    }
    let (unread, never_read, is_pseudo) = marks("\"add\"");
    assert_eq!(unread.split(' ').count(), 4, "{unread}");
    assert_eq!(never_read, ["", "sr_c"]);
    assert!(!is_pseudo);
    // An instruction in between that does not read the flag changes nothing for the setter.
    let text = load(
        "(add (add (load32 (add $a $b)) $b) 1)",
        &[
            SET,
            "LD_RRM rs1=$a op=\"add\" rs2=$b rd=$t",
            "LD_RRM rs1=$t op=\"addc\" rs2=$b rd=$dst",
        ],
    );
    passes(lanai(), &text);
    let (unread, never_read, is_pseudo) = marks_of(&text);
    assert!(!unread.split(' ').any(|name| name == "sr_c"), "{unread}");
    assert_eq!(never_read, ["", "sr_c", ""]);
    assert!(is_pseudo, "the flag is passed on");
}
