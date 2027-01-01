//! Rules that replace one of their operands, for which LLVM may have to copy it. Most of these
//! rules are wrong, as in the other tests here. All instructions cost 1, except where a test
//! says otherwise. `scripts/compare-costs.sh` asks the compiler the same questions, because
//! toymin has no such instructions.
use super::*;

/// The rules of stage 4 for Lanai have `REPLACES`, and the hand-written ones have `SELECTS`.
const REPLACES: &str = "select replaces\n(select (eq $a $b) $c $d)\nSUBS_R rs1=$a rs2=$b rd=r0\n\
                        ADD_R_COND rs1=r0 rs2=$d rd=$c -> $dst cond=ne\n\n";
const SELECTS: &str = "select selects\n(select (eq $a $b) $c $d)\nSUBS_R rs1=$a rs2=$b rd=r0\n\
                       SEL rs1=$c rs2=$d rd=$dst cond=eq\n\n";

fn lanai() -> common::Toy {
    (isa_lanai::machine(), isa_lanai::abi::abi())
}

fn equal(numbers: [u32; 2]) -> Rc<Tree> {
    let compare = Operation::Compare(Comparison::Eq);
    let [a, b] = numbers.map(|number| Rc::new(register(number)));
    node(compare, &[&a, &b])
}

/// One `select`, and another one whose second value is the first.
fn one_and_two() -> [Rc<Tree>; 2] {
    let [c, d, g] = [2, 3, 6].map(|number| Rc::new(register(number)));
    let one = choice(&equal([0, 1]), &c, &d);
    let two = choice(&equal([4, 5]), &g, &one);
    [one, two]
}

/// The rules for the tree on Lanai, for both orders of these in the file.
fn in_both_orders(costs: &[(&str, u16)], [a, b]: [&str; 2], tree: &Rc<Tree>, wanted: &[&str]) {
    for text in [[a, b].concat(), [b, a].concat()] {
        with_toy(lanai(), costs, &text, |model, rules| {
            let (names, _) = chosen_with(model, rules, tree, &[]).unwrap();
            assert_eq!(names, wanted, "{text}");
        });
    }
}

#[test]
fn a_rule_that_replaces_an_operand_is_worse() {
    let [one, two] = one_and_two();
    in_both_orders(&[], [REPLACES, SELECTS], &one, &["selects"]);
    in_both_orders(&[], [REPLACES, SELECTS], &two, &["selects", "selects"]);
    // More cycles are not better.
    let costs = [("rr_select", 2)];
    in_both_orders(&costs, [REPLACES, SELECTS], &one, &["replaces"]);
    in_both_orders(&costs, [REPLACES, SELECTS], &two, &["replaces", "replaces"]);
}

/// Two rules replace two operands. One rule for everything has the same cycles and more
/// additional registers, and replaces one.
#[test]
fn replaced_operands_are_added_up() {
    let [_, two] = one_and_two();
    let all = "select all\n(select (eq $e $f) $g (select (eq $a $b) $c $d))\n\
               SUBS_R rs1=$a rs2=$b rd=r0\nSEL rs1=$c rs2=$d rd=$t cond=eq\n\
               SUBS_R rs1=$e rs2=$f rd=r0\n\
               ADD_R_COND rs1=r0 rs2=$t rd=$g -> $dst cond=ne\n\n";
    in_both_orders(&[], [REPLACES, all], &two, &["all"]);
    // As many as the two rules, so the registers decide.
    let selects = "SEL rs1=$c rs2=$d rd=$t cond=eq";
    assert!(all.contains(selects));
    let twice = all.replace(selects, "ADD_R_COND rs1=r0 rs2=$d rd=$c -> $t cond=ne");
    let wanted = ["replaces", "replaces"];
    in_both_orders(&[], [REPLACES, &twice], &two, &wanted);
}

/// A rule can replace the values that it has made itself, and a separate rule for the same
/// instruction replaces an operand. So one large rule wins, although it needs a register.
#[test]
fn a_rule_can_replace_its_own_values() {
    let add = |a: &str, b: &str, result: &str| {
        format!(
            "SUBS_R rs1={a} rs2={b} rd=r0\nADD_R_COND rs1=r0 rs2={b} rd={a} -> {result} cond=ne\n"
        )
    };
    let small = format!("select small\n(add $a $b)\n{}\n", add("$a", "$b", "$dst"));
    let large = format!(
        "select large\n(add (add $a $b) (add $c $d))\n{}{}{}\n",
        add("$a", "$b", "$t"),
        add("$c", "$d", "$u"),
        add("$t", "$u", "$dst"),
    );
    let [a, b, c, d] = [0, 1, 2, 3].map(|number| Rc::new(register(number)));
    let [left, right] =
        [[&a, &b], [&c, &d]].map(|both| node(Operation::Binary(Binary::Add), &both));
    let sum = node(Operation::Binary(Binary::Add), &[&left, &right]);
    in_both_orders(&[], [&small, &large], &sum, &["large"]);
}
