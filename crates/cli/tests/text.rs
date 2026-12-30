//! A rule that is written as text and read again must be the same.
use std::{fs, path::Path};

use cli::{targets, with_model};
use rules::{Action, Node, Rule, RuleSet, number::Number};

const RULES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/unproved-rules");

#[test]
fn hand_written_rules() {
    for (machine, _) in targets() {
        with_model(&machine.name, |model, _| {
            let file = Path::new(RULES).join(format!("{}.rules", machine.name));
            let read = RuleSet::parse(model, &fs::read_to_string(file)?).unwrap();
            let texts: Vec<_> = read.rules.iter().map(|rule| rule.text(model)).collect();
            assert_eq!(RuleSet::parse(model, &texts.join("\n")), Ok(read));
            Ok(())
        })
        .unwrap();
    }
}

#[test]
fn numbers() {
    // No parentheses that are not needed, and none missing.
    let numbers = [
        "a - b - c",
        "a - (b - c)",
        "(a + b) * c",
        "a + b * c",
        "-(a + b) - -a",
        "~a & 255 | b ^ c",
        "a & (255 | b)",
        "a < b == (c < a)",
        "a << 3 >> 2",
        "a << (3 >> 2)",
        "(a == 1 || b == 2) && c != 3",
        "a == 1 || b == 2 && c >= 3",
        "sext(a + 1, 8) - zext(a >> 4, 28)",
        "~-a",
        "-(-a * b)",
    ];
    with_model("toymin", |model, _| {
        for number in numbers {
            let text = format!(
                "rewrite numbers\n  (fshl #a #b #c)\n  if {number}\n  (add #(-(a + 1)) -24)\n"
            );
            let set = RuleSet::parse(model, &text).unwrap();
            assert_eq!(set.rules[0].text(model), text);
        }
        Ok(())
    })
    .unwrap();
}

/// The parser never makes a negative literal in a number, but a tool can.
#[test]
fn negative_literals() {
    with_model("toymin", |model, _| {
        let set = RuleSet::parse(model, "rewrite one\n  (copy $a)\n  (add $a 1)\n").unwrap();
        let rule = Rule {
            action: Action::Rewrite(Node::Number(Number::Literal(-7))),
            ..set.rules[0].clone()
        };
        let read = RuleSet::parse(model, &rule.text(model)).unwrap();
        assert_eq!(read.rules, [rule]);
        Ok(())
    })
    .unwrap();
}
