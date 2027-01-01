//! Reads what an instruction does as a pattern, instead of comparing it with one. This
//! finds patterns with several operations, such as `(add $a (shl $b #c))` for an
//! addition with a shifted register.
//!
//! [`model::meaning`] says what the instruction does, in the notation of rule files. Here
//! this becomes operations of the catalogue. Nothing here has to be right: the result is
//! a candidate like all others, and the prover decides about it.
use std::collections::{BTreeMap, BTreeSet};

use isa_spec::{
    isa_specification::ArchitecturalRegister,
    syntax::{NEGATIVE_ZERO, OperandKind},
};
use model::{
    TargetModel, Write,
    meaning::{self, Action as Effect, Target, Unshown, actions},
};
use rules::{
    Action, Node, Operand, Place, Rule, Step,
    number::{Constants, Number, NumberOperator},
    operation::{Binary, Comparison, Operation, Unary},
    refusal,
    select::holds_numbers,
    unusable,
};

use crate::{
    found::Unread,
    instructions::{
        Position, choices, combine, has_result, implicit_reads, is_repeated, kind, label, pool,
    },
    numbers::{all_of, literals, named_numbers, templates},
    pattern::{CONSTANTS, Kind, LABEL, Pattern, REGISTERS, Shape, is_known, is_rotation, is_shift},
    trial::{FIELDS, assign},
};

/// What reading all instructions gives.
#[derive(Default)]
pub struct Read {
    /// Rules for each pattern, which is the same for all of them.
    pub patterns: Vec<Vec<Rule>>,
    /// The same for patterns with a `select` that is only there for some distances of a
    /// shift, if nothing simpler among the others is right.
    pub with_cases: Vec<Vec<Rule>>,
    /// Instructions that no pattern was found for, not even one of the catalogue, with
    /// the reason.
    pub unread: Vec<Unread>,
}

/// Reads every instruction of an ISA. Leaves out patterns with one operation, because
/// `known` has them. An error means that a question about the target has no answer.
pub fn read(model: &TargetModel, known: &[Pattern]) -> Result<Read, String> {
    let known: BTreeSet<_> = known.iter().map(|p| p.node.text(model)).collect();
    let mut all = Rules::default();
    let mut unread = vec![];
    for (form, syntax) in model.syntax.forms.iter().enumerate() {
        let name = &syntax.form.name;
        let explain = |error| format!("{name}: {error}");
        let mut add = |reason| {
            unread.push(Unread {
                instruction: name.clone(),
                reason,
            });
        };
        // The rule check refuses an instruction that can read a flag, whatever its
        // operands are. Other registers can be a part of the pattern, such as `sp`.
        let has_flag = implicit_reads(model, form).any(|register| register.width != 32);
        let kind = kind(model, form, Position::SecondOfTwo).map_err(explain)?;
        let Some(kind) = kind.filter(|_| !has_flag) else {
            // The same instruction without this operand is read.
            if !is_repeated(model, form) {
                add(why_not(model, form).map_err(explain)?);
            }
            continue;
        };
        match read_form(model, form, kind).map_err(explain)? {
            Ok(rules) => {
                all.simple.extend(rules.simple);
                all.with_cases.extend(rules.with_cases);
            }
            Err(reason) => add(reason),
        }
    }
    let by_pattern = |rules: Vec<Rule>| {
        let mut found: BTreeMap<_, Vec<Rule>> = BTreeMap::new();
        for rule in rules {
            let pattern = rule.pattern.text(model);
            let Node::Operation(_, operands) = &rule.pattern else {
                unreachable!("every pattern is an operation");
            };
            // The catalogue has no pattern for a certain register, such as `sp`.
            let is_new = |o: &Node| matches!(o, Node::Operation(..) | Node::Fixed(_));
            let is_larger = operands.iter().any(is_new) || rule.into.is_some();
            let is_known = rule.into.is_none() && known.contains(&pattern);
            if is_larger && !is_known {
                let into = rule
                    .into
                    .map(|register| rules::register_name(model, register));
                let same = found.entry((into, pattern)).or_default();
                if !same.contains(&rule) {
                    same.push(rule);
                }
            }
        }
        found.into_values().collect()
    };
    Ok(Read {
        patterns: by_pattern(all.simple),
        with_cases: by_pattern(all.with_cases),
        unread,
    })
}

/// The rules of [`Read`], in any order.
#[derive(Default)]
struct Rules {
    simple: Vec<Rule>,
    with_cases: Vec<Rule>,
}

/// Why no pattern can be the same as an instruction.
fn why_not(model: &TargetModel, form: usize) -> Result<String, String> {
    if let Some(reason) = unusable(model, form)? {
        return Ok(reason);
    }
    let mut flags = implicit_reads(model, form).filter(|register| register.width != 32);
    if let Some(flag) = flags.next() {
        let name = rules::register_name(model, flag);
        return Ok(format!("it can read {name}, which has no known value"));
    }
    Ok(match &model.instructions[form].transfer {
        Some(_) if model.instructions[form].memory.is_empty() => "it always jumps".into(),
        Some(_) => "it jumps and uses memory".into(),
        None => "it uses memory more than once".into(),
    })
}

/// The rules with a form for every choice of its registers. If there is none, a reason.
fn read_form(
    model: &TargetModel,
    form: usize,
    kind: Kind,
) -> Result<Result<Rules, String>, String> {
    let syntax = &model.syntax.forms[form];
    let facts = &model.instructions[form].operands;
    let mut shape = Shape {
        kind,
        registers: 0,
        constants: 0,
        has_symbol: false,
    };
    let operands = 0..syntax.operands.len();
    let is_input = |index: &usize| {
        syntax.operands[*index].operand.kind == OperandKind::Register
            && facts[*index].access.needs_old_value()
    };
    shape.registers = operands.clone().filter(is_input).count();
    if pool(model, form).is_some() {
        // It loads a constant, which the catalogue has.
        return Ok(Ok(Rules::default()));
    }
    if shape.registers > REGISTERS.len() {
        return Ok(Err("it reads too many registers".into()));
    }
    let numbers: Vec<_> = operands
        .clone()
        .map(|index| samples(model, form, index))
        .collect();
    let all = operands.map(|index| {
        let mut all = choices(model, form, index, shape, Position::Only);
        // First without a certain number.
        if !numbers[index].is_empty() {
            all.truncate(1);
            for choice in &mut all {
                choice.operand = Operand::Number(Number::Constant(
                    syntax.operands[index].operand.name.clone(),
                ));
            }
        }
        all
    });
    let all: Vec<_> = all.collect();
    let mut rules = Rules::default();
    let mut reason = None;
    combine(&all, &mut vec![], &mut |chosen| {
        // Each register once and in this order. The names do not matter.
        let read = chosen.iter().filter_map(|choice| match &choice.operand {
            Operand::Register {
                input: Some(Place::Virtual(name)),
                ..
            } => Some(name),
            _ => None,
        });
        if !read.eq(REGISTERS
            .iter()
            .take(chosen.iter().filter(|c| c.uses != 0).count()))
        {
            return Ok(());
        }
        // Without an operand for the result, it can be in a certain register.
        let into = match has_result(shape, chosen) {
            true => vec![None],
            false if chosen.iter().any(|choice| choice.is_result) => return Ok(()),
            false => written(model, form).map(Some).collect(),
        };
        let step = Step {
            form,
            operands: chosen.iter().map(|c| c.operand.clone()).collect(),
        };
        for into in into {
            let reader = Reader {
                model,
                form,
                kind,
                numbers: &numbers,
                into,
            };
            if let Err(why) = reader.try_step(step.clone(), &mut rules)? {
                reason.get_or_insert(why);
            }
        }
        Ok(())
    })?;
    Ok(match reason {
        Some(reason) if rules.simple.is_empty() && rules.with_cases.is_empty() => Err(reason),
        None if rules.simple.is_empty() && rules.with_cases.is_empty() => {
            Err("it changes only flags, or nothing".into())
        }
        _ => Ok(rules),
    })
}

/// Registers that an instruction always writes, and no operand names.
fn written(model: &TargetModel, form: usize) -> impl Iterator<Item = ArchitecturalRegister> {
    let implicit = model.instructions[form].implicit.iter();
    let written =
        implicit.filter(|(register, access)| register.width == 32 && access.write == Write::Always);
    written.map(|(register, _)| *register)
}

/// Values of an operand that is a number, with the numbers that a rule writes for them.
/// Empty for all other operands.
fn samples(model: &TargetModel, form: usize, index: usize) -> Vec<(i64, i64)> {
    let operand = &model.syntax.forms[form].operands[index];
    if label(&model.instructions[form]) == Some(index) {
        return vec![];
    }
    match &operand.operand.kind {
        OperandKind::Register | OperandKind::RegisterList => return vec![],
        OperandKind::Names(_) => {
            return named_numbers(operand, &model.syntax.syntax.immediate_prefix).collect();
        }
        _ => {}
    }
    let mask = (1 << operand.bits.len()) - 1;
    let raw: BTreeSet<_> = FIELDS.iter().map(|field| field & mask).collect();
    let values = raw.into_iter().filter_map(|raw| operand.decode(raw).ok());
    let values = values.filter(|value| *value != NEGATIVE_ZERO);
    values.map(|value| (value, value)).collect()
}

/// What a calculation says about the bits above the lowest 32.
#[derive(Clone, Copy, Default)]
struct Above {
    /// They are 0.
    is_unsigned: bool,
    /// They are copies of bit 31.
    is_signed: bool,
}

impl Above {
    const SIGNED: Self = Self {
        is_unsigned: false,
        is_signed: true,
    };
    const BOTH: Self = Self {
        is_unsigned: true,
        is_signed: true,
    };

    fn both(self, other: Self) -> Self {
        Self {
            is_unsigned: self.is_unsigned && other.is_unsigned,
            is_signed: self.is_signed && other.is_signed,
        }
    }
}

type Shown = meaning::Node;

/// Why there is no rule.
enum Why {
    /// It can be different if the instruction gets a certain number.
    Number(&'static str),
    Other(String),
}

impl From<String> for Why {
    fn from(reason: String) -> Self {
        Self::Other(reason)
    }
}

impl From<&str> for Why {
    fn from(reason: &str) -> Self {
        Self::Other(reason.into())
    }
}

struct Reader<'r> {
    model: &'r TargetModel<'r>,
    form: usize,
    kind: Kind,
    /// The [`samples`] of each operand.
    numbers: &'r [Vec<(i64, i64)>],
    /// A certain register that has the result.
    into: Option<ArchitecturalRegister>,
}

/// What each name of a register in a meaning is in the pattern.
type Registers = BTreeMap<String, Node>;

/// Whether an operand has its own name as its number, because that is not chosen yet.
fn is_open(operand: &Operand) -> bool {
    matches!(operand, Operand::Number(Number::Constant(_)))
}

impl Reader<'_> {
    /// Adds the rule with these operands, or those for each number that one of them can
    /// be. The inner error is the reason why there is none.
    ///
    /// Only then does it need a rule for each number.
    fn try_step(&self, step: Step, rules: &mut Rules) -> Result<Result<(), String>, String> {
        let reason = match self.rules(&step) {
            Ok((rule, simpler)) => match refusal(self.model, &rule)? {
                None => {
                    if simpler.is_empty() {
                        rules.simple.push(rule);
                        return Ok(Ok(()));
                    }
                    rules.with_cases.push(rule);
                    for rule in simpler {
                        if refusal(self.model, &rule)?.is_none() {
                            rules.simple.push(rule);
                        }
                    }
                    return Ok(Ok(()));
                }
                Some(reason) => {
                    let name = &self.model.syntax.forms[self.form].form.name;
                    let start = format!("`{name}`: ");
                    reason.strip_prefix(&start).unwrap_or(&reason).to_owned()
                }
            },
            Err(Why::Other(reason)) => return Ok(Err(reason)),
            Err(Why::Number(reason)) => reason.into(),
        };
        let Some(index) = step.operands.iter().position(is_open) else {
            return Ok(Err(reason));
        };
        let mut is_found = false;
        let operand = &self.model.syntax.forms[step.form].operands[index];
        for number in literals(operand) {
            let mut step = step.clone();
            step.operands[index] = Operand::Number(Number::Literal(number));
            is_found |= self.try_step(step, rules)?.is_ok();
        }
        Ok(if is_found { Ok(()) } else { Err(reason) })
    }

    /// The rule with these operands, and simpler ones that may be right too.
    fn rules(&self, step: &Step) -> Result<(Rule, Vec<Rule>), Why> {
        let assigned = assign(self.model, step).ok_or("there are too few registers")?;
        let syntax = &self.model.syntax.forms[step.form];
        let mut chosen = vec![];
        let implicit = implicit_reads(self.model, self.form).filter(|r| r.width == 32);
        let implicit = implicit.map(|r| Ok((self.name(r)?, Node::Fixed(r))));
        let mut registers = implicit.collect::<Result<Registers, String>>()?;
        let mut result = self.into.map(|register| self.name(register)).transpose()?;
        for (index, operand) in step.operands.iter().enumerate() {
            let value = match (operand, assigned[index]) {
                (Operand::Register { input, output }, Some((value, register))) => {
                    let name = self.name(register)?;
                    let known = |register| self.model.abi.registers.constant(register);
                    let input = match input {
                        Some(Place::Virtual(input)) => Some(Node::Register(input.clone())),
                        Some(Place::Fixed(fixed)) => known(*fixed).map(|v| literal(v.into())),
                        None => None,
                    };
                    if let Some(input) = input {
                        registers.insert(name.clone(), input);
                    }
                    if *output == Some(Place::Virtual(rules::RESULT.into())) {
                        result = Some(name);
                    }
                    Some(value)
                }
                (Operand::Number(Number::Literal(value)), _) => Some(*value),
                _ => None,
            };
            let operand = &syntax.operands[index];
            chosen.push(value.map(|value| operand.encode(value)).transpose()?);
        }
        // Another form has the numbers that this one cannot hold.
        if !holds_numbers(self.model, step, None)? {
            return Err("the ISA has no such instruction".into());
        }
        let effects = actions(self.model, step.form, &chosen)?;
        let pattern = self.pattern(&effects, result.as_deref(), &registers)?;
        let mut simpler = without_cases(&pattern);
        simpler.retain(|other| *other != pattern && matches!(other, Node::Operation(..)));
        let rule = self.finish(pattern, step.clone())?;
        let simpler = simpler.into_iter();
        // Without some arm, a register can be missing.
        let simpler = simpler.filter_map(|pattern| self.finish(pattern, step.clone()).ok());
        Ok((rule, simpler.collect()))
    }

    fn name(&self, register: ArchitecturalRegister) -> Result<String, String> {
        let role = self.model.abi.registers.get(register);
        Ok(role.ok_or("a register has no name")?.name.clone())
    }

    /// The pattern, still with calculated numbers.
    fn pattern(
        &self,
        effects: &[Result<Effect, Unshown>],
        result: Option<&str>,
        registers: &Registers,
    ) -> Result<Node, Why> {
        let is_wanted = |target: &Target| match (self.kind, target) {
            (Kind::Store, Target::Memory { .. }) => true,
            (Kind::Branch, Target::Register(name)) => name == "pc",
            (Kind::Value | Kind::Load, Target::Register(name)) => Some(&**name) == result,
            _ => false,
        };
        let mut wanted = vec![];
        for effect in effects {
            match effect {
                Ok(effect) if is_wanted(&effect.target) => wanted.push(effect),
                Ok(_) => {}
                // It can be the one that is looked for. For a branch, the PC is missed
                // below.
                Err(effect) => {
                    if effect.register.is_none() || effect.register.as_deref() == result {
                        return Err(effect.reason.clone().into());
                    }
                }
            }
        }
        let [effect] = wanted[..] else {
            return Err(format!("it has {} effects of the same kind", wanted.len()).into());
        };
        // No pattern has a value that nobody knows.
        let new_value = effect.value.known().ok_or("its value can be unknown")?;
        let tree = Trees {
            reader: self,
            registers,
        };
        let mut condition: Option<Shown> = None;
        for part in &effect.conditions {
            match tree.number(part) {
                Some(number) if self.usual(&number)? => {}
                Some(_) => return Err("it usually does nothing".into()),
                None => {
                    let part = part.clone();
                    condition = Some(match condition {
                        Some(all) => Shown::Binary("&&", all.into(), part.into()),
                        None => part,
                    });
                }
            }
        }
        let node = match &effect.target {
            Target::Register(_) if self.kind == Kind::Branch => {
                let condition = match (&condition, new_value) {
                    (Some(condition), _) => condition,
                    (None, Shown::Call("select", parts)) => &parts[0],
                    _ => return Err("it always jumps".into()),
                };
                let operands = vec![tree.condition(condition)?, Node::Label(LABEL.into())];
                return Ok(Node::Operation(Operation::Branch, operands));
            }
            Target::Register(name) => {
                let value = tree.low(new_value)?;
                match condition {
                    None => value,
                    // Otherwise it keeps its value.
                    Some(condition) => {
                        let old = tree.low(&Shown::Name(name.clone()))?;
                        tree.selected(&condition, value, old)?
                    }
                }
            }
            Target::Memory { .. } if condition.is_some() => {
                return Err("it stores only under a condition".into());
            }
            Target::Memory { address, bits } => {
                // A store ignores the other bits.
                let value = match new_value {
                    Shown::Call("zext" | "sext", parts) if matches!(parts[1], Shown::Literal(w) if w >= i64::from(*bits)) => {
                        &parts[0]
                    }
                    value => value,
                };
                Node::Operation(
                    Operation::Store(*bits as u8),
                    vec![tree.low(address)?, tree.low(value)?],
                )
            }
        };
        let Node::Operation(operation, operands) = &node else {
            // A copy of a register or a constant is in the catalogue.
            return Ok(match node {
                Node::Number(_) => Node::Operation(Operation::Value, vec![node]),
                _ => Node::Operation(Operation::Copy, vec![node]),
            });
        };
        let mut is_inside = false;
        for operand in operands {
            operand.visit(&mut |node| {
                is_inside |= matches!(node, Node::Operation(Operation::Load { .. }, _));
            });
        }
        if is_inside {
            return Err(
                "it calculates with a value that it loads, and no pattern can contain a load"
                    .into(),
            );
        }
        if self.kind == Kind::Load && !matches!(operation, Operation::Load { .. }) {
            return Err("the result is not what it loads".into());
        }
        Ok(node)
    }

    /// Whether a condition about the numbers of the instruction holds for most of the
    /// samples. A rule for these can still be wrong for the others.
    fn usual(&self, condition: &Number) -> Result<bool, Why> {
        let index = self.operand(condition)?;
        let Some(index) = index else {
            return Ok(condition.evaluate(&Constants::new())? != 0);
        };
        let samples = &self.numbers[index];
        let mut count = 0;
        for (value, _) in samples {
            let name = self.name_of(index).to_owned();
            count += usize::from(condition.evaluate(&[(name, *value)].into())? != 0);
        }
        Ok(2 * count > samples.len())
    }

    /// The only operand that a number depends on, if any.
    fn operand(&self, number: &Number) -> Result<Option<usize>, Why> {
        let mut used = BTreeSet::new();
        names(number, &mut used);
        let mut used = used.into_iter();
        match (used.next(), used.next()) {
            (None, _) => Ok(None),
            (Some(name), None) => Ok(self.index(name)),
            _ => Err(Why::Number("one number comes from two operands")),
        }
    }

    fn name_of(&self, operand: usize) -> &str {
        &self.model.syntax.forms[self.form].operands[operand]
            .operand
            .name
    }

    fn index(&self, name: &str) -> Option<usize> {
        (0..self.numbers.len()).find(|index| self.name_of(*index) == name)
    }

    /// Gives the constants and registers of a pattern their names, and says how the
    /// instruction gets its numbers from them.
    fn finish(&self, mut pattern: Node, mut step: Step) -> Result<Rule, Why> {
        let mut numbers = vec![];
        pattern.visit(&mut |node| {
            if let Node::Number(number) = node
                && !matches!(number, Number::Literal(_))
            {
                numbers.push(number.clone());
            }
        });
        let mut conditions = vec![];
        let operands = &self.model.syntax.forms[step.form].operands;
        // Those that still have their own name as a number.
        let mut open: BTreeSet<_> = (0..operands.len())
            .filter(|index| is_open(&step.operands[*index]))
            .collect();
        for (index, number) in numbers.iter().enumerate() {
            let name = *CONSTANTS
                .get(index)
                .ok_or(Why::Number("it has too many constants"))?;
            let operand = self.operand(number)?.expect("it is no literal");
            if !open.remove(&operand) {
                return Err(Why::Number("two constants depend on the same operand"));
            }
            let samples = &self.numbers[operand];
            let mut all = templates(name, &operands[operand]).into_iter();
            let own = &operands[operand].operand.name;
            // Not for a number that cannot be calculated, such as after a long shift.
            let template = all.find(|template| {
                samples.iter().all(|(value, written)| {
                    let value = number.evaluate(&[(own.clone(), *value)].into());
                    value.is_ok_and(|value| value as u32 == template.constant_for(*written, 0))
                })
            });
            let template = template.ok_or(Why::Number("no constant gives its number"))?;
            conditions.extend(template.condition);
            step.operands[operand] = match operands[operand].operand.kind {
                OperandKind::Names(_) => Operand::Named(template.number),
                _ => Operand::Number(template.number),
            };
        }
        if let Some(index) = open.first() {
            return Err(format!("`{}` changes something else", self.name_of(*index)).into());
        }
        let (mut constants, mut registers) = (0, vec![]);
        rename(&mut pattern, &mut constants, &mut registers);
        for operand in &mut step.operands {
            if let Operand::Register {
                input: Some(Place::Virtual(name)),
                ..
            } = operand
            {
                let index = registers.iter().position(|known| known == name);
                let index = index.ok_or("the result does not depend on a register")?;
                *name = REGISTERS[index].into();
            }
        }
        let Node::Operation(operation, _) = &pattern else {
            unreachable!("every pattern is an operation");
        };
        let form = &self.model.syntax.forms[step.form].form.name;
        Ok(Rule {
            name: format!("{}_as_{}", form.to_lowercase(), operation.name()),
            pattern,
            into: self.into,
            condition: all_of(conditions.into_iter()),
            action: Action::Select(vec![step]),
            moves_sp: None,
        })
    }
}

/// The pattern with only one arm of each `select`, for every choice of these. The
/// specification says what a shift does for each distance, for example with
/// `select(b < 32, a << b, 0)`. In a pattern, long shifts are not defined, so `a << b`
/// is enough. Also leaves out a mask that only matters for long distances.
fn without_cases(node: &Node) -> Vec<Node> {
    let Node::Operation(operation, operands) = node else {
        return vec![node.clone()];
    };
    if *operation == Operation::Select {
        return operands[1..].iter().flat_map(without_cases).collect();
    }
    let mut all = vec![vec![]];
    for operand in operands {
        let choices = without_cases(operand);
        let longer = all.iter().flat_map(|before: &Vec<Node>| {
            choices
                .iter()
                .map(|choice| [&before[..], std::slice::from_ref(choice)].concat())
        });
        all = longer.collect();
    }
    let mut found = vec![];
    for operands in all {
        // A rotation does the same for 32 more, so its mask never matters.
        let is_rotation = is_rotation(*operation);
        if (is_shift(*operation) || is_rotation)
            && let Node::Operation(Operation::Binary(Binary::And), parts) = &operands[1]
            && let Node::Number(Number::Literal(mask)) = parts[1]
            && mask & 31 == 31
        {
            let operands = vec![operands[0].clone(), parts[0].clone()];
            found.push(Node::Operation(*operation, operands));
            if is_rotation {
                continue;
            }
        }
        found.push(Node::Operation(*operation, operands));
    }
    found
}

/// Names the constants of a pattern in the order of its text, and its registers too.
fn rename(node: &mut Node, constants: &mut usize, registers: &mut Vec<String>) {
    match node {
        Node::Operation(_, operands) => {
            for operand in operands {
                rename(operand, constants, registers);
            }
        }
        Node::Number(number) if !matches!(number, Number::Literal(_)) => {
            *node = Node::Constant(CONSTANTS[*constants].into());
            *constants += 1;
        }
        Node::Register(name) => {
            let index = registers.iter().position(|known| known == name);
            let index = index.unwrap_or_else(|| {
                registers.push(name.clone());
                registers.len() - 1
            });
            *name = REGISTERS[index].into();
        }
        _ => {}
    }
}

/// The names in a number.
fn names<'n>(number: &'n Number, found: &mut BTreeSet<&'n str>) {
    match number {
        Number::Literal(_) => {}
        Number::Constant(name) => _ = found.insert(name),
        Number::Negate(a) | Number::Not(a) | Number::Extend { number: a, .. } => names(a, found),
        Number::Binary(_, a, b) => {
            names(a, found);
            names(b, found);
        }
    }
}

/// Turns the notation of a meaning into operations. There, numbers have 64 bits.
struct Trees<'t> {
    reader: &'t Reader<'t>,
    registers: &'t Registers,
}

impl Trees<'_> {
    /// A calculation without any register.
    fn number(&self, shown: &Shown) -> Option<Number> {
        let all = |a, b| Some((self.number(a)?.into(), self.number(b)?.into()));
        let number = match shown {
            Shown::Literal(value) => Number::Literal(*value),
            Shown::Name(name) => {
                let index = self.reader.index(name)?;
                (!self.reader.numbers[index].is_empty()).then(|| Number::Constant(name.clone()))?
            }
            Shown::Not(a) => Number::Not(self.number(a)?.into()),
            Shown::Negate(a) => Number::Negate(self.number(a)?.into()),
            Shown::Binary(operator, a, b) => {
                let (a, b) = all(a, b)?;
                Number::Binary(NumberOperator::named(operator)?, a, b)
            }
            Shown::Call(name @ ("sext" | "zext"), parts) => Number::Extend {
                signed: *name == "sext",
                bits: width(&parts[1])?,
                number: self.number(&parts[0])?.into(),
            },
            // `b + (c != 0) * (a - b)`
            Shown::Call("select", parts) => {
                let binary = |operator, a, b| Number::Binary(operator, Box::new(a), Box::new(b));
                let [c, a, b] = [0, 1, 2].map(|index| self.number(&parts[index]));
                let (c, a, b) = (c?, a?, b?);
                let is_first = binary(NumberOperator::NotEqual, c, Number::Literal(0));
                let more = binary(NumberOperator::Subtract, a, b.clone());
                let more = binary(NumberOperator::Multiply, is_first, more);
                binary(NumberOperator::Add, b, more)
            }
            Shown::Call(..) => return None,
        };
        // Most numbers of an instruction are known.
        if number.has_constants() {
            return Some(number);
        }
        number.evaluate(&Constants::new()).ok().map(Number::Literal)
    }

    /// What is above the lowest 32 bits.
    fn above(&self, shown: &Shown) -> Above {
        if let Some(number) = self.number(shown) {
            let Number::Literal(value) = number else {
                // Whatever it is compared with decides, and then the prover.
                return Above::BOTH;
            };
            return Above {
                is_unsigned: u32::try_from(value).is_ok(),
                is_signed: i32::try_from(value).is_ok(),
            };
        }
        match shown {
            Shown::Name(_) => Above::SIGNED,
            Shown::Not(a) => Above {
                is_unsigned: false,
                ..self.above(a)
            },
            Shown::Binary("&", a, b) => {
                let (a, b) = (self.above(a), self.above(b));
                let is_unsigned = a.is_unsigned || b.is_unsigned;
                // Without the sign bit, both are true.
                let is_small = [a, b].iter().any(|a| a.is_unsigned && a.is_signed);
                Above {
                    is_unsigned,
                    is_signed: is_small || a.is_signed && b.is_signed,
                }
            }
            Shown::Binary("|" | "^", a, b) => self.above(a).both(self.above(b)),
            Shown::Binary(">>", a, _) => self.above(a),
            Shown::Binary("+" | "-" | "*" | "<<", ..) | Shown::Negate(_) => Above::default(),
            Shown::Binary(..) => Above::BOTH,
            Shown::Call("sext" | "zext", parts) => match (shown, width(&parts[1])) {
                (Shown::Call("sext", _), Some(..=32)) => Above::SIGNED,
                (_, Some(..32)) => Above::BOTH,
                (Shown::Call("zext", _), Some(32)) => Above {
                    is_unsigned: true,
                    is_signed: false,
                },
                _ => Above::default(),
            },
            Shown::Call("select", parts) => self.above(&parts[1]).both(self.above(&parts[2])),
            Shown::Call("load8" | "load16" | "ctpop" | "is", _) => Above::BOTH,
            Shown::Call("load32" | "rotr" | "divu" | "remu", _) => Above::SIGNED,
            _ => Above::default(),
        }
    }

    /// The lowest 32 bits.
    fn low(&self, shown: &Shown) -> Result<Node, Why> {
        if let Some(number) = self.number(shown) {
            return Ok(match number {
                Number::Literal(value) => literal(value),
                number => Node::Number(number),
            });
        }
        let simple = |operation, a, b| Ok(operate(operation, self.low(a)?, self.low(b)?));
        match shown {
            Shown::Literal(value) => Ok(literal(*value)),
            Shown::Name(name) => {
                let register = self.registers.get(name);
                register
                    .cloned()
                    .ok_or_else(|| format!("it uses `{name}`").into())
            }
            Shown::Not(a) => Ok(operate(Binary::Xor, self.low(a)?, literal(-1))),
            Shown::Negate(a) => Ok(operate(Binary::Sub, literal(0), self.low(a)?)),
            Shown::Binary(operator, a, b) => match *operator {
                "+" => simple(Binary::Add, a, b),
                "-" => simple(Binary::Sub, a, b),
                "*" => simple(Binary::Mul, a, b),
                "&" | "&&" => simple(Binary::And, a, b),
                "|" | "||" => simple(Binary::Or, a, b),
                "^" => simple(Binary::Xor, a, b),
                "<<" => simple(Binary::ShiftLeft, a, b),
                ">>" => self.shifted_right(a, b),
                _ => self.compared(operator, a, b),
            },
            Shown::Call(name, parts) => match *name {
                "sext" | "zext" => {
                    let bits = width(&parts[1]).ok_or("a number with an unknown width")?;
                    self.extended(*name == "sext", &parts[0], bits)
                }
                "select" => {
                    let condition = &parts[0];
                    if let Some(condition) = self.number(condition) {
                        let index = if self.reader.usual(&condition)? { 1 } else { 2 };
                        return self.low(&parts[index]);
                    }
                    let (a, b) = (self.low(&parts[1])?, self.low(&parts[2])?);
                    self.selected(condition, a, b)
                }
                "rotr" => simple(Binary::RotateRight, &parts[0], &parts[1]),
                "divu" => simple(Binary::DivUnsigned, &parts[0], &parts[1]),
                "remu" => simple(Binary::RemUnsigned, &parts[0], &parts[1]),
                "ctpop" => {
                    let operation = Operation::Unary(Unary::CountOnes);
                    Ok(Node::Operation(operation, vec![self.low(&parts[0])?]))
                }
                "load8" | "load16" | "load32" => {
                    let bits = name["load".len()..].parse().expect("it is a number");
                    self.load(bits, false, &parts[0])
                }
                _ => Err(format!("no operation is like `{name}`").into()),
            },
        }
    }

    fn selected(&self, condition: &Shown, a: Node, b: Node) -> Result<Node, Why> {
        if a == b {
            return Ok(a);
        }
        let condition = self.condition(condition)?;
        Ok(match sign(&condition) {
            // Only copies of the sign bit.
            Some(number) if (&a, &b) == (&literal(-1), &literal(0)) => {
                operate(Binary::ShiftRightArithmetic, number, literal(31))
            }
            _ => Node::Operation(Operation::Select, vec![condition, a, b]),
        })
    }

    fn load(&self, bits: u8, signed: bool, address: &Shown) -> Result<Node, Why> {
        let operation = Operation::Load { bits, signed };
        Ok(Node::Operation(operation, vec![self.low(address)?]))
    }

    /// The lowest bits of a number, extended to 32.
    fn extended(&self, signed: bool, shown: &Shown, bits: u8) -> Result<Node, Why> {
        if bits >= 32 {
            return self.low(shown);
        }
        let rest = literal(32 - i64::from(bits));
        match shown {
            Shown::Call("load8", parts) if signed && bits == 8 => {
                return self.load(8, true, &parts[0]);
            }
            Shown::Call("load16", parts) if signed && bits == 16 => {
                return self.load(16, true, &parts[0]);
            }
            // The upper bits of a number need no other operation.
            Shown::Binary(">>", a, b) if self.low(b)? == rest => {
                let shift = if signed {
                    Binary::ShiftRightArithmetic
                } else {
                    Binary::ShiftRightLogical
                };
                return Ok(operate(shift, self.low(a)?, rest));
            }
            _ => {}
        }
        let inner = match shown {
            // The signs that this shift adds are cut off.
            Shown::Binary(">>", a, b) if matches!(self.number(b), Some(Number::Literal(b)) if b + i64::from(bits) < 32) => {
                operate(Binary::ShiftRightLogical, self.low(a)?, self.low(b)?)
            }
            _ => self.low(shown)?,
        };
        Ok(match (signed, bits) {
            (false, _) => operate(Binary::And, inner, literal((1 << bits) - 1)),
            (true, 1) => operate(
                Binary::Sub,
                literal(0),
                operate(Binary::And, inner, literal(1)),
            ),
            (true, 8 | 16) => Node::Operation(Operation::SignExtend(bits), vec![inner]),
            (true, _) => operate(
                Binary::ShiftRightArithmetic,
                operate(Binary::ShiftLeft, inner, rest.clone()),
                rest,
            ),
        })
    }

    fn shifted_right(&self, a: &Shown, b: &Shown) -> Result<Node, Why> {
        if let Shown::Binary("*", c, d) = a
            && matches!(self.number(b), Some(Number::Literal(32)))
        {
            let factors = self.above(c).both(self.above(d));
            let operation = match factors {
                Above {
                    is_unsigned: true, ..
                } => Binary::MulHighUnsigned,
                Above {
                    is_signed: true, ..
                } => Binary::MulHighSigned,
                _ => return Err("the upper half of another product".into()),
            };
            return Ok(operate(operation, self.low(c)?, self.low(d)?));
        }
        let above = self.above(a);
        let operation = match above.is_unsigned {
            true => Binary::ShiftRightLogical,
            false if above.is_signed => Binary::ShiftRightArithmetic,
            false => return Err("it calculates with more than 32 bits".into()),
        };
        Ok(operate(operation, self.low(a)?, self.low(b)?))
    }

    fn compared(&self, operator: &str, a: &Shown, b: &Shown) -> Result<Node, Why> {
        use Comparison::*;
        let both = self.above(a).both(self.above(b));
        if !both.is_unsigned && !both.is_signed {
            return Err("it compares numbers with more than 32 bits".into());
        }
        let comparison = match (operator, both.is_signed) {
            ("==", _) => Eq,
            ("!=", _) => Ne,
            ("<", true) => LessSigned,
            ("<", false) => LessUnsigned,
            (">=", true) => GreaterEqualSigned,
            (">=", false) => GreaterEqualUnsigned,
            _ => return Err(format!("no operation is like `{operator}`").into()),
        };
        let (a, b) = (self.low(a)?, self.low(b)?);
        // Another comparison, or its opposite.
        if let (Node::Operation(Operation::Compare(inner), operands), true) =
            (&a, b == literal(0) && matches!(comparison, Eq | Ne))
        {
            let inner = if comparison == Eq {
                inner.opposite()
            } else {
                *inner
            };
            return Ok(Node::Operation(Operation::Compare(inner), operands.clone()));
        }
        Ok(ordered(Operation::Compare(comparison), a, b))
    }

    /// For a `branch` or a `select`.
    fn condition(&self, shown: &Shown) -> Result<Node, Why> {
        let node = self.low(shown)?;
        Ok(match &node {
            // LLVM leaves out such a comparison.
            Node::Operation(Operation::Compare(comparison), operands)
                if matches!(operands[1], Node::Number(Number::Literal(number))
                    if is_known(*comparison, number)) =>
            {
                return Err("its condition is always the same".into());
            }
            Node::Operation(Operation::Compare(_), _) => node,
            _ => ordered(Operation::Compare(Comparison::Ne), node, literal(0)),
        })
    }
}

/// The number whose highest bit a condition asks for.
fn sign(condition: &Node) -> Option<Node> {
    let Node::Operation(Operation::Compare(Comparison::Ne), operands) = condition else {
        return None;
    };
    let Node::Operation(Operation::Binary(Binary::ShiftRightLogical), parts) = &operands[0] else {
        return None;
    };
    let is_sign = operands[1] == literal(0) && parts[1] == literal(31);
    is_sign.then(|| parts[0].clone())
}

fn width(shown: &Shown) -> Option<u8> {
    match shown {
        Shown::Literal(bits) => (*bits).try_into().ok(),
        _ => None,
    }
}

/// A number in a pattern, as rules write it.
fn literal(value: i64) -> Node {
    Node::Number(Number::Literal((value as i32).into()))
}

/// An operation in the form that LLVM gives it, as far as that is simple.
fn operate(operation: Binary, a: Node, b: Node) -> Node {
    let known = |node: &Node| match node {
        Node::Number(Number::Literal(value)) => Some(*value as u32),
        _ => None,
    };
    let all = Operation::Binary(operation);
    if let (Some(a), Some(b)) = (known(&a), known(&b))
        && let Ok(Some(value)) = all.calculate(&[a, b])
    {
        return literal(value.into());
    }
    match (operation, a, b) {
        // Nothing is left of the lowest 32 bits.
        (Binary::ShiftLeft, _, b) if known(&b).is_some_and(|distance| distance >= 32) => literal(0),
        (Binary::Or | Binary::Add, a, b) if known(&b) == Some(0) => a,
        // LLVM knows the result.
        (
            Binary::ShiftLeft
            | Binary::ShiftRightLogical
            | Binary::ShiftRightArithmetic
            | Binary::DivUnsigned
            | Binary::RemUnsigned,
            a,
            _,
        ) if known(&a) == Some(0) => a,
        (Binary::And, a, b) if known(&b) == Some(u32::MAX) => a,
        (Binary::Mul, a, b) if known(&b) == Some(1) => a,
        // LLVM adds the opposite number.
        (Binary::Sub, a, Node::Number(number)) => {
            let number = match number {
                Number::Literal(value) => literal(value.wrapping_neg()),
                number => Node::Number(Number::Negate(number.into())),
            };
            ordered(Operation::Binary(Binary::Add), a, number)
        }
        (_, a, b) => ordered(all, a, b),
    }
}

/// If the operands can change places, a number comes last, and before it another
/// operation. The compiler tries both orders anyway.
fn ordered(operation: Operation, a: Node, b: Node) -> Node {
    let place = |node: &Node| match node {
        Node::Number(_) | Node::Constant(_) => 2,
        Node::Operation(..) => 1,
        _ => 0,
    };
    match operation.can_swap() && place(&a) > place(&b) {
        true => Node::Operation(operation.swapped(), vec![b, a]),
        false => Node::Operation(operation, vec![a, b]),
    }
}
