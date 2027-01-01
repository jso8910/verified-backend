//! Shows what an instruction does, in the notation of rule files: such as
//! `$rd = $ra + imm`. [`NOTATION`] says what else it uses.
//!
//! Nothing depends on this text, except people and LLMs that read it. It must still be
//! exact, so every part that the notation cannot express is listed as missing.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Display, Formatter},
};

use isa_spec::{
    evaluator::evaluate,
    instruction_semantics::{Effect, Expr, RegisterValue, constant},
    isa_specification::ArchitecturalRegister,
    semantic_matching::{BitWord, MachineState, bit_mask},
    syntax::{NEGATIVE_ZERO, OperandKind, ResolvedOperand},
};

use crate::{
    TargetModel,
    context::{Context, constant_value, is_bool, negate, number, visit},
    form::{Resolved, is_allowed, resolve},
    pool_address,
};

/// For whoever reads a [`Meaning`].
pub const NOTATION: &str = "\
The right sides use the values from before the instruction. Numbers have 64 bits while they \
are calculated, as in rules, and a register gets the lowest ones. `$ra` is the value of the \
register in the operand `ra`, and `imm` is the number that a rule writes for the operand `imm`. \
Registers and `load32` start sign-extended, flags are 0 or 1, and `load8` and `load16` extend \
with zeros. Addresses count modulo 2^32. `sext(a, 8)` and `zext(a, 8)` extend the lowest 8 bits. \
A shift by 64 or more gives 0, or -1 for `>>` of a negative number. `select(c, a, b)` is `a` if \
`c` is not 0, else `b`. `rotr`, `ctpop`, `divu` and `remu` are the operations of rules, but \
`divu(a, 0)` is -1 and `remu(a, 0)` is `a`. `is($rd, r1)` is 1 if both are the same register, \
whatever its value is. A write to a register that never changes does nothing. On the right, `pc` is the address of the \
instruction. On the left, it is the one of the next instruction. \
An effect that begins with `if c:` happens only if `c` is not 0. Otherwise, its register keeps \
its value, or nothing is stored, unless the effect says what happens otherwise. \
Some operands have names, such as `eq (0)`: a rule writes `eq`, and the effects use 0. \
`\"by N\" for N = 1..3 (4*N)` stands for `\"by 1\" (4)`, `\"by 2\" (8)` and `\"by 3\" (12)`. \
Instead of a number, some operands can be an address, which the linker fills in: `@s` is the \
symbol or label `@s` of the pattern, `reloc(\"%hi\", @s)` the part of it that this relocation \
stores, and `pool(c)` or `pool(@s)` a word near the code with this value.";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meaning {
    /// What each operand can be.
    pub operands: Vec<String>,
    /// Everything happens at the same time.
    pub effects: Vec<String>,
    /// Long conditions that the effects only name: after `if`, the name of this operand alone
    /// stands for the condition, and not for the number of the operand.
    pub conditions: BTreeMap<String, String>,
    /// What the effects do not say.
    pub missing: Vec<String>,
    /// What it calculates, in the words of the effects, such as `+` or `load8`, and
    /// `jump`. This leaves out calculations of addresses, and those for flags if it also
    /// does something else.
    pub operations: BTreeSet<&'static str>,
}

/// One effect of an instruction, as trees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    /// It happens only if none of these is 0.
    pub conditions: Vec<Node>,
    pub target: Target,
    pub value: Value,
    /// The width of `value`.
    width: u16,
}

/// What the target holds afterwards. A type of its own, so that nobody takes a value that
/// can be unknown for a known one. Only the lowest bits of a node are right: as many as the
/// target has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Known(Node),
    /// `value` if `condition` is not 0, and otherwise something that nobody knows.
    KnownIf {
        condition: Node,
        value: Node,
    },
    Unknown,
}

impl Value {
    /// The value, if it is known in every case.
    pub fn known(&self) -> Option<&Node> {
        match self {
            Self::Known(value) => Some(value),
            Self::KnownIf { .. } | Self::Unknown => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// `$rd` for an operand, or the name of a register.
    Register(String),
    Memory {
        address: Node,
        bits: u16,
    },
}

/// An effect that the notation cannot express.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unshown {
    /// The register that it changes, if that is known.
    pub register: Option<String>,
    pub reason: String,
}

/// What a form does with these raw values of its operands. Whatever is `None` can have
/// any value, and has the name of the operand.
pub fn actions(
    model: &TargetModel,
    form: usize,
    chosen: &[Option<u64>],
) -> Result<Vec<Result<Action, Unshown>>, String> {
    let context = Context::new(model.machine, model.abi, model.question_limit);
    let syntax = &model.syntax.forms[form];
    let resolved = resolve(&context, syntax, chosen)?.ok_or("no encoding is allowed")?;
    let writer = Writer {
        model,
        context: &context,
        operands: &syntax.operands,
    };
    let actions = resolved.effects.iter().map(|effect| {
        let action = writer.action(effect);
        action.map_err(|what| Unshown {
            register: match effect {
                Effect::WriteRegister { register, .. } => writer.register(register).ok(),
                Effect::WriteMemory { .. } => None,
            },
            reason: format!("{}: {what}", writer.target(effect)),
        })
    });
    Ok(actions.collect())
}

/// What a form does, for all operands.
pub fn meaning(model: &TargetModel, form: usize) -> Result<Meaning, String> {
    meaning_with(model, form, &mut BTreeMap::new())
}

/// What each form does. In all of them, a name in [`Meaning::conditions`] stands for the same
/// condition.
pub fn meanings(model: &TargetModel) -> Vec<Result<Meaning, String>> {
    let mut known = BTreeMap::new();
    let forms = 0..model.syntax.forms.len();
    forms
        .map(|form| meaning_with(model, form, &mut known))
        .collect()
}

/// `known` has the conditions of other forms. One with the same name that differs is written in
/// full.
fn meaning_with(
    model: &TargetModel,
    form: usize,
    known: &mut BTreeMap<String, String>,
) -> Result<Meaning, String> {
    let context = Context::new(model.machine, model.abi, model.question_limit);
    let syntax = &model.syntax.forms[form];
    let any = vec![None; syntax.operands.len()];
    let resolved = resolve(&context, syntax, &any)?;
    let Resolved {
        effects, undefined, ..
    } = resolved.ok_or("no encoding is allowed")?;
    let writer = Writer {
        model,
        context: &context,
        operands: &syntax.operands,
    };
    let mut meaning = Meaning {
        operands: writer.operand_texts(form),
        ..Meaning::default()
    };
    let mut for_flags = BTreeSet::new();
    let actions: Vec<_> = effects.iter().map(|effect| writer.action(effect)).collect();
    let named = writer.named_conditions(actions.iter().flatten());
    let named = named.into_iter().filter(|(name, condition)| {
        let text = condition.to_string();
        *known.entry(name.clone()).or_insert_with(|| text.clone()) == text
    });
    let named: Vec<_> = named.collect();
    let texts = named
        .iter()
        .map(|(name, node)| (name.clone(), node.to_string()));
    meaning.conditions = texts.collect();
    for (effect, action) in effects.iter().zip(actions) {
        match action.and_then(|action| shows(action, &named)) {
            Ok(Shows {
                text,
                operations,
                is_flag,
            }) => {
                meaning.effects.push(text);
                let all = if is_flag {
                    &mut for_flags
                } else {
                    &mut meaning.operations
                };
                all.extend(operations);
            }
            Err(what) => {
                let target = writer.target(effect);
                meaning.missing.push(format!("{target}: {what}"));
            }
        }
    }
    if meaning.operations.is_empty() {
        meaning.operations = for_flags;
    }
    let effect = &syntax.form.side_effects;
    let effect = effect.iter().map(|effect| format!("it also {effect}"));
    meaning.missing.extend(effect);
    let cases = undefined.iter();
    let cases = cases.map(|case| format!("the manual does not define it if {}", case.reason));
    meaning.missing.extend(cases);
    let slots = model.instructions[form].delay_slots;
    if slots > 0 {
        let text = format!("instructions after it that run before the jump: {slots}");
        meaning.missing.push(text);
    }
    Ok(meaning)
}

/// A calculation in the notation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Literal(i64),
    /// `$ra`, `r0` or `imm`.
    Name(String),
    Not(Box<Node>),
    Negate(Box<Node>),
    Binary(&'static str, Box<Node>, Box<Node>),
    Call(&'static str, Vec<Node>),
}

/// How tightly an operator of rule files binds.
fn precedence(operator: &str) -> usize {
    match operator {
        "||" => 0,
        "&&" => 1,
        "==" | "!=" | "<=" | ">=" | "<" | ">" => 2,
        "|" | "^" => 3,
        "&" => 4,
        "<<" | ">>" => 5,
        "+" | "-" => 6,
        _ => 7,
    }
}

impl Node {
    fn write(&self, f: &mut Formatter, outside: usize) -> fmt::Result {
        match self {
            Self::Literal(value) if (-4096..4096).contains(value) => write!(f, "{value}"),
            Self::Literal(value) if *value < 0 => write!(f, "-{:#x}", value.unsigned_abs()),
            Self::Literal(value) => write!(f, "{value:#x}"),
            Self::Name(name) => f.write_str(name),
            Self::Not(a) => {
                f.write_str("~")?;
                a.write(f, 8)
            }
            Self::Negate(a) => {
                f.write_str("-")?;
                a.write(f, 8)
            }
            Self::Binary(operator, a, b) => {
                let own = precedence(operator);
                let needs = own < outside;
                f.write_str(if needs { "(" } else { "" })?;
                // A comparison of comparisons would be hard to read.
                a.write(f, own + usize::from(own == 2))?;
                write!(f, " {operator} ")?;
                b.write(f, own + 1)?;
                f.write_str(if needs { ")" } else { "" })
            }
            Self::Call(name, arguments) => {
                write!(f, "{name}(")?;
                for (index, argument) in arguments.iter().enumerate() {
                    f.write_str(if index == 0 { "" } else { ", " })?;
                    argument.write(f, 0)?;
                }
                f.write_str(")")
            }
        }
    }
}

impl Node {
    fn has(&self, is_it: &dyn Fn(&Node) -> bool) -> bool {
        is_it(self)
            || match self {
                Self::Literal(_) | Self::Name(_) => false,
                Self::Not(a) | Self::Negate(a) => a.has(is_it),
                Self::Binary(_, a, b) => a.has(is_it) || b.has(is_it),
                Self::Call(_, arguments) => arguments.iter().any(|a| a.has(is_it)),
            }
    }

    fn operations(&self, found: &mut BTreeSet<&'static str>) {
        match self {
            Self::Literal(_) | Self::Name(_) => {}
            Self::Not(a) => {
                found.insert("~");
                a.operations(found);
            }
            Self::Negate(a) => {
                found.insert("-");
                a.operations(found);
            }
            Self::Binary(operator, a, b) => {
                found.insert(operator);
                a.operations(found);
                b.operations(found);
            }
            Self::Call(name, arguments) => {
                found.insert(name);
                if !name.starts_with("load") {
                    arguments.iter().for_each(|a| a.operations(found));
                }
            }
        }
    }
}

impl Display for Node {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        self.write(f, 0)
    }
}

/// A node for a value with fewer bits. The lowest `width` bits of the 64 are always
/// right.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Shown {
    node: Node,
    width: u16,
    /// The other bits are 0.
    is_unsigned: bool,
    /// The other bits are copies of the highest one.
    is_signed: bool,
}

/// What the notation has no words for.
type Missing = String;

impl Shown {
    fn new(node: Node, width: u16, is_unsigned: bool, is_signed: bool) -> Self {
        let is_whole = width == 64;
        Self {
            node,
            width,
            is_unsigned: is_unsigned && !is_whole,
            is_signed: is_signed || is_whole,
        }
    }

    /// Only the lowest bits are right.
    fn low(node: Node, width: u16) -> Self {
        Self::new(node, width, false, false)
    }

    /// 0 or 1.
    fn bit(node: Node) -> Self {
        Self::new(node, 1, true, false)
    }

    fn literal(value: BitWord) -> Self {
        let BitWord { value, width } = value;
        let is_negative = value >> (width - 1) == 1;
        let signed = (value | if is_negative { !bit_mask(width) } else { 0 }) as i64;
        // Masks are easier to read without a sign.
        match is_negative && (signed < -4096 || width == 1) && width < 64 {
            true => Self::new(Node::Literal(value as i64), width, true, false),
            false => Self::new(Node::Literal(signed), width, !is_negative, true),
        }
    }

    fn as_unsigned(&self) -> Result<Node, Missing> {
        match self {
            Self {
                node: Node::Literal(value),
                width: ..64,
                ..
            } => Ok(Node::Literal(
                (*value as u128 & bit_mask(self.width)) as i64,
            )),
            Self {
                is_unsigned: true, ..
            } => Ok(self.node.clone()),
            Self { width: 64, .. } => Err("an unsigned number with 64 bits".into()),
            _ => Ok(extended("zext", self)),
        }
    }

    fn as_signed(&self) -> Node {
        match self.node {
            Node::Literal(value) => {
                let unused = 64 - u32::from(self.width);
                Node::Literal(value << unused >> unused)
            }
            _ if self.is_signed => self.node.clone(),
            _ => extended("sext", self),
        }
    }
}

fn extended(name: &'static str, shown: &Shown) -> Node {
    let width = Node::Literal(shown.width.into());
    // Extending other bits before changes nothing.
    let inner = match &shown.node {
        Node::Call("sext" | "zext", arguments) if matches!(arguments[1], Node::Literal(bits) if bits >= shown.width.into()) => {
            arguments[0].clone()
        }
        node => node.clone(),
    };
    Node::Call(name, vec![inner, width])
}

/// Leaves out what does nothing.
fn binary(operator: &'static str, a: Node, b: Node) -> Node {
    match (operator, a, b) {
        ("+" | "-" | "|" | "^" | "<<" | ">>", a, Node::Literal(0)) => a,
        ("+" | "|" | "^", Node::Literal(0), b) => b,
        ("-", Node::Literal(0), b) => Node::Negate(b.into()),
        ("-", a, Node::Negate(b)) => Node::Binary("+", a.into(), b),
        ("-", a, Node::Literal(b)) if (-4096..0).contains(&b) => {
            Node::Binary("+", a.into(), Node::Literal(-b).into())
        }
        ("+", a, Node::Literal(b)) if (-4096..0).contains(&b) => {
            Node::Binary("-", a.into(), Node::Literal(-b).into())
        }
        (operator, a, b) => Node::Binary(operator, a.into(), b.into()),
    }
}

fn select(condition: Node, a: Node, b: Node) -> Node {
    match a == b {
        true => a,
        false => Node::Call("select", vec![condition, a, b]),
    }
}

/// An effect.
struct Shows {
    text: String,
    operations: BTreeSet<&'static str>,
    /// Whether it only changes a flag.
    is_flag: bool,
}

/// `named` has the conditions that a name of an operand stands for.
fn shows(action: Action, named: &[(String, Node)]) -> Result<Shows, Missing> {
    let Action {
        conditions,
        target,
        value,
        width,
    } = action;
    let name_of = |part: &Node| {
        let named = named.iter().find(|(_, condition)| condition == part);
        named.map(|(name, _)| name.clone())
    };
    let conditions = conditions.iter().map(|part| match name_of(part) {
        Some(name) => name,
        // `&&` binds tighter only than `||`.
        None if matches!(part, Node::Binary("||", ..)) => format!("({part})"),
        None => part.to_string(),
    });
    let mut condition = conditions.collect::<Vec<_>>().join(" && ");
    if !condition.is_empty() {
        condition = format!("if {condition}: ");
    }
    let mut operations = BTreeSet::new();
    if target == Target::Register("pc".into()) {
        operations.insert("jump");
    } else {
        match &value {
            Value::Known(value) => value.operations(&mut operations),
            Value::KnownIf { condition, value } => {
                condition.operations(&mut operations);
                value.operations(&mut operations);
            }
            Value::Unknown => {}
        }
    }
    let is_flag = matches!(target, Target::Register(_)) && width == 1;
    let action = match target {
        Target::Register(name) => match value {
            Value::Known(value) => format!("{name} = {value}"),
            Value::KnownIf {
                condition: is_known,
                value,
            } => {
                let is_known = name_of(&is_known).unwrap_or_else(|| is_known.to_string());
                let text = format!("if {is_known}: {name} = {value}, otherwise {name} is unknown");
                // So nobody mixes up the two conditions.
                match condition.is_empty() {
                    true => text,
                    false => format!("({text})"),
                }
            }
            Value::Unknown => format!("{name} is unknown"),
        },
        Target::Memory { address, bits } => {
            let store = match bits {
                8 => "store8",
                16 => "store16",
                _ => "store32",
            };
            operations.insert(store);
            let value = value.known().ok_or("it stores an unknown value")?;
            format!("{store}({address}, {value})")
        }
    };
    Ok(Shows {
        text: format!("{condition}{action}"),
        operations,
        is_flag,
    })
}

struct Writer<'a> {
    model: &'a TargetModel<'a>,
    context: &'a Context<'a>,
    operands: &'a [ResolvedOperand<'a>],
}

impl Writer<'_> {
    /// One line for each operand, and for each pair of registers that must differ.
    fn operand_texts(&self, form: usize) -> Vec<String> {
        let facts = &self.model.instructions[form];
        let syntax = &self.model.syntax.forms[form];
        let texts = self.operands.iter().zip(&facts.operands).enumerate().map(
            |(index, (resolved, facts))| {
                let operand = &resolved.operand;
                let mut text = match &operand.kind {
                    OperandKind::Register => {
                        let names = self.model.named(&facts.registers);
                        format!("${}: {names}, {}", operand.name, facts.access)
                    }
                    OperandKind::RegisterList => {
                        let names = self.model.named(&facts.registers);
                        format!(
                            "{}: a set of registers with the bits {names}, which no rule can write",
                            operand.name
                        )
                    }
                    OperandKind::Names(names) => {
                        let is_allowed = is_allowed(syntax, index);
                        let names = names
                            .iter()
                            .filter(|(value, _)| is_allowed((*value).into()));
                        let names = names.map(|(value, name)| (i64::from(*value), name.as_str()));
                        format!(
                            "{}: one of {}",
                            operand.name,
                            named_numbers(names.collect())
                        )
                    }
                    _ => format!(
                        "{}: {}",
                        operand.name,
                        numbers(resolved, is_allowed(syntax, index))
                    ),
                };
                let addresses = self.addresses(form, index);
                if !addresses.is_empty() {
                    text += &format!(", or {}", addresses.join(", "));
                }
                text
            },
        );
        let distinct = &self.model.syntax.forms[form].distinct;
        let distinct = distinct.iter().map(|pair| {
            let [a, b] = pair.map(|index| &self.operands[index].operand.name);
            format!("${a} and ${b} must be different registers")
        });
        texts.chain(distinct).collect()
    }

    /// What a rule can write for an operand instead of a number, so that the linker fills
    /// it in.
    fn addresses(&self, form: usize, operand: usize) -> Vec<String> {
        let relocations = &self.model.instructions[form].operands[operand].relocations;
        let mut texts = vec![];
        for index in relocations {
            let text = match &self.model.abi.elf.relocations[*index].operator {
                Some(operator) => format!("reloc(\"{operator}\", @s)"),
                None => "@s".into(),
            };
            // Several relocations can have the same operator.
            if !texts.contains(&text) {
                texts.push(text);
            }
        }
        if pool_address(self.model, form, operand).is_some() {
            texts.extend(["pool(c)".into(), "pool(@s)".into()]);
        }
        texts
    }

    fn action(&self, effect: &Effect) -> Result<Action, Missing> {
        let (Effect::WriteRegister { guard, .. } | Effect::WriteMemory { guard, .. }) = effect;
        let mut known = vec![];
        split(guard, &mut known);
        let mut conditions = vec![];
        for part in &known {
            if constant_value(part).is_none() && !self.is_ignored(part, effect) {
                conditions.push(self.show(part, &[])?.as_unsigned()?);
            }
        }
        let known = &known[..];
        let (target, value, width) = match effect {
            Effect::WriteRegister {
                register, value, ..
            } => {
                let target = Target::Register(self.register(register)?);
                let width = value.width().ok_or("a value without a width")?;
                let value = match value {
                    RegisterValue::Known(value) => Value::Known(self.show(value, known)?.node),
                    RegisterValue::KnownIf { condition, .. } if is_bool(condition, false) => {
                        Value::Unknown
                    }
                    RegisterValue::KnownIf { condition, value } => {
                        // The value means something only then.
                        let mut known = known.to_vec();
                        split(condition, &mut known);
                        Value::KnownIf {
                            condition: self.show(condition, &[])?.as_unsigned()?,
                            value: self.show(value, &known)?.node,
                        }
                    }
                };
                (target, value, width)
            }
            Effect::WriteMemory {
                address,
                value,
                width,
                ..
            } => {
                let address = self.show(address, known)?.node;
                let shown = self.show(value, known)?;
                let bits = access(*width)?;
                let target = Target::Memory { address, bits };
                (target, Value::Known(shown.node), shown.width)
            }
        };
        Ok(Action {
            conditions,
            target,
            value,
            width,
        })
    }

    /// The conditions that depend on an operand with names, such as `eq`, in a long calculation
    /// that lists its cases, each with the name of this operand. No other condition of the form
    /// uses the operand, so its name alone says everything.
    fn named_conditions<'n>(
        &self,
        actions: impl Iterator<Item = &'n Action>,
    ) -> Vec<(String, Node)> {
        // Also those under which a value is known: they follow an `if` too.
        let conditions = actions.flat_map(|action| {
            let is_known = match &action.value {
                Value::KnownIf { condition, .. } => Some(condition),
                Value::Known(_) | Value::Unknown => None,
            };
            action.conditions.iter().chain(is_known)
        });
        let all: Vec<_> = conditions.collect();
        let mut named: Vec<(String, Node)> = vec![];
        for resolved in self.operands {
            let operand = &resolved.operand;
            let name = Node::Name(operand.name.clone());
            let mut uses = all.iter().filter(|part| part.has(&|node| *node == name));
            let Some(first) = uses.next() else {
                continue;
            };
            let is_long = first.has(&|node| matches!(node, Node::Call("select", _)));
            let is_new = named.iter().all(|(_, known)| known != *first);
            if matches!(operand.kind, OperandKind::Names(_))
                && is_long
                && is_new
                && uses.all(|other| other == first)
            {
                named.push((operand.name.clone(), (*first).clone()));
            }
        }
        named
    }

    /// Whether `condition` only says that a register is not one that never changes. A
    /// write to such a register does nothing anyway.
    fn is_ignored(&self, condition: &Expr, effect: &Effect) -> bool {
        let (Expr::Not(inner), Effect::WriteRegister { register, .. }) = (condition, effect) else {
            return false;
        };
        let Expr::Equal(a, b) = &**inner else {
            return false;
        };
        let mut constants = self.model.abi.registers.constants.iter();
        **a == *register
            && constants.any(|(known, _)| constant_value(b) == constant_value(&number(*known)))
    }

    /// What an effect changes, if the rest cannot be shown.
    fn target(&self, effect: &Effect) -> String {
        match effect {
            Effect::WriteRegister { register, .. } => {
                let name = self.register(register);
                name.map_or("the new value of a register".into(), |name| {
                    format!("the new value of `{name}`")
                })
            }
            Effect::WriteMemory { .. } => "a store".into(),
        }
    }

    fn register(&self, selector: &Expr) -> Result<String, Missing> {
        if let Some(index) = self.context.as_operand(selector) {
            return Ok(format!("${}", self.operands[index].operand.name));
        }
        let mut known = self.model.machine.isa.registers.iter();
        let pc = self.model.machine.isa.pc;
        let is_it = |register: &&ArchitecturalRegister| {
            constant_value(selector) == constant_value(&number(**register))
        };
        match known.find(is_it) {
            _ if is_it(&&pc) => Ok("pc".into()),
            Some(register) => match self.model.abi.registers.get(*register) {
                Some(role) => Ok(role.name.clone()),
                None => Err("a register without a name".into()),
            },
            None => Err("a register whose number is calculated".into()),
        }
    }

    /// `known` has conditions that hold here.
    fn show(&self, expr: &Expr, known: &[Expr]) -> Result<Shown, Missing> {
        let width = expr.expr_width().ok_or("a value without a width")?;
        if width > 64 {
            return Err("a value with more than 64 bits".into());
        }
        if let Some(shown) = self.rotated(expr, width) {
            return Ok(shown);
        }
        if let Some(index) = self.context.as_operand(expr) {
            return self.fields(index, 0, width, known);
        }
        let show = |expr: &Expr| self.show(expr, known);
        let both = |a: &Expr, b: &Expr| -> Result<_, Missing> { Ok((show(a)?, show(b)?)) };
        let simple = |operator, a: &Expr, b: &Expr| {
            let (a, b) = both(a, b)?;
            Ok(Shown::low(binary(operator, a.node, b.node), width))
        };
        match expr {
            Expr::Const { value, width } => Ok(Shown::literal(BitWord::new(*value, *width))),
            Expr::Operand(_) | Expr::DerivedValue(_) => Err("a field of the encoding".into()),
            Expr::ReadRegister { register, .. } => {
                let name = Node::Name(self.register(register)?);
                if name == Node::Name("pc".into()) {
                    let offset = Node::Literal(self.model.machine.pc_read_offset.into());
                    return Ok(Shown::low(binary("+", name, offset), width));
                }
                Ok(Shown::new(name, width, width == 1, width == 32))
            }
            Expr::ReadMemory { address, .. } => {
                let name = match access(width)? {
                    8 => "load8",
                    16 => "load16",
                    _ => "load32",
                };
                let load = Node::Call(name, vec![show(address)?.node]);
                Ok(Shown::new(load, width, width < 32, width == 32))
            }
            Expr::Add(a, b) => simple("+", a, b),
            Expr::Sub(a, b) => simple("-", a, b),
            Expr::Mul(a, b) => simple("*", a, b),
            Expr::And(a, b) if width == 1 => self.connected("&&", a, b, known),
            Expr::Or(a, b) if width == 1 => self.connected("||", a, b, known),
            Expr::Xor(a, b) if width == 1 => self.compared("!=", a, b, known),
            Expr::And(a, b) => {
                let (a, b) = both(a, b)?;
                let is_unsigned = a.is_unsigned || b.is_unsigned;
                let is_signed = a.is_signed && b.is_signed;
                let node = binary("&", a.node, b.node);
                Ok(Shown::new(node, width, is_unsigned, is_signed))
            }
            Expr::Or(a, b) | Expr::Xor(a, b) => {
                let operator = if matches!(expr, Expr::Or(..)) {
                    "|"
                } else {
                    "^"
                };
                let (a, b) = both(a, b)?;
                let is_unsigned = a.is_unsigned && b.is_unsigned;
                let is_signed = a.is_signed && b.is_signed;
                let node = binary(operator, a.node, b.node);
                Ok(Shown::new(node, width, is_unsigned, is_signed))
            }
            Expr::Not(a) if width == 1 => self.negated(a, known),
            Expr::Not(a) => {
                let a = show(a)?;
                Ok(Shown::new(
                    Node::Not(a.node.into()),
                    width,
                    false,
                    a.is_signed,
                ))
            }
            Expr::ShiftLeft(a, b) => {
                let (a, b) = both(a, b)?;
                Ok(self.shifted_left(a.node, b.as_unsigned()?, width))
            }
            Expr::LogicalShiftRight(a, b) => {
                let (a, b) = both(a, b)?;
                let node = binary(">>", a.as_unsigned()?, b.as_unsigned()?);
                Ok(Shown::new(node, width, true, false))
            }
            Expr::ArithmeticShiftRight(a, b) => {
                let (a, b) = both(a, b)?;
                let node = binary(">>", a.as_signed(), b.as_unsigned()?);
                Ok(Shown::new(node, width, false, true))
            }
            Expr::RotateRight(a, b) => self.operation("rotr", both(a, b)?, width),
            Expr::UnsignedDivide(a, b) => self.operation("divu", both(a, b)?, width),
            Expr::UnsignedRemainder(a, b) => self.operation("remu", both(a, b)?, width),
            Expr::CountOnes(a) => {
                let count = Node::Call("ctpop", vec![show(a)?.as_unsigned()?]);
                match width {
                    ..7 => Ok(Shown::low(count, width)),
                    7..=32 => Ok(Shown::new(count, width, true, true)),
                    _ => Err(format!("a count of ones in {width} bits")),
                }
            }
            Expr::Equal(a, b) => self.compared("==", a, b, known),
            Expr::UnsignedLessThan(a, b) => {
                let (a, b) = both(a, b)?;
                let node = binary("<", a.as_unsigned()?, b.as_unsigned()?);
                Ok(Shown::bit(node))
            }
            Expr::SignedLessThan(a, b) => {
                let (a, b) = both(a, b)?;
                Ok(Shown::bit(binary("<", a.as_signed(), b.as_signed())))
            }
            Expr::Extract { value, high, low } => {
                if let Some(index) = self.context.as_operand(value) {
                    return self.fields(index, *low, width, known);
                }
                Ok(extracted(show(value)?, *high, *low))
            }
            Expr::Concat(parts) => {
                let parts = self.merged(parts);
                let mut parts = parts.iter();
                let first = show(parts.next().ok_or("nothing")?)?;
                parts.try_fold(first, |high, low| self.joined(&high, &show(low)?))
            }
            Expr::ZeroExtend { value, .. } => {
                let value = show(value)?;
                let is_positive = value.width < width;
                Ok(Shown::new(value.as_unsigned()?, width, true, is_positive))
            }
            Expr::SignExtend { value, .. } => {
                let value = show(value)?;
                let is_small = value.is_unsigned && value.is_signed;
                Ok(Shown::new(value.as_signed(), width, is_small, true))
            }
            Expr::AddCarryOut {
                lhs,
                rhs,
                carry_in,
                width: bits,
            } => {
                let sum = self.sum(["+", "+"], [lhs, rhs, carry_in], known, false)?;
                Ok(Shown::bit(binary(">>", sum, Node::Literal((*bits).into()))))
            }
            Expr::SubCarryOut {
                lhs,
                rhs,
                borrow_in,
                ..
            } => {
                if constant_value(borrow_in).is_some_and(|borrow| borrow.value == 0) {
                    let (a, b) = both(lhs, rhs)?;
                    let node = binary(">=", a.as_unsigned()?, b.as_unsigned()?);
                    return Ok(Shown::bit(node));
                }
                let sum = self.sum(["-", "-"], [lhs, rhs, borrow_in], known, false)?;
                Ok(Shown::bit(binary(">=", sum, Node::Literal(0))))
            }
            Expr::AddOverflow {
                lhs,
                rhs,
                carry_in: flag,
                width: bits,
            }
            | Expr::SubOverflow {
                lhs,
                rhs,
                borrow_in: flag,
                width: bits,
            } => {
                let signs = match expr {
                    Expr::AddOverflow { .. } => ["+", "+"],
                    _ => ["-", "-"],
                };
                let sum = self.sum(signs, [lhs, rhs, flag], known, true)?;
                let cut = Shown::low(sum.clone(), *bits).as_signed();
                Ok(Shown::bit(binary("!=", sum, cut)))
            }
            Expr::Select {
                condition,
                when_true,
                when_false,
            } => self.selected(condition, when_true, when_false, known),
        }
    }

    fn selected(
        &self,
        condition: &Expr,
        when_true: &Expr,
        when_false: &Expr,
        known: &[Expr],
    ) -> Result<Shown, Missing> {
        // A register that never changes has its value anyway.
        if let Expr::Equal(selector, named) = condition
            && let Some(value) = constant_value(when_true)
        {
            let constants = &self.model.abi.registers.constants;
            let is_it = |(register, constant): &&(ArchitecturalRegister, u32)| {
                constant_value(named) == constant_value(&number(*register))
                    && u128::from(*constant) & bit_mask(value.width) == value.value
            };
            if constants.iter().any(|constant| is_it(&constant)) && reads(when_false, selector) {
                return self.show(when_false, known);
            }
        }
        let opposite = negate(condition.clone());
        if known.contains(condition) {
            return self.show(when_true, known);
        }
        if known.contains(&opposite) {
            return self.show(when_false, known);
        }
        let width = when_true.expr_width().unwrap_or_default();
        if let Some(sum) = self.signed_sum(condition, when_true, when_false, known) {
            return sum.map(|sum| Shown::low(sum, width));
        }
        let under = |condition: &Expr, arm: &Expr| {
            self.show(arm, &[known, std::slice::from_ref(condition)].concat())
        };
        let a = under(condition, when_true)?;
        let b = under(&opposite, when_false)?;
        let condition = self.show(condition, known)?.as_unsigned()?;
        let is_unsigned = a.is_unsigned && b.is_unsigned;
        let is_signed = a.is_signed && b.is_signed;
        let one = |shown: &Shown| shown.is_unsigned && shown.node == Node::Literal(1);
        let zero = |shown: &Shown| shown.is_unsigned && shown.node == Node::Literal(0);
        let node = match one(&a) && zero(&b) {
            true => condition,
            false => select(condition, a.node, b.node),
        };
        Ok(Shown::new(node, width, is_unsigned, is_signed))
    }

    /// Recognizes the sum with an operand whose sign has a field of its own.
    fn signed_sum(
        &self,
        condition: &Expr,
        when_true: &Expr,
        when_false: &Expr,
        known: &[Expr],
    ) -> Option<Result<Node, Missing>> {
        let (Expr::Extract { value, .. }, Expr::Add(a, added), Expr::Sub(b, subtracted)) =
            (condition, when_true, when_false)
        else {
            return None;
        };
        let resolved = &self.operands[self.context.as_operand(value)?];
        let is_split = resolved.operand.kind == OperandKind::SignMagnitude;
        if !is_split || a != b || added != subtracted {
            return None;
        }
        let name = Node::Name(resolved.operand.name.clone());
        let magnitude = self.show(added, std::slice::from_ref(condition)).ok()?.node;
        let is_all = match &magnitude {
            Node::Call("zext", arguments) => {
                let rest = resolved.bits.len() - resolved.first_width;
                let bits = rest as i64 + i64::from(resolved.operand.low_zeros);
                arguments[0] == name && arguments[1] == Node::Literal(bits)
            }
            magnitude => *magnitude == name,
        };
        let sum = |a: Shown| binary("+", a.node, name);
        is_all.then(|| self.show(a, known).map(sum))
    }

    fn connected(
        &self,
        operator: &'static str,
        a: &Expr,
        b: &Expr,
        known: &[Expr],
    ) -> Result<Shown, Missing> {
        let [a, b] = [a, b].map(|part| self.show(part, known).and_then(|part| part.as_unsigned()));
        Ok(Shown::bit(binary(operator, a?, b?)))
    }

    fn negated(&self, expr: &Expr, known: &[Expr]) -> Result<Shown, Missing> {
        if let Expr::Equal(a, b) = expr {
            return self.compared("!=", a, b, known);
        }
        Ok(Shown::bit(match self.show(expr, known)?.as_unsigned()? {
            Node::Binary("<", a, b) => Node::Binary(">=", a, b),
            Node::Binary(">=", a, b) => Node::Binary("<", a, b),
            Node::Binary("!=", a, b) => Node::Binary("==", a, b),
            Node::Binary("==", a, b) => Node::Binary("!=", a, b),
            node => binary("==", node, Node::Literal(0)),
        }))
    }

    /// Both sides need the same kind of number. The one that needs less text is taken.
    fn compared(
        &self,
        operator: &'static str,
        a: &Expr,
        b: &Expr,
        known: &[Expr],
    ) -> Result<Shown, Missing> {
        let is_register = |expr: &Expr| {
            let index = self.context.as_operand(expr);
            index.is_some_and(|index| self.operands[index].operand.kind == OperandKind::Register)
        };
        if is_register(a) || is_register(b) {
            let names = [Node::Name(self.register(a)?), Node::Name(self.register(b)?)];
            let is_same = Node::Call("is", names.into());
            return Ok(Shown::bit(match operator {
                "==" => is_same,
                _ => binary("==", is_same, Node::Literal(0)),
            }));
        }
        let (a, b) = (self.show(a, known)?, self.show(b, known)?);
        let missing = |kind: fn(&Shown) -> bool| {
            let parts = [&a, &b].into_iter();
            let parts = parts.filter(|part| !matches!(part.node, Node::Literal(_)));
            parts.filter(|part| !kind(part)).count()
        };
        let node = match missing(|s| s.is_unsigned) <= missing(|s| s.is_signed) {
            true => binary(operator, a.as_unsigned()?, b.as_unsigned()?),
            false => binary(operator, a.as_signed(), b.as_signed()),
        };
        Ok(Shown::bit(node))
    }

    /// The exact sum of two numbers and a flag.
    fn sum(
        &self,
        operators: [&'static str; 2],
        parts: [&Expr; 3],
        known: &[Expr],
        is_signed: bool,
    ) -> Result<Node, Missing> {
        let [a, b, flag] = parts.map(|part| self.show(part, known));
        let (a, b, flag) = (a?, b?, flag?);
        if a.width > 62 {
            return Err("the carry of a sum with 64 bits".into());
        }
        let number = |part: &Shown| match is_signed {
            true => Ok(part.as_signed()),
            false => part.as_unsigned(),
        };
        let sum = binary(operators[0], number(&a)?, number(&b)?);
        Ok(binary(operators[1], sum, flag.as_unsigned()?))
    }

    /// An operation of rule files on 32 bits.
    fn operation(
        &self,
        name: &'static str,
        (a, b): (Shown, Shown),
        width: u16,
    ) -> Result<Shown, Missing> {
        if width != 32 {
            return Err(format!("`{name}` of {width} bits"));
        }
        let call = Node::Call(name, vec![a.node, b.node]);
        Ok(Shown::new(call, width, false, true))
    }

    /// `width` bits of an operand's fields, from bit `low` up, as a part of the number
    /// that a rule writes.
    fn fields(&self, index: usize, low: u16, width: u16, known: &[Expr]) -> Result<Shown, Missing> {
        let resolved = &self.operands[index];
        let operand = &resolved.operand;
        let name = Node::Name(operand.name.clone());
        let all = resolved.bits.len() as u16;
        let zeros = i64::from(operand.low_zeros);
        let part = |number: Node, is_signed: bool| {
            let fields = binary(">>", number, Node::Literal(zeros));
            let fields = Shown::new(fields, all, !is_signed, is_signed);
            match width == all {
                true => fields,
                false => extracted(fields, low + width - 1, low),
            }
        };
        match operand.kind {
            OperandKind::Register => {
                let name = &operand.name;
                Err(format!("it depends on which register `${name}` is"))
            }
            OperandKind::Immediate { signed } => Ok(part(name, signed)),
            OperandKind::PcRelative { offset } => {
                Ok(part(binary("-", name, Node::Literal(offset.into())), true))
            }
            OperandKind::RegisterList
            | OperandKind::Names(_)
            | OperandKind::ExplicitRotation { .. } => {
                let fields = Shown::new(name, all, true, false);
                Ok(match width == all {
                    true => fields,
                    false => extracted(fields, low + width - 1, low),
                })
            }
            OperandKind::OnesElsewhere => {
                let fields = binary(">>", name, Node::Literal(zeros));
                Ok(extracted(Shown::low(fields, all), low + width - 1, low))
            }
            OperandKind::SignMagnitude => {
                let rest = all - resolved.first_width as u16;
                let is_positive = binary(">=", name.clone(), Node::Literal(0));
                if (low, width) == (rest, all - rest) {
                    return Ok(Shown::bit(is_positive));
                }
                if low != 0 || width != rest {
                    return Err(format!("a part of the encoding of `{}`", operand.name));
                }
                // The sign is the first field, and often known.
                let sign = |expr: &Expr| match expr {
                    Expr::Extract { value, low, .. } => {
                        *low == rest && self.context.as_operand(value) == Some(index)
                    }
                    _ => false,
                };
                let is_known = known.iter().find_map(|condition| match condition {
                    Expr::Not(inner) => sign(inner).then_some(false),
                    condition => sign(condition).then_some(true),
                });
                let minus = Node::Negate(name.clone().into());
                let magnitude = match is_known {
                    Some(true) => name,
                    Some(false) => minus,
                    None => select(is_positive, name, minus),
                };
                let node = binary(">>", magnitude, Node::Literal(zeros));
                // The number that subtracts 0 has other high bits.
                Ok(Shown::low(node, width))
            }
            OperandKind::Rotated { .. } => {
                Err(format!("a part of the encoding of `{}`", operand.name))
            }
        }
    }

    /// The parts of a concatenation, where neighbors in the same operand are one part.
    fn merged(&self, parts: &[Expr]) -> Vec<Expr> {
        let mut merged: Vec<Expr> = vec![];
        for part in parts {
            if let Expr::Extract { value, high, low } = part
                && self.context.as_operand(value).is_some()
                && let Some(Expr::Extract {
                    value: before,
                    low: end,
                    ..
                }) = merged.last_mut()
                && before == value
                && *end == high + 1
            {
                *end = *low;
                continue;
            }
            merged.push(part.clone());
        }
        merged
    }

    /// `expr` with this value for the only operand that it uses.
    fn replaced(&self, expr: &Expr, value: &Expr) -> Expr {
        match self.context.as_operand(expr) {
            Some(_) => value.clone(),
            None => expr
                .clone()
                .map_children(|child| self.replaced(&child, value)),
        }
    }

    /// Whether the lowest bits of a number are 0, because no encoding has others.
    fn has_zeros(&self, number: &Node, zeros: i64) -> bool {
        match number {
            Node::Name(name) => self.operands.iter().any(|resolved| {
                let operand = &resolved.operand;
                let has_zeros =
                    !matches!(operand.kind, OperandKind::PcRelative { offset } if offset != 0);
                operand.name == *name && i64::from(operand.low_zeros) == zeros && has_zeros
            }),
            Node::Negate(inner) => self.has_zeros(inner, zeros),
            Node::Binary("-", name, offset) => {
                let is_distance = |resolved: &ResolvedOperand| {
                    let operand = &resolved.operand;
                    let OperandKind::PcRelative { offset: known } = operand.kind else {
                        return false;
                    };
                    **name == Node::Name(operand.name.clone())
                        && **offset == Node::Literal(known.into())
                        && i64::from(operand.low_zeros) == zeros
                };
                self.operands.iter().any(is_distance)
            }
            _ => false,
        }
    }

    fn shifted_left(&self, a: Node, distance: Node, width: u16) -> Shown {
        Shown::low(
            match (&a, &distance) {
                (Node::Binary(">>", inner, zeros), Node::Literal(wanted))
                    if **zeros == distance && self.has_zeros(inner, *wanted) =>
                {
                    (**inner).clone()
                }
                _ => binary("<<", a, distance),
            },
            width,
        )
    }

    fn joined(&self, high: &Shown, low: &Shown) -> Result<Shown, Missing> {
        let width = high.width + low.width;
        if high.node == Node::Literal(0) {
            return Ok(Shown::new(low.as_unsigned()?, width, true, true));
        }
        let distance = Node::Literal(low.width.into());
        let moved = self.shifted_left(high.node.clone(), distance, width);
        let node = binary("|", moved.node, low.as_unsigned()?);
        Ok(Shown::new(node, width, high.is_unsigned, high.is_signed))
    }

    /// Recognizes the value of a rotated operand, and whether it is rotated at all, by
    /// trying all of its encodings.
    fn rotated(&self, expr: &Expr, width: u16) -> Option<Shown> {
        let mut used = vec![];
        let mut reads_more = false;
        visit(expr, &mut |part| match self.context.as_operand(part) {
            Some(index) => used.push(index),
            None => reads_more |= matches!(part, Expr::ReadMemory { .. }),
        });
        let first = *used.first()?;
        let operand = &self.operands[first];
        let OperandKind::Rotated { signed, .. } = operand.operand.kind else {
            return None;
        };
        let bits = operand.bits.len();
        if reads_more || used.iter().any(|index| *index != first) || ![1, 32].contains(&width) {
            return None;
        }
        // A read of any other register is an error here, and so no match.
        let is_always = |expected: &dyn Fn(i64) -> u128| {
            (0..1u64 << bits).all(|raw| {
                let Ok(value) = operand.decode(raw) else {
                    return true;
                };
                let given = self.replaced(expr, &constant(raw.into(), bits as u16));
                evaluate(&given, &MachineState::default())
                    .is_ok_and(|given| given.value == expected(value))
            })
        };
        let name = Node::Name(operand.operand.name.clone());
        let value = Shown::new(name, 32, !signed, signed);
        if width == 32 {
            return is_always(&|value| u128::from(value as u32)).then_some(value);
        }
        // A number that fits without a rotation always has none.
        let limit = 1i64 << (bits - operand.first_width);
        let is_small = |value: i64| u128::from(i64::from(value as u32) < limit);
        let value = value.as_unsigned().ok()?;
        for (operator, holds) in [("<", 1), (">=", 0)] {
            if is_always(&|value| u128::from(is_small(value) == holds)) {
                let node = binary(operator, value, Node::Literal(limit));
                return Some(Shown::bit(node));
            }
        }
        None
    }
}

/// The conditions that must all hold for `guard`.
fn split(guard: &Expr, parts: &mut Vec<Expr>) {
    match guard {
        Expr::And(a, b) => [a, b].iter().for_each(|part| split(part, parts)),
        _ => parts.push(guard.clone()),
    }
}

/// Whether `expr` is the value of this register, apart from other registers that never
/// change.
fn reads(expr: &Expr, selector: &Expr) -> bool {
    match expr {
        Expr::ReadRegister { register, .. } => **register == *selector,
        Expr::Select {
            condition,
            when_false,
            ..
        } => {
            matches!(&**condition, Expr::Equal(a, _) if **a == *selector)
                && reads(when_false, selector)
        }
        _ => false,
    }
}

/// A name of an operand as in a rule.
fn written(name: &str) -> String {
    let is_word = |c: char| c.is_ascii_lowercase() || c == '_';
    match !name.is_empty() && name.chars().all(is_word) {
        true => name.into(),
        false => format!("\"{name}\""),
    }
}

/// Names with their numbers. At least three names that only differ in a number, and whose own
/// numbers have a formula, are one range.
fn named_numbers(mut left: Vec<(i64, &str)>) -> String {
    const FEWEST: i64 = 3;
    let mut texts = vec![];
    while let Some(&(value, name)) = left.first() {
        let ranges = numbered(name).and_then(|(before, first, after)| {
            let value_of = |number: i64| {
                let wanted = format!("{before}{number}{after}");
                let found = left.iter().find(|(_, name)| *name == wanted);
                found.map(|(value, _)| *value)
            };
            let step = value_of(first + 1)? - value;
            let fits = |number: &i64| value_of(*number) == Some(value + step * (number - first));
            let last = (first + 1..).take_while(fits).last()?;
            (last - first + 1 >= FEWEST).then_some((before, first..=last, after, step))
        });
        let Some((before, numbers, after, step)) = ranges else {
            texts.push(format!("{} ({value})", written(name)));
            left.remove(0);
            continue;
        };
        let (first, last) = (*numbers.start(), *numbers.end());
        let product = match step {
            1 => "N".into(),
            _ => format!("{step}*N"),
        };
        let formula = match value - step * first {
            0 => product,
            more @ 1.. => format!("{product} + {more}"),
            less => format!("{product} - {}", -less),
        };
        texts.push(format!(
            "\"{before}N{after}\" for N = {first}..{last} ({formula})"
        ));
        let names: Vec<_> = numbers.map(|n| format!("{before}{n}{after}")).collect();
        left.retain(|(_, name)| !names.iter().any(|known| known == name));
    }
    texts.join(", ")
}

/// The last number in a name, and what is around it. None if `N` could not stand for it.
fn numbered(name: &str) -> Option<(&str, i64, &str)> {
    let end = name.rfind(|c: char| c.is_ascii_digit())? + 1;
    let digits = name[..end]
        .trim_end_matches(|c: char| c.is_ascii_digit())
        .len();
    let (before, number, after) = (&name[..digits], &name[digits..end], &name[end..]);
    let value: i64 = number.parse().ok()?;
    // Not `01`, which the formula would write as `1`.
    let is_plain = value.to_string() == number && !name.contains('N');
    is_plain.then_some((before, value, after))
}

/// So many numbers that an operand cannot be are listed.
const FEW: usize = 4;

/// The numbers that a rule can write for an operand.
fn numbers(resolved: &ResolvedOperand, is_allowed: impl Fn(u64) -> bool) -> String {
    let operand = &resolved.operand;
    let bits = resolved.bits.len();
    let steps = match &operand.kind {
        OperandKind::Rotated { step, .. } | OperandKind::ExplicitRotation { step } => {
            let rest = bits - resolved.first_width;
            let fields = format!("{rest} bits that are rotated by a multiple of {step}");
            return match operand.kind {
                OperandKind::Rotated { signed: true, .. } => {
                    format!("{fields}, as a signed 32-bit number")
                }
                OperandKind::Rotated { .. } => fields,
                _ => format!("the encoding of {fields}, if there is another one for the number"),
            };
        }
        _ if operand.low_zeros == 0 => String::new(),
        _ => format!(" in steps of {}", 1u64 << operand.low_zeros),
    };
    let all = [
        0,
        1 << (bits - 1),
        (1 << (bits - 1)) - 1,
        u64::MAX >> (64 - bits),
        1,
    ];
    let all = all.iter().filter_map(|raw| resolved.decode(*raw).ok());
    // This one means 0, too.
    let all = Vec::from_iter(all.filter(|value| *value != NEGATIVE_ZERO));
    let (low, high) = (all.iter().min(), all.iter().max());
    let end = |value: Option<&i64>| Node::Literal(value.copied().unwrap_or_default());
    let range = format!("from {} to {}{steps}", end(low), end(high));
    // Another form has some numbers, such as an offset of 0 on Lanai.
    let refused = (0..1u64 << bits.min(16)).filter(|raw| !is_allowed(*raw));
    let refused: Vec<_> = refused.take(FEW + 1).collect();
    match refused.len() {
        0 => range,
        1..=FEW => {
            let refused = refused.iter().filter_map(|raw| resolved.decode(*raw).ok());
            let refused = refused.map(|value| Node::Literal(value).to_string());
            format!(
                "{range}, except {}",
                refused.collect::<Vec<_>>().join(" and ")
            )
        }
        _ => runs(resolved, is_allowed)
            .filter(|_| operand.low_zeros == 0)
            .unwrap_or_else(|| format!("{range}, but not all of them")),
    }
}

/// The allowed numbers as ranges without gaps, if there are at most [`FEW`] of them.
fn runs(resolved: &ResolvedOperand, is_allowed: impl Fn(u64) -> bool) -> Option<String> {
    let bits = resolved.bits.len();
    // `numbers` looks at no more than these.
    if bits > 16 {
        return None;
    }
    let allowed = (0..1u64 << bits).filter(|raw| is_allowed(*raw));
    let allowed = allowed.filter_map(|raw| resolved.decode(raw).ok());
    // This one means 0, too.
    let allowed: BTreeSet<_> = allowed.filter(|value| *value != NEGATIVE_ZERO).collect();
    ranges(&allowed)
}

fn ranges(numbers: &BTreeSet<i64>) -> Option<String> {
    let mut runs: Vec<(i64, i64)> = vec![];
    for value in numbers {
        match runs.last_mut() {
            Some((_, high)) if *high + 1 == *value => *high = *value,
            _ => runs.push((*value, *value)),
        }
    }
    let shown = |(low, high): &(i64, i64)| match low == high {
        true => Node::Literal(*low).to_string(),
        false => format!("from {} to {}", Node::Literal(*low), Node::Literal(*high)),
    };
    match &runs[..] {
        [] => None,
        [(low, high)] if low == high => Some(format!("only {}", Node::Literal(*low))),
        _ if runs.len() > FEW => None,
        _ => Some(runs.iter().map(shown).collect::<Vec<_>>().join(" or ")),
    }
}

fn access(width: u16) -> Result<u16, Missing> {
    match width {
        8 | 16 | 32 => Ok(width),
        _ => Err(format!("an access to {width} bits of memory")),
    }
}

fn extracted(value: Shown, high: u16, low: u16) -> Shown {
    let is_top = high == value.width - 1;
    let (is_unsigned, is_signed) = (is_top && value.is_unsigned, is_top && value.is_signed);
    let node = binary(">>", value.node, Node::Literal(low.into()));
    Shown::new(node, high - low + 1, is_unsigned, is_signed)
}

#[cfg(test)]
mod tests {
    use super::named_numbers;

    #[test]
    fn shows_names_as_ranges_only_if_their_numbers_have_a_formula() {
        let named = |names: &[(i64, &str)]| named_numbers(names.to_vec());
        let all: &[(&[(i64, &str)], &str)] = &[
            (
                &[(8, "by 2"), (4, "by 1"), (12, "by 3"), (16, "by 4")],
                "\"by N\" for N = 2..4 (4*N), \"by 1\" (4)",
            ),
            // Two kinds in turns, one of them downwards, and a name in between.
            (
                &[
                    (0, "a1b"),
                    (31, "r1"),
                    (9, "eq"),
                    (1, "a2b"),
                    (30, "r2"),
                    (2, "a3b"),
                    (29, "r3"),
                ],
                "\"aNb\" for N = 1..3 (N - 1), \"rN\" for N = 1..3 (-1*N + 32), eq (9)",
            ),
            // Two are no range, and neither are numbers without a formula.
            (&[(1, "x1"), (2, "x2")], "\"x1\" (1), \"x2\" (2)"),
            (
                &[(1, "x1"), (2, "x2"), (4, "x3")],
                "\"x1\" (1), \"x2\" (2), \"x3\" (4)",
            ),
            // The `N` would have two meanings, and `01` is not the number 1.
            (
                &[(1, "N1"), (2, "N2"), (3, "N3")],
                "\"N1\" (1), \"N2\" (2), \"N3\" (3)",
            ),
            (
                &[(1, "x01"), (2, "x02"), (3, "x03")],
                "\"x01\" (1), \"x02\" (2), \"x03\" (3)",
            ),
        ];
        for (names, expected) in all {
            assert_eq!(named(names), *expected);
        }
    }
}
