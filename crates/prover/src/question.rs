//! What both kinds of rules have in common: unknown inputs, assumptions, and the
//! way from an answer of the solver to an answer about the rule.
use std::{collections::HashMap, time::Duration};

use isa_spec::{
    claim::{Example, Reason, Unknown},
    evaluator::{Fault, ReadState, evaluate_with_endianness},
    instruction_semantics::{Expr, bool_const, constant, equal},
    isa_specification::ArchitecturalRegister,
    semantic_matching::{BitWord, MachineState},
};
use model::{
    TargetModel,
    conditions::{all, any, both, choose, either, negate},
    lost_access,
    places::{is_multiple, number, offset, same_number, selector},
    sequence::{
        self, NoVerdict, Requirement, RequirementKind, Semantics, Sequence, Verdict, with_limit,
    },
};
use rules::{
    Action, Node, Rule,
    number::{Number, Unknowns},
    operation::Operation,
    test::{About, Case, Chosen},
    tree::{Access, Side, Source, Tree, describe},
};

use crate::{
    Method, Open,
    division::{self, Fact},
    method::Budget,
    steps::Help,
};

/// Why a rule is not proved.
pub enum Failure {
    Wrong(String),
    Unknown(Open),
    Unsupported(String),
    Error(String),
}

impl Failure {
    pub fn text(self) -> String {
        match self {
            Self::Unknown(open) => open.reason,
            Self::Wrong(text) | Self::Unsupported(text) | Self::Error(text) => text,
        }
    }
}

/// For a problem that no rule should cause.
impl From<String> for Failure {
    fn from(error: String) -> Self {
        Self::Error(error)
    }
}

/// What the solver found when it was asked for inputs.
#[derive(Clone, Debug)]
pub struct Search {
    pub found: Vec<Case>,
    /// Why there are not as many as wanted.
    pub end: Option<End>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// It has shown that there is no other one.
    NoMore,
    /// It gave no answer, for this reason.
    Unknown(String),
}

/// Gives any expression of a claim its value in a counterexample.
pub type Calculate<'c> = &'c dyn Fn(&Expr) -> Result<u32, String>;

/// The inputs of a rule, and what is known about them.
pub struct Question<'q> {
    pub model: &'q TargetModel<'q>,
    pub semantics: &'q Semantics<'q>,
    pub rule: &'q Rule,
    /// The state before the rule.
    pub before: Sequence<'q>,
    /// Of the pattern's registers.
    pub values: HashMap<String, Expr>,
    pub constants: Unknowns,
    /// Of symbols and labels.
    pub addresses: HashMap<String, Expr>,
    assumptions: Vec<Expr>,
    pub help: &'q Help<'q>,
    /// About the divisions of both sides. They are always true.
    facts: Vec<Expr>,
    /// Proved facts of an agent, for values of this rule. They are always true.
    uses: Vec<Expr>,
    /// Whether the numbers that the rule calculates have a value.
    are_valid: Expr,
    /// The width of each unknown value.
    unknowns: Vec<u16>,
}

impl<'q> Question<'q> {
    /// `values` still need the pattern's registers.
    pub fn new(
        model: &'q TargetModel<'q>,
        semantics: &'q Semantics<'q>,
        rule: &'q Rule,
        help: &'q Help<'q>,
    ) -> Result<Self, Failure> {
        let mut question = Self {
            model,
            semantics,
            rule,
            before: semantics.sequence(),
            values: HashMap::new(),
            constants: Unknowns::new(),
            addresses: HashMap::new(),
            assumptions: vec![],
            help,
            facts: vec![],
            uses: vec![],
            are_valid: bool_const(true),
            unknowns: vec![],
        };
        rule.pattern.visit(&mut |node| match node {
            Node::Constant(name) => {
                let value = question.unknown(32);
                question.constants.insert(name.clone(), value);
            }
            Node::Symbol(name) | Node::Label(name) => {
                let address = question.unknown(32);
                if matches!(node, Node::Label(_)) {
                    // A label is the address of an instruction, and the assembler
                    // aligns those.
                    question.assume_instruction(&address);
                }
                question.addresses.insert(name.clone(), address);
            }
            _ => {}
        });
        if let Some(condition) = &rule.condition {
            // `applies` in Rules.cpp uses the rule only then.
            let holds = condition.holds(&question.constants)?;
            question.assume(holds);
        }
        Ok(question)
    }

    /// A value that nothing is known about.
    pub fn unknown(&mut self, width: u16) -> Expr {
        let number = u16::try_from(self.unknowns.len()).expect("a rule has few values");
        self.unknowns.push(width);
        self.semantics.unknown(number, width)
    }

    /// Say at each call why this holds whenever the compiler uses the rule.
    pub fn assume(&mut self, condition: Expr) {
        self.assumptions.push(condition);
    }

    /// Adds the facts that an agent uses for this rule. `after` has the sequence of a
    /// `select` rule, and each value that its instructions write.
    ///
    /// This assumes nothing about the rule: a proved fact is true for all values, also for
    /// one that means nothing because a requirement does not hold.
    pub fn use_facts(
        &mut self,
        mut after: Option<(&mut Sequence<'q>, &HashMap<String, Expr>)>,
    ) -> Result<(), Failure> {
        for used in self.help.uses {
            let mut leaves = vec![];
            for value in &used.values {
                value.visit(&mut |node| {
                    if !matches!(node, Node::Operation(..)) {
                        leaves.push(node.clone());
                    }
                });
            }
            let mut is_before = true;
            let mut known = vec![];
            for leaf in leaves {
                let value = match &leaf {
                    Node::Register(name) if !self.values.contains_key(name) => {
                        is_before = false;
                        let written = after.as_ref().and_then(|(_, written)| written.get(name));
                        written
                            .ok_or_else(|| format!("`${name}` has no value"))?
                            .clone()
                    }
                    // The rule does not depend on this number, so it does not have to be
                    // valid. It has 32 bits anyway.
                    Node::Number(number) => number.operand(&self.constants)?.value,
                    leaf => self.leaf(leaf)?,
                };
                known.push((leaf, value));
            }
            let sequence = match &mut after {
                Some((after, _)) if !is_before => after,
                _ => &mut self.before,
            };
            let statement = self.help.proved.statement(used, &known, sequence)?;
            self.uses.push(statement);
        }
        Ok(())
    }

    /// An instruction is at this address, so the assembler has aligned it.
    pub fn assume_instruction(&mut self, address: &Expr) {
        let alignment = self.model.machine.instruction_alignment;
        self.assume(is_multiple(address.clone(), alignment));
    }

    /// What one side of the rule does.
    pub fn describe(&mut self, node: &Node, side: Side) -> Result<Tree, Failure> {
        describe(node, side, self.model.machine.strict_alignment, self)
    }

    /// A number that the rule calculates. The compiler does not check that it has
    /// a value, so the prover must show this.
    pub fn calculate(&mut self, number: &Number) -> Result<Expr, Failure> {
        let number = number.operand(&self.constants)?;
        self.are_valid = both(self.are_valid.clone(), number.is_valid);
        Ok(number.value)
    }

    /// The inputs that do not depend on the kind of rule. [`Self::show`] adds the
    /// state.
    pub fn case(&self, calculate: Calculate) -> Result<Case, String> {
        let named = |names: &HashMap<String, Expr>| {
            let named = names.iter();
            let named = named.map(|(name, value)| Ok((name.clone(), calculate(value)?)));
            named.collect::<Result<_, String>>()
        };
        let constants = self.constants.iter();
        let constants =
            constants.map(|(name, value)| Ok((name.clone(), i64::from(calculate(value)? as i32))));
        Ok(Case {
            about: About::Rule,
            placements: vec![],
            registers: Chosen::ForEachValue(Default::default()),
            values: named(&self.values)?,
            constants: constants.collect::<Result<_, String>>()?,
            addresses: named(&self.addresses)?,
            before: MachineState::default(),
        })
    }

    /// Shows that every requirement of `after` and all `parts` hold for all
    /// inputs, and that they say something: that there are inputs for which the
    /// pattern has a result.
    ///
    /// `case` turns a counterexample into the inputs for both sides. It gets a
    /// function that calculates any expression of the claim.
    pub fn show(
        &self,
        after: Option<Sequence>,
        mut parts: Vec<Expr>,
        has_result: &Expr,
        budget: &Budget,
        case: impl Fn(Calculate) -> Result<Case, String>,
    ) -> Result<(), Failure> {
        parts.push(self.are_valid.clone());
        let sequences: Vec<_> = [&self.before].into_iter().chain(&after).collect();
        let unknown = |requirement: Option<(usize, Requirement)>, reason| {
            let place = match requirement {
                Some((
                    _,
                    Requirement {
                        instruction, kind, ..
                    },
                )) => {
                    let instruction = instruction + 1;
                    format!(" (requirement {kind:?} of instruction {instruction})")
                }
                None => String::new(),
            };
            Failure::Unknown(open(reason, budget.limit, &place))
        };
        let never = || Failure::Error(crate::NEVER.into());
        match self.ask(&sequences, &all(parts), &self.uses, budget)? {
            Verdict::Proved => {}
            Verdict::Contradiction => return Err(never()),
            // There is nothing to run, because the evaluator leaves it out too.
            Verdict::Broken { requirement, .. }
                if requirement.kind == RequirementKind::Accesses =>
            {
                let Action::Select(steps) = &self.rule.action else {
                    unreachable!("only instructions have requirements");
                };
                let form = steps[requirement.instruction].form;
                let reason = lost_access(&self.model.syntax.forms[form]);
                return Err(Failure::Unsupported(reason));
            }
            Verdict::Refuted(example) | Verdict::Broken { example, .. } => {
                return Err(self.replay(&sequences, example, case));
            }
            Verdict::Unknown {
                requirement,
                reason,
            } => return Err(unknown(requirement, reason)),
        }

        // This is about the rule alone. So the example also shows that what the uses say
        // is no contradiction, which would prove everything.
        match self.ask(&sequences, &negate(has_result.clone()), &[], budget)? {
            Verdict::Refuted(example) => self.check_uses(&sequences, &example),
            Verdict::Proved | Verdict::Contradiction => Err(never()),
            Verdict::Broken { .. } => Err(Failure::Error(
                "the prover has a mistake: a requirement held only once".into(),
            )),
            Verdict::Unknown {
                requirement,
                reason,
            } => Err(unknown(requirement, reason)),
        }
    }

    fn ask(
        &self,
        sequences: &[&Sequence],
        conclusion: &Expr,
        uses: &[Expr],
        budget: &Budget,
    ) -> Result<Verdict, Failure> {
        let facts = &self.facts;
        let verdict = budget.bits(|left| {
            self.semantics.prove_with(
                sequences,
                &self.assumptions,
                sequence::Help { facts, uses },
                conclusion,
                left,
                &|claim, optional| budget.whole_numbers(claim, optional),
            )
        });
        verdict.map_err(Failure::from)
    }

    /// Whether everything that the uses say is true in this example, for the evaluator. A
    /// proved fact is true everywhere, so anything else is a mistake of the prover.
    fn check_uses(&self, sequences: &[&Sequence], example: &Example) -> Result<(), Failure> {
        let wrong = self.in_example(sequences, example, |calculate| {
            for used in &self.uses {
                if calculate(used)? == 0 {
                    return Ok(Some(used));
                }
            }
            Ok(None)
        });
        match wrong? {
            None => Ok(()),
            Some(used) => Err(Failure::Error(crate::contradicts(
                "the solver has proved a fact that is false for the evaluator",
                &format!("{used:?} is 0 in {example:?}"),
            ))),
        }
    }

    /// [`Self::find`] for any input, and then for those at the edges of what the rule
    /// applies to: each constant once with the next number and once with the one before
    /// it, to which the rule does not apply. Each comes with what was asked for.
    pub fn find_all(
        &mut self,
        after: Option<&Sequence>,
        wanted: &Expr,
        count: usize,
        limit: Duration,
        case: &dyn Fn(&Self, Calculate) -> Result<Case, String>,
    ) -> Result<Vec<(String, Search)>, Failure> {
        let mut all = vec![(String::new(), wanted.clone())];
        for (name, value) in &self.constants {
            for (what, distance) in [("+ 1", 1), ("- 1", -1)] {
                let mut constants = self.constants.clone();
                constants.insert(name.clone(), offset(value.clone(), distance));
                let applies = self.rule.applicability(self.model, &constants)?;
                let at_edge = both(wanted.clone(), negate(applies));
                all.push((format!("not for {name} {what}"), at_edge));
            }
        }
        let searches = all.into_iter();
        searches
            .map(|(what, wanted)| Ok((what, self.find(after, &wanted, count, limit, case)?)))
            .collect()
    }

    /// Asks for up to `count` inputs to which the rule applies and for which `wanted`
    /// is true. Each has another operand of the pattern than all before. `limit` is for
    /// each question to the solver, and `case` is as for [`Self::show`].
    ///
    /// This proves nothing. Whoever uses the inputs must run them in the evaluator.
    pub fn find(
        &mut self,
        after: Option<&Sequence>,
        wanted: &Expr,
        count: usize,
        limit: Duration,
        case: &dyn Fn(&Self, Calculate) -> Result<Case, String>,
    ) -> Result<Search, Failure> {
        let mut wanted = vec![wanted.clone()];
        let mut found = vec![];
        while found.len() < count {
            let mut input = match self.example(after, &wanted, limit, case)? {
                Ok(input) => input,
                Err(end) => {
                    return Ok(Search {
                        found,
                        end: Some(end),
                    });
                }
            };
            // The solver likes 0. So ask for a mixed number in each operand, and keep
            // those that are possible together.
            let kept = wanted.len();
            for (operand, _) in self.operands(&input)? {
                let number = (32 * found.len() + wanted.len()) as u32;
                let number = number.wrapping_mul(0x9e37_79b9);
                wanted.push(equal(operand, constant(number.into(), 32)));
                match self.example(after, &wanted, limit, case)? {
                    Ok(better) => input = better,
                    Err(_) => drop(wanted.pop()),
                }
            }
            wanted.truncate(kept);
            let same = self.operands(&input)?.into_iter();
            let same = same.map(|(operand, value)| equal(operand, constant(value.into(), 32)));
            wanted.push(negate(all(same)));
            found.push(input);
        }
        Ok(Search { found, end: None })
    }

    /// One input for which all of `wanted` is true, or why there is none.
    fn example(
        &self,
        after: Option<&Sequence>,
        wanted: &[Expr],
        limit: Duration,
        case: &dyn Fn(&Self, Calculate) -> Result<Case, String>,
    ) -> Result<Result<Case, End>, Failure> {
        let sequences: Vec<_> = [&self.before].into_iter().chain(after).collect();
        let none = negate(all(wanted.iter().cloned()));
        // Bits know every operation, and an input is easier to find than a proof.
        let budget = Budget::new(Some(Method::Bits), limit);
        match self.ask(&sequences, &none, &[], &budget)? {
            Verdict::Refuted(example) => {
                let input = self.input(&sequences, &example, |calculate| case(self, calculate));
                Ok(Ok(input?))
            }
            Verdict::Proved => Ok(Err(End::NoMore)),
            Verdict::Unknown { reason, .. } => Ok(Err(End::Unknown(reason.to_string()))),
            verdict @ (Verdict::Contradiction | Verdict::Broken { .. }) => Err(Failure::Error(
                format!("the prover has a mistake: a proved rule has {verdict:?}"),
            )),
        }
    }

    /// The operands of the pattern that are no fixed numbers, with their values in a
    /// case.
    fn operands(&mut self, case: &Case) -> Result<Vec<(Expr, u32)>, Failure> {
        let mut leaves: Vec<(Node, u32)> = vec![];
        self.rule.pattern.visit(&mut |node| {
            let value = match node {
                Node::Register(name) => case.values[name],
                Node::Fixed(register) => case.before_of(*register),
                Node::Constant(name) => case.constants[name] as u32,
                Node::Symbol(name) | Node::Label(name) => case.addresses[name],
                Node::Operation(..) | Node::Number(_) => return,
            };
            let leaf = (node.clone(), value);
            if !leaves.contains(&leaf) {
                leaves.push(leaf);
            }
        });
        let leaves = leaves.into_iter();
        leaves
            .map(|(leaf, value)| Ok((self.leaf(&leaf)?, value)))
            .collect()
    }

    /// The inputs of an example of the solver.
    fn input(
        &self,
        sequences: &[&Sequence],
        example: &Example,
        case: impl Fn(Calculate) -> Result<Case, String>,
    ) -> Result<Case, String> {
        let mut case = self.in_example(sequences, example, case)?;
        case.before = Filled {
            question: self,
            example,
        }
        .state();
        Ok(case)
    }

    /// Gives `work` the value of each expression of the claim in an example.
    fn in_example<R>(
        &self,
        sequences: &[&Sequence],
        example: &Example,
        work: impl FnOnce(Calculate) -> Result<R, String>,
    ) -> Result<R, String> {
        let filled = Filled {
            question: self,
            example,
        };
        let order = self.model.machine.data_endianness;
        let calculate = |expr: &Expr| -> Result<u32, String> {
            let text = |error| format!("{error}");
            let before = sequences[0].in_state(&filled).map_err(text)?;
            let value = match sequences.get(1) {
                Some(after) => {
                    let after = after.in_state(&before).map_err(text)?;
                    evaluate_with_endianness(expr, &after, order)
                }
                None => evaluate_with_endianness(expr, &before, order),
            };
            Ok(value.map_err(text)?.value as u32)
        };
        work(&calculate).map_err(|error| format!("the counterexample has no value: {error}"))
    }

    /// Runs a counterexample in the evaluator.
    fn replay(
        &self,
        sequences: &[&Sequence],
        example: Example,
        case: impl Fn(Calculate) -> Result<Case, String>,
    ) -> Failure {
        match self.input(sequences, &example, case) {
            Ok(case) => match case.clone().mistake(self.model, self.rule) {
                Ok(Some(mistake)) => Failure::Wrong(mistake),
                Err(error) => Failure::Error(format!(
                    "the evaluator cannot run a counterexample: {error}"
                )),
                Ok(None) => {
                    let mut case = case;
                    case.before.registers.retain(|_, value| value.value != 0);
                    Failure::Error(nothing_wrong(&format!(
                        "{case:?}. Every other register is 0"
                    )))
                }
            },
            Err(error) => Failure::Error(error),
        }
    }
}

impl From<NoVerdict> for Failure {
    fn from(error: NoVerdict) -> Self {
        Self::Error(match error {
            // Usually found here, before the rule runs with the example.
            NoVerdict::NothingWrong(text) => nothing_wrong(&text),
            NoVerdict::Error(text) => text,
        })
    }
}

/// Why something is open. `place` comes at the end of both texts.
pub fn open(reason: Unknown, limit: Duration, place: &str) -> Open {
    let for_agents = without_limit(&reason);
    let reason = with_limit(reason, limit);
    Open {
        reason: format!("{reason}{place}"),
        for_agents: format!("{for_agents}{place}"),
    }
}

/// The error if the evaluator finds nothing wrong for the solver's own example.
fn nothing_wrong(example: &str) -> String {
    crate::contradicts(
        "the solver calls the rule wrong, but the evaluator finds nothing wrong for the solver's \
         own example",
        &format!("The example: {example}"),
    )
}

/// What is open, without the time limit. The solver's own words are left out too, because
/// they can show whether it got whole numbers.
fn without_limit(open: &Unknown) -> String {
    let (Unknown::Conclusion(reason) | Unknown::Assumptions(reason)) = open;
    let why = match reason {
        Reason::TimeLimit(_) => "the time was not enough",
        Reason::Solver(_) => "the solver gave up",
    };
    open.to_string().replace(&reason.to_string(), why)
}

impl Source for Question<'_> {
    type Error = Failure;

    fn leaf(&mut self, leaf: &Node) -> Result<Expr, Failure> {
        Ok(match leaf {
            Node::Register(name) => self.values[name].clone(),
            Node::Fixed(register) => self.before.register(&number(*register), 32)?,
            Node::Constant(name) => self.constants[name].clone(),
            Node::Number(number) => self.calculate(number)?,
            Node::Symbol(name) | Node::Label(name) => self.addresses[name].clone(),
            Node::Operation(..) => unreachable!("a leaf is no operation"),
        })
    }

    fn access(&mut self, _: &Access) -> Result<(), Failure> {
        // All of memory is unknown.
        Ok(())
    }

    fn operation(&mut self, operation: Operation, operands: &[Expr]) {
        if !self.help.leaves_out_division
            && let Some(fact) = division::fact(operation, operands).map(Fact::always)
            && !self.facts.contains(&fact)
        {
            self.facts.push(fact);
        }
    }

    fn shorten(&mut self, value: Expr) -> Result<Expr, Failure> {
        Ok(self.before.name(value))
    }
}

/// A counterexample with a value for everything. What it lacks does not matter
/// to the part of the claim that it refutes.
struct Filled<'e> {
    question: &'e Question<'e>,
    example: &'e Example,
}

impl Filled<'_> {
    /// Every register of the ISA, and the bytes that matter.
    fn state(&self) -> MachineState {
        let mut state = MachineState::default();
        let machine = &self.question.model.machine.isa;
        for register in machine.registers.iter().chain([&machine.pc]) {
            let value = self.architectural(*register);
            state.registers.insert(register.identifier.into(), value);
        }
        for (address, byte) in &self.example.memory {
            let byte = BitWord::new((*byte).into(), 8);
            state.memory.insert((*address, 8), byte);
        }
        state
    }

    fn architectural(&self, register: ArchitecturalRegister) -> BitWord {
        let constant = self.question.model.abi.registers.constant(register);
        let known = self.example.registers.get(&selector(register)).copied();
        let width = register.width.into();
        match constant {
            Some(value) => BitWord::new(value.into(), width),
            None => known.unwrap_or(BitWord::new(0, width)),
        }
    }
}

impl ReadState for Filled<'_> {
    fn read_register(&self, selector: BitWord) -> Result<BitWord, Fault> {
        if let Some(value) = self.example.registers.get(&selector) {
            return Ok(*value);
        }
        let selector = constant(selector.value, selector.width);
        let isa = &self.question.model.machine.isa;
        let mut registers = isa.registers.iter().chain([&isa.pc]);
        if let Some(register) = registers.find(|register| number(**register) == selector) {
            return Ok(self.architectural(*register));
        }
        let mut unknowns = (0..).zip(&self.question.unknowns);
        let found = unknowns.find(|(number, width)| {
            let unknown = self.question.semantics.unknown(*number, **width);
            matches!(unknown, Expr::ReadRegister { register, .. } if *register == selector)
        });
        let (_, width) = found.ok_or(Fault::Unmapped)?;
        Ok(BitWord::new(0, *width))
    }

    fn register_width(&self, selector: BitWord) -> Result<u16, Fault> {
        self.read_register(selector).map(|value| value.width)
    }

    fn read_byte(&self, address: u128) -> Result<u8, Fault> {
        Ok(self.example.memory.get(&address).copied().unwrap_or(0))
    }

    fn check_store(&self, _: u128) -> Result<(), Fault> {
        Ok(())
    }
}

/// An access that happens if the condition is 1.
pub struct Guarded {
    pub condition: Expr,
    pub access: Access,
}

/// Whether the actual accesses are the expected ones, each exactly once, in any
/// order.
pub fn same_accesses(expected: &[Access], actual: &[Guarded]) -> Expr {
    let Some((first, others)) = expected.split_first() else {
        return all(actual.iter().map(|actual| negate(actual.condition.clone())));
    };
    any((0..actual.len()).map(|index| {
        let Guarded { condition, access } = &actual[index];
        let is_same = match access.bytes == first.bytes {
            true => same_number(&access.address, &first.address),
            false => bool_const(false),
        };
        let without = |guarded: &Guarded| Guarded {
            condition: guarded.condition.clone(),
            access: guarded.access.clone(),
        };
        let rest = actual[..index].iter().chain(&actual[index + 1..]);
        let rest: Vec<_> = rest.map(without).collect();
        all([condition.clone(), is_same, same_accesses(others, &rest)])
    }))
}

/// `then`, wherever the condition is 1.
pub fn implies(condition: &Expr, then: Expr) -> Expr {
    either(negate(condition.clone()), then)
}

/// The bits that an operand has for a register whose number is unknown.
/// `candidates` are the registers that it can be, each with those bits.
pub fn chosen_register(
    selector: &Expr,
    candidates: &[(u64, ArchitecturalRegister)],
    width: u16,
) -> Expr {
    let is_number = |(raw, register): &(u64, ArchitecturalRegister)| {
        number(*register) == constant((*raw).into(), width)
    };
    if candidates.iter().all(is_number) {
        return selector.clone();
    }
    candidates
        .iter()
        .fold(constant(0, width), |rest, (raw, register)| {
            let is_this = same_number(selector, &number(*register));
            choose(is_this, constant((*raw).into(), width), rest)
        })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rules::RuleSet;

    use super::*;

    #[test]
    fn agents_hear_what_is_open_without_the_limit() {
        for (reason, why) in [
            (
                Reason::TimeLimit(Duration::from_millis(1500)),
                "the time was not enough",
            ),
            // Only whole numbers have a theory of arithmetic.
            (
                Reason::Solver("(incomplete (theory arithmetic))".into()),
                "the solver gave up",
            ),
        ] {
            for (open, what) in [
                (Unknown::Conclusion(reason.clone()), "claim holds: "),
                (Unknown::Assumptions(reason), "contradict each other: "),
            ] {
                let text = without_limit(&open);
                assert!(text.ends_with(&format!("{what}{why}")), "{text}");
            }
        }
    }

    /// The rule is right, and the claim about it is wrong on purpose. So the solver has an
    /// example that shows nothing, as after a mistake in the prover.
    #[test]
    fn an_example_that_shows_nothing_is_a_contradiction() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        for (text, is_wrong) in [
            ("rewrite right\n  (sub $a #c)\n  (add $a #(-c))", false),
            ("rewrite wrong\n  (sub $a #c)\n  (add $a #c)", true),
            // It does not apply to the example.
            (
                "rewrite never\n  (sub $a #c)\n  if c == 7\n  (add $a #c)",
                false,
            ),
        ] {
            let rule = RuleSet::parse(&model, text).unwrap().rules.remove(0);
            let (semantics, help) = (Semantics::new(&model), Help::default());
            let mut question = Question::new(&model, &semantics, &rule, &help)
                .ok()
                .unwrap();
            let value = question.unknown(32);
            question.values.insert("a".into(), value);
            question.assumptions.clear();
            let is_five = equal(question.constants["c"].clone(), constant(5, 32));
            question.assume(is_five);
            let budget = Budget::new(None, Duration::from_secs(60));
            let answer = question.show(
                None,
                vec![bool_const(false)],
                &bool_const(true),
                &budget,
                |calculate| question.case(calculate),
            );
            match answer {
                Err(Failure::Wrong(example)) => assert!(is_wrong, "{text}: {example}"),
                Err(Failure::Error(error)) => {
                    assert!(!is_wrong && crate::is_contradiction(&error), "{error}");
                    assert!(error.contains("The example: "), "{error}");
                    assert!(error.contains(r#"constants: {"c": 5}"#), "{error}");
                }
                _ => panic!("{text}: there must be an example"),
            }
        }
    }
}
