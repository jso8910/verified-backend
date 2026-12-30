//! Proves the helper facts of an agent, and says what a use of one states.
//!
//! A fact with the conditions K and the statement F is proved for all values of its
//! variables: wherever K is true, F is. The solver gets nothing about the rule, and only
//! uses of facts that are proved already. So a use for the values e adds "if K(e), then
//! F(e)", which is true in every state, whatever e is and whatever the rule does. That
//! is why a use can never prove too much, also without its condition.
use std::time::Duration;

use isa_spec::{
    claim::Example,
    instruction_semantics::{Expr, constant, equal},
};
use model::{
    TargetModel,
    conditions::{all, negate},
    sequence::{self, Semantics, Sequence, Verdict},
};
use rules::{
    Node,
    operation::Meaning,
    steps::{Fact, Method, Proof, Use},
    tree::{Access, Side, Source, describe},
};

use crate::{
    Open,
    method::{Budget, Times},
    question::{Failure, implies, open},
};

/// What the solver is told about a rule beside the claim.
#[derive(Default)]
pub struct Help<'h> {
    /// For tests, and to find out whether a proof needs [the fact](crate::division).
    pub leaves_out_division: bool,
    pub proved: Proved<'h>,
    /// Of the proved facts.
    pub uses: &'h [Use],
}

/// Facts that the solver has proved for all values. Only [`prove`] adds one.
#[derive(Default)]
pub struct Proved<'p>(Vec<&'p Fact>);

/// Proves the facts in their order, up to the first that has no proof. `limit` is for each
/// of them, and for each method. Also returns the times, for those that were tried.
pub fn prove<'p>(
    model: &TargetModel,
    proof: &'p Proof,
    limit: Duration,
) -> (Result<Proved<'p>, Failure>, Vec<(String, Times)>) {
    let mut proved = Proved::default();
    let mut times = vec![];
    for fact in &proof.facts {
        let budget = Budget::new(fact.method, limit);
        let result = proved.show(model, fact, &budget);
        times.push((fact.name.clone(), budget.times()));
        match result {
            Ok(()) => proved.0.push(fact),
            Err(failure) => return (Err(about(fact, failure)), times),
        }
    }
    (Ok(proved), times)
}

/// Names the fact.
fn about(fact: &Fact, failure: Failure) -> Failure {
    let named = |text: String| format!("the fact `{}`: {text}", fact.name);
    match failure {
        Failure::Unknown(open) => Failure::Unknown(Open {
            reason: named(open.reason),
            for_agents: named(open.for_agents),
        }),
        // Nothing here says anything about the rule.
        Failure::Wrong(text) | Failure::Unsupported(text) | Failure::Error(text) => {
            Failure::Error(named(text))
        }
    }
}

impl Proved<'_> {
    /// Shows that a fact is true for all values of its variables.
    fn show(&self, model: &TargetModel, fact: &Fact, budget: &Budget) -> Result<(), Failure> {
        let semantics = Semantics::new(model);
        // Without instructions. It only gives names to values.
        let mut sequence = semantics.sequence();
        let numbers = 0..u16::try_from(fact.variables.len()).expect("a line has few words");
        let variables: Vec<_> = numbers.map(|n| semantics.unknown(n, 32)).collect();
        let known = named(fact, &variables)?;
        let conditions = truths(&fact.conditions, &known, &mut sequence)?;
        let statement = truth(&fact.statement, &known, &mut sequence)?;
        let uses = fact.uses.iter();
        let uses = uses.map(|used| self.statement(used, &known, &mut sequence));
        let uses: Vec<_> = uses.collect::<Result<_, _>>()?;
        let verdict = budget.bits(|left| {
            let help = sequence::Help {
                facts: &[],
                uses: &uses,
            };
            semantics.prove_with(
                &[&sequence],
                &conditions,
                help,
                &statement,
                left,
                &|claim| budget.whole_numbers(claim),
            )
        });
        let reason = match verdict? {
            Verdict::Proved => return Ok(()),
            Verdict::Contradiction => "its conditions are never all true".into(),
            Verdict::Refuted(example) => wrong(fact, &variables, &example),
            Verdict::Unknown { reason, .. } => {
                let mut open = budget.explain(open(reason, budget.limit, ""));
                // The agent has chosen the method, so it may know what that cannot do.
                if fact.method == Some(Method::WholeNumbers) && budget.has_refused() {
                    open.for_agents.clone_from(&open.reason);
                }
                return Err(Failure::Unknown(open));
            }
            Verdict::Broken { .. } => {
                return Err("a fact has no instructions".to_owned().into());
            }
        };
        Err(Failure::Unknown((&*reason).into()))
    }

    /// What a use says, which is true in every state. `known` has the value of each leaf
    /// in the expressions of the use, and `sequence` all names in them.
    pub fn statement(
        &self,
        used: &Use,
        known: &[(Node, Expr)],
        sequence: &mut Sequence,
    ) -> Result<Expr, Failure> {
        // The reader has refused all others.
        let fact = self.0.iter().find(|fact| fact.name == used.fact);
        let fact = fact.ok_or_else(|| format!("the fact `{}` is not proved", used.fact))?;
        let values = used.values.iter();
        let values = values.map(|node| value(node, known, sequence));
        let values: Vec<_> = values.collect::<Result<_, _>>()?;
        let known = named(fact, &values)?;
        let conditions = truths(&fact.conditions, &known, sequence)?;
        let statement = truth(&fact.statement, &known, sequence)?;
        Ok(implies(&all(conditions), statement))
    }
}

/// The variables of a fact with these values.
fn named(fact: &Fact, values: &[Expr]) -> Result<Vec<(Node, Expr)>, Failure> {
    let name = &fact.name;
    if values.len() != fact.variables.len() {
        return Err(format!("the fact `{name}` gets another number of values").into());
    }
    if values.iter().any(|value| value.expr_width() != Some(32)) {
        return Err(format!("the fact `{name}` is only proved for values with 32 bits").into());
    }
    let variables = fact.variables.iter().cloned().map(Node::Register);
    Ok(variables.zip(values.iter().cloned()).collect())
}

fn truths(
    nodes: &[Node],
    known: &[(Node, Expr)],
    sequence: &mut Sequence,
) -> Result<Vec<Expr>, Failure> {
    let nodes = nodes.iter();
    nodes.map(|node| truth(node, known, sequence)).collect()
}

/// Whether an expression is not 0.
fn truth(node: &Node, known: &[(Node, Expr)], sequence: &mut Sequence) -> Result<Expr, Failure> {
    let value = value(node, known, sequence)?;
    Ok(negate(equal(value, constant(0, 32))))
}

/// The 32 bits of an expression. It always has a value: where an operation is undefined, it
/// is the one that the evaluator calculates.
fn value(node: &Node, known: &[(Node, Expr)], sequence: &mut Sequence) -> Result<Expr, Failure> {
    let mut values = Values { known, sequence };
    // Side and alignment only matter for what is undefined.
    let tree = describe(node, Side::Replacement, true, &mut values)?;
    match tree.meaning {
        Meaning::Value(value) => Ok(value),
        Meaning::Store { .. } | Meaning::Branch(_) => {
            Err("a step has an operation without a value".to_owned().into())
        }
    }
}

struct Values<'v, 's> {
    known: &'v [(Node, Expr)],
    /// Gives names to values, so that expressions stay small.
    sequence: &'v mut Sequence<'s>,
}

impl Source for Values<'_, '_> {
    type Error = Failure;

    fn leaf(&mut self, leaf: &Node) -> Result<Expr, Failure> {
        let found = self.known.iter().find(|(known, _)| known == leaf);
        match (found, leaf) {
            (Some((_, value)), _) => Ok(value.clone()),
            // The numbers of a fact, which name no constants.
            (None, Node::Number(number)) => Ok(number.operand(&Default::default())?.value),
            (None, _) => Err(format!("a step names {leaf:?}, which has no value").into()),
        }
    }

    fn access(&mut self, _: &Access) -> Result<(), Failure> {
        Err("a step reads memory".to_owned().into())
    }

    fn shorten(&mut self, value: Expr) -> Result<Expr, Failure> {
        Ok(self.sequence.name(value))
    }
}

/// For whom the example against a fact is.
fn wrong(fact: &Fact, variables: &[Expr], example: &Example) -> String {
    let values = fact.variables.iter().zip(variables);
    let values = values.map(|(name, variable)| {
        let is_it = |selector: &&isa_spec::semantic_matching::BitWord| {
            let selector = constant(selector.value, selector.width);
            matches!(variable, Expr::ReadRegister { register, .. } if **register == selector)
        };
        // One that does not matter is not in the example.
        let known = example
            .registers
            .iter()
            .find(|(selector, _)| is_it(selector));
        let value = known.map_or(0, |(_, value)| value.value);
        format!("${name} = {value:#x}")
    });
    let values: Vec<_> = values.collect();
    match values.is_empty() {
        true => "it is wrong".into(),
        false => format!("it is wrong for {}", values.join(", ")),
    }
}
