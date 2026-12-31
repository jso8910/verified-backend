//! Refuses rules that cannot become code, whatever they calculate.
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Mutex,
};

use isa_abi::registers::{Preservation, ReturnAddress};
use isa_spec::{isa_specification::ArchitecturalRegister, syntax::OperandKind};
pub use model::pool_address;
use model::{Destination, OperandModel, TargetModel, Transfer, Write};

use crate::{
    Action, Node, Operand, Place, PoolValue, RESULT, Rule, Step, number::Number,
    operation::Operation, select::holds_numbers,
};

/// The most nodes that a pattern can have. `Match::Swaps` in `Rules.cpp` has a bit
/// for each.
const MAX_NODES: usize = 32;

/// Why nobody can use a rule, or why that is not known.
pub fn check(model: &TargetModel, rule: &Rule) -> Result<(), String> {
    refusal(model, rule)?.map_or(Ok(()), Err)
}

/// Why nobody can use a rule, if there is a reason. An error is no reason: it means
/// that a question about the target has no answer.
pub fn refusal(model: &TargetModel, rule: &Rule) -> Result<Option<String>, String> {
    Refusals::new(model).refusal(rule)
}

/// A form, and the encoding of each register that a rule names itself.
type Chosen = (usize, Vec<Option<u64>>);

/// [`refusal`] for many rules for the same target. It remembers the answers of
/// [`model::find_lost_access`], which take longer than everything else.
pub struct Refusals<'m> {
    model: &'m TargetModel<'m>,
    lost: Mutex<HashMap<Chosen, Result<Option<String>, String>>>,
}

impl<'m> Refusals<'m> {
    pub fn new(model: &'m TargetModel<'m>) -> Self {
        Self {
            model,
            lost: Mutex::default(),
        }
    }

    pub fn model(&self) -> &'m TargetModel<'m> {
        self.model
    }

    pub fn refusal(&self, rule: &Rule) -> Result<Option<String>, String> {
        if let Err(reason) = check_parts(self.model, rule) {
            return Ok(Some(reason));
        }
        for step in rule.steps() {
            if let Some(reason) = self.lost_access(step)? {
                return Ok(Some(reason));
            }
        }
        Ok(None)
    }

    /// The registers that the rule names itself can be hard-wired. The compiler
    /// chooses the others, and never such a one.
    fn lost_access(&self, step: &Step) -> Result<Option<String>, String> {
        let known = &self.model.instructions[step.form].operands;
        let syntax = &self.model.syntax.forms[step.form].operands;
        let operands = step.operands.iter().zip(known).zip(syntax);
        let chosen = operands.map(|((operand, known), syntax)| {
            let Some(Place::Fixed(register)) = operand.register() else {
                return Ok(None);
            };
            let mut named = known.registers.iter().filter(|(_, r)| r == register);
            named
                .next()
                .map(|(value, _)| syntax.encode(*value))
                .transpose()
        });
        let chosen = (step.form, chosen.collect::<Result<Vec<_>, String>>()?);
        let lost = || self.lost.lock().expect("no other thread has crashed");
        if let Some(answer) = lost().get(&chosen) {
            return answer.clone();
        }
        let answer = model::find_lost_access(self.model, chosen.0, &chosen.1);
        lost().insert(chosen, answer.clone());
        answer
    }
}

/// Everything that needs no question about the target.
fn check_parts(model: &TargetModel, rule: &Rule) -> Result<(), String> {
    let Node::Operation(operation, _) = rule.pattern else {
        return Err("a pattern must be an operation".into());
    };
    let mut nodes = 0;
    rule.pattern.visit(&mut |_| nodes += 1);
    if nodes > MAX_NODES {
        return Err(format!(
            "the pattern has {nodes} parts, and at most {MAX_NODES} are allowed. Every operation, \
             value, constant, number, fixed register, symbol and label is a part"
        ));
    }
    let bound = Names::of(&rule.pattern)?;
    if bound.registers.contains(RESULT) {
        return Err(format!("`${RESULT}` is the result, not an operand"));
    }
    check_nesting(&rule.pattern, true)?;
    match &rule.action {
        // First, because it explains more than the other reasons.
        Action::Combine(replacement) => check_combine(model, &rule.pattern, replacement)?,
        Action::Select(_) | Action::Rewrite(_) => {}
    }
    check_fixed(model, rule)?;
    if let Some(condition) = &rule.condition {
        bound.check_number(condition)?;
    }
    match &rule.action {
        Action::Rewrite(node) | Action::Combine(node) => {
            if rule.into.is_some() {
                let kind = rule.action.kind();
                return Err(format!("a {kind} cannot choose a register"));
            }
            check_nesting(node, true)?;
            bound.check_rewrite(node, &Kept::of(model, &rule.pattern))?;
            let kept = matches!(node, Node::Operation(o, _) if !o.has_value());
            if kept == operation.has_value() {
                return Err("only one side has a value".into());
            }
            Ok(())
        }
        Action::Select(steps) if steps.is_empty() => Err("it has no instructions".into()),
        Action::Select(steps) => check_steps(model, rule, operation, &bound, steps),
    }
}

/// A flag has fewer bits than a value.
fn check_fixed(model: &TargetModel, rule: &Rule) -> Result<(), String> {
    let mut registers = Vec::from_iter(rule.into);
    let mut add = |node: &Node| {
        if let Node::Fixed(register) = node {
            registers.push(*register);
        }
    };
    rule.pattern.visit(&mut add);
    match &rule.action {
        Action::Rewrite(node) | Action::Combine(node) => node.visit(&mut add),
        // Instructions name registers themselves, and flags are among them.
        Action::Select(_) => {}
    }
    match registers.iter().find(|register| register.width != 32) {
        Some(register) => Err(format!(
            "{} cannot be a value, because its width is {} and not 32",
            name(model, *register),
            register.width
        )),
        None => Ok(()),
    }
}

/// Stores and branches have no value, so no operation can use one. The
/// condition of a branch or `select` is a comparison.
fn check_nesting(node: &Node, is_root: bool) -> Result<(), String> {
    let Node::Operation(operation, operands) = node else {
        return Ok(());
    };
    if !is_root && !operation.has_value() {
        return Err(format!("`{}` has no value", operation.name()));
    }
    if matches!(operation, Operation::Branch | Operation::Select)
        && !matches!(&operands[0], Node::Operation(Operation::Compare(_), _))
    {
        let name = operation.name();
        return Err(format!("the condition of `{name}` must be a comparison"));
    }
    if *operation == Operation::Branch && !matches!(operands[1], Node::Label(_)) {
        return Err("a branch needs a label such as `@l`".into());
    }
    operands.iter().try_for_each(|o| check_nesting(o, false))
}

/// What a `combine` rule may have, besides what holds for every rule. docs/rules.md has the
/// same list with the reasons. The pass that applies these rules relies on all of it.
fn check_combine(model: &TargetModel, pattern: &Node, replacement: &Node) -> Result<(), String> {
    let mut refused = None;
    let mut refuse = |reason: String| {
        refused.get_or_insert(reason);
    };
    for (side, is_pattern) in [(pattern, true), (replacement, false)] {
        side.visit(&mut |node| match node {
            Node::Fixed(register) => refuse(format!(
                "a `combine` rule cannot use {}, because it applies before the compiler chooses \
                 registers and stack addresses",
                name(model, *register)
            )),
            Node::Symbol(symbol) => refuse(format!(
                "a `combine` rule cannot use the symbol `@{symbol}`, because a rule cannot \
                 calculate with its address"
            )),
            Node::Operation(Operation::Copy, _) => refuse(
                "a `combine` rule cannot use `copy`, because LLVM has no operation for it".into(),
            ),
            Node::Operation(Operation::Value, _) if is_pattern => refuse(
                "the pattern of a `combine` rule cannot have `value`, because it would match \
                 every constant of the program"
                    .into(),
            ),
            _ => {}
        });
    }
    if let Some(reason) = refused {
        return Err(reason);
    }

    let root = |node: &Node| match node {
        Node::Operation(operation, _) => Some(*operation),
        _ => None,
    };
    let is_branch = |node: &Node| root(node) == Some(Operation::Branch);
    if is_branch(pattern) != is_branch(replacement) {
        return Err("a branch must be the outermost operation on both sides".into());
    }
    let accesses = |node: &Node| {
        let (mut loads, mut stores) = (0, 0);
        node.visit(&mut |node| match root(node) {
            Some(Operation::Load { .. }) => loads += 1,
            Some(Operation::Store(_)) => stores += 1,
            _ => {}
        });
        (loads, stores)
    };
    let wanted = accesses(pattern);
    // `check_nesting` refuses a store inside of another operation.
    // Also a load in the address of another one is inside of an operation.
    let outermost = usize::from(matches!(root(pattern), Some(Operation::Load { .. })));
    if wanted.0 > outermost {
        return Err(
            "a load must be the outermost operation of the pattern of a `combine` rule, because \
             the program can store something between the load and the operations around it"
                .into(),
        );
    }
    if wanted != accesses(replacement) {
        return Err(
            "the replacement of a `combine` rule must have the same load or store as the \
             pattern, once, and no other"
                .into(),
        );
    }
    Ok(())
}

/// Names that a pattern binds.
#[derive(Default)]
struct Names {
    registers: BTreeSet<String>,
    constants: BTreeSet<String>,
    symbols: BTreeSet<String>,
    labels: BTreeSet<String>,
}

impl Names {
    fn of(pattern: &Node) -> Result<Self, String> {
        let mut names = Self::default();
        let mut repeated = None;
        pattern.visit(&mut |node| {
            let (set, name) = match node {
                // The same register twice means equal operands.
                Node::Register(name) => {
                    names.registers.insert(name.clone());
                    return;
                }
                Node::Constant(name) => (&mut names.constants, name),
                Node::Symbol(name) => (&mut names.symbols, name),
                Node::Label(name) => (&mut names.labels, name),
                Node::Operation(..) | Node::Fixed(_) | Node::Number(_) => return,
            };
            if !set.insert(name.clone()) {
                repeated = Some(name.clone());
            }
        });
        // Both are addresses, and one name must mean one address.
        let repeated =
            repeated.or_else(|| names.symbols.intersection(&names.labels).next().cloned());
        match repeated {
            Some(name) => Err(format!("the pattern has `{name}` twice")),
            None => Ok(names),
        }
    }

    fn check_number(&self, number: &Number) -> Result<(), String> {
        match number {
            Number::Literal(_) => Ok(()),
            Number::Constant(name) => bound(&self.constants, "constant", name),
            Number::Negate(n) | Number::Not(n) | Number::Extend { number: n, .. } => {
                self.check_number(n)
            }
            Number::Binary(_, a, b) => self.check_number(a).and_then(|()| self.check_number(b)),
        }
    }

    fn check_rewrite(&self, node: &Node, kept: &Kept) -> Result<(), String> {
        match node {
            Node::Operation(_, operands) => {
                let mut operands = operands.iter();
                operands.try_for_each(|operand| self.check_rewrite(operand, kept))
            }
            Node::Register(name) => bound(&self.registers, "register", name),
            Node::Constant(name) => bound(&self.constants, "constant", name),
            Node::Symbol(name) => bound(&self.symbols, "symbol", name),
            Node::Label(name) => bound(&self.labels, "label", name),
            Node::Number(number) => self.check_number(number),
            Node::Fixed(register) => kept.check(*register),
        }
    }
}

/// Whether a step of a proof can use this expression: it is about the inputs of the rule
/// and the values that its instructions write, each of which has only one value. `unknown`
/// has the names that the proof itself has given so far.
pub fn check_step_value(
    model: &TargetModel,
    rule: &Rule,
    unknown: &[String],
    value: &Node,
) -> Result<(), String> {
    let mut names = Names::of(&rule.pattern)?;
    names.registers.extend(rule.written().map(String::from));
    names.registers.extend(unknown.iter().cloned());
    let mut missing = None;
    value.visit(&mut |node| match node {
        Node::Register(name) if !names.registers.contains(name) => missing = Some(name.clone()),
        _ => {}
    });
    match missing {
        Some(name) => Err(format!("the rule has no value `${name}`")),
        None => names.check_rewrite(value, &Kept::of(model, &rule.pattern)),
    }
}

/// The fixed registers that a rule can read, in its instructions or in a
/// replacement. A proof takes each as one value. Other code can change the others
/// in between, because the compiler does not know that the rule needs them.
struct Kept<'a> {
    model: &'a TargetModel<'a>,
    registers: HashSet<ArchitecturalRegister>,
}

impl<'a> Kept<'a> {
    /// Before the first instruction.
    fn of(model: &'a TargetModel<'a>, pattern: &Node) -> Self {
        let mut registers = HashSet::from([model.abi.registers.stack_pointer]);
        pattern.visit(&mut |node| {
            if let Node::Fixed(register) = node {
                registers.insert(*register);
            }
        });
        Self { model, registers }
    }

    fn check(&self, register: ArchitecturalRegister) -> Result<(), String> {
        let name = name(self.model, register);
        // Also if the pattern names it.
        if register == self.model.machine.isa.pc {
            return Err(format!("{name} has another value at each instruction"));
        }
        let is_constant = self.model.abi.registers.constant(register).is_some();
        match is_constant || self.registers.contains(&register) {
            true => Ok(()),
            false => Err(format!(
                "{name} has no known value, because other code can change it. A rule can read the \
                 stack pointer, registers in its pattern, and those that never change"
            )),
        }
    }
}

fn bound(names: &BTreeSet<String>, kind: &str, name: &str) -> Result<(), String> {
    match names.contains(name) {
        true => Ok(()),
        // An agent that writes `#32` means the number.
        false if kind == "constant" && name.parse::<u32>().is_ok() => Err(format!(
            "the pattern has no constant `{name}`. Write the number itself without `#`, as in \
             `(add $a {name})`. `#` is only for the constants that the pattern names"
        )),
        false => Err(format!("the pattern has no {kind} `{name}`")),
    }
}

fn check_steps(
    model: &TargetModel,
    rule: &Rule,
    operation: Operation,
    bound: &Names,
    steps: &[Step],
) -> Result<(), String> {
    let mut values = bound.registers.clone();
    let mut kept = Kept::of(model, &rule.pattern);
    let name = |register| name(model, register);
    // The prologue of a function saves what the register has at the start. The compiler
    // stops if it reads a register that any rule changes, even one that it did not use.
    let return_address = match model.abi.registers.return_address {
        ReturnAddress::Register(register) => Some(register),
        ReturnAddress::Stack { .. } => None,
    };
    let in_between = |register| {
        format!(
            "{} has the return address, and a rule cannot use it for a value in between. Pass \
             the value in a new `$name` instead",
            name(register)
        )
    };
    let mut holds_result = false;
    let mut has_result = false;
    for (index, step) in steps.iter().enumerate() {
        let form = &model.syntax.forms[step.form];
        let facts = &model.instructions[step.form];
        let error = |message: String| Err(format!("`{}`: {message}", form.form.name));
        model::refuse_undescribed_effect(&form.form)?;
        check_transfer(model, operation, bound, step, index + 1 == steps.len()).or_else(error)?;

        for (operand, facts) in step.operands.iter().zip(&facts.operands) {
            let Operand::Register { input, output } = operand else {
                continue;
            };
            check_access(facts, input.is_some(), output.is_some()).or_else(error)?;
            match input {
                Some(Place::Virtual(value)) if !values.contains(value) => {
                    return error(format!("`${value}` has no value yet"));
                }
                Some(Place::Fixed(register))
                    if holds_result && Some(*register) == return_address =>
                {
                    return error(in_between(*register));
                }
                Some(Place::Fixed(register)) => kept.check(*register).or_else(error)?,
                _ => {}
            }
        }
        check_distinct(model, step).or_else(error)?;
        // Constants from the pattern are known only when the rule is used.
        match holds_numbers(model, step, None) {
            Ok(true) => {}
            Ok(false) => return error(NUMBERS.into()),
            Err(reason) => return error(reason),
        }
        for (register, access) in &facts.implicit {
            if access.read {
                let register = *register;
                if holds_result && Some(register) == return_address {
                    return error(in_between(register));
                }
                let explain =
                    |reason| error(format!("it reads {} by itself: {reason}", name(register)));
                kept.check(register).or_else(explain)?;
            }
        }
        check_replaced(model, step).or_else(error)?;
        for (index, operand) in step.operands.iter().enumerate() {
            check_address(model, step.form, index, operand).or_else(error)?;
            // `WordPlacement` runs before `ExpandBranches`, so nothing would replace
            // the value by the place of its word.
            if operation == Operation::Branch && matches!(operand, Operand::Pool(_)) {
                return error(format!(
                    "operand `{}` cannot be `pool(...)` in a rule for `branch`, because branches \
                     become instructions after the words near the code have got their places. Use \
                     a register in the pattern, as in `(branch (eq $a $b) @l)`, and load the \
                     constant or address in a rule of its own, for `(value #c)` or `(value @s)`",
                    form.operands[index].operand.name
                ));
            }
            match operand {
                Operand::Number(number)
                | Operand::Named(number)
                | Operand::Pool(PoolValue::Number(number)) => {
                    bound.check_number(number).or_else(error)?;
                }
                Operand::Pool(PoolValue::Symbol(symbol)) => {
                    self::bound(&bound.symbols, "symbol", symbol).or_else(error)?;
                }
                Operand::Symbol { symbol, .. } if !bound.labels.contains(symbol) => {
                    self::bound(&bound.symbols, "symbol", symbol).or_else(error)?;
                }
                Operand::Symbol { .. } | Operand::Register { .. } => {}
            }
        }

        // Writes take effect after all reads.
        for operand in &step.operands {
            match operand {
                Operand::Register {
                    output: Some(Place::Virtual(value)),
                    ..
                } => {
                    if !values.insert(value.clone()) {
                        return error(format!("`${value}` has a value already"));
                    }
                    has_result |= rule.into.is_none() && value == RESULT;
                }
                Operand::Register {
                    output: Some(Place::Fixed(register)),
                    ..
                } => {
                    let constant = model.abi.registers.constant(*register).is_some();
                    if Some(*register) != rule.into && !constant {
                        return error(format!("it writes {}", name(*register)));
                    }
                    has_result |= !constant;
                }
                _ => {}
            }
        }
        for (register, access) in &facts.implicit {
            if access.write == Write::Never {
                continue;
            }
            let role = model.abi.registers.get(*register);
            let is_free = role.is_some_and(|role| match role.preservation {
                Preservation::Caller => true,
                Preservation::Callee => register.width == 1,
                Preservation::Reserved => false,
            });
            if Some(*register) == rule.into {
                has_result = true;
            } else if Some(*register) == return_address {
                let reason = in_between(*register);
                return error(format!("it changes {}. {reason}", name(*register)));
            } else if !is_free {
                return error(format!("it changes {}", name(*register)));
            }
            // Nothing comes between two instructions if one needs what another one
            // leaves there.
            kept.registers.insert(*register);
        }
        // Whatever wrote it above can only be the result of the rule.
        holds_result |= has_result && rule.into == return_address;
    }
    if has_result != operation.has_value() {
        return Err(match has_result {
            true => format!("`{}` has no value to store", operation.name()),
            false => "no instruction writes the result".into(),
        });
    }
    Ok(())
}

/// Why instructions that belong to no rule cannot run one after the other, if there is a
/// reason. Such instructions may do what a rule may not, such as changing the stack
/// pointer. But if the ISA specification leaves out something that one does, nobody could
/// show it.
pub(crate) fn check_given(model: &TargetModel, steps: &[Step]) -> Result<(), String> {
    for (index, step) in steps.iter().enumerate() {
        let form = &model.syntax.forms[step.form];
        let facts = &model.instructions[step.form];
        let error = |message: String| {
            let number = index + 1;
            Err(format!(
                "instruction {number}, `{}`: {message}",
                form.form.name
            ))
        };
        if let Some(effect) = model::undescribed_effect(form.form) {
            return error(format!(
                "it has {effect}. So nobody can show all that it does"
            ));
        }
        let writes_pc = step.operands.iter().any(|operand| {
            matches!(operand, Operand::Register { output: Some(Place::Fixed(register)), .. }
                if *register == model.machine.isa.pc)
        });
        if index + 1 < steps.len() && (facts.transfer.is_some() || writes_pc) {
            return error("only the last instruction can jump".into());
        }
        for (operand, facts) in step.operands.iter().zip(&facts.operands) {
            if let Operand::Register { input, output } = operand {
                check_access(facts, input.is_some(), output.is_some()).or_else(error)?;
            }
        }
        for pair in &form.distinct {
            check_not_shared(model, step, *pair).or_else(error)?;
        }
        if !holds_numbers(model, step, None).or_else(|reason| error(reason).map(|()| false))? {
            return error(NUMBERS.into());
        }
        check_replaced(model, step).or_else(error)?;
        check_one_value(model, step).or_else(error)?;
        for (index, operand) in step.operands.iter().enumerate() {
            check_address(model, step.form, index, operand).or_else(error)?;
        }
        if Refusals::new(model).lost_access(step)?.is_some() {
            let reason = "with a register that never changes in this place, a processor may still \
                          access memory, but the ISA specification leaves the access out. So \
                          nobody can show all that it does";
            return error(reason.into());
        }
    }
    Ok(())
}

/// Refuses to put two values into the register of one name: an operand that reads and
/// writes has the register of its new name, and another operand can read the old value of
/// that name. A rule has no such names, because each gets a value only once.
fn check_one_value(model: &TargetModel, step: &Step) -> Result<(), String> {
    let operands = &model.syntax.forms[step.form].operands;
    let mut old: Vec<(&Place, &Place, &str)> = vec![];
    for (operand, syntax) in step.operands.iter().zip(operands) {
        let (
            Some(place),
            Operand::Register {
                input: Some(input), ..
            },
        ) = (operand.register(), operand)
        else {
            continue;
        };
        let ours = &*syntax.operand.name;
        let mut others = old.iter().filter(|(other, ..)| *other == place);
        if let Some((_, _, theirs)) = others.find(|(_, value, _)| *value != input) {
            return Err(format!(
                "`{theirs}` and `{ours}` need different values in one register, because the new \
                 value of one has the name that the other one reads. Give the new value another \
                 name"
            ));
        }
        old.push((place, input, ours));
    }
    Ok(())
}

/// Why no instruction can have its numbers.
const NUMBERS: &str = "the ISA does not allow it with these numbers";

/// Whether an operand names a value to read and one to write, as the instruction does.
/// A register that may keep its old value needs one.
fn check_access(facts: &OperandModel, has_input: bool, has_output: bool) -> Result<(), String> {
    let reads = facts.access.needs_old_value();
    let writes = facts.access.write != Write::Never;
    if has_input == reads && has_output == writes {
        return Ok(());
    }
    let wanted = match (reads, writes) {
        (true, true) => "reads and writes a register, as in `$a -> $b`",
        (true, false) => "only reads a register",
        (false, true) => "only writes a register",
        (false, false) => "does not use a register",
    };
    Err(format!("it {wanted}"))
}

/// Refuses to replace the value of a fixed register before an instruction that
/// also needs the old one there. The register would need two values at once.
/// Without this, the prover would take the two as equal.
fn check_replaced(model: &TargetModel, step: &Step) -> Result<(), String> {
    let facts = &model.instructions[step.form];
    let operand_name = |index: usize| &model.syntax.forms[step.form].operands[index].operand.name;
    for (index, operand) in step.operands.iter().enumerate() {
        let Operand::Register {
            input: Some(value),
            output: Some(place @ Place::Fixed(register)),
        } = operand
        else {
            continue;
        };
        if value == place {
            continue;
        }
        let ours = operand_name(index);
        let fixed = name(model, *register);
        let mut implicit = facts.implicit.iter();
        // An instruction that writes the register only sometimes needs its old
        // value too.
        if implicit.any(|(known, access)| known == register && access.needs_old_value()) {
            return Err(format!(
                "`{ours}` replaces the value of {fixed}, which the instruction needs without \
                 an operand for it. \
                 Write a new value instead, as in `{ours}=$a -> $new`, and copy `$new` to \
                 {fixed} in an instruction after it"
            ));
        }
        for (other, operand) in step.operands.iter().enumerate() {
            let Operand::Register {
                input: Some(read), ..
            } = operand
            else {
                continue;
            };
            let theirs = operand_name(other);
            // Even if the value then goes to another register: LLVM makes one
            // copy after the other, so it can be replaced before it is copied.
            if read == place {
                return Err(format!(
                    "`{ours}` replaces the value of {fixed}, which `{theirs}` reads. Copy the \
                     old value in an instruction before, as in `$old`, and read `$old` instead \
                     of {fixed}"
                ));
            }
            if operand.register() == Some(place) && read != value {
                return Err(format!(
                    "`{ours}` and `{theirs}` put different values in {fixed}. Write one of the \
                     results to a new value instead"
                ));
            }
        }
    }
    Ok(())
}

/// Refuses to put two operands that must differ into one register.
fn check_distinct(model: &TargetModel, step: &Step) -> Result<(), String> {
    for pair in &model.syntax.forms[step.form].distinct {
        check_not_shared(model, step, *pair)?;
        let places = pair.map(|operand| step.operands[operand].register());
        let is_virtual = |place: &Option<&Place>| matches!(place, Some(Place::Virtual(_)));
        if let Some(reason) = unequal_inputs(model, step.form, *pair)
            && places.iter().any(is_virtual)
        {
            return Err(reason);
        }
    }
    Ok(())
}

/// Refuses one place for two operands that must differ.
fn check_not_shared(model: &TargetModel, step: &Step, pair: [usize; 2]) -> Result<(), String> {
    let form = &model.syntax.forms[step.form];
    // The old value of an operand that is read and written does not count. If
    // it is also the other operand, LLVM copies it to another register.
    let places = pair.map(|operand| step.operands[operand].register());
    if let [Some(ours), Some(theirs)] = places
        && ours == theirs
    {
        let names = pair.map(|operand| format!("`{}`", form.operands[operand].operand.name));
        let names = names.join(" and ");
        let shared = match ours {
            Place::Virtual(name) => format!("`${name}`"),
            Place::Fixed(register) => name(model, *register),
        };
        return Err(format!(
            "operands {names} must be different registers, but both use {shared}"
        ));
    }
    Ok(())
}

/// Why no rule can use a form at all, if there is a reason. An error means that this
/// is not known.
pub fn unusable(model: &TargetModel, form: usize) -> Result<Option<String>, String> {
    let resolved = &model.syntax.forms[form];
    if let Some(effect) = model::undescribed_effect(resolved.form) {
        return Ok(Some(format!("it has {effect}")));
    }
    let mut operands = resolved.operands.iter();
    if operands.any(|o| o.operand.kind == OperandKind::RegisterList) {
        return Ok(Some(NO_LISTS.into()));
    }
    let transfer = model.instructions[form].transfer.as_ref();
    if let Some(Err(reason)) = transfer.map(label_of) {
        return Ok(Some(reason));
    }
    // Without any register that the rule chooses.
    let nothing = vec![None; resolved.operands.len()];
    model::find_lost_access(model, form, &nothing)
}

/// Why no rule can use an instruction with such an operand.
pub const NO_LISTS: &str = "rules cannot use register lists";

/// The operand with the label of a jump. A rule can jump nowhere else.
pub fn label_of(transfer: &Transfer) -> Result<usize, String> {
    match transfer.target {
        Destination::Label(operand) | Destination::Absolute(operand) => Ok(operand),
        Destination::Register(_) | Destination::Memory(_) | Destination::Other => {
            Err("it jumps, but not to a label".into())
        }
    }
}

/// What a rule must take care of if this pair of operands must differ, and the
/// instruction only reads both. LLVM can keep a result apart from an operand, but two
/// operands can be the same value, as in `x * x`. Two fixed registers always differ,
/// also later: LLVM could only replace operands that are marked `renamable`, and these
/// never are.
pub fn unequal_inputs(model: &TargetModel, form: usize, pair: [usize; 2]) -> Option<String> {
    let operands = &model.instructions[form].operands;
    let is_written = |operand: usize| operands[operand].access.write != Write::Never;
    if pair.into_iter().any(is_written) {
        return None;
    }
    let form = &model.syntax.forms[form];
    let [a, b] = pair.map(|operand| &form.operands[operand].operand.name);
    Some(format!(
        "it needs two different registers for `{a}` and `{b}`, which it only reads. A rule can \
         use it only with two fixed registers. LLVM cannot keep two values apart, because both \
         can be the same one"
    ))
}

/// The name of a register in an error message.
pub fn name(model: &TargetModel, register: ArchitecturalRegister) -> String {
    let role = model.abi.registers.get(register);
    role.map_or("the PC".into(), |role| format!("`{}`", role.name))
}

/// Symbols need a relocation, and pools a PC-relative load.
fn check_address(
    model: &TargetModel,
    form: usize,
    index: usize,
    operand: &Operand,
) -> Result<(), String> {
    let name = || &model.syntax.forms[form].operands[index].operand.name;
    match operand {
        Operand::Symbol { operator, .. } => {
            let relocations = model.instructions[form].operands[index].relocations.iter();
            let mut relocations = relocations.map(|&r| &model.abi.elf.relocations[r]);
            match relocations.any(|r| r.operator == *operator) {
                true => Ok(()),
                false => Err(format!(
                    "operand `{}` has no relocation {}",
                    name(),
                    match operator {
                        Some(operator) => format!("for \"{operator}\""),
                        None => "for a plain symbol".into(),
                    }
                )),
            }
        }
        Operand::Pool(_) if pool_address(model, form, index).is_none() => Err(format!(
            "operand `{}` is not the distance from the PC to a word that it loads",
            name()
        )),
        _ => Ok(()),
    }
}

/// Only the last instruction of a branch may change the PC.
fn check_transfer(
    model: &TargetModel,
    operation: Operation,
    bound: &Names,
    step: &Step,
    is_last: bool,
) -> Result<(), String> {
    let facts = &model.instructions[step.form];
    let operands = step.operands.iter().zip(&facts.operands);
    for (operand, facts) in operands {
        if let Operand::Register {
            output: Some(Place::Fixed(register)),
            ..
        } = operand
            && *register == model.machine.isa.pc
            && !facts.registers.is_empty()
        {
            return Err("it writes the PC".into());
        }
    }
    let is_branch = operation == Operation::Branch && is_last;
    let Some(transfer) = &facts.transfer else {
        return match is_branch {
            true => Err("a branch must end with a jump to its label".into()),
            false => Ok(()),
        };
    };
    let target = label_of(transfer)?;
    if !is_branch {
        return Err("it changes the PC".into());
    }
    match &step.operands[target] {
        Operand::Symbol {
            operator: None,
            symbol,
        } if bound.labels.contains(symbol) => {}
        _ => return Err("it must go to the label of the pattern".into()),
    }
    let kinds = &model.syntax.forms[step.form].operands;
    let others = step
        .operands
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != target);
    for (index, operand) in others {
        if let Operand::Symbol { symbol, .. } = operand
            && bound.labels.contains(symbol)
        {
            let name = &kinds[index].operand.name;
            return Err(format!("operand `{name}` cannot be a label"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use rand::{RngExt, SeedableRng, rngs::StdRng};

    use super::*;
    use crate::number::Number;

    /// The answer without anything remembered.
    fn asked_again(model: &TargetModel, step: &Step) -> Result<Option<String>, String> {
        let syntax = &model.syntax.forms[step.form].operands;
        let known = &model.instructions[step.form].operands;
        let operands = step.operands.iter().zip(known).zip(syntax);
        let chosen = operands.map(|((operand, known), syntax)| {
            let Some(Place::Fixed(register)) = operand.register() else {
                return Ok(None);
            };
            let named = known.registers.iter().find(|(_, r)| r == register);
            named.map(|(value, _)| syntax.encode(*value)).transpose()
        });
        let chosen = chosen.collect::<Result<Vec<_>, String>>()?;
        model::find_lost_access(model, step.form, &chosen)
    }

    /// An operand with any register, also with one that it cannot name.
    fn operand(model: &TargetModel, step: (usize, usize), random: &mut StdRng) -> Operand {
        let registers = &model.instructions[step.0].operands[step.1].registers;
        let (Some((_, first)), Some((_, last))) = (registers.first(), registers.last()) else {
            return Operand::Number(Number::Literal(random.random_range(0..9)));
        };
        let all = &model.machine.isa.registers;
        let place = match random.random_range(0..5) {
            0 => Place::Virtual(["a", "b"][random.random_range(0..2)].into()),
            // The special ones are often the first and the last.
            1 => Place::Fixed(*first),
            2 => Place::Fixed(*last),
            3 => Place::Fixed(registers[random.random_range(0..registers.len())].1),
            _ => Place::Fixed(all[random.random_range(0..all.len())]),
        };
        let (input, output) = match random.random_range(0..3) {
            0 => (Some(place), None),
            1 => (None, Some(place)),
            _ => (Some(Place::Virtual("a".into())), Some(place)),
        };
        Operand::Register { input, output }
    }

    /// Whatever was asked before, the answer is the one for this instruction with these
    /// registers. It decides which rules are refused.
    #[test]
    fn a_remembered_answer_is_the_right_one() {
        let mut lost = 0;
        for (machine, abi) in [
            (isa_riscv::machine(), isa_riscv::abi::ilp32()),
            (isa_arm::machine(), isa_arm::abi::aapcs32()),
            (toy_isas::toymixed::machine(), toy_isas::toymixed::abi()),
        ] {
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let mut random = StdRng::seed_from_u64(1);
            let mut steps = vec![];
            for form in 0..model.syntax.forms.len() {
                let count = model.instructions[form].operands.len();
                for _ in 0..10 {
                    let operands = (0..count).map(|i| operand(&model, (form, i), &mut random));
                    let operands = operands.collect();
                    steps.push(Step { form, operands });
                }
            }
            let refusals = Refusals::new(&model);
            // Each one twice.
            for step in steps.iter().chain(steps.iter().rev()) {
                let answer = refusals.lost_access(step);
                assert_eq!(
                    answer,
                    asked_again(&model, step),
                    "{} {step:?}",
                    machine.name
                );
                lost += usize::from(matches!(answer, Ok(Some(_))));
            }
        }
        assert!(lost > 0, "no instruction loses an access");
    }
}
