//! Accesses to memory that a specification leaves out for some registers.
//!
//! `isa-spec` describes a load as the value of a register write. If the register
//! is hard-wired, such as RISC-V's `x0`, that write does not happen, and in the
//! specification the load does not happen either. But a manual can say that the
//! processor still accesses the address, so that it can trap or reach a device.
//! Nothing can be proved about such an instruction, so this finds them.
//!
//! An instruction that does not run because of a flag, or that has a list of
//! registers to load, is different. There the manual says that nothing happens.
use std::collections::BTreeSet;

use isa_spec::{
    instruction_semantics::{Effect, Expr, OperandRef, RegisterRef, RegisterValue},
    syntax::{OperandKind, ResolvedForm},
};

use crate::{
    TargetModel,
    context::{Context, all, any, conjuncts, either, is_bool, negate},
    form::Resolver,
};

/// A place in the effects that loads or stores. The parts are as they are in the
/// specification, because simplifying them could already remove the access.
struct Occurrence {
    is_store: bool,
    address: Expr,
    width: u16,
    /// All of these must be true to get there.
    path: Vec<Expr>,
}

impl Occurrence {
    /// Several places can describe one access, for example with another result if
    /// the destination is the PC.
    fn is_same_access(&self, other: &Self) -> bool {
        (self.is_store, self.width) == (other.is_store, other.width)
            && self.address == other.address
    }
}

struct Search<'a> {
    syntax: &'a ResolvedForm<'a>,
    /// The fields that name registers.
    register_fields: BTreeSet<&'a str>,
    found: Vec<Occurrence>,
}

impl<'a> Search<'a> {
    fn new(syntax: &'a ResolvedForm<'a>) -> Self {
        let mut search = Self {
            syntax,
            register_fields: BTreeSet::new(),
            found: vec![],
        };
        // Also fields that are fixed in this form, so they are no operands.
        let operands = syntax.operands.iter();
        let operands = operands.filter(|o| o.operand.kind == OperandKind::Register);
        let fields = operands.flat_map(|o| &o.operand.fields);
        search.register_fields.extend(fields.map(String::as_str));
        for effect in &syntax.instruction.effects {
            if let Effect::WriteRegister { register, .. } = effect {
                search.add_fields(register);
            }
            for part in parts(effect) {
                search.add_selectors(part);
            }
        }
        search
    }

    fn derived(&self, expr: &Expr) -> Option<&'a Expr> {
        let Expr::DerivedValue(name) = expr else {
            return None;
        };
        let mut values = self.syntax.encoding.derived_values.iter();
        values.find(|v| v.name == *name).map(|v| &v.value)
    }

    fn field(expr: &Expr) -> Option<&str> {
        match expr {
            Expr::Operand(
                OperandRef::ImmediateField(name)
                | OperandRef::RegisterField(RegisterRef::FromField(name)),
            ) => Some(name),
            _ => None,
        }
    }

    /// Adds the fields in the number of a register.
    fn add_fields(&mut self, selector: &Expr) {
        if let Some(name) = Self::field(selector) {
            let mut fields = self.syntax.encoding.fields.iter();
            let field = fields.find_map(|f| f.name.as_deref().filter(|f| *f == name));
            self.register_fields.extend(field);
        }
        if let Some(value) = self.derived(selector) {
            self.add_fields(value);
        }
        selector.visit_children(|child| self.add_fields(child));
    }

    fn add_selectors(&mut self, expr: &Expr) {
        if let Expr::ReadRegister { register, .. } = expr {
            self.add_fields(register);
        }
        if let Some(value) = self.derived(expr) {
            self.add_selectors(value);
        }
        expr.visit_children(|child| self.add_selectors(child));
    }

    /// Whether the number of a register decides something in `expr`, and not only
    /// the value in that register.
    fn has_number(&self, expr: &Expr) -> bool {
        if matches!(expr, Expr::ReadRegister { .. }) {
            return false;
        }
        if let Some(value) = self.derived(expr) {
            return self.has_number(value);
        }
        let mut found = Self::field(expr).is_some_and(|f| self.register_fields.contains(f));
        expr.visit_children(|child| found |= self.has_number(child));
        found
    }

    fn effect(&mut self, effect: &Effect) {
        let mut path = vec![];
        match effect {
            Effect::WriteRegister {
                guard,
                register,
                value,
            } => {
                self.condition(guard, &mut path);
                self.expr(register, &mut path);
                match value {
                    RegisterValue::Known(value) => self.expr(value, &mut path),
                    RegisterValue::KnownIf { condition, value } => {
                        self.condition(condition, &mut path);
                        self.expr(value, &mut path);
                    }
                }
            }
            Effect::WriteMemory {
                guard,
                address,
                value,
                width,
            } => {
                self.condition(guard, &mut path);
                self.expr(address, &mut path);
                self.expr(value, &mut path);
                self.found.push(Occurrence {
                    is_store: true,
                    address: address.clone(),
                    width: *width,
                    path,
                });
            }
        }
    }

    /// Adds the parts of a condition to the path. What follows counts only if it is true.
    fn condition(&mut self, condition: &Expr, path: &mut Vec<Expr>) {
        let start = path.len();
        conjuncts(condition, path);
        // The other parts can remove a load in one of them.
        for index in start..path.len() {
            let mut others = path.clone();
            let part = others.remove(index);
            self.expr(&part, &mut others);
        }
    }

    fn expr(&mut self, expr: &Expr, path: &mut Vec<Expr>) {
        if let Some(value) = self.derived(expr) {
            return self.expr(value, path);
        }
        match expr {
            Expr::Select {
                condition,
                when_true,
                when_false,
            } => {
                self.expr(condition, path);
                let condition = condition.as_ref().clone();
                for (condition, arm) in [
                    (condition.clone(), when_true),
                    (negate(condition), when_false),
                ] {
                    let length = path.len();
                    // Not all of a longer path, so that each part is there once.
                    let mut added = vec![];
                    conjuncts(&condition, &mut added);
                    path.extend(added);
                    self.expr(arm, path);
                    path.truncate(length);
                }
            }
            Expr::ReadMemory { address, width } => {
                self.found.push(Occurrence {
                    is_store: false,
                    address: address.as_ref().clone(),
                    width: *width,
                    path: path.clone(),
                });
                self.expr(address, path);
            }
            _ => expr.visit_children(|child| self.expr(child, path)),
        }
    }
}

fn parts(effect: &Effect) -> Vec<&Expr> {
    match effect {
        Effect::WriteRegister {
            guard,
            register,
            value,
        } => [guard, register].into_iter().chain(value.parts()).collect(),
        Effect::WriteMemory {
            guard,
            address,
            value,
            ..
        } => vec![guard, address, value],
    }
}

/// Conditions that hold if the effects have every access that the instruction
/// makes with other registers. Some operands can have a constant raw value.
///
/// Fails if these values already remove an access.
pub(crate) fn conditions(
    context: &Context,
    syntax: &ResolvedForm,
    chosen: &[Option<u64>],
) -> Result<Vec<Expr>, String> {
    let mut search = Search::new(syntax);
    for effect in &syntax.instruction.effects {
        search.effect(effect);
    }
    let mut resolver = Resolver::new(context, syntax, chosen);
    let mut resolve = |path: &[&Expr]| -> Result<Expr, String> {
        let parts = path.iter().map(|part| resolver.resolve(part));
        Ok(all(parts.collect::<Result<Vec<_>, _>>()?))
    };
    let mut conditions = vec![];
    for occurrence in &search.found {
        let others = occurrence.path.iter().filter(|p| !search.has_number(p));
        let others = resolve(&Vec::from_iter(others))?;
        // Then the form never makes this access, with any register.
        if is_bool(&others, false) {
            continue;
        }
        let same = search.found.iter().filter(|o| o.is_same_access(occurrence));
        let (mut paths, mut by_number) = (vec![], vec![]);
        for other in same {
            paths.push(resolve(&Vec::from_iter(&other.path))?);
            let numbers = other.path.iter().filter(|p| search.has_number(p));
            by_number.push(resolve(&Vec::from_iter(numbers))?);
        }
        // The number changes nothing here.
        if paths.contains(&others) {
            continue;
        }
        let (paths, by_number) = (any(paths), any(by_number));
        if is_bool(&paths, false) || is_bool(&by_number, false) {
            return Err(refusal(syntax));
        }
        let condition = either(negate(others), paths);
        if !is_bool(&condition, true) && !conditions.contains(&condition) {
            conditions.push(condition);
        }
    }
    Ok(conditions)
}

/// The only text of this refusal, because a person or an LLM that writes a rule
/// must see the reason wherever it happens.
pub fn refusal(syntax: &ResolvedForm) -> String {
    format!(
        "`{}` cannot be used in a rule with a register that never changes in this place. A \
         processor may still access memory then, but the ISA specification leaves the access \
         out. A proof would ignore it.",
        syntax.form.name
    )
}

/// The reason if an instruction loses an access to memory with these registers.
/// `chosen` has the raw value of each operand that is known. An error means that
/// nobody knows.
pub fn find_lost_access(
    model: &TargetModel,
    form: usize,
    chosen: &[Option<u64>],
) -> Result<Option<String>, String> {
    let context = Context::new(model.machine, model.abi, model.question_limit);
    let syntax = &model.syntax.forms[form];
    match conditions(&context, syntax, chosen) {
        Ok(_) => Ok(None),
        Err(reason) if reason == refusal(syntax) => Ok(Some(reason)),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use isa_spec::{
        bit::Bit,
        instruction_semantics::{
            and_expr, bool_const, constant, derived_value, equal, immediate_field, not_expr,
            read_memory, read_register_field, register_field, select,
        },
        isa_specification::dv,
    };

    use super::*;

    /// Made-up effects, because no known ISA has most of these.
    #[test]
    fn every_way_to_lose_an_access_is_found() {
        let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let context = Context::new(&machine, &abi, model.question_limit);
        let mut forms = model.syntax.forms.iter();
        let add = forms.find(|form| form.form.name == "ADD").unwrap();
        let x = |field| read_register_field(field, 32);
        let zero = || constant(0, 32);
        let load = || read_memory(x("rs1"), 32);
        let is_0 = |field| equal(immediate_field(field), constant(0, 5));
        let writes_rd = || not_expr(is_0("rd"));
        let always = || bool_const(true);
        let set = |guard, value| Effect::write_register_if(guard, register_field("rd"), value);
        let set_x5 = |guard, value| Effect::write_register_if(guard, constant(5, 5), value);
        let set_x5_if_known =
            |known, value| Effect::write_register_known_if(always(), known, constant(5, 5), value);
        let store = |guard| Effect::WriteMemory {
            guard,
            address: x("rs1"),
            value: x("rs2"),
            width: 32,
        };
        let state = || equal(x("rs2"), zero());
        // The effects, and whether `rd` = 0 loses an access.
        let cases = [
            (vec![set(writes_rd(), load())], true),
            (vec![set(writes_rd(), x("rs1"))], false),
            (vec![store(writes_rd())], true),
            (vec![store(always()), set(writes_rd(), x("rs2"))], false),
            // The other part of a guard loads.
            (
                vec![set(and_expr(writes_rd(), equal(load(), zero())), zero())],
                true,
            ),
            // An arm that is not taken.
            (
                vec![set_x5(always(), select(is_0("rd"), zero(), load()))],
                true,
            ),
            // Another register gets the value.
            (
                vec![set_x5(writes_rd(), load()), set(writes_rd(), zero())],
                true,
            ),
            // One of two loads.
            (
                vec![
                    set(writes_rd(), load()),
                    set_x5(always(), read_memory(x("rs2"), 32)),
                ],
                true,
            ),
            // Something else still makes the same load.
            (
                vec![set(writes_rd(), load()), set_x5(always(), load())],
                false,
            ),
            (
                vec![set_x5(always(), select(is_0("rd"), load(), load()))],
                false,
            ),
            // A register's value also decides.
            (vec![set(and_expr(state(), writes_rd()), load())], true),
            (vec![set_x5(state(), load())], false),
            // A load for a value that is then unknown.
            (vec![set_x5_if_known(writes_rd(), load())], true),
            (vec![set_x5_if_known(state(), load())], false),
            // The condition of a value loads.
            (
                vec![set_x5_if_known(
                    and_expr(writes_rd(), equal(load(), zero())),
                    zero(),
                )],
                true,
            ),
            // For other registers it is always made, here only sometimes.
            (
                vec![set(writes_rd(), load()), set_x5(state(), load())],
                true,
            ),
        ];
        let rd = add.form.operands.iter().position(|o| o.fields == ["rd"]);
        let rd = rd.unwrap();
        for (index, (effects, is_lost)) in cases.into_iter().enumerate() {
            let mut instruction = add.instruction.clone();
            instruction.effects = effects;
            let mut form = add.clone();
            form.instruction = &instruction;
            let ask = |value| {
                let mut chosen = vec![None; form.operands.len()];
                chosen[rd] = value;
                conditions(&context, &form, &chosen)
            };
            assert_eq!(ask(Some(5)), Ok(vec![]), "{index}");
            if is_lost {
                assert_ne!(ask(None), Ok(vec![]), "{index}");
            }
            let with_0 = ask(Some(0));
            let is_harmless = with_0.as_ref().is_ok_and(Vec::is_empty);
            assert_eq!(!is_harmless, is_lost, "{index}: {with_0:?}");
        }

        // The load and the condition can have names.
        let mut encoding = add.encoding.clone();
        encoding.derived_values = vec![dv("loaded", load()), dv("is_kept", writes_rd())];
        let mut instruction = add.instruction.clone();
        instruction.effects = vec![set(derived_value("is_kept"), derived_value("loaded"))];
        let mut form = add.clone();
        (form.encoding, form.instruction) = (&encoding, &instruction);
        let mut chosen = vec![None; form.operands.len()];
        chosen[rd] = Some(0);
        assert_eq!(conditions(&context, &form, &chosen), Err(refusal(&form)));

        // A form can have the hard-wired register in its encoding.
        let mut forms = model.syntax.forms.iter();
        let mut form = forms.find(|f| f.form.name == "LW").unwrap().clone();
        let rd = form.operands.iter().position(|o| o.operand.name == "rd");
        let operand = form.operands.remove(rd.unwrap());
        let last = form.pattern.len() - 1;
        for bit in &operand.bits {
            form.pattern.bits[last - bit] = Bit::Low;
        }
        let chosen = vec![None; form.operands.len()];
        assert_eq!(conditions(&context, &form, &chosen), Err(refusal(&form)));
    }
}
