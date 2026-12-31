//! Proofs in steps, as an agent writes them: `proof RULE`, and below it helper facts and
//! their uses, unknown values, cases and steps in between. `docs/prover.md` describes the form.
//!
//! This only reads them, and nothing here is proved. A mistake here can make a proof fail,
//! but no rule is proved by what a step says: the prover shows every fact, and makes the
//! claim from the rule itself.
use std::{ops::RangeInclusive, slice};

use model::TargetModel;
use serde::{Deserialize, Serialize};

use crate::{
    Node, Rule,
    check::check_step_value,
    number::Constants,
    operation::Operation,
    parse::{self, Line, Parser, Token, read},
};

/// How the solver sees the numbers of a claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Bits,
    /// Knows only some operations, but the laws of arithmetic.
    WholeNumbers,
}

impl Method {
    /// Each with its word in a file.
    pub const WORDS: [(Self, &'static str); 2] =
        [(Self::Bits, "bits"), (Self::WholeNumbers, "whole-numbers")];
}

/// The steps for one rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    pub rule: String,
    pub facts: Vec<Fact>,
    /// For the proof of the rule itself, in every case.
    pub steps: Vec<Step>,
    /// Empty if there is only one.
    pub cases: Vec<Case>,
}

impl Proof {
    /// How many steps it has: facts, uses, unknown values, steps in between and cases.
    pub fn count(&self) -> usize {
        let facts = self.facts.iter().map(|fact| 1 + fact.uses.len());
        let cases = self.cases.iter().map(|case| 1 + case.steps.len());
        facts.chain(cases).sum::<usize>() + self.steps.len()
    }
}

/// Something that helps to prove the rule itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Use(Use),
    /// `$name` stands for this value in the steps after it. The solver only knows about it
    /// what the uses say.
    Unknown {
        name: String,
        value: Node,
    },
    /// With several, B1 to Bn, the solver shows that the pattern is equal to B1, each of them
    /// to the next one, and Bn to what replaces the pattern. For a branch, a value stands for
    /// whether it is not 0.
    Then {
        value: Node,
        /// For the step that ends at this value. `None` if nobody chose one.
        method: Option<Method>,
    },
}

impl Step {
    /// Every expression in it.
    pub fn values(&self) -> &[Node] {
        match self {
            Self::Use(used) => &used.values,
            Self::Unknown { value, .. } | Self::Then { value, .. } => slice::from_ref(value),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    /// It is this case where the value is not 0. `None` stands for everything that no other
    /// case has.
    pub condition: Option<Node>,
    /// Only for this case.
    pub steps: Vec<Step>,
}

/// A statement about all values of its variables, which have 32 bits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub name: String,
    pub variables: Vec<String>,
    /// The statement only has to be true where all of these are not 0.
    pub conditions: Vec<Node>,
    /// Of facts before this one.
    pub uses: Vec<Use>,
    /// It is true where it is not 0.
    pub statement: Node,
    /// `None` if nobody chose one.
    pub method: Option<Method>,
}

/// A fact, for these values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub fact: String,
    /// One for each variable of the fact.
    pub values: Vec<Node>,
}

/// A fact that belongs to the prover. A step can use it like one of the agent, for other
/// values than those that the prover adds by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltIn {
    /// No fact of an agent can have it.
    pub name: &'static str,
    /// How an agent would write it, below its name. The prover has its own expression, and a
    /// test there shows that this is what it says.
    pub text: &'static str,
    /// One sentence for agents.
    pub purpose: &'static str,
}

impl BuiltIn {
    /// As a `fact` in a block.
    pub fn block(self) -> String {
        format!("fact {} {}", self.name, self.text)
    }

    /// How many variables each of them has.
    const VARIABLES: usize = 2;
}

pub const BUILT_IN: [BuiltIn; 2] = [
    BuiltIn {
        name: "divide-unsigned",
        text: "$x $y
  if (ne $y 0)
  (eq $x (add (mul (divu $x $y) $y) (remu $x $y)))",
        purpose: "The law about an unsigned division and its remainder.",
    },
    BuiltIn {
        name: "divide-signed",
        text: "$x $y
  if (ne $y 0)
  (eq $x (add (mul (divs $x $y) $y) (rems $x $y)))",
        purpose: "The law about a signed division and its remainder.",
    },
];

/// A number without constants of the rule must be one of these, with or without a sign.
const NUMBERS: RangeInclusive<i64> = i32::MIN as i64..=u32::MAX as i64;

/// A line, with those that are indented below it.
struct Block<'l> {
    line: &'l Line,
    below: Vec<&'l Line>,
}

/// Reads the steps for several rules. An error names the line.
pub fn proofs(model: &TargetModel, text: &str) -> Result<Vec<Proof>, String> {
    let lines = parse::lines(text)?;
    let raw: Vec<_> = text.lines().collect();
    let is_header = |(_, tokens): &&Line| first_word(tokens) == Some("proof");
    let mut proofs: Vec<Proof> = vec![];
    let mut rest = &lines[..];
    while let Some((header, after)) = rest.split_first() {
        let (number, tokens) = header;
        let [Token::Name(word), Token::Name(rule)] = &tokens[..] else {
            return Err(format!("line {number}: expected `proof RULE`"));
        };
        if word != "proof" {
            return Err(format!("line {number}: `{word}` is not `proof`"));
        }
        let end = after.iter().position(|line| is_header(&line));
        let (body, others) = after.split_at(end.unwrap_or(after.len()));
        rest = others;
        if proofs.iter().any(|known| known.rule == *rule) {
            return Err(format!("line {number}: two proofs are for {rule}"));
        }
        proofs.push(proof(model, rule, &blocks(&raw, header, body)?)?);
    }
    Ok(proofs)
}

fn first_word(tokens: &[Token]) -> Option<&str> {
    match tokens.first() {
        Some(Token::Name(word)) => Some(word),
        _ => None,
    }
}

/// The steps below a header. What belongs together is only said by the indentation, so it
/// must leave no doubt.
fn blocks<'l>(
    raw: &[&str],
    (header, _): &Line,
    body: &'l [Line],
) -> Result<Vec<Block<'l>>, String> {
    let depth = |number: usize| {
        let line = raw[number - 1];
        let indentation = &line[..line.len() - line.trim_start().len()];
        match indentation.chars().all(|c| c == ' ') {
            true => Ok(indentation.len()),
            false => Err(format!("line {number}: only spaces can indent it")),
        }
    };
    let (first, _) = body
        .first()
        .ok_or_else(|| format!("line {header}: no steps"))?;
    let (outside, steps) = (depth(*header)?, depth(*first)?);
    if steps <= outside {
        return Err(format!("line {first}: it must be indented below `proof`"));
    }
    let mut blocks: Vec<Block> = vec![];
    // Of the lines below the current step.
    let mut inside = None;
    for line in body {
        let own = depth(line.0)?;
        if own == steps {
            let below = vec![];
            blocks.push(Block { line, below });
            inside = None;
        } else if own > steps && *inside.get_or_insert(own) == own {
            let step = blocks.last_mut().expect("the first line starts one");
            step.below.push(line);
        } else {
            return Err(format!(
                "line {}: its indentation fits no line above it",
                line.0
            ));
        }
    }
    Ok(blocks)
}

fn proof(model: &TargetModel, rule: &str, blocks: &[Block]) -> Result<Proof, String> {
    let mut proof = Proof {
        rule: rule.into(),
        facts: vec![],
        steps: vec![],
        cases: vec![],
    };
    for Block { line, below } in blocks {
        let number = line.0;
        match first_word(&line.1) {
            // It would be refused below the case too.
            Some("then") if !proof.cases.is_empty() => {
                return Err(format!("line {number}: {THEN_IN_CASE}"));
            }
            Some(word) if word != "case" && !proof.cases.is_empty() => {
                return Err(format!(
                    "line {number}: `{word}` is for one case, below its `case`, or for all of \
                     them, above the first"
                ));
            }
            Some("fact") => {
                let fact = fact(model, &proof.facts, line, below)?;
                proof.facts.push(fact);
            }
            Some("case") => {
                let case = case(model, rule, &proof, line, below)?;
                if let Some(Case {
                    condition: None, ..
                }) = proof.cases.last()
                {
                    return Err(format!("line {number}: no case can be after `case else`"));
                }
                proof.cases.push(case);
            }
            _ => {
                let above: Vec<_> = proof.steps.iter().flat_map(Step::values).collect();
                let mut step = read(model, rule, line, |parser| {
                    step(parser, &proof.facts, &above, rule)
                })?;
                for line in below {
                    let Step::Then { method, .. } = &mut step else {
                        return Err(format!("line {}: nothing can be below this step", line.0));
                    };
                    read(model, rule, line, |parser| {
                        if parser.tokens.first() != Some(&Token::Name("with".into())) {
                            return Err(parser.unexpected("only `with` below `then`"));
                        }
                        word(parser)?;
                        choose(method, parser)
                    })?;
                }
                proof.steps.push(step);
            }
        }
    }
    match (&proof.cases[..], blocks.last()) {
        ([_], Some(last)) => Err(format!(
            "line {}: one case alone is none. `case else` stands for all others",
            last.line.0
        )),
        _ => Ok(proof),
    }
}

const THEN_IN_CASE: &str = "`then` below a case is not built yet, only above the first one";

/// A case, with its own steps below it.
fn case(
    model: &TargetModel,
    rule: &str,
    proof: &Proof,
    header: &Line,
    below: &[&Line],
) -> Result<Case, String> {
    let condition = read(model, rule, header, |parser| {
        word(parser)?;
        if parser.tokens == [Token::Name("else".into())] {
            parser.next();
            return Ok(None);
        }
        expression(parser).map(Some)
    })?;
    let mut steps: Vec<Step> = vec![];
    for line in below {
        let above = proof.steps.iter().chain(&steps).flat_map(Step::values);
        let above: Vec<_> = above.chain(&condition).collect();
        let step = read(model, rule, line, |parser| {
            match step(parser, &proof.facts, &above, rule)? {
                Step::Then { .. } => Err(THEN_IN_CASE.into()),
                step => Ok(step),
            }
        })?;
        steps.push(step);
    }
    Ok(Case { condition, steps })
}

/// A step for the rule itself. `above` has all expressions before it that it belongs to.
fn step(parser: &mut Parser, facts: &[Fact], above: &[&Node], rule: &str) -> Result<Step, String> {
    match &*word(parser)? {
        "use" => used(parser, facts, rule).map(Step::Use),
        "unknown" => {
            let Some(Token::Marked('$', name)) = parser.next().cloned() else {
                return Err("expected a name such as `$q` after `unknown`".into());
            };
            let value = expression(parser)?;
            // Otherwise, it would have two meanings.
            if above.iter().chain([&&value]).any(|node| names(node, &name)) {
                return Err(format!("`${name}` is used before it means something"));
            }
            Ok(Step::Unknown { name, value })
        }
        "then" => expression(parser).map(|value| Step::Then {
            value,
            method: None,
        }),
        "if" => Err("`if` belongs to a fact, below it".into()),
        "with" => Err("`with` belongs to a fact or to `then`, below it".into()),
        "fact" => Err("a fact is for all cases, so it must be above the first one".into()),
        "case" => Err("a case inside a case is not built yet".into()),
        word => Err(no_step(word)),
    }
}

/// Whether an expression has this value in it.
fn names(node: &Node, name: &str) -> bool {
    let mut is_there = false;
    node.visit(&mut |part| is_there |= matches!(part, Node::Register(known) if known == name));
    is_there
}

/// A fact, with the lines below it. It can only use `earlier` ones, so no fact ever uses
/// itself.
fn fact(
    model: &TargetModel,
    earlier: &[Fact],
    header: &Line,
    below: &[&Line],
) -> Result<Fact, String> {
    let (name, variables) = read(model, "fact", header, |parser| {
        word(parser)?;
        if let Some(BuiltIn { name, .. }) = built_in(parser) {
            return Err(format!(
                "`{name}` is a built-in fact. Give yours another name"
            ));
        }
        let name = word(parser)?;
        if earlier.iter().any(|fact| fact.name == name) {
            return Err(format!("two facts are named {name}"));
        }
        let mut variables = vec![];
        while let Some(Token::Marked('$', variable)) = parser.tokens.first() {
            if variables.contains(variable) {
                return Err(format!("`${variable}` is there twice"));
            }
            variables.push(variable.clone());
            parser.next();
        }
        Ok((name, variables))
    })?;
    let about = |node: &Node| about_all_values(node, &variables);
    let (mut conditions, mut uses) = (vec![], vec![]);
    let (mut statement, mut method) = (None, None);
    for line in below {
        read(model, &name, line, |parser| {
            let first = match parser.tokens.first() {
                Some(Token::Name(_)) => Some(word(parser)?),
                _ => None,
            };
            match (first.as_deref(), &statement) {
                (Some("if"), None) => {
                    let condition = expression(parser)?;
                    about(&condition)?;
                    conditions.push(condition);
                }
                (Some("use"), None) => {
                    let used = used(parser, earlier, &name)?;
                    used.values.iter().try_for_each(about)?;
                    uses.push(used);
                }
                (None, None) => {
                    let node = expression(parser)?;
                    about(&node)?;
                    statement = Some(node);
                }
                (Some("with"), Some(_)) => choose(&mut method, parser)?,
                (Some("with"), None) => {
                    return Err("`with` comes after the statement of the fact".into());
                }
                (Some(word @ ("if" | "use")), Some(_)) => {
                    return Err(format!("`{word}` comes before the statement of the fact"));
                }
                (None, Some(_)) => return Err("a fact has only one statement".into()),
                (Some(word @ ("unknown" | "case" | "then")), _) => {
                    return Err(format!("`{word}` is no step of a fact"));
                }
                (Some(word), _) => return Err(no_step(word)),
            }
            Ok(())
        })?;
    }
    let line = header.0;
    Ok(Fact {
        statement: statement.ok_or_else(|| format!("line {line}: {name}: no statement"))?,
        name,
        variables,
        conditions,
        uses,
        method,
    })
}

fn no_step(word: &str) -> String {
    format!("`{word}` is no step")
}

fn word(parser: &mut Parser) -> Result<String, String> {
    match parser.tokens.first().cloned() {
        Some(Token::Name(word)) => {
            parser.next();
            Ok(word)
        }
        _ => Err(parser.unexpected("a word")),
    }
}

/// Reads what comes after `with`, which can only be there once.
fn choose(method: &mut Option<Method>, parser: &mut Parser) -> Result<(), String> {
    if method.is_some() {
        return Err("a method is chosen already".into());
    }
    *method = Some(chosen(parser)?);
    Ok(())
}

/// What is left after a name such as `whole-numbers`, which is several words for the reader.
fn after<'t>(tokens: &'t [Token], name: &str) -> Option<&'t [Token]> {
    let words = parse::lines(name).expect("these are words");
    tokens.strip_prefix(&words[0].1[..])
}

/// Reads the name of a built-in fact, if there is one.
fn built_in(parser: &mut Parser) -> Option<BuiltIn> {
    let mut known = BUILT_IN.into_iter();
    known.find(|fact| match after(parser.tokens, fact.name) {
        Some(rest) => {
            parser.tokens = rest;
            true
        }
        None => false,
    })
}

fn chosen(parser: &mut Parser) -> Result<Method, String> {
    let is = |word| after(parser.tokens, word).is_some_and(<[_]>::is_empty);
    let found = Method::WORDS.iter().find(|(_, word)| is(word));
    let (method, _) = found.ok_or_else(|| parser.unexpected("only `bits` or `whole-numbers`"))?;
    parser.tokens = &[];
    Ok(*method)
}

/// What comes after `use`. `earlier` has the facts that it can name, and `by` who uses it.
fn used(parser: &mut Parser, earlier: &[Fact], by: &str) -> Result<Use, String> {
    let own = built_in(parser);
    let name = own.map_or_else(|| word(parser), |fact| Ok(fact.name.into()))?;
    let mut values = vec![];
    while !parser.tokens.is_empty() {
        values.push(expression(parser)?);
    }
    let known = earlier.iter().find(|fact| fact.name == name);
    let known = known.map(|fact| fact.variables.len());
    let wanted = known.or(own.map(|_| BuiltIn::VARIABLES));
    let wanted = wanted.ok_or_else(|| match name == by {
        true => format!("the fact `{name}` cannot use itself"),
        false => format!("there is no fact `{name}` above this line"),
    })?;
    let found = values.len();
    match wanted == found {
        true => Ok(Use { fact: name, values }),
        false => Err(format!(
            "the fact `{name}` has {wanted} variables, and gets {found} values"
        )),
    }
}

/// An expression with 32 bits that needs nothing but the values of its names.
fn expression(parser: &mut Parser) -> Result<Node, String> {
    let node = parser.node(false)?;
    let mut problem = None;
    node.visit(&mut |part| {
        let found = match part {
            Node::Operation(Operation::Load { .. }, _) => {
                Some("steps cannot name memory yet".to_owned())
            }
            Node::Operation(operation, _) if !operation.has_value() => {
                Some(format!("`{}` has no value", operation.name()))
            }
            // It could shift by too much.
            Node::Number(number) if !number.has_constants() => {
                match number.evaluate(&Constants::new()) {
                    Ok(value) if NUMBERS.contains(&value) => None,
                    Ok(value) => Some(format!("{value} does not fit in 32 bits")),
                    Err(error) => Some(error),
                }
            }
            _ => None,
        };
        problem = problem.take().or(found);
    });
    problem.map_or(Ok(node), Err)
}

/// Whether an expression has a value for all values of these variables, and depends on
/// nothing else.
fn about_all_values(node: &Node, variables: &[String]) -> Result<(), String> {
    let mut problem = None;
    node.visit(&mut |part| {
        let found = match part {
            Node::Register(name) if !variables.contains(name) => {
                Some(format!("the fact has no variable `${name}`"))
            }
            Node::Register(_) | Node::Operation(..) => None,
            Node::Number(number) if !number.has_constants() => None,
            _ => Some("a fact can only name its variables and numbers".into()),
        };
        problem = problem.take().or(found);
    });
    problem.map_or(Ok(()), Err)
}

impl Proof {
    /// Whether a step or a fact uses one of [`BUILT_IN`].
    pub fn uses_built_in(&self) -> bool {
        let in_cases = self.cases.iter().flat_map(|case| &case.steps);
        let steps = self.steps.iter().chain(in_cases);
        let steps = steps.filter_map(|step| match step {
            Step::Use(used) => Some(used),
            Step::Unknown { .. } | Step::Then { .. } => None,
        });
        let mut uses = steps.chain(self.facts.iter().flat_map(|fact| &fact.uses));
        uses.any(|used| BUILT_IN.iter().any(|fact| fact.name == used.fact))
    }

    /// Whether it is for this rule, and every name in it means something there.
    pub fn check(&self, model: &TargetModel, rule: &Rule) -> Result<(), String> {
        if self.rule != rule.name {
            return Err(format!(
                "the steps are for {}, and not for {}",
                self.rule, rule.name
            ));
        }
        let mut names = vec![];
        check_steps(model, rule, &self.steps, &mut names)?;
        for case in &self.cases {
            // What only means something in one case is nothing in the others.
            let mut names = names.clone();
            if let Some(condition) = &case.condition {
                check_step_value(model, rule, &names, condition)?;
            }
            check_steps(model, rule, &case.steps, &mut names)?;
            if case.steps.iter().any(|s| matches!(s, Step::Then { .. })) {
                return Err(THEN_IN_CASE.into());
            }
        }
        Ok(())
    }
}

/// `names` has the unknown values before these steps, and gets theirs.
fn check_steps(
    model: &TargetModel,
    rule: &Rule,
    steps: &[Step],
    names: &mut Vec<String>,
) -> Result<(), String> {
    for step in steps {
        for value in step.values() {
            check_step_value(model, rule, names, value)?;
        }
        match step {
            Step::Use(_) => {}
            Step::Unknown { name, .. } => {
                // A name has one meaning, also between two unknown values.
                if check_step_value(model, rule, names, &Node::Register(name.clone())).is_ok() {
                    return Err(format!("`${name}` has a value already"));
                }
                names.push(name.clone());
            }
            Step::Then { .. } => {
                if let Node::Operation(Operation::Store(bits @ ..32), _) = &rule.pattern {
                    return Err(format!(
                        "`then` has a value with 32 bits, but the rule stores {bits}"
                    ));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::RuleSet;

    use super::*;

    const DIVISION: &str = "proof remu
  fact division $x $y ; with a comment
    if (ne $y 0)
    (eq $x (add (mul (divu $x $y) $y)
      (remu $x $y)))
    with whole-numbers
";

    fn on_toymin<R>(work: impl FnOnce(&TargetModel) -> R) -> R {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        work(&TargetModel::derive(&machine, &abi).unwrap())
    }

    #[test]
    fn everything_is_read() {
        let text = format!(
            "{DIVISION}  use division $a #(c + 1)\n\nproof other\n  fact one $x\n    (eq $x 1)\n  \
             fact two\n    use one 0xffff_ffff\n    if 1\n    if #(1 << 4)\n    0\n    with bits\n"
        );
        on_toymin(|model| {
            let [remu, other] = <[Proof; 2]>::try_from(proofs(model, &text).unwrap()).unwrap();
            assert_eq!([&*remu.rule, &*other.rule], ["remu", "other"]);
            let texts = |nodes: &[Node]| Vec::from_iter(nodes.iter().map(|node| node.text(model)));
            let [division] = &remu.facts[..] else {
                panic!("{:?}", remu.facts);
            };
            assert_eq!(division.name, "division");
            assert_eq!(division.variables, ["x", "y"]);
            assert_eq!(texts(&division.conditions), ["(ne $y 0)"]);
            let statement = "(eq $x (add (mul (divu $x $y) $y) (remu $x $y)))";
            assert_eq!(division.statement.text(model), statement);
            assert_eq!(division.method, Some(Method::WholeNumbers));
            let [Step::Use(used)] = &remu.steps[..] else {
                panic!("{:?}", remu.steps);
            };
            assert_eq!(used.fact, "division");
            assert_eq!(texts(&used.values), ["$a", "#(c + 1)"]);
            let [one, two] = &other.facts[..] else {
                panic!("{:?}", other.facts);
            };
            assert_eq!((one.method, one.uses.len()), (None, 0));
            assert_eq!(texts(&two.uses[0].values), ["4294967295"]);
            assert_eq!(texts(&two.conditions), ["1", "#(1 << 4)"]);
            assert_eq!(two.method, Some(Method::Bits));
            assert!(other.steps.is_empty() && other.cases.is_empty());
        });
    }

    #[test]
    fn steps_in_between_are_read() {
        let text = "proof r
  then (sub $a 1)
    with whole-numbers
  unknown $q $a
  then $q
  then 3
    with bits
  case 1
  case else
";
        on_toymin(|model| {
            let proof = proofs(model, text).unwrap().remove(0);
            let steps = proof.steps.iter().filter_map(|step| match step {
                Step::Then { value, method } => Some((value.text(model), *method)),
                _ => None,
            });
            let expected = [
                ("(sub $a 1)", Some(Method::WholeNumbers)),
                ("$q", None),
                ("3", Some(Method::Bits)),
            ];
            let expected = expected.map(|(value, method)| (value.to_owned(), method));
            assert_eq!(Vec::from_iter(steps), expected);
            assert_eq!((proof.steps.len(), proof.cases.len()), (4, 2));
        });
    }

    #[test]
    fn unknown_values_and_cases_are_read() {
        let text = "proof r
  fact f $x
    1
  unknown $q (divu $a $b)
  use f $q
  case (lts $q 0)
    unknown $r (sub $a $q)
    use f $r
  case $b
  case else
    unknown $r $b
";
        on_toymin(|model| {
            let [proof] = <[Proof; 1]>::try_from(proofs(model, text).unwrap()).unwrap();
            let shown = |step: &Step| {
                let values = step.values().iter().map(|value| value.text(model));
                let name = match step {
                    Step::Use(used) => used.fact.clone(),
                    Step::Unknown { name, .. } => format!("${name}"),
                    Step::Then { .. } => "then".into(),
                };
                format!("{name} {}", Vec::from_iter(values).join(" "))
            };
            let all = |steps: &[Step]| Vec::from_iter(steps.iter().map(shown));
            assert_eq!(all(&proof.steps), ["$q (divu $a $b)", "f $q"]);
            let cases = proof.cases.iter().map(|case| {
                let condition = case.condition.as_ref().map(|node| node.text(model));
                (condition, all(&case.steps))
            });
            let expected = [
                (Some("(lts $q 0)"), vec!["$r (sub $a $q)", "f $r"]),
                (Some("$b"), vec![]),
                (None, vec!["$r $b"]),
            ];
            let expected = expected.map(|(condition, steps)| (condition.map(String::from), steps));
            let cases: Vec<_> = cases.collect();
            for ((condition, steps), (wanted, wanted_steps)) in cases.iter().zip(&expected) {
                assert_eq!(
                    (condition, &steps[..]),
                    (
                        wanted,
                        &Vec::from_iter(wanted_steps.iter().map(|step| step.to_string()))[..]
                    )
                );
            }
            assert_eq!(cases.len(), expected.len());
        });
    }

    /// Each line of a wrong text, with the start of its error.
    #[test]
    fn mistakes_name_their_line() {
        let fact = "proof r\n  fact f $x\n    ";
        let used = "proof r\n  fact f $x\n    1\n  ";
        let cases = [
            ("select r", "", "line 1: `select` is not `proof`"),
            ("proof", "", "line 1: expected `proof RULE`"),
            ("proof r", "", "line 1: no steps"),
            ("proof r\nuse f", "", "line 2: it must be indented"),
            (used, "\nproof r\n  use f 1", "line 5: two proofs are for r"),
            // Only the indentation says what belongs together.
            (fact, "1\n   with bits", "line 4: its indentation"),
            (fact, "1\n     with bits", "line 4: its indentation"),
            (fact, "1\n with bits", "line 4: its indentation"),
            ("proof r\n\tfact f", "", "line 2: only spaces"),
            (used, "use f 1\n    use f 1", "line 5: nothing can be below"),
            // Its parts have one order.
            ("proof r\n  fact f $x", "", "line 2: f: no statement"),
            (fact, "with bits\n    1", "line 3: f: `with` comes after"),
            (fact, "1\n    if 1", "line 4: f: `if` comes before"),
            (fact, "1\n    use f 1", "line 4: f: `use` comes before"),
            (fact, "1\n    1", "line 4: f: a fact has only one"),
            (
                fact,
                "1\n    with bits\n    with bits",
                "line 5: f: a method",
            ),
            (fact, "1\n    with luck", "line 4: f: expected only `bits`"),
            (fact, "1\n    with whole", "line 4: f: expected only `bits`"),
            (fact, "1\n    with bits 1", "line 4: f: expected only"),
            (used, "if 1", "line 4: r: `if` belongs to a fact"),
            (used, "with bits", "line 4: r: `with` belongs to a fact"),
            ("proof r\n  1", "", "line 2: r: expected a word"),
            // Steps in between.
            (used, "then", "line 4: r: "),
            (used, "then 1 2", "line 4: r: "),
            (used, "then $q 1", "line 4: r: "),
            (used, "then (load32 $a)", "line 4: r: steps cannot name"),
            (used, "then (store32 $a $b)", "line 4: r: `store32` has no"),
            (used, "then (branch $a @l)", "line 4: r: "),
            (used, "then 4294967296", "line 4: r: 4294967296 does not"),
            (
                used,
                "then 1\n    use f 1",
                "line 5: r: expected only `with`",
            ),
            (used, "then 1\n    1", "line 5: r: expected only `with`"),
            (used, "then 1 with bits", "line 4: r: "),
            (used, "then 1\n    with", "line 5: r: expected only `bits`"),
            (used, "then 1\n  with bits", "line 5: r: `with` belongs to"),
            (
                used,
                "then 1\n    with bits\n    with bits",
                "line 6: r: a method is chosen already",
            ),
            (used, "use f 1\n    with bits", "line 5: nothing can be"),
            (
                used,
                "then $q\n  unknown $q 1",
                "line 5: r: `$q` is used before",
            ),
            (used, "case 1\n    then 1", "line 5: r: `then` below a case"),
            (
                used,
                "case 1\n  then 1",
                "line 5: `then` below a case is not built yet, only above the first one",
            ),
            (fact, "then 1", "line 3: f: `then` is no step of a fact"),
            // Other steps.
            (fact, "unknown $q 1", "line 3: f: `unknown` is no step of a"),
            (fact, "case 1", "line 3: f: `case` is no step of a fact"),
            // Unknown values. Each must mean something before it is used, also inside itself.
            (used, "unknown 1", "line 4: r: expected a name such as"),
            (used, "unknown q 1", "line 4: r: expected a name such as"),
            (used, "unknown #q 1", "line 4: r: expected a name such as"),
            (used, "unknown $q", "line 4: r: "),
            (used, "unknown $q 1 2", "line 4: r: "),
            (
                used,
                "unknown $q (load32 $a)",
                "line 4: r: steps cannot name",
            ),
            (used, "unknown $q 1\n    use f 1", "line 5: nothing can be"),
            (
                used,
                "unknown $q (add $q 1)",
                "line 4: r: `$q` is used before",
            ),
            (
                used,
                "use f (add $a $q)\n  unknown $q 1",
                "line 5: r: `$q` is used before",
            ),
            (
                used,
                "unknown $p $q\n  unknown $q 1",
                "line 5: r: `$q` is used before",
            ),
            (
                used,
                "case $q\n    unknown $q 1\n  case else",
                "line 5: r: `$q` is used before",
            ),
            (
                used,
                "use f $q\n  case 1\n    unknown $q 1\n  case else",
                "line 6: r: `$q` is used before",
            ),
            // Cases.
            (used, "case", "line 4: r: "),
            (used, "case 1 2", "line 4: r: "),
            (used, "case else 1", "line 4: r: "),
            (used, "case (load32 $a)", "line 4: r: steps cannot name"),
            (used, "case 1", "line 4: one case alone"),
            (used, "case else", "line 4: one case alone"),
            (used, "case else\n  case 1", "line 5: no case can be after"),
            (
                used,
                "case else\n  case else",
                "line 5: no case can be after",
            ),
            (
                used,
                "case 1\n  use f 1\n  case else",
                "line 5: `use` is for one",
            ),
            (used, "case 1\n  fact g\n    1", "line 5: `fact` is for one"),
            (used, "case 1\n    fact g", "line 5: r: a fact is for all"),
            (
                used,
                "case 1\n    case 2",
                "line 5: r: a case inside a case",
            ),
            (
                used,
                "case 1\n    if 2",
                "line 5: r: `if` belongs to a fact",
            ),
            (
                used,
                "case 1\n    use g 1",
                "line 5: r: there is no fact `g`",
            ),
            (
                used,
                "case 1\n    use f 1\n     use f 1",
                "line 6: its indentation",
            ),
            (used, "hope 1", "line 4: r: `hope` is no step"),
            // No circles.
            (
                fact,
                "use f $x\n    1",
                "line 3: f: the fact `f` cannot use",
            ),
            (
                fact,
                "use g $x\n    1\n  fact g $x\n    1",
                "line 3: f: there is no fact `g` above",
            ),
            (used, "use g 1", "line 4: r: there is no fact `g` above"),
            (used, "fact f\n    1", "line 4: fact: two facts are named f"),
            (used, "use f", "line 4: r: the fact `f` has 1 variables"),
            (used, "use f 1 2", "line 4: r: the fact `f` has 1 variables"),
            // What an expression can name.
            ("proof r\n  fact f $x $x", "", "line 2: fact: `$x` is there"),
            (fact, "$a", "line 3: f: the fact has no variable `$a`"),
            (fact, "(add $x (sub 0 $a))", "line 3: f: the fact has no"),
            (fact, "if $a\n    1", "line 3: f: the fact has no variable"),
            (fact, "#c", "line 3: f: a fact can only name"),
            (fact, "#(c + 1)", "line 3: f: a fact can only name"),
            (fact, "@s", "line 3: f: a fact can only name"),
            (fact, "(add sp $x)", "line 3: f: a fact can only name"),
            (fact, "(load32 $x)", "line 3: f: steps cannot name memory"),
            (used, "use f (load8s $a)", "line 4: r: steps cannot name"),
            (fact, "(store32 $x $x)", "line 3: f: `store32` has no value"),
            // Numbers with other widths.
            (fact, "4294967296", "line 3: f: 4294967296 does not fit"),
            (fact, "-2147483649", "line 3: f: -2147483649 does not fit"),
            (fact, "#(1 << 32)", "line 3: f: 4294967296 does not fit"),
            (fact, "#(1 << 64)", "line 3: f: "),
            (used, "use f #(1 << 64)", "line 4: r: "),
        ];
        on_toymin(|model| {
            for (start, end, expected) in cases {
                let text = format!("{start}{end}");
                let error = proofs(model, &text).expect_err(&text);
                assert!(error.starts_with(expected), "{error}\n{text}");
            }
        });
    }

    #[test]
    fn steps_must_fit_the_rule() {
        let rule = "select r\n (add $a #c)\n ADDI rd=$t ra=$a imm=c\n ADDI rd=$dst ra=$t imm=0";
        let used = |value| format!("proof r\n  fact f $x\n    1\n  use f {value}");
        on_toymin(|model| {
            let set = RuleSet::parse(model, rule).unwrap();
            let check = |text: &str| proofs(model, text).unwrap()[0].check(model, &set.rules[0]);
            for value in ["$a", "$t", "$dst", "#c", "#(c * 2)", "(add $a (sub $t #c))"] {
                assert_eq!(check(&used(value)), Ok(()), "{value}");
            }
            for (value, expected) in [
                ("$b", "the rule has no value `$b`"),
                // A variable of a fact means nothing outside.
                ("(add $x $a)", "the rule has no value `$x`"),
                ("#d", "the pattern has no constant `d`"),
                ("#(d + 1)", "the pattern has no constant `d`"),
                ("@s", "the pattern has no symbol `s`"),
            ] {
                assert_eq!(check(&used(value)), Err(expected.into()), "{value}");
            }
            for (steps, expected) in [
                ("unknown $q (add $a $t)\n  use f $q\n  use f $dst", Ok(())),
                ("unknown $q $a\n  unknown $p $q\n  use f $p", Ok(())),
                ("unknown $q $p", Err("the rule has no value `$p`")),
                // Every name has one meaning.
                ("unknown $a 1", Err("`$a` has a value already")),
                ("unknown $t 1", Err("`$t` has a value already")),
                (
                    "unknown $q 1\n  unknown $q 2",
                    Err("`$q` has a value already"),
                ),
                (
                    "unknown $q 1\n  case 1\n    unknown $q 2\n  case else",
                    Err("`$q` has a value already"),
                ),
                // What means something in one case is nothing in another one, or in all.
                (
                    "case 1\n    unknown $q 1\n    use f $q\n  case $a\n    unknown $q 2",
                    Ok(()),
                ),
                (
                    "case 1\n    unknown $q 1\n  case else\n    use f $q",
                    Err("the rule has no value `$q`"),
                ),
                (
                    "case 1\n    unknown $q 1\n  case $q",
                    Err("the rule has no value `$q`"),
                ),
                ("case $x\n  case else", Err("the rule has no value `$x`")),
                (
                    "case #d\n  case else",
                    Err("the pattern has no constant `d`"),
                ),
            ] {
                let text = format!("proof r\n  fact f $x\n    1\n  {steps}");
                assert_eq!(check(&text), expected.map_err(String::from), "{steps}");
            }
            let other = used("$a").replace("proof r", "proof q");
            let error = "the steps are for q, and not for r";
            assert_eq!(check(&other), Err(error.into()));
        });
    }
}
