//! Queries for the generated compiler's rule test hook.
use std::{fmt::Write, path::Path};

use model::TargetModel;
use rules::{Operand, Rule, number::Constants, select::operand_value};

use crate::tools::Tools;

pub fn expected_line(model: &TargetModel, rule: &Rule, constants: &Constants) -> String {
    let applies = rule
        .applies(model, constants)
        .unwrap_or_else(|e| panic!("{}: {e}", rule.name));
    if !applies {
        return "0".into();
    }
    let mut line = String::from("1");
    for step in rule.steps() {
        for (index, operand) in step.operands.iter().enumerate() {
            if !matches!(operand, Operand::Number(_) | Operand::Named(_)) {
                continue;
            }
            let value = operand_value(model, step.form, index, operand, constants)
                .unwrap_or_else(|e| panic!("{}: {e}", rule.name))
                .unwrap_or_else(|| panic!("{}: applied rule missing operand value", rule.name));
            write!(line, " {value}").unwrap();
        }
    }
    line
}

#[derive(Default)]
pub struct Queries {
    input: String,
    expected: Vec<String>,
}

impl Queries {
    pub fn add(&mut self, name: &str, values: &[i64], expected: String) {
        write!(self.input, "{name}").unwrap();
        for value in values {
            write!(self.input, " {value}").unwrap();
        }
        self.input.push('\n');
        self.expected.push(expected);
    }

    pub fn check(&self, model: &TargetModel, tools: &Tools, name: &str) {
        let ir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/codegen/unreachable.ll");
        let input = tools.write(name, &self.input);
        let flag = format!("-{}-test-rules={}", model.names.triple, input.display());
        let run = tools.llc(&[&flag, "-o", "-"], &ir);
        run.succeeded();
        let actual: Vec<_> = run.output.lines().collect();
        assert_eq!(actual.len(), self.expected.len(), "rule query line count");
        for ((got, want), query) in actual.iter().zip(&self.expected).zip(self.input.lines()) {
            assert_eq!(got, want, "mismatch on query `{query}`");
        }
        let applied = self
            .expected
            .iter()
            .filter(|line| line.starts_with('1'))
            .count();
        println!(
            "{} rule evaluations matched crates/rules ({applied} applied)",
            actual.len()
        );
    }
}
