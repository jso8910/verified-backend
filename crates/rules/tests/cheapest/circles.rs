//! Answers inside circles: a way that leads back to an open operation does not count, so the
//! answer depends on what is open.
use std::{fs, rc::Rc};

use rules::{
    compiler::{Compiler, MAX_REWRITES, MAX_STEPS, Tree, everything},
    operation::{Binary, Comparison, Operation},
};

use super::{
    ADDITION, FROM_SELECT, LESS, MUL, PRODUCT, SUB, SUBTRACTION, TO_SELECT, choice, chosen_with,
    costs, less, literal, node, register, with,
};

/// An LLM wrote these three. Each writes a `select` with its own condition again, whose last
/// resorts are `select`s.
const WITH_CONDITION: &str = "\
rewrite sel_xk_eq0
  (select (eq $a 0) $x #k)
  (xor (and (xor $x #k) (sub 0 (eq $a 0))) #k)

rewrite sel_kx_eq0
  (select (eq $a 0) #k $x)
  (xor (and (xor $x #k) (add (eq $a 0) -1)) #k)

rewrite sel0k_eq0
  (select (eq $a 0) 0 #d)
  (and (sub 0 (ne $a 0)) #d)

";

/// So many steps are enough for each expression. If answers inside circles were not kept, two of
/// them would need more than 70,000. `scripts/compare-costs.sh` has a limit for the compiler.
const ENOUGH: usize = 10_000;

#[test]
fn circles_need_few_steps() {
    let usual = fs::read_to_string(super::common::hand_written::rule_file("toymin")).unwrap();
    let [x, y] = [0, 1].map(|number| Rc::new(register(number)));
    let [zero, five] = [0, 5].map(|number| Rc::new(literal(number)));
    let [is_zero, is_not_zero] =
        [Comparison::Eq, Comparison::Ne].map(|kind| node(Operation::Compare(kind), &[&x, &zero]));
    let both = node(
        Operation::Binary(Binary::And),
        &[&is_not_zero, &less(&x, &y)],
    );
    with(
        &[],
        &(WITH_CONDITION.to_owned() + &*usual),
        |model, rules| {
            let compiler = Compiler::new(model, rules).unwrap();
            let is_used = vec![true; rules.rules.len()];
            for tree in [
                choice(&is_zero, &y, &five),
                choice(&is_zero, &zero, &five),
                choice(&is_not_zero, &zero, &five),
                both,
                is_zero,
                is_not_zero,
            ] {
                compiler.set_limits(ENOUGH, MAX_REWRITES);
                let cases = compiler.costs(&is_used, &tree, &[], None, everything(0));
                assert!(!cases.unwrap()[0].is_estimate, "{tree:?}");
                compiler.set_limits(MAX_STEPS, MAX_REWRITES);
                costs(&compiler, &tree, &[]);
            }
        },
    );
}

/// The `select` is asked for inside the comparison, where only its dear rule is left, and inside
/// the product, where the comparison is cheap. Both times one rewrite is around it, and both
/// times a way leads back. So the answers differ only because something else is open.
#[test]
fn an_answer_in_one_circle_is_not_that_in_another() {
    let by_or = "select by_or\n(select (ltu $a $b) 1 0)\nOR rd=$dst ra=$a rb=$b\n\n";
    let to_product = "rewrite to_product\n(select (ltu $a $b) 1 0)\n(mul $a $b)\n\n";
    let from_product = "rewrite from_product\n(mul $a $b)\n(select (ltu $a $b) 1 0)\n\n";
    let product = PRODUCT.replace("AND", "XOR");
    let rules = [
        TO_SELECT,
        FROM_SELECT,
        to_product,
        from_product,
        LESS,
        by_or,
        &product,
        SUBTRACTION,
    ];
    let [x, y] = [0, 1].map(|number| Rc::new(register(number)));
    let [zero, one] = [0, 1].map(|number| Rc::new(literal(number)));
    let select = choice(&less(&x, &y), &one, &zero);
    let trees: [Rc<Tree>; 3] = [less(&x, &y), node(MUL, &[&x, &y]), select];
    // The cheapest of the three instructions is that for the comparison, and then the product.
    for costs in [
        [("AND", 1), ("OR", 9), ("XOR", 20)],
        [("AND", 20), ("OR", 9), ("XOR", 1)],
    ] {
        with(&costs, &rules.concat(), |model, rules| {
            let cycles = |tree: &Rc<Tree>| chosen_with(model, rules, tree, &[]).unwrap().1;
            for a in &trees {
                assert_eq!(cycles(a), 1, "{a:?}");
                for b in &trees {
                    assert_eq!(cycles(&node(SUB, &[a, b])), 3, "{a:?}\n{b:?}");
                }
            }
        });
    }
}

/// The product is asked for twice, and both times a way leads back to the difference. Inside
/// `first`, one of the two rewrites is used up, so only the dear instruction is left. Without
/// `first`, two more rewrites make the product a cheap sum.
#[test]
fn an_answer_in_a_circle_counts_only_inside_equally_many_rewrites() {
    let rewrites = "\
rewrite first
  (sub $a $b)
  $a

rewrite back
  (mul $a $b)
  (sub (mul $a $b) $b)

rewrite one
  (mul $a $b)
  (xor $a $b)

rewrite two
  (xor $a $b)
  (add $a $b)

";
    let rules = [rewrites, ADDITION, PRODUCT, SUBTRACTION].concat();
    // The instruction for the product.
    with(&[("AND", 20)], &rules, |model, rules| {
        let compiler = Compiler::new(model, rules).unwrap();
        let is_used = vec![true; rules.rules.len()];
        let [x, y] = [0, 1].map(|number| Rc::new(register(number)));
        let tree = node(SUB, &[&node(MUL, &[&x, &y]), &y]);
        compiler.set_limits(MAX_STEPS, 2);
        let cases = compiler.costs(&is_used, &tree, &[], None, everything(0));
        assert_eq!(cases.unwrap()[0].cost.unwrap().cycles, 2);
    });
}
