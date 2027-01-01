//! The work list through its public interface.
mod common;

use common::{Target, hand_written, toymin};
use rules::{RuleSet, stack_pointer::StackPointer, work_list::WorkList};

/// The condition holds for some of the first examples and not for others, so the solver is not
/// asked about it. Only the comparison of both calculations would notice if `^` were wrong in
/// Rust, for example only for 1 and 0x55: 1 is the first example. They agree, so there is a list.
#[test]
fn a_condition_that_only_the_comparison_checks_gets_a_list() {
    toymin().with(|model| {
        let rule = "select small\n  (value #c)\n  if (c ^ 0x55) < 0x60\n  \
                    LUI rd=$dst imm=c & 0xfff\n";
        let file = hand_written::rule_file(&model.machine.name);
        let others = std::fs::read_to_string(file).unwrap();
        let mut rules = RuleSet::parse(model, &format!("{rule}\n{others}")).unwrap();
        for rule in &mut rules.rules {
            // This test does not depend on the right answers.
            rule.moves_sp = Some(StackPointer::May);
        }
        let list = WorkList::decided(model, &rules);
        assert!(list.is_ok(), "{:?}", list.err());
    });
}
