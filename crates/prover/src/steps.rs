//! Proves the helper facts of an agent, and says what a use of one states.
//!
//! A fact with the conditions K and the statement F is proved for all values of its
//! variables: wherever K is true, F is. The solver gets nothing about the rule, and only
//! uses of facts that are proved already. So a use for the values e adds "if K(e), then
//! F(e)", which is true in every state, whatever e is and whatever the rule does. That
//! is why a use can never prove too much, also without its condition.
use std::time::{Duration, Instant};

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
    steps::{Case, Fact, Proof, Step, Use},
    tree::{Access, Side, Source, describe},
};

use crate::{
    Open, division,
    method::{Budget, Times},
    question::{Failure, implies, open},
};

/// What the solver is told about a rule beside the claim.
#[derive(Default)]
pub struct Help<'h> {
    /// For tests, and to find out whether a proof needs [the fact](crate::division).
    pub leaves_out_division: bool,
    pub proved: Proved<'h>,
    /// For every case. The uses are of the proved facts.
    pub steps: &'h [Step],
    pub cases: &'h [Case],
}

impl Help<'_> {
    /// Whether nothing here can name a value of an instruction.
    pub fn has_no_steps(&self) -> bool {
        self.steps.is_empty() && self.cases.is_empty()
    }
}

/// Facts that the solver has proved for all values. Only [`prove`] adds one.
#[derive(Default)]
pub struct Proved<'p>(Vec<&'p Fact>);

/// What holds for the steps of every rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepSettings {
    /// `false` leaves out the built-in facts about division. Then no step can use one either.
    pub has_built_in_fact: bool,
    /// All facts of one question about a rule together get the time limit of the solver this
    /// many times.
    pub fact_limits: u32,
}

impl Default for StepSettings {
    fn default() -> Self {
        Self {
            has_built_in_fact: true,
            fact_limits: 3,
        }
    }
}

impl StepSettings {
    pub fn with_built_in_fact(has_built_in_fact: bool) -> Self {
        Self {
            has_built_in_fact,
            ..Self::default()
        }
    }
}

/// Proves the facts in their order, up to the first that has no proof. `limit` is for each
/// of them, and for each method, and `total` for all of them. Also returns the times, for
/// those that were tried.
pub fn prove<'p>(
    model: &TargetModel,
    proof: &'p Proof,
    limit: Duration,
    total: Duration,
) -> (Result<Proved<'p>, Failure>, Vec<(String, Times)>) {
    // `None` if that is too late to be a time.
    let end = Instant::now().checked_add(total);
    let mut proved = Proved::default();
    let mut times = vec![];
    for fact in &proof.facts {
        let budget = Budget::new(fact.method, limit).until(end);
        let result = proved.show(model, fact, &budget);
        times.push((fact.name.clone(), budget.times()));
        match result {
            Ok(()) => proved.0.push(fact),
            Err(failure) => {
                let is_over = end.is_some_and(|end| Instant::now() >= end);
                let failure = match failure {
                    Failure::Unknown(open) if is_over => Failure::Unknown(after(total, open)),
                    failure => failure,
                };
                return (Err(about(fact, failure)), times);
            }
        }
    }
    (Ok(proved), times)
}

/// Says that the time for all facts was over too. Agents hear no times.
fn after(total: Duration, open: Open) -> Open {
    let named = |text: String, time: &str| {
        format!("{text}. All facts of a rule together get {time}, and it was over")
    };
    Open {
        reason: named(open.reason, &format!("{total:?}")),
        for_agents: named(open.for_agents, "a limited time"),
    }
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
                uses: &uses,
                ..Default::default()
            };
            semantics.prove_with(
                &[&sequence],
                &conditions,
                help,
                &statement,
                left,
                &|claim, optional| budget.whole_numbers(claim, optional),
            )
        });
        let reason = match verdict? {
            Verdict::Proved => return Ok(()),
            Verdict::Contradiction => "its conditions are never all true".into(),
            Verdict::Refuted(example) => wrong(fact, &variables, &example),
            Verdict::Unknown { reason, .. } => {
                let open = open(reason, budget.limit, "");
                return Err(Failure::Unknown(budget.explain_choice(fact.method, open)));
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
        let values = used.values.iter();
        let values = values.map(|node| value(node, known, sequence));
        let values: Vec<_> = values.collect::<Result<_, _>>()?;
        let have_32_bits = values.iter().all(|value| value.expr_width() == Some(32));
        if have_32_bits && let Some(fact) = division::named(&used.fact, &values) {
            return Ok(fact.always());
        }
        // The reader has refused all others.
        let fact = self.0.iter().find(|fact| fact.name == used.fact);
        let fact = fact.ok_or_else(|| format!("the fact `{}` is not proved", used.fact))?;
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
pub fn truth(
    node: &Node,
    known: &[(Node, Expr)],
    sequence: &mut Sequence,
) -> Result<Expr, Failure> {
    let value = value(node, known, sequence)?;
    Ok(negate(equal(value, constant(0, 32))))
}

/// The 32 bits of an expression. It always has a value: where an operation is undefined, it
/// is the one that the evaluator calculates.
pub fn value(
    node: &Node,
    known: &[(Node, Expr)],
    sequence: &mut Sequence,
) -> Result<Expr, Failure> {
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

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use isa_spec::{
        claim::{Answer, Claim},
        evaluator::evaluate_with_endianness,
        instruction_semantics::{extract, zero_extend},
        semantic_matching::{BitWord, MachineState},
    };
    use rules::{
        RuleSet,
        steps::{Method, proofs},
        test::About,
    };

    use super::*;
    use crate::whole::Refusal;

    const LIMIT: Duration = Duration::from_secs(20);

    fn on_toymin(work: impl FnOnce(&TargetModel)) {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        work(&TargetModel::derive(&machine, &abi).unwrap());
    }

    fn read(model: &TargetModel, facts: &str) -> Proof {
        let proof = format!("proof r\n{facts}");
        proofs(model, &proof).unwrap().remove(0)
    }

    /// What a use says is true for all values, also where a condition is false or an
    /// operation is undefined.
    #[test]
    fn a_use_is_always_true() {
        let facts = "  fact division $x $y
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y) (remu $x $y)))
    with whole-numbers
  fact edges $x $y
    (or (eq (divu $x 0) -1) (ltu (shl $x $y) 5))
  fact later $x $y
    use division $y $x
    if (ltu $y $x)
    if $y
    (eq (remu $y $x) $y)
  use division $a $b
  use edges $a $b
  use later $a $b
";
        on_toymin(|model| {
            let proof = read(model, facts);
            let (proved, times) = prove(model, &proof, LIMIT, LIMIT);
            let proved = proved.unwrap_or_else(|failure| panic!("{}", failure.text()));
            assert_eq!(times.len(), 3);
            let edges = [0, 1, 2, 31, 32, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff];
            let semantics = Semantics::new(model);
            for (a, b) in edges.iter().flat_map(|a| edges.map(|b| (*a, b))) {
                let known = [("a", a), ("b", b)]
                    .map(|(name, value)| (Node::Register(name.into()), constant(value, 32)));
                for step in &proof.steps {
                    let Step::Use(used) = step else {
                        panic!("{step:?}");
                    };
                    let mut sequence = semantics.sequence();
                    let statement = proved.statement(used, &known, &mut sequence);
                    let statement =
                        statement.unwrap_or_else(|failure| panic!("{}", failure.text()));
                    let state = MachineState::default();
                    let state = sequence.in_state(&state).unwrap();
                    let order = model.machine.data_endianness;
                    let value = evaluate_with_endianness(&statement, &state, order);
                    assert_eq!(value, Ok(BitWord::bool(true)), "{used:?} for {a}, {b}");
                }
            }
        });
    }

    /// Q465. Each of these facts needs the whole time for bits, and then a little for whole
    /// numbers. So each has a proof within its own limit, but all of them take longer than the
    /// time for all.
    #[test]
    fn all_facts_share_a_time() {
        let fact = |number: usize| {
            format!(
                "  fact division{number} $x $y
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y) (remu $x $y)))
"
            )
        };
        let facts: String = (1..=5).map(fact).collect();
        on_toymin(|model| {
            let proof = read(model, &facts);
            let limit = Duration::from_secs(1);
            let (proved, times) = prove(model, &proof, limit, 60 * limit);
            assert!(proved.is_ok());
            assert_eq!(times.len(), 5);
            for (name, times) in &times {
                assert_eq!(
                    times.method(),
                    Some(Method::WholeNumbers),
                    "{name}: {times}"
                );
            }

            let start = Instant::now();
            let (proved, times) = prove(model, &proof, limit, 3 * limit);
            assert!(start.elapsed() < 5 * limit, "{:?}", start.elapsed());
            let Err(Failure::Unknown(open)) = proved else {
                panic!("the time for all facts was not over: {times:?}");
            };
            // The last one that was tried, and not the one after it.
            let (last, _) = times.last().unwrap();
            assert!((2..5).contains(&times.len()), "{times:?}");
            for (text, time) in [(open.reason, "3s"), (open.for_agents, "a limited time")] {
                assert!(text.starts_with(&format!("the fact `{last}`: ")), "{text}");
                let shared = format!("All facts of a rule together get {time}, and it was over");
                assert!(text.ends_with(&shared), "{text}");
            }

            // One that is too slow alone is not about the others.
            let (proved, _) = prove(model, &proof, Duration::ZERO, limit);
            let Err(Failure::Unknown(open)) = proved else {
                panic!("nothing is proved without time");
            };
            assert!(!open.reason.contains("together"), "{}", open.reason);
        });
    }

    /// The facts are about values with 32 bits. The reader has no expression with another
    /// width, so only a mistake of the prover can give one.
    #[test]
    fn a_variable_has_32_bits() {
        on_toymin(|model| {
            let proof = read(model, "  fact f $x\n    (eq $x $x)\n  use f $a");
            let proved = prove(model, &proof, LIMIT, LIMIT).0;
            let proved = proved.unwrap_or_else(|failure| panic!("{}", failure.text()));
            let semantics = Semantics::new(model);
            let value = semantics.unknown(0, 32);
            for (value, is_right) in [
                (value.clone(), true),
                (extract(value.clone(), 15, 0), false),
                (equal(value.clone(), value.clone()), false),
                (zero_extend(value, 64), false),
            ] {
                let known = [(Node::Register("a".into()), value)];
                let mut sequence = semantics.sequence();
                let [Step::Use(used)] = &proof.steps[..] else {
                    panic!("{:?}", proof.steps);
                };
                let statement = proved.statement(used, &known, &mut sequence);
                match statement {
                    Ok(_) => assert!(is_right, "{known:?}"),
                    Err(failure) => {
                        assert!(!is_right);
                        let text = failure.text();
                        assert!(
                            text.contains("only proved for values with 32 bits"),
                            "{text}"
                        );
                    }
                }
            }
        });
    }

    /// The reader refuses it already: a proved fact says nothing about memory.
    #[test]
    fn a_step_reads_no_memory() {
        on_toymin(|model| {
            let text = "rewrite r\n (load32 $a)\n (load32 (add $a 0))";
            let rule = RuleSet::parse(model, text).unwrap().rules.remove(0);
            let semantics = Semantics::new(model);
            let known = [(Node::Register("a".into()), semantics.unknown(0, 32))];
            let read = value(&rule.pattern, &known, &mut semantics.sequence());
            let text = read.map_err(Failure::text).unwrap_err();
            assert!(text.contains("a step reads memory"), "{text}");
        });
    }

    thread_local! {
        static ASKED: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
    }

    /// Keeps the question for whole numbers, and answers it. New names get their numbers in
    /// the order in which they come, because one question goes on where the last one stopped.
    /// For toymin, they have 89 bits, as in no other value. If that changes, the test fails.
    fn keep(claim: &Claim, limit: Duration) -> Result<Answer, Refusal> {
        let text = format!(
            "{:?} {:?} {:?}",
            claim.definitions, claim.assumptions, claim.conclusion
        );
        let mut parts = text.split("{ value: ");
        let mut plain = parts.next().unwrap().to_owned();
        let mut names = vec![];
        for part in parts {
            match part.split_once(", width: 89 }") {
                Some((name, rest)) if !name.contains(' ') => {
                    let index = names.iter().position(|other| *other == name);
                    let index = index.unwrap_or_else(|| {
                        names.push(name);
                        names.len() - 1
                    });
                    plain += &format!("{{ name {index} }}{rest}");
                }
                _ => plain += part,
            }
        }
        ASKED.with_borrow_mut(|asked| asked.push(plain));
        crate::whole::check(claim, limit)
    }

    /// A file only says that whole numbers proved a fact. So a repetition must ask them the
    /// same as after bits.
    #[test]
    fn whole_numbers_get_the_same_question_after_bits() {
        let facts = "  fact small $x $y
    if (ltu $x 65536)
    if (ltu $y 65536)
    (leu (mul $x $y) 0xfffe0001)
  fact division $x $y
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y) (remu $x $y)))
  fact both $x $y
    use small $y $x
    use division (mul $x $y) $y
    if (ne $y 0)
    (and (eq $x (add (mul (divu $x $y) $y) (remu $x $y))) (eq (mul $x $y) (mul $y $x)))
";
        on_toymin(|model| {
            let proof = read(model, facts);
            for (index, fact) in proof.facts.iter().enumerate() {
                let ask = |method| {
                    let proved = Proved(proof.facts[..index].iter().collect());
                    ASKED.with_borrow_mut(Vec::clear);
                    let budget = Budget::with_second(method, keep, Duration::from_millis(1));
                    // Only the question counts here.
                    let _ = proved.show(model, fact, &budget);
                    ASKED.with_borrow(Vec::clone)
                };
                let after_bits = ask(None);
                assert_eq!(after_bits.len(), 1, "{}", fact.name);
                assert_eq!(after_bits, ask(Some(Method::WholeNumbers)), "{}", fact.name);
            }
        });
    }

    /// If the solver ever proved a wrong fact, it could prove a wrong rule. The example
    /// that the rule needs anyway usually shows the mistake.
    #[test]
    fn a_wrong_fact_is_a_contradiction() {
        on_toymin(|model| {
            let ask = |rule: &str, statement: &str| {
                let rule = &RuleSet::parse(model, rule).unwrap().rules[0];
                let fact = format!("  fact f $x\n    {statement}\n  use f (mul $a $b)");
                let proof = read(model, &fact);
                let help = Help {
                    proved: Proved(vec![&proof.facts[0]]),
                    steps: &proof.steps,
                    ..Help::default()
                };
                let budget = Budget::new(Some(Method::Bits), LIMIT);
                crate::solve_within(model, rule, About::Rule, &help, &budget)
            };
            let rule = "rewrite r\n (ltu (mul $a $b) 5)\n (ltu $a $a)";
            // With the second fact, this pattern would never have a result. So the example
            // must come from the rule alone.
            let shift = "rewrite r\n (shl $a (mul $a $b))\n (shl $a (mul $b $a))";
            for (rule, statement) in [(rule, "(leu 5 $x)"), (shift, "(leu 32 $x)")] {
                let error = ask(rule, statement).unwrap_err();
                assert!(crate::is_contradiction(&error), "{error}");
                assert!(error.contains("a fact that is false"), "{error}");
            }
            // One that is false everywhere does not even prove the rule.
            let answer = ask(rule, "(ne $x $x)").unwrap();
            assert!(matches!(answer, crate::Answer::Wrong(_)), "{answer:?}");
        });
    }

    /// The same for a fact that only one case uses.
    #[test]
    fn a_wrong_fact_in_a_case_is_a_contradiction() {
        on_toymin(|model| {
            let rule = "rewrite r\n (ltu (mul $a $b) 5)\n (ltu $a $a)";
            let rule = &RuleSet::parse(model, rule).unwrap().rules[0];
            let proof = read(
                model,
                "  fact f $x\n    (leu 5 $x)\n  case (eq $a $a)\n    use f (mul $a $b)\n  case else",
            );
            let help = Help {
                proved: Proved(vec![&proof.facts[0]]),
                steps: &proof.steps,
                cases: &proof.cases,
                ..Help::default()
            };
            let budget = Budget::new(Some(Method::Bits), LIMIT);
            let error = crate::solve_within(model, rule, About::Rule, &help, &budget).unwrap_err();
            assert!(crate::is_contradiction(&error), "{error}");
            assert!(error.contains("a fact that is false"), "{error}");
        });
    }
}
