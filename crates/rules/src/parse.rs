//! Reads rule files.
use isa_spec::{isa_specification::ArchitecturalRegister, syntax::OperandKind};
use model::{TargetModel, Write};

use crate::{
    Action, Node, Operand, Place, PoolValue, Rule, Step,
    check::NO_LISTS,
    number::{Number, NumberOperator, PRECEDENCE},
    operation::Operation,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    /// A name after `$`, `#` or `@`, with that character.
    Marked(char, String),
    Name(String),
    Number(i64),
    Text(String),
    Symbol(&'static str),
}

/// Longer ones come first.
const SYMBOLS: [&str; 23] = [
    "->", "==", "!=", "<=", ">=", "<<", ">>", "&&", "||", "<", ">", "|", "^", "&", "+", "-", "*",
    "~", "(", ")", ",", "=", "#",
];

/// The lines with words, without comments. A line that leaves a parenthesis open
/// continues on the next one.
pub fn lines(text: &str) -> Result<Vec<Line>, String> {
    let mut lines: Vec<Line> = vec![];
    let mut depth = 0;
    for (number, line) in (1..).zip(text.lines()) {
        if let Some(hidden) = line.chars().find(|c| is_hidden(*c)) {
            return Err(format!(
                "line {number}: the character U+{:04X} is invisible or controls how text is \
                 shown. Rule files must not have it, also not in comments",
                u32::from(hidden)
            ));
        }
        let tokens = tokens(line).map_err(|e| format!("line {number}: {e}"))?;
        let change = tokens.iter().map(|token| match token {
            Token::Symbol("(") => 1,
            Token::Symbol(")") => -1,
            _ => 0,
        });
        let change: i32 = change.sum();
        match lines.last_mut() {
            Some((_, last)) if depth > 0 => last.extend(tokens),
            _ if tokens.is_empty() => {}
            _ => lines.push((number, tokens)),
        }
        depth += change;
    }
    Ok(lines)
}

/// A left side without a rule around it.
pub fn left_side(model: &TargetModel, text: &str) -> Result<Node, String> {
    match &lines(text)?[..] {
        [line] => read(model, "left side", line, |parser| parser.node(true)),
        _ => Err("a left side has one line".into()),
    }
}

/// Instructions without a rule around them, written as in a rule.
pub fn steps(model: &TargetModel, text: &str) -> Result<Vec<Step>, String> {
    let lines = lines(text)?;
    let steps = lines
        .iter()
        .map(|line| read(model, "instructions", line, |parser| parser.step()));
    steps.collect()
}

/// Rules with the line where each starts.
pub fn rules(model: &TargetModel, text: &str) -> Result<Vec<(usize, Rule)>, String> {
    let lines = lines(text)?;
    let is_header = |line: &[Token]| matches!(line, [Token::Name(kind), Token::Name(_)] if Kind::named(kind).is_some());
    let mut rules = vec![];
    let mut rest = &lines[..];
    while let Some(((number, header), after)) = rest.split_first() {
        let [Token::Name(kind), Token::Name(name)] = &header[..] else {
            return Err(format!(
                "line {number}: expected `select NAME`, `rewrite NAME` or `combine NAME`"
            ));
        };
        let Some(kind) = Kind::named(kind) else {
            return Err(format!(
                "line {number}: `{kind}` is not `select`, `rewrite` or `combine`"
            ));
        };
        if name.len() > MAX_NAME {
            return Err(format!(
                "line {number}: the name of the rule has {} characters, and at most {MAX_NAME} are \
                 allowed. Choose a shorter one",
                name.len()
            ));
        }
        let end = after.iter().position(|(_, line)| is_header(line));
        let (body, others) = after.split_at(end.unwrap_or(after.len()));
        rest = others;
        let rule = rule(model, kind, name, *number, body)?;
        rules.push((*number, rule));
    }
    Ok(rules)
}

/// What a header says about the lines after the condition.
#[derive(Clone, Copy)]
enum Kind {
    /// Instructions.
    Select,
    /// One replacement, for one of these.
    Operations(fn(Node) -> Action),
}

impl Kind {
    fn named(name: &str) -> Option<Self> {
        match name {
            "select" => Some(Self::Select),
            "rewrite" => Some(Self::Operations(Action::Rewrite)),
            "combine" => Some(Self::Operations(Action::Combine)),
            _ => None,
        }
    }
}

/// Whether a person could see something else than what is read here. For example, an
/// editor can show the text after a carriage return in a comment as a line of its own.
/// The end of a line is not in it any more, also if it is CRLF.
fn is_hidden(c: char) -> bool {
    match c {
        ' ' | '\t' => false,
        // `Default_Ignorable_Code_Point` of Unicode, which nothing in the standard library
        // knows, and the marks for notes between lines.
        '\u{ad}'
        | '\u{34f}'
        | '\u{61c}'
        | '\u{115f}'..='\u{1160}'
        | '\u{17b4}'..='\u{17b5}'
        | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{3164}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}'
        | '\u{ffa0}'
        | '\u{fff0}'..='\u{fffb}'
        | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0000}'..='\u{e0fff}' => true,
        // Other spaces and ends of lines, such as U+00A0 and U+2028.
        c => c.is_control() || c.is_whitespace(),
    }
}

/// Its number in the text, and its words.
pub type Line = (usize, Vec<Token>);

/// The most words and symbols in a line. Expressions are trees that recursive
/// functions go through, and each level needs at least one word or symbol. So
/// this also limits their depth, before the stack of the program is full. The
/// hand-written rules have less than 50.
const MAX_TOKENS: usize = 500;

/// The most instructions in a rule. The time limit of a proof does not cover the work
/// before the solver, and 800 instructions took 19 seconds. The longest hand-written
/// rule has 10.
const MAX_INSTRUCTIONS: usize = 50;

/// The most characters in the name of a rule. A name is ASCII. The longest hand-written
/// one has 48.
const MAX_NAME: usize = 100;

/// Reads a whole line. An error names it, and `what` it belongs to.
pub fn read<T>(
    model: &TargetModel,
    what: &str,
    (line, tokens): &Line,
    read: impl FnOnce(&mut Parser) -> Result<T, String>,
) -> Result<T, String> {
    if tokens.len() > MAX_TOKENS {
        return Err(format!(
            "line {line}: {what}: the line has {} words and symbols, and at most {MAX_TOKENS} are allowed",
            tokens.len()
        ));
    }
    let mut parser = Parser { model, tokens };
    let result = read(&mut parser).and_then(|value| parser.end().map(|()| value));
    let count = |symbol| {
        let is_it = |token: &&Token| **token == Token::Symbol(symbol);
        tokens.iter().filter(is_it).count()
    };
    // Then the next lines belong to this one, and the error can be about them.
    let hint = match count("(") > count(")") {
        true => "a `(` has no `)`, so the next lines count as a part of this one: ",
        false => "",
    };
    result.map_err(|e| format!("line {line}: {what}: {hint}{e}"))
}

fn rule(
    model: &TargetModel,
    kind: Kind,
    name: &str,
    header: usize,
    body: &[Line],
) -> Result<Rule, String> {
    let missing = |what| format!("line {header}: {name}: no {what}");
    let (pattern, mut body) = body.split_first().ok_or_else(|| missing("pattern"))?;
    let (pattern, into) = read(model, name, pattern, |parser| {
        let pattern = parser.node(true)?;
        let into = parser.accept("->").then(|| parser.fixed()).transpose()?;
        Ok((pattern, into))
    })?;
    let mut condition = None;
    if let Some(((line, tokens), rest)) = body.split_first()
        && let Some((Token::Name(word), tokens)) = tokens.split_first()
        && word == "if"
    {
        let line = (*line, tokens.to_vec());
        condition = Some(read(model, name, &line, |parser| parser.number())?);
        body = rest;
    }
    let lines = body.iter();
    let action = match kind {
        Kind::Select => {
            if lines.len() > MAX_INSTRUCTIONS {
                return Err(format!(
                    "line {header}: {name}: the rule has {} instructions, and at most \
                     {MAX_INSTRUCTIONS} are allowed. Find a shorter sequence, or use `rewrite` \
                     with operations that have rules of their own",
                    lines.len()
                ));
            }
            let steps = lines.map(|line| read(model, name, line, |parser| parser.step()));
            Action::Select(steps.collect::<Result<_, _>>()?)
        }
        Kind::Operations(action) => {
            let nodes = lines.map(|line| read(model, name, line, |parser| parser.node(false)));
            let [node] = <[Node; 1]>::try_from(nodes.collect::<Result<Vec<_>, _>>()?)
                .map_err(|_| format!("line {header}: {name}: expected one replacement"))?;
            action(node)
        }
    };
    if action == Action::Select(vec![]) {
        return Err(missing("instructions"));
    }
    Ok(Rule {
        name: name.into(),
        pattern,
        into,
        condition,
        action,
        moves_sp: None,
    })
}

fn tokens(line: &str) -> Result<Vec<Token>, String> {
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    let mut tokens = vec![];
    let mut rest = line;
    loop {
        rest = rest.trim_start();
        let Some(first) = rest.chars().next() else {
            return Ok(tokens);
        };
        let name_after = |start: usize| {
            let name = &rest[start..];
            &name[..name.find(|c| !is_name(c)).unwrap_or(name.len())]
        };
        if first == ';' {
            return Ok(tokens);
        } else if first == '"' {
            let end = rest[1..].find('"').ok_or("a text has no end")?;
            tokens.push(Token::Text(rest[1..=end].into()));
            rest = &rest[end + 2..];
        } else if first.is_ascii_digit() {
            let text = name_after(0);
            let digits = text.replace('_', "");
            let number = match digits.strip_prefix("0x") {
                Some(digits) => i64::from_str_radix(digits, 16),
                None => digits.parse(),
            };
            tokens.push(Token::Number(
                number.map_err(|_| format!("`{text}` is not a number"))?,
            ));
            rest = &rest[text.len()..];
        } else if is_name(first) {
            let name = name_after(0);
            tokens.push(Token::Name(name.into()));
            rest = &rest[name.len()..];
        } else if matches!(first, '$' | '#' | '@') && !name_after(1).is_empty() {
            let name = name_after(1);
            tokens.push(Token::Marked(first, name.into()));
            rest = &rest[1 + name.len()..];
        } else if let Some(symbol) = SYMBOLS.iter().find(|symbol| rest.starts_with(**symbol)) {
            tokens.push(Token::Symbol(symbol));
            rest = &rest[symbol.len()..];
        } else {
            return Err(format!("unexpected `{first}`"));
        }
    }
}

pub struct Parser<'p> {
    model: &'p TargetModel<'p>,
    pub tokens: &'p [Token],
}

impl Parser<'_> {
    pub fn next(&mut self) -> Option<&Token> {
        let (first, rest) = self.tokens.split_first()?;
        self.tokens = rest;
        Some(first)
    }

    fn accept(&mut self, symbol: &str) -> bool {
        let found = matches!(self.tokens.first(), Some(Token::Symbol(s)) if *s == symbol);
        if found {
            self.tokens = &self.tokens[1..];
        }
        found
    }

    fn expect(&mut self, symbol: &str) -> Result<(), String> {
        match self.accept(symbol) {
            true => Ok(()),
            false => Err(self.unexpected(&format!("`{symbol}`"))),
        }
    }

    pub fn unexpected(&self, wanted: &str) -> String {
        let found = match self.tokens.first() {
            None => return format!("expected {wanted}, but the line ends"),
            Some(Token::Marked(mark, name)) => format!("{mark}{name}"),
            Some(Token::Name(name)) => name.clone(),
            Some(Token::Number(number)) => number.to_string(),
            Some(Token::Text(text)) => format!("\"{text}\""),
            Some(Token::Symbol(symbol)) => (*symbol).into(),
        };
        format!("expected {wanted}, found `{found}`")
    }

    fn end(&self) -> Result<(), String> {
        match self.tokens {
            [] => Ok(()),
            _ => Err(self.unexpected("the end of the line")),
        }
    }

    /// A register by its name in the ABI.
    fn fixed(&mut self) -> Result<ArchitecturalRegister, String> {
        let Some(Token::Name(name)) = self.tokens.first().cloned() else {
            return Err(self.unexpected("a register"));
        };
        let role = self.model.abi.registers.named(&name);
        let role = role.ok_or_else(|| format!("the ABI has no register `{name}`"))?;
        self.next();
        Ok(role.register)
    }

    /// In a pattern, a number is a literal. Elsewhere it can be calculated.
    pub fn node(&mut self, is_pattern: bool) -> Result<Node, String> {
        match self.tokens.first().cloned() {
            Some(Token::Marked(mark, name)) => {
                self.next();
                Ok(match mark {
                    '$' => Node::Register(name),
                    '#' => Node::Constant(name),
                    _ => Node::Symbol(name),
                })
            }
            Some(Token::Name(_)) => self.fixed().map(Node::Fixed),
            Some(Token::Symbol("#")) if !is_pattern => {
                self.next();
                self.expect("(")?;
                let number = self.number()?;
                self.expect(")")?;
                Ok(Node::Number(number))
            }
            Some(Token::Number(_) | Token::Symbol("-")) => {
                let sign = if self.accept("-") { -1 } else { 1 };
                match self.next() {
                    Some(Token::Number(n)) => Ok(Node::Number(Number::Literal(sign * n))),
                    _ => Err("expected a number after `-`".into()),
                }
            }
            Some(Token::Symbol("(")) => {
                self.next();
                let Some(Token::Name(name)) = self.next().cloned() else {
                    return Err("expected an operation after `(`".into());
                };
                let operation = Operation::named(&name);
                let operation = operation.ok_or_else(|| format!("unknown operation `{name}`"))?;
                let mut operands = vec![];
                while !self.accept(")") {
                    let operand = self.node(is_pattern)?;
                    let is_label = operation == Operation::Branch && operands.len() == 1;
                    operands.push(match operand {
                        Node::Symbol(label) if is_label => Node::Label(label),
                        operand => operand,
                    });
                }
                if operands.len() != operation.operands() {
                    let (wanted, found) = (operation.operands(), operands.len());
                    return Err(format!("`{name}` has {wanted} operands, not {found}"));
                }
                Ok(Node::Operation(operation, operands))
            }
            _ => Err(self.unexpected("an operation or a value")),
        }
    }

    fn number(&mut self) -> Result<Number, String> {
        self.binary(&PRECEDENCE)
    }

    fn binary(&mut self, levels: &[&[(&'static str, NumberOperator)]]) -> Result<Number, String> {
        let Some((level, tighter)) = levels.split_first() else {
            return self.unary();
        };
        let mut left = self.binary(tighter)?;
        while let Some((_, operator)) = level.iter().find(|(symbol, _)| self.accept(symbol)) {
            let right = self.binary(tighter)?;
            left = Number::Binary(*operator, left.into(), right.into());
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Number, String> {
        if self.accept("-") {
            return Ok(Number::Negate(self.unary()?.into()));
        }
        if self.accept("~") {
            return Ok(Number::Not(self.unary()?.into()));
        }
        if self.accept("(") {
            let number = self.number()?;
            self.expect(")")?;
            return Ok(number);
        }
        match self.tokens.first().cloned() {
            Some(Token::Number(value)) => {
                self.next();
                Ok(Number::Literal(value))
            }
            Some(Token::Name(name)) if name == "sext" || name == "zext" => {
                self.next();
                self.expect("(")?;
                let number = self.number()?.into();
                self.expect(",")?;
                let bits = match self.next() {
                    Some(Token::Number(bits @ 1..=64)) => *bits as u8,
                    _ => return Err(format!("`{name}` needs a width from 1 to 64")),
                };
                self.expect(")")?;
                Ok(Number::Extend {
                    signed: name == "sext",
                    bits,
                    number,
                })
            }
            Some(Token::Name(name)) => {
                self.next();
                Ok(Number::Constant(name))
            }
            _ => Err(self.unexpected("a number")),
        }
    }

    fn step(&mut self) -> Result<Step, String> {
        let Some(Token::Name(name)) = self.tokens.first().cloned() else {
            return Err(self.unexpected("an instruction"));
        };
        self.next();
        let mut forms = self.model.syntax.forms.iter();
        let form = forms.position(|form| form.form.name == name);
        let form = form.ok_or_else(|| format!("the target has no instruction form `{name}`"))?;
        let names = self.model.syntax.forms[form].operands.iter();
        let names: Vec<_> = names.map(|o| &o.operand.name).collect();
        let mut operands: Vec<Option<Operand>> = vec![None; names.len()];
        while let Some(Token::Name(operand)) = self.tokens.first().cloned() {
            self.next();
            self.expect("=")?;
            let index = names.iter().position(|name| **name == operand);
            let index = index.ok_or_else(|| format!("`{name}` has no operand `{operand}`"))?;
            let value = self.operand(form, index);
            let value = value.map_err(|e| format!("operand `{operand}` of `{name}`: {e}"))?;
            if operands[index].replace(value).is_some() {
                return Err(format!("operand `{operand}` of `{name}` is given twice"));
            }
        }
        let operands = operands.into_iter().zip(names).map(|(operand, wanted)| {
            operand.ok_or_else(|| format!("`{name}` needs operand `{wanted}`"))
        });
        Ok(Step {
            form,
            operands: operands.collect::<Result<_, _>>()?,
        })
    }

    fn operand(&mut self, form: usize, index: usize) -> Result<Operand, String> {
        let kind = &self.model.syntax.forms[form].operands[index].operand.kind;
        match (kind, self.tokens.first().cloned()) {
            (OperandKind::Register, _) => {
                let first = self.place()?;
                let access = self.model.instructions[form].operands[index].access;
                if self.accept("->") {
                    let output = Some(self.place()?);
                    let input = Some(first);
                    return Ok(Operand::Register { input, output });
                }
                Ok(match access.write == Write::Never {
                    true => Operand::Register {
                        input: Some(first),
                        output: None,
                    },
                    false => Operand::Register {
                        input: None,
                        output: Some(first),
                    },
                })
            }
            (OperandKind::RegisterList, _) => Err(NO_LISTS.into()),
            (OperandKind::Names(names), Some(token)) => {
                if let Token::Name(text) | Token::Text(text) = &token
                    && let Some((value, _)) = names.iter().find(|(_, name)| name == text)
                {
                    self.next();
                    return Ok(Operand::Number(Number::Literal((*value).into())));
                }
                if let Token::Text(text) = token {
                    return Err(format!("\"{text}\" is not one of its names"));
                }
                Ok(Operand::Named(self.number()?))
            }
            (_, Some(Token::Marked('@', symbol))) => {
                self.next();
                Ok(Operand::Symbol {
                    operator: None,
                    symbol,
                })
            }
            (_, Some(Token::Name(name))) if name == "reloc" => {
                self.next();
                self.expect("(")?;
                let Some(Token::Text(operator)) = self.next().cloned() else {
                    return Err("expected an operator such as \"%hi\"".into());
                };
                self.expect(",")?;
                let symbol = self.symbol()?;
                self.expect(")")?;
                Ok(Operand::Symbol {
                    operator: Some(operator),
                    symbol,
                })
            }
            (_, Some(Token::Name(name))) if name == "pool" => {
                self.next();
                self.expect("(")?;
                let value = match self.tokens.first() {
                    Some(Token::Marked('@', _)) => PoolValue::Symbol(self.symbol()?),
                    _ => PoolValue::Number(self.number()?),
                };
                self.expect(")")?;
                Ok(Operand::Pool(value))
            }
            _ => self.number().map(Operand::Number),
        }
    }

    fn symbol(&mut self) -> Result<String, String> {
        match self.tokens.first().cloned() {
            Some(Token::Marked('@', name)) => {
                self.next();
                Ok(name)
            }
            _ => Err(self.unexpected("a symbol such as `@s`")),
        }
    }

    fn place(&mut self) -> Result<Place, String> {
        match self.tokens.first().cloned() {
            Some(Token::Marked('$', name)) => {
                self.next();
                Ok(Place::Virtual(name))
            }
            _ => self.fixed().map(Place::Fixed),
        }
    }
}
