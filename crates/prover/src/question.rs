//! What both kinds of rules have in common: unknown inputs, assumptions, and the
//! way from an answer of the solver to an answer about the rule.
use std::{
    collections::{BTreeMap, HashMap},
    slice,
    time::Duration,
};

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
        self, Case as StepCase, Cases, Conclusion, NoVerdict, Otherwise, Requirement,
        RequirementKind, Semantics, Sequence, Verdict, with_limit,
    },
};
use rules::{
    Action, Node, Rule,
    number::{Number, Unknowns},
    operation::Operation,
    steps::Step,
    test::{About, Case, Chosen, UnknownValue},
    tree::{Access, Side, Source, Tree, describe},
};

use crate::{
    Method, Open,
    division::{self, Fact},
    method::Budget,
    steps::{Help, truth, value},
};

/// The sequence of a `select` rule, and each value that its instructions write.
pub type After<'a, 'q> = (&'a mut Sequence<'q>, &'a HashMap<String, Expr>);

/// The unknown values that a step can name, and whether each is from before the
/// instructions.
type Names = HashMap<String, (Expr, bool)>;

/// A step in between.
#[derive(Clone)]
struct Between {
    /// 32 bits.
    value: Expr,
    text: String,
    /// For the step that ends here.
    method: Option<Method>,
}

/// What steps of an agent say about the values of a rule.
#[derive(Default)]
struct Said {
    /// Proved facts, which are always true.
    uses: Vec<Expr>,
    /// The values that are unknown.
    unknown: Vec<Expr>,
    between: Vec<Between>,
}

impl Said {
    fn extend(&mut self, other: &Self) {
        self.uses.extend_from_slice(&other.uses);
        self.unknown.extend_from_slice(&other.unknown);
        self.between.extend_from_slice(&other.between);
    }

    fn help(&self) -> sequence::Help<'_> {
        sequence::Help {
            uses: &self.uses,
            unknown: &self.unknown,
            ..Default::default()
        }
    }
}

/// The part of a claim that is about what the pattern calculates: a value, what it stores, or
/// whether it branches.
#[derive(Default)]
pub struct Calculated {
    /// This part of the claim itself.
    whole: Vec<Expr>,
    /// With steps in between. Together they say at least as much as `whole`.
    steps: Vec<Link>,
    /// Other parts of the claim, which are always asked, but only after this one. Whole
    /// numbers can find a wrong value, but stop at the first question about memory.
    pub later: Vec<Expr>,
}

/// One step of a proof, from one value to the next.
struct Link {
    claim: Expr,
    /// For the answer.
    name: String,
    /// `None` if nobody chose one.
    method: Option<Method>,
}

impl Calculated {
    /// The two sides do not do the same kind of thing.
    pub fn never() -> Self {
        Self {
            whole: vec![bool_const(false)],
            ..Self::default()
        }
    }
}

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
    /// The steps of an agent that count for every case.
    steps: Said,
    /// Those of them that are not about values that instructions calculate.
    steps_before: Said,
    /// The cases of an agent. Nothing has shown yet that they cover everything.
    cases: Vec<StepCase>,
    /// Whether no case is about a value that an instruction calculates.
    cases_are_before: bool,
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
            steps: Said::default(),
            steps_before: Said::default(),
            cases: vec![],
            cases_are_before: true,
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

    /// Reads the steps of an agent for this rule. `after` has the sequence of a `select`
    /// rule, and each value that its instructions write.
    ///
    /// This assumes nothing about the rule: a proved fact is true for all values, also for
    /// one that means nothing because a requirement does not hold. The other steps only say
    /// how the claim is shown.
    pub fn read_steps(&mut self, mut after: Option<After<'_, 'q>>) -> Result<(), Failure> {
        let help = self.help;
        let mut names = HashMap::new();
        (self.steps, self.steps_before) = self.steps(help.steps, &mut names, &mut after)?;
        for case in help.cases {
            let condition = match &case.condition {
                Some(condition) => {
                    let (known, is_before) =
                        self.known(slice::from_ref(condition), &names, &after)?;
                    self.cases_are_before &= is_before;
                    truth(condition, &known, self.sequence(is_before, &mut after))?
                }
                None => {
                    let others = self.cases.iter().map(|case| case.condition.clone());
                    negate(any(others))
                }
            };
            let (steps, _) = self.steps(&case.steps, &mut names.clone(), &mut after)?;
            let Said {
                uses,
                unknown,
                between,
            } = steps;
            if !between.is_empty() {
                return Err("a step in between is only for one case".to_owned().into());
            }
            self.cases.push(StepCase {
                condition,
                uses,
                unknown,
            });
        }
        Ok(())
    }

    /// What these steps say, and the part of it that is not about values that instructions
    /// calculate. `names` gets the names of the unknown values.
    fn steps(
        &mut self,
        steps: &[Step],
        names: &mut Names,
        after: &mut Option<After<'_, 'q>>,
    ) -> Result<(Said, Said), Failure> {
        let (mut all, mut before) = (Said::default(), Said::default());
        for step in steps {
            let (known, is_before) = self.known(step.values(), names, after)?;
            let proved = &self.help.proved;
            let sequence = self.sequence(is_before, after);
            let said = match step {
                Step::Use(used) => Said {
                    uses: vec![proved.statement(used, &known, sequence)?],
                    ..Said::default()
                },
                Step::Unknown { name, value: node } => {
                    // With a name, it looks the same everywhere.
                    let value = value(node, &known, sequence)?;
                    let value = sequence.name(value);
                    names.insert(name.clone(), (value.clone(), is_before));
                    Said {
                        unknown: vec![value],
                        ..Said::default()
                    }
                }
                Step::Then {
                    value: node,
                    method,
                } => {
                    let value = value(node, &known, sequence)?;
                    let between = Between {
                        value: sequence.name(value),
                        text: node.text(self.model),
                        method: *method,
                    };
                    Said {
                        between: vec![between],
                        ..Said::default()
                    }
                }
            };
            if is_before {
                before.extend(&said);
            }
            all.extend(&said);
        }
        Ok((all, before))
    }

    /// The part of the claim about what the pattern calculates, which is `value` wherever
    /// `is_defined` is true. `same` makes this part from any value that stands for it.
    ///
    /// With the steps in between B1 to Bn, the solver shows `value = B1`, ..., and
    /// `same(Bn)`, each wherever `is_defined` is true. There, `value` and Bn are the same
    /// number in every state, so `same(value)` is true too. `same` must be true by itself
    /// where `is_defined` is not. Nothing here depends on what the steps say.
    ///
    /// The method of an agent for Bi is for the step that ends there. Nobody chooses one for
    /// `same(Bn)`.
    pub fn calculated(
        &self,
        value: &Expr,
        is_defined: &Expr,
        is_condition: bool,
        mut same: impl FnMut(Expr) -> Result<Expr, Failure>,
    ) -> Result<Calculated, Failure> {
        let mut steps = vec![];
        let (mut last, mut last_text) = (value.clone(), "the pattern".to_owned());
        for Between {
            value,
            text,
            method,
        } in &self.steps.between
        {
            let between = match is_condition {
                true => negate(equal(value.clone(), constant(0, 32))),
                false => value.clone(),
            };
            // The reader has refused this already.
            if between.expr_width() != last.expr_width() {
                let error = format!("`then {text}` has another width than what it stands for");
                return Err(error.into());
            }
            steps.push(Link {
                claim: implies(is_defined, equal(last, between.clone())),
                name: format!("the step from {last_text} to `{text}`"),
                method: *method,
            });
            (last, last_text) = (between, format!("`{text}`"));
        }
        if !steps.is_empty() {
            steps.push(Link {
                claim: same(last)?,
                name: format!("the step from {last_text} to what replaces the pattern"),
                method: None,
            });
        }
        Ok(Calculated {
            whole: vec![same(value.clone())?],
            steps,
            later: vec![],
        })
    }

    /// The sequence that has all names in an expression.
    fn sequence<'s>(
        &'s mut self,
        is_before: bool,
        after: &'s mut Option<After<'_, 'q>>,
    ) -> &'s mut Sequence<'q> {
        match after {
            Some((after, _)) if !is_before => after,
            _ => &mut self.before,
        }
    }

    /// The value of each leaf in these expressions of a step, and whether all of them are
    /// from before the instructions.
    fn known(
        &mut self,
        nodes: &[Node],
        names: &Names,
        after: &Option<After<'_, 'q>>,
    ) -> Result<(Vec<(Node, Expr)>, bool), Failure> {
        let mut leaves = vec![];
        for node in nodes {
            node.visit(&mut |node| {
                if !matches!(node, Node::Operation(..)) {
                    leaves.push(node.clone());
                }
            });
        }
        let mut all_before = true;
        let mut known = vec![];
        for leaf in leaves {
            let value = match &leaf {
                Node::Register(name) if !self.values.contains_key(name) => {
                    let written = after.as_ref().and_then(|(_, written)| written.get(name));
                    let written = written.map(|value| (value.clone(), false));
                    let found = names.get(name).cloned().or(written);
                    let (value, is_before) =
                        found.ok_or_else(|| format!("`${name}` has no value"))?;
                    all_before &= is_before;
                    value
                }
                // The rule does not depend on this number, so it does not have to be
                // valid. It has 32 bits anyway.
                Node::Number(number) => number.operand(&self.constants)?.value,
                leaf => self.leaf(leaf)?,
            };
            known.push((leaf, value));
        }
        Ok((known, all_before))
    }

    /// An instruction is at this address, so the assembler has aligned it.
    pub fn assume_instruction(&mut self, address: &Expr) {
        let alignment = self.model.machine.instruction_alignment;
        self.assume(is_multiple(address.clone(), alignment));
    }

    /// Whether the pattern has the address of this symbol as a value. The target of a branch
    /// is none.
    pub fn is_value(&self, symbol: &str) -> bool {
        let mut is_value = false;
        self.rule.pattern.visit(&mut |node| {
            is_value |= matches!(node, Node::Symbol(name) if name == symbol);
        });
        is_value
    }

    /// Whether `condition` is true for every address of a symbol, and every address `own` of
    /// an instruction. No other assumption counts, not even one of the rule.
    pub fn always(
        &self,
        own: &Expr,
        condition: &Expr,
        budget: &Budget,
    ) -> Result<Verdict, Failure> {
        let alignment = self.model.machine.instruction_alignment;
        let assumptions = [is_multiple(own.clone(), alignment)];
        let verdict = budget.bits(|left| {
            let whole: Otherwise = &|claim, optional| budget.whole_numbers(claim, optional);
            let nothing = sequence::Help::default();
            self.semantics
                .prove_with(&[], &assumptions, nothing, condition, left, whole)
        });
        verdict.map_err(Failure::from)
    }

    /// The address of a symbol in an example of [`Self::always`].
    pub fn address_in(&self, symbol: &str, example: &Example) -> Result<u32, String> {
        self.in_example(&[&self.before], example, |calculate| {
            calculate(&self.addresses[symbol])
        })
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
            unknown: vec![],
        })
    }

    /// Shows that every requirement of `after`, all `parts` and `calculated` hold for all
    /// inputs, and that they say something: that there are inputs for which the
    /// pattern has a result.
    ///
    /// `case` turns a counterexample into the inputs for both sides. It gets a
    /// function that calculates any expression of the claim.
    pub fn show(
        &self,
        after: Option<Sequence>,
        parts: Vec<Expr>,
        calculated: Calculated,
        has_result: &Expr,
        budget: &Budget,
        case: impl Fn(Calculate) -> Result<Case, String>,
    ) -> Result<(), Failure> {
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
        // Without the cases, the solver may still find a mistake in the rule.
        let (cases, gap) = match budget.half(|| self.cover(&sequences, budget))? {
            Ok(cases) => (cases, None),
            Err(gap) => (None, Some(gap)),
        };
        let help = sequence::Help {
            cases: cases.as_ref(),
            ..self.steps.help()
        };
        let Calculated {
            whole,
            steps,
            mut later,
        } = calculated;
        later.push(self.are_valid.clone());
        let shown = match &gap {
            None if !steps.is_empty() => {
                Some(budget.half(|| self.show_steps(&sequences, &steps, help, budget))?)
            }
            _ => None,
        };
        // Only steps that are all shown stand for this part of the claim.
        let (whole, open) = match shown {
            Some(Ok(())) => (vec![], None),
            Some(Err(open)) => (whole, Some(open)),
            None => (whole, None),
        };
        let claim = all(parts.into_iter().chain(whole).chain(later));
        let verdict = self.ask(&sequences, &claim, help, budget)?;
        // Without the steps or the cases, this can only show that the rule is wrong.
        if let Verdict::Proved | Verdict::Unknown { .. } = verdict {
            if let Some(open) = open {
                // It has those of its step already.
                budget.forget_operations();
                return Err(open);
            }
            if let Some(gap) = gap {
                return Err(gap);
            }
        }
        match verdict {
            Verdict::Proved => {}
            Verdict::Contradiction => return Err(never()),
            // There is nothing to run, because the evaluator leaves it out too.
            Verdict::Broken { requirement, .. }
                if requirement.kind == RequirementKind::Accesses =>
            {
                let steps = match &self.rule.action {
                    Action::Select(steps) => steps,
                    Action::Rewrite(_) | Action::Combine(_) => {
                        unreachable!("only instructions have requirements")
                    }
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
        let nothing = sequence::Help::default();
        let verdict = self.ask(&sequences, &negate(has_result.clone()), nothing, budget)?;
        let is_late = matches!(
            &verdict,
            Verdict::Unknown {
                reason: Unknown::Conclusion(Reason::TimeLimit(_)),
                ..
            }
        );
        // The rule itself is proved. So any input answers this question, wherever it is from.
        if is_late
            && let wanted = [&self.assumptions[..], slice::from_ref(has_result)].concat()
            && let Some(example) = self.semantics.example(&sequences, &wanted)
        {
            return self.check_steps(&sequences, &example);
        }
        match verdict {
            Verdict::Refuted(example) => self.check_steps(&sequences, &example),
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

    /// Shows each step in between. The caller does this in [half of the time](Budget::half).
    ///
    /// The inner error names the first step that is not shown. An example against it says
    /// nothing about the rule, so nobody replays it.
    fn show_steps(
        &self,
        sequences: &[&Sequence],
        steps: &[Link],
        help: sequence::Help,
        budget: &Budget,
    ) -> Result<Result<(), Failure>, Failure> {
        let claims = steps.iter().map(|step| (&step.claim, step.method));
        let (verdict, shown) = self.ask_each(sequences, &Vec::from_iter(claims), help, budget)?;
        let limit = budget.limit / 2;
        let open = match verdict {
            Verdict::Proved => Ok(()),
            Verdict::Contradiction => return Err(Failure::Error(crate::NEVER.into())),
            // The question about the rule finds this mistake too.
            Verdict::Broken { .. } => Err("a requirement comes before the steps in between".into()),
            Verdict::Unknown {
                requirement: Some(_),
                reason,
            } => Err(open(
                reason,
                limit,
                " (a requirement before the steps in between)",
            )),
            Verdict::Refuted(example) => {
                let inputs = self.inputs(sequences, &example)?;
                let example = match inputs.is_empty() {
                    true => String::new(),
                    false => format!(", for example for {inputs}"),
                };
                Err((&*format!("{} is wrong{example}", steps[shown].name)).into())
            }
            Verdict::Unknown { reason, .. } => {
                let Link { name, method, .. } = &steps[shown];
                let open = open(reason, limit, "");
                let Open { reason, for_agents } = budget.explain_choice(*method, open);
                Err(Open {
                    reason: format!("{name}: {reason}"),
                    for_agents: format!("{name}: {for_agents}"),
                })
            }
        };
        budget.forget_operations();
        Ok(open.map_err(Failure::Unknown))
    }

    /// The inputs of an example that have a name in the rule.
    fn inputs(&self, sequences: &[&Sequence], example: &Example) -> Result<String, String> {
        self.in_example(sequences, example, |calculate| {
            let case = self.case(calculate)?;
            let values = BTreeMap::from_iter(case.values).into_iter();
            let values = values.map(|(name, value)| format!("${name} = {value:#x}"));
            let constants = BTreeMap::from_iter(case.constants).into_iter();
            let constants = constants.map(|(name, value)| format!("{name} = {value}"));
            Ok(Vec::from_iter(values.chain(constants)).join(", "))
        })
    }

    /// Shows that the cases cover everything, in [half of the time](Budget::half). The
    /// inner error says why this is not so, or not known. `None` if there are no cases.
    fn cover(
        &self,
        sequences: &[&Sequence],
        budget: &Budget,
    ) -> Result<Result<Option<Cases>, Failure>, Failure> {
        if self.cases.is_empty() {
            return Ok(Ok(None));
        }
        // Without the instructions, this also counts for their requirements. Then no step can
        // be about a value that they calculate.
        let (sequences, steps) = match self.cases_are_before {
            true => (&sequences[..1], &self.steps_before),
            false => (sequences, &self.steps),
        };
        let help = sequence::Help {
            facts: &self.facts,
            ..steps.help()
        };
        let verdict = budget.bits(|left| {
            self.semantics.cover(
                sequences,
                &self.assumptions,
                help,
                self.cases.clone(),
                left,
                &|claim, optional| budget.whole_numbers(claim, optional),
            )
        });
        let undecided = "it is not decided whether the cases cover everything";
        Ok(Err(match verdict? {
            Ok(cases) => return Ok(Ok(Some(cases))),
            Err(Verdict::Contradiction) => return Err(Failure::Error(crate::NEVER.into())),
            Err(Verdict::Refuted(example)) => {
                let inputs = self.inputs(sequences, &example)?;
                let example = match inputs.is_empty() {
                    true => String::new(),
                    false => format!(", for example not {inputs}"),
                };
                let text = format!("the cases do not cover everything{example}");
                Failure::Unknown((&*text).into())
            }
            // The question about the rule finds this mistake too.
            Err(Verdict::Broken { .. }) => Failure::Unknown(undecided.into()),
            Err(Verdict::Unknown { reason, .. }) => {
                let Open { reason, for_agents } = open(reason, budget.limit / 2, "");
                Failure::Unknown(Open {
                    reason: format!("{undecided}: {reason}"),
                    for_agents: format!("{undecided}: {for_agents}"),
                })
            }
            Err(Verdict::Proved) => {
                return Err("a proof about cases has no cases".to_owned().into());
            }
        }))
    }

    fn ask(
        &self,
        sequences: &[&Sequence],
        conclusion: &Expr,
        help: sequence::Help,
        budget: &Budget,
    ) -> Result<Verdict, Failure> {
        let (verdict, _) = self.ask_each(sequences, &[(conclusion, None)], help, budget)?;
        Ok(verdict)
    }

    /// Up to the first conclusion that is not shown. Also says how many are shown. A method
    /// that an agent has chosen for one is the only one for it, and nothing else gets it.
    /// `help` does not need the built-in facts.
    fn ask_each(
        &self,
        sequences: &[&Sequence],
        conclusions: &[(&Expr, Option<Method>)],
        help: sequence::Help,
        budget: &Budget,
    ) -> Result<(Verdict, usize), Failure> {
        let help = sequence::Help {
            facts: &self.facts,
            ..help
        };
        let as_usual: Otherwise = &|claim, optional| budget.whole_numbers(claim, optional);
        let nobody: Otherwise = &|_, _| Ok(None);
        let whole: Otherwise = &|claim, optional| budget.chosen_whole_numbers(claim, optional);
        let conclusions = conclusions.iter().map(|(claim, method)| Conclusion {
            claim,
            has_time: *method != Some(Method::WholeNumbers),
            otherwise: match method {
                None => as_usual,
                Some(Method::Bits) => nobody,
                Some(Method::WholeNumbers) => whole,
            },
        });
        let conclusions: Vec<_> = conclusions.collect();
        let assumptions = &self.assumptions;
        let verdict = budget.bits(|left| {
            self.semantics
                .prove_each(sequences, assumptions, help, &conclusions, left, as_usual)
        });
        verdict.map_err(Failure::from)
    }

    /// Whether everything that the uses say is true in this example, for the evaluator, and
    /// one of the cases holds. This is proved for everything, so anything else is a mistake
    /// of the prover.
    fn check_steps(&self, sequences: &[&Sequence], example: &Example) -> Result<(), Failure> {
        let in_cases = self.cases.iter().flat_map(|case| &case.uses);
        let uses = self.steps.uses.iter().chain(in_cases);
        let uses = uses.map(|used| (used, "a fact that is false for the evaluator"));
        let one_holds = any(self.cases.iter().map(|case| case.condition.clone()));
        let covers = "that the cases cover everything, but the evaluator finds a gap";
        let covers = (!self.cases.is_empty()).then_some((&one_holds, covers));
        let wrong = self.in_example(sequences, example, |calculate| {
            for (proved, what) in uses.chain(covers) {
                if calculate(proved)? == 0 {
                    return Ok(Some((proved, what)));
                }
            }
            Ok(None)
        });
        match wrong? {
            None => Ok(()),
            Some((proved, what)) => Err(Failure::Error(crate::contradicts(
                &format!("the solver has proved {what}"),
                &format!("{proved:?} is 0 in {example:?}"),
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
        match self.ask(&sequences, &none, sequence::Help::default(), &budget)? {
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
        let mut case = self.in_example(sequences, example, |calculate| {
            let mut case = case(calculate)?;
            case.unknown = unknown_values(sequences, calculate)?;
            Ok(case)
        })?;
        case.before = Filled {
            question: self,
            sequences,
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
            sequences,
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
                Ok(Some(mistake)) => Failure::Wrong(match self.unlisted_reads(case) {
                    // A reader of the example would not find the reason, because the
                    // example names no flag that should not matter.
                    Some(reads) => format!(
                        "{mistake}. This goes wrong only because an instruction reads a flag \
                         after other instructions have changed it: {reads}. The target model \
                         does not say so, so the model has a mistake"
                    ),
                    None => mistake,
                }),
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

    /// Which instructions read which flags although the target model does not say so, if an
    /// example shows a mistake only because of that. See
    /// [`Placement::flags`](rules::test::Placement::flags).
    fn unlisted_reads(&self, mut case: Case) -> Option<String> {
        let mistake = |case: &Case| case.clone().mistake(self.model, self.rule);
        let mut without = case.clone();
        let placements = without.placements.iter_mut();
        placements.for_each(|placement| placement.flags.clear());
        if !matches!(mistake(&without), Ok(None)) {
            return None;
        }
        // Leaves out each flag that the mistake does not need. The first instruction comes
        // first: while later ones still have their own values, its value reaches no other.
        let mut reads = vec![];
        for (index, step) in self.rule.steps().iter().enumerate() {
            for flag in case.placements[index].flags.clone() {
                let mut without = case.clone();
                without.placements[index].flags.retain(|one| *one != flag);
                if matches!(mistake(&without), Ok(Some(_))) {
                    case = without;
                    continue;
                }
                let form = &self.model.syntax.forms[step.form].form.name;
                let role = self.model.abi.registers.get(flag.0);
                let flag = role.map_or("a flag".into(), |role| format!("`{}`", role.name));
                reads.push(format!("instruction {}, `{form}`, reads {flag}", index + 1));
            }
        }
        Some(reads.join(", and "))
    }
}

/// What the instructions of these sequences leave in registers in an example, where the
/// manual does not say it. Only the last sequence has instructions.
fn unknown_values(
    sequences: &[&Sequence],
    calculate: Calculate,
) -> Result<Vec<UnknownValue>, String> {
    let bits = |expr: &Expr| {
        let width = expr.expr_width().expect("the sequence has checked it");
        Ok::<_, String>(BitWord::new(calculate(expr)?.into(), width))
    };
    let mut values = vec![];
    for write in sequences.iter().flat_map(|s| s.unknown_writes()) {
        if calculate(&write.condition)? != 0 {
            values.push(UnknownValue {
                instruction: write.instruction,
                register: bits(&write.register)?,
                value: bits(&write.value)?,
            });
        }
    }
    Ok(values)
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
    sequences: &'e [&'e Sequence<'e>],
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
        let mut left = self.sequences.iter().flat_map(|s| s.unknown_writes());
        let left = left.find_map(|write| match &write.value {
            Expr::ReadRegister { register, width } if **register == selector => Some(*width),
            _ => None,
        });
        let width = found.map(|(_, width)| *width).or(left);
        Ok(BitWord::new(0, width.ok_or(Fault::Unmapped)?))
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

    /// The solver has shown that one case holds, so only a mistake in it can cause this.
    #[test]
    fn an_example_without_a_case_is_a_contradiction() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let text = "rewrite right\n  (sub $a #c)\n  (add $a #(-c))";
        let rule = RuleSet::parse(&model, text).unwrap().rules.remove(0);
        let (semantics, help) = (Semantics::new(&model), Help::default());
        for (holds, one_holds) in [
            (vec![], true),
            (vec![false, false], false),
            (vec![false, true], true),
        ] {
            let mut question = Question::new(&model, &semantics, &rule, &help)
                .ok()
                .unwrap();
            let cases = holds.iter().map(|holds| StepCase {
                condition: bool_const(*holds),
                uses: vec![],
                unknown: vec![],
            });
            question.cases = cases.collect();
            let checked = question.check_steps(&[&question.before], &Example::default());
            match checked {
                Ok(()) => assert!(one_holds, "{holds:?}"),
                Err(Failure::Error(error)) => {
                    assert!(!one_holds && crate::is_contradiction(&error), "{error}");
                    assert!(error.contains("the evaluator finds a gap"), "{error}");
                }
                Err(_) => panic!("{holds:?}: this is always an error"),
            }
        }
    }

    /// An example has only what its part of the claim needs. All else is 0, with the width
    /// that the question has given to it.
    #[test]
    fn what_an_example_lacks_is_0() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let text = "rewrite right\n  (sub $a #c)\n  (add $a #(-c))";
        let rule = RuleSet::parse(&model, text).unwrap().rules.remove(0);
        let (semantics, help) = (Semantics::new(&model), Help::default());
        let mut question = Question::new(&model, &semantics, &rule, &help)
            .ok()
            .unwrap();
        // The constant is the first one.
        let widths = [32, 4, 8].map(|width| (width, question.unknown(width)));
        let example = Example {
            memory: [(0x100, 0xab)].into(),
            ..Default::default()
        };
        let filled = Filled {
            question: &question,
            sequences: &[&question.before],
            example: &example,
        };
        for (width, unknown) in widths {
            let Expr::ReadRegister { register, .. } = unknown else {
                panic!("{unknown:?}");
            };
            let order = machine.data_endianness;
            let selector = evaluate_with_endianness(&register, &example, order).unwrap();
            let value = filled.read_register(selector);
            assert_eq!(value, Ok(BitWord::new(0, width)));
            assert_eq!(filled.register_width(selector), Ok(width));
        }
        assert_eq!(filled.read_byte(0x100), Ok(0xab));
        assert_eq!(filled.read_byte(0x101), Ok(0));
    }

    /// The reader refuses it already, so only a mistake there can cause this.
    #[test]
    fn a_step_in_between_has_the_width_of_the_value() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let text = "rewrite right\n  (sub $a #c)\n  (add $a #(-c))";
        let rule = RuleSet::parse(&model, text).unwrap().rules.remove(0);
        let (semantics, help) = (Semantics::new(&model), Help::default());
        let mut question = Question::new(&model, &semantics, &rule, &help)
            .ok()
            .unwrap();
        let between = question.unknown(32);
        question.steps.between.push(Between {
            value: between,
            text: "$a".into(),
            method: None,
        });
        for (width, is_condition, is_right) in [
            (32, false, true),
            (8, false, false),
            (64, false, false),
            (1, true, true),
            (32, true, false),
        ] {
            let value = question.unknown(width);
            let same = |value: Expr| Ok(equal(value.clone(), value));
            let calculated = question.calculated(&value, &bool_const(true), is_condition, same);
            match calculated {
                Ok(calculated) => assert!(is_right && calculated.steps.len() == 2, "{width}"),
                Err(failure) => {
                    let text = failure.text();
                    assert!(
                        !is_right && text.contains("another width"),
                        "{width}: {text}"
                    );
                }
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
                Calculated::default(),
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
                    // Every one is 0, and the text says so.
                    assert!(error.contains("registers: {}"), "{error}");
                }
                _ => panic!("{text}: there must be an example"),
            }
        }
    }
}
