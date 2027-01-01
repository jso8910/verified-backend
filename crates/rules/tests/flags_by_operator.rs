//! Instructions that read a flag only for some of their operators (Q559 in
//! docs/decisions.md). Lanai's loads and stores can calculate the address from two registers,
//! and only `addc` and `subb` read the carry flag for it.
mod common;

use std::time::Duration;

use common::{LIMIT, RUNS, Toy, fails, passes};
use isa_spec::syntax::OperandKind;
use model::{Access, TargetModel, Write, is_flag};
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

const COMPARE: &str = "SUBS_R rs1=$a rs2=$b rd=r0";

/// Why the prover alone calls the rule wrong.
fn reason(model: &TargetModel, text: &str) -> String {
    let set = RuleSet::parse(model, text).unwrap();
    let answer = solve_with(model, &set.rules[0], About::Rule, Some(Method::Bits), LIMIT);
    let Answer::Wrong(reason) = answer.unwrap().0 else {
        panic!("{text}: the prover does not notice it");
    };
    reason
}

/// What the prover says if the list is the reason.
const BLAME: &str = "only because an instruction reads a flag";

/// The prover alone calls the rule wrong, and says that the list is the reason. `read` is
/// the instruction and the flag.
fn prover_blames_the_list(model: &TargetModel, text: &str, read: &str) {
    let reason = reason(model, text);
    for part in [BLAME, read] {
        assert!(reason.contains(part), "{text}: {reason}");
    }
}

/// An instruction of the rule sets the flag. With the wrong list, nothing keeps the two
/// instructions together. The prover forgets the flag then, and the random tester also runs
/// the instructions in other orders. Each of them notices the mistake alone.
#[test]
fn without_the_check_a_flag_is_not_kept() {
    let toy = lanai();
    let wrong = without_readers(&toy);
    let read = from_sum("\"addc\"");
    let carry = "instruction 2, `LD_RRM`, reads `sr_c`.";
    let equal = "instruction 2, `SCC`, reads `sr_z`.";
    for (text, reads) in [
        (load("(add (add $a $b) 1)", &[SET, &read]), carry),
        (load("(add $a $b)", &[CLEAR, &read]), carry),
        (
            format!("select eq\n (eq $a $b)\n {COMPARE}\n SCC rd=$dst cond=\"eq\""),
            equal,
        ),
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
        prover_blames_the_list(&wrong, &text, reads);
    }
}

/// These stay together whatever the list says. But the compiler marks the flag as dead and
/// its use as undefined, so LLVM could change it between the instructions after all. Only the
/// prover notices it, because the instructions have only this order.
#[test]
fn a_wrong_list_matters_in_rules_that_stay_together() {
    let toy = lanai();
    let mut wrong = TargetModel::derive(&toy.0, &toy.1).unwrap();
    // All branches stay together. No operand decides what this one reads.
    for (form, facts) in wrong.syntax.forms.iter().zip(&mut wrong.instructions) {
        if form.form.name == "BEQ" {
            let flags = facts.implicit.iter_mut().filter(|(r, _)| is_flag(*r));
            flags.for_each(|(_, access)| access.read = false);
        }
    }
    let branch = format!("select branch\n (branch (eq $a $b) @l)\n {COMPARE}\n BEQ target=@l");
    passes(lanai(), &branch);
    let set = RuleSet::parse(&wrong, &branch).unwrap();
    assert!(set.rules[0].is_pseudo(&wrong));
    prover_blames_the_list(&wrong, &branch, "instruction 2, `BEQ`, reads `sr_z`.");
    let tested = test_within(&wrong, &set.rules[0], About::Rule, RUNS, Duration::MAX);
    assert!(tested.is_ok(), "only the prover notices it: {tested:?}");
}

/// An instruction that adds the carry flag can also write it, and the list can also lack the
/// flag altogether.
#[test]
fn a_reader_can_write_the_flag_or_be_missing_in_the_list() {
    let arm = (isa_arm::machine(), isa_arm::abi::aapcs32());
    let sum = "(add $a $b)";
    let plus_one = "(add (add $a $b) 1)";
    let compare = "CMP_R rn=$a rm=$a";
    // The first rule of each line is right, and the second is wrong.
    for (toy, form, operands, flag, [first, second]) in [
        (
            &lanai(),
            "ADDC_R",
            "rs1=$a rs2=$b",
            "sr_c",
            [(plus_one, SET), (sum, SET)],
        ),
        (
            &lanai(),
            "ADDCS_R",
            "rs1=$a rs2=$b",
            "sr_c",
            [(plus_one, SET), (sum, SET)],
        ),
        (
            &lanai(),
            "ADDCS_R",
            "rs1=$a rs2=$b",
            "sr_c",
            [(sum, CLEAR), (plus_one, CLEAR)],
        ),
        (
            &arm,
            "ADC_R",
            "rn=$a rm=$b",
            "cpsr_c",
            [(plus_one, compare), (sum, compare)],
        ),
        (
            &arm,
            "ADCS_R",
            "rn=$a rm=$b",
            "cpsr_c",
            [(plus_one, compare), (sum, compare)],
        ),
    ] {
        let rule = |(pattern, setter)| {
            format!("select add\n {pattern}\n {setter}\n {form} {operands} rd=$dst")
        };
        let right = TargetModel::derive(&toy.0, &toy.1).unwrap();
        passes(&right, &rule(first));
        // A normal mistake is not the list's, also if the list is wrong.
        let is_normal = |model: &TargetModel| {
            let reason = reason(model, &rule(second));
            assert!(!reason.contains(BLAME), "{reason}");
        };
        is_normal(&right);
        let read = format!("instruction 2, `{form}`, reads `{flag}`.");
        for is_missing in [false, true] {
            let mut wrong = TargetModel::derive(&toy.0, &toy.1).unwrap();
            for facts in &mut wrong.instructions {
                let flags = facts.implicit.iter_mut().filter(|(r, _)| is_flag(*r));
                flags.for_each(|(_, access)| access.read = false);
                let is_left =
                    |r, access: Access| !is_flag(r) || !is_missing || access != Access::default();
                facts.implicit.retain(|(r, access)| is_left(*r, *access));
            }
            prover_blames_the_list(&wrong, &rule(first), &read);
            is_normal(&wrong);
        }
    }
}

/// Nothing sets the flag, and two instructions read it. But it can change between them, so
/// the two numbers are not always the same.
#[test]
fn an_unknown_flag_is_new_for_each_instruction() {
    let toy = lanai();
    let text = "select zero\n (value 0)\n SCC rd=$x cond=eq\n SCC rd=$y cond=eq\n \
                SUB_R rs1=$x rs2=$y rd=$dst";
    prover_blames_the_list(&without_readers(&toy), text, "`SCC`, reads `sr_z`");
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

/// Right rules stay proved, for both ways in which LLVM chooses registers.
#[test]
fn a_flag_passes_over_instructions_that_do_not_read_it() {
    let load_between = "LD_RRM rs1=$a op=\"add\" rs2=$b rd=$t";
    let passed_on = load(
        "(add (add (load32 (add $a $b)) $b) 1)",
        &[
            SET,
            load_between,
            "LD_RRM rs1=$t op=\"addc\" rs2=$b rd=$dst",
        ],
    );
    passes(lanai(), &passed_on);
    // With the wrong value of the flag, it is wrong, also this far away.
    let wrong = passed_on.replace(SET, CLEAR);
    fails(lanai(), &wrong, "misaligned");
    // The flag is read before and after the instruction that does not read it.
    let twice = [
        COMPARE,
        "SCC rd=$x cond=\"eq\"",
        "ADD_R rs1=$a rs2=$x rd=$y",
        "SCC rd=$z cond=\"eq\"",
        "ADD_R rs1=$y rs2=$z rd=$dst",
    ];
    let pattern = "(add (add $a (eq $a $b)) (eq $a $b))";
    let rule = |steps: &[&str]| format!("select add\n {pattern}\n {}", steps.join("\n "));
    passes(lanai(), &rule(&twice));
    // Only the last write before the instruction counts.
    let mut again = twice.to_vec();
    again.insert(3, SET);
    fails(lanai(), &rule(&again), "it gives");
}

/// An instruction that keeps the old value of a flag in some cases needs it, also if the
/// model says only that.
#[test]
fn a_flag_that_may_stay_is_not_forgotten() {
    let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
    let mut model = TargetModel::derive(&machine, &abi).unwrap();
    let rule = |pattern: &str, second: &str, last: &str| {
        format!(
            "select both\n {pattern}\n MOV_I rd=$z imm=0\n CMP_R rn=$a rm=$b\n \
             CMP_R_COND rn=$c rm=$d cond=\"{second}\"\n \
             MOV_I_COND rd=$z -> $dst imm=1 cond=\"{last}\""
        )
    };
    let both = |second| rule("(and (eq $a $b) (eq $c $d))", second, "eq");
    // If `$a` is `$b`, the first comparison has set the carry flag, and it stays.
    let one = rule("(or (eq $a $b) (geu $c $d))", "ne", "hs");
    passes(&model, &both("eq"));
    fails(&model, &both("ne"), "it gives");
    passes(&model, &one);
    for (form, facts) in model.syntax.forms.iter().zip(&mut model.instructions) {
        if form.form.name == "CMP_R_COND" {
            for (register, access) in &mut facts.implicit {
                assert_eq!((access.read, access.write), (true, Write::Sometimes));
                // It decides whether the instruction compares, so it is read.
                access.read = model.abi.registers.get(*register).unwrap().name == "cpsr_z";
            }
        }
    }
    passes(&model, &both("eq"));
    passes(&model, &one);
}
