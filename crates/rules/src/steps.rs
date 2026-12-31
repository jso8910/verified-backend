//! Proofs in steps, as an agent writes them: `proof RULE`, and below it helper facts and
//! their uses. `docs/prover.md` describes the form.
//!
//! This only reads them, and nothing here is proved. A mistake here can make a proof fail,
//! but no rule is proved by what a step says: the prover shows every fact, and makes the
//! claim from the rule itself.
use std::ops::RangeInclusive;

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
    /// What the proof of the rule itself uses.
    pub uses: Vec<Use>,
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

/// These are decided, but not built.
const LATER: [&str; 3] = ["unknown", "case", "then"];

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
        uses: vec![],
    };
    for Block { line, below } in blocks {
        if first_word(&line.1) == Some("fact") {
            let fact = fact(model, &proof.facts, line, below)?;
            proof.facts.push(fact);
            continue;
        }
        let used = read(model, rule, line, |parser| match word(parser)?.as_str() {
            "use" => used(parser, &proof.facts, rule),
            word @ ("if" | "with") => Err(format!("`{word}` belongs to a fact, below it")),
            word => Err(unknown_word(word)),
        })?;
        if let Some((below, _)) = below.first() {
            return Err(format!("line {below}: nothing can be below `use`"));
        }
        proof.uses.push(used);
    }
    Ok(proof)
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
                (Some("with"), Some(_)) if method.is_none() => method = Some(chosen(parser)?),
                (Some("with"), Some(_)) => return Err("a method is chosen already".into()),
                (Some("with"), None) => {
                    return Err("`with` comes after the statement of the fact".into());
                }
                (Some(word @ ("if" | "use")), Some(_)) => {
                    return Err(format!("`{word}` comes before the statement of the fact"));
                }
                (None, Some(_)) => return Err("a fact has only one statement".into()),
                (Some(word), _) => return Err(unknown_word(word)),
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

fn unknown_word(word: &str) -> String {
    match LATER.contains(&word) {
        true => format!("steps with `{word}` are not built yet"),
        false => format!("`{word}` is no step"),
    }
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

/// What comes after `with`.
fn chosen(parser: &mut Parser) -> Result<Method, String> {
    // `whole-numbers` is three words for the reader.
    let is = |wanted: &str| {
        let words = parse::lines(wanted).expect("these are words");
        words[0].1 == parser.tokens
    };
    let found = Method::WORDS.iter().find(|(_, word)| is(word));
    let (method, _) = found.ok_or_else(|| parser.unexpected("only `bits` or `whole-numbers`"))?;
    parser.tokens = &[];
    Ok(*method)
}

/// What comes after `use`. `earlier` has the facts that it can name, and `by` who uses it.
fn used(parser: &mut Parser, earlier: &[Fact], by: &str) -> Result<Use, String> {
    let name = word(parser)?;
    let mut values = vec![];
    while !parser.tokens.is_empty() {
        values.push(expression(parser)?);
    }
    let known = earlier.iter().find(|fact| fact.name == name);
    let known = known.ok_or_else(|| match name == by {
        true => format!("the fact `{name}` cannot use itself"),
        false => format!("there is no fact `{name}` above this line"),
    })?;
    let (wanted, found) = (known.variables.len(), values.len());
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
    /// Whether it is for this rule, and every name in it means something there.
    pub fn check(&self, model: &TargetModel, rule: &Rule) -> Result<(), String> {
        if self.rule != rule.name {
            return Err(format!(
                "the steps are for {}, and not for {}",
                self.rule, rule.name
            ));
        }
        let values = self.uses.iter().flat_map(|used| &used.values);
        for value in values {
            check_step_value(model, rule, value)?;
        }
        Ok(())
    }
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
            assert_eq!(remu.uses[0].fact, "division");
            assert_eq!(texts(&remu.uses[0].values), ["$a", "#(c + 1)"]);
            let [one, two] = &other.facts[..] else {
                panic!("{:?}", other.facts);
            };
            assert_eq!((one.method, one.uses.len()), (None, 0));
            assert_eq!(texts(&two.uses[0].values), ["4294967295"]);
            assert_eq!(texts(&two.conditions), ["1", "#(1 << 4)"]);
            assert_eq!(two.method, Some(Method::Bits));
            assert!(other.uses.is_empty());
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
            // Other steps.
            (used, "unknown $q 1", "line 4: r: steps with `unknown` are"),
            (used, "case 1", "line 4: r: steps with `case` are not built"),
            (used, "then 1", "line 4: r: steps with `then` are not built"),
            (fact, "unknown $q 1", "line 3: f: steps with `unknown` are"),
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
            let other = used("$a").replace("proof r", "proof q");
            let error = "the steps are for q, and not for r";
            assert_eq!(check(&other), Err(error.into()));
        });
    }
}
