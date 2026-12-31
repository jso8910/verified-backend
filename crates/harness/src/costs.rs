//! What agents see of the costs of instructions and rules. The numbers come from
//! [`Rule::cost_with`], and nothing is compared here.
use std::sync::OnceLock;

use isa_spec::{isa_specification::DecodeIndex, syntax::OperandKind};
use model::TargetModel;
use rules::{Action, Node, Operand, Place, Rule, Step, number::Number};
use serde::Serialize;

/// The cost of a single instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Cost {
    Cycles(u32),
    /// One word that says why there is no number.
    Without(&'static str),
}

/// It depends on how many registers are in an operand.
const VARIES: Cost = Cost::Without("varies");
pub const UNKNOWN: &str = "unknown";
/// Nobody has looked yet. A later answer has the costs.
pub const NOT_YET: &str = "not calculated yet";

pub struct Costs<'m> {
    model: &'m TargetModel<'m>,
    /// Making it takes long, so all calls share it.
    decoder: OnceLock<DecodeIndex<'m>>,
}

impl<'m> Costs<'m> {
    pub fn new(model: &'m TargetModel<'m>) -> Self {
        Self {
            model,
            decoder: OnceLock::new(),
        }
    }

    fn cycles(&self, rule: &Rule) -> Result<u32, String> {
        let decoder = || self.model.machine.isa.decode_index();
        rule.cost_with(self.model, self.decoder.get_or_init(decoder))
    }

    /// The cycles and the size, such as `5 (8 bytes)`, as the compiler compares them (Q340). Only a `select` rule has them. A
    /// missing number is no reason to refuse a rule.
    pub fn of_rule(&self, rule: &Rule) -> Option<String> {
        let Action::Select(_) = rule.action else {
            return None;
        };
        let cycles = self.cycles(rule);
        let cycles = cycles.map_or(UNKNOWN.into(), |cycles| cycles.to_string());
        Some(format!(
            "{cycles} ({} bytes)",
            rule.bytes_with_words(self.model)
        ))
    }

    /// What the instruction adds to the cost of a rule that does not know its operands.
    pub fn of_form(&self, form: usize) -> Cost {
        let mut operands = self.model.syntax.forms[form].operands.iter();
        if operands.any(|operand| matches!(operand.operand.kind, OperandKind::RegisterList)) {
            return VARIES;
        }
        let cycles = alone(self.model, form).and_then(|rule| self.cycles(&rule).ok());
        cycles.map_or(Cost::Without(UNKNOWN), Cost::Cycles)
    }
}

/// A rule with only this instruction, to ask for its cost. Nobody proves or adds it: its
/// registers are arbitrary different ones, and its numbers are not known. `None` if there are
/// not enough registers.
fn alone(model: &TargetModel, form: usize) -> Option<Rule> {
    let mut used = vec![];
    let operands = model.instructions[form].operands.iter().map(|facts| {
        if facts.registers.is_empty() {
            return Some(Operand::Number(Number::Constant("c".into())));
        }
        let free = || {
            let registers = facts.registers.iter().map(|(_, register)| *register);
            registers.filter(|register| !used.contains(register))
        };
        // Values of a rule are only in these. Others can be special, such as the PC.
        let register = free().find(|register| model.is_allocatable(*register));
        let register = register.or_else(|| free().next())?;
        used.push(register);
        Some(Operand::Register {
            input: Some(Place::Fixed(register)),
            output: None,
        })
    });
    let operands = operands.collect::<Option<_>>()?;
    Some(Rule {
        name: "alone".into(),
        pattern: Node::Number(Number::Literal(0)),
        into: None,
        condition: None,
        action: Action::Select(vec![Step { form, operands }]),
        moves_sp: None,
    })
}

#[cfg(test)]
mod tests {
    use isa_abi::Abi;
    use isa_spec::machine::Machine;
    use rules::RuleSet;

    use super::*;

    fn check(target: (Machine, Abi), expected: &[(&str, Cost)]) {
        let (machine, abi) = target;
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let costs = Costs::new(&model);
        let forms = model.syntax.forms.iter().enumerate();
        let all: Vec<_> = forms
            .map(|(form, syntax)| (&*syntax.form.name, costs.of_form(form)))
            .collect();
        let unknown: Vec<_> = all
            .iter()
            .filter(|(_, cost)| *cost == Cost::Without(UNKNOWN))
            .collect();
        assert!(unknown.is_empty(), "{unknown:?}");
        for (name, cost) in expected {
            let (_, found) = all.iter().find(|(other, _)| other == name).expect(name);
            assert_eq!(found, cost, "{name}");
        }
    }

    /// The numbers are from the tables in docs/instruction-costs.md.
    #[test]
    fn every_instruction_has_a_cost() {
        let cycles = Cost::Cycles;
        check(
            (isa_arm::machine(), isa_arm::abi::aapcs32()),
            &[
                ("ADD_R", cycles(1)),
                ("LSL_R", cycles(2)),
                ("MUL", cycles(3)),
                // The higher cost, because nobody knows the condition.
                ("MUL_COND", cycles(3)),
                ("UMULL", cycles(4)),
                ("LDR_I", cycles(3)),
                ("BEQ", cycles(3)),
                ("LDM_WB", VARIES),
            ],
        );
        check(
            (isa_or1k::machine(), isa_or1k::abi::abi()),
            &[("MUL", cycles(3)), ("DIV", cycles(32))],
        );
        check((isa_lanai::machine(), isa_lanai::abi::abi()), &[]);
        check((isa_riscv::machine(), isa_riscv::abi::ilp32()), &[]);
        check(
            (toy_isas::toymin::machine(), toy_isas::toymin::abi()),
            &[("ADD", cycles(1)), ("LW", cycles(1))],
        );
    }

    /// 4 bytes for the load, and 4 for the word.
    #[test]
    fn a_word_near_the_code_counts() {
        let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let text = "select constant\n(value #c)\nLDR_I_PCREL rd=$dst offset=pool(c)";
        let rules = RuleSet::parse(&model, text).unwrap().rules;
        let cost = Costs::new(&model).of_rule(&rules[0]);
        assert_eq!(cost.as_deref(), Some("3 (8 bytes)"));
    }
}
