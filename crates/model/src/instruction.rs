//! Facts about one instruction form: accesses, memory and control transfer.
use std::slice;

use isa_spec::{
    instruction_semantics::{
        Effect, Expr, RegisterValue, add, bool_const, constant, equal, extract, not_expr,
        read_memory, select, sub,
    },
    isa_specification::ArchitecturalRegister,
    syntax::OperandKind,
};

use crate::{
    Access, Address, Base, Destination, InstructionModel, MemoryModel, OperandModel, Transfer,
    Write,
    context::{Context, all, any, both, constant_value, either, negate, number},
    form::{Form, Named, Reached, Read, offset, reads, reads_in},
    relocation,
};

/// Facts that later steps need beside the model.
pub(crate) struct Facts<'a> {
    pub form: Form<'a>,
    pub model: InstructionModel,
    /// When the instruction transfers control.
    pub taken: Expr,
}

impl<'a> Facts<'a> {
    /// Everything but [`Transfer::link`] and [`Transfer::inverse`].
    pub fn new(form: Form<'a>) -> Result<Self, String> {
        let context = form.context;
        check_windows(&form)?;
        let reads = reads(context, &form.effects, &form.undefined);
        check_lists(&form, &reads)?;
        let accesses = Accesses::new(&form, &reads)?;
        let (memory, addresses) = memory(&form, &reads)?;
        let (taken, transfer) = transfer(&form, &memory, &addresses)?;
        let operands = (0..form.syntax.operands.len())
            .map(|i| {
                Ok(OperandModel {
                    registers: form.registers[i].clone(),
                    access: accesses.operand(i)?,
                    relocations: relocation::matching(context, form.syntax, i),
                })
            })
            .collect::<Result<_, String>>()?;
        let mut undefined = vec![];
        for case in &form.undefined {
            if form.possible(slice::from_ref(&case.condition))? {
                undefined.push(case.reason.clone());
            }
        }
        let mut model = InstructionModel {
            size: (form.syntax.pattern.len() / 8) as u8,
            operands,
            implicit: accesses.implicit()?,
            reads_no_flag: vec![],
            reads_pc: accesses
                .any_possible(&accesses.reads, Named::Fixed(context.machine.isa.pc))?,
            undefined,
            memory,
            transfer,
            delay_slots: form.delay_slots()?,
        };
        if model.can_read_flag() {
            model.reads_no_flag = reads_no_flag(&form);
        }
        Ok(Self { form, model, taken })
    }

    /// See [`crate::does_only_its_effects`].
    pub fn does_only_its_effects(&self) -> bool {
        crate::does_only_its_effects(self.form.syntax.form, &self.model)
    }

    /// Bytes of the instruction and its delay slots, if each slot holds an
    /// instruction of `slot_size` bytes.
    pub fn size_with_slots(&self, slot_size: u8) -> i64 {
        i64::from(self.model.size) + i64::from(self.model.delay_slots) * i64::from(slot_size)
    }

    /// The address after the instruction and its delay slots.
    pub fn return_address(&self, slot_size: u8) -> Expr {
        offset(self.form.own_address(), self.size_with_slots(slot_size))
    }

    /// The register that receives the return address of every transfer.
    pub fn find_link(&self, slot_size: u8) -> Result<Option<Base>, String> {
        let form = &self.form;
        let address = self.return_address(slot_size);
        for (guard, register, value) in form.register_writes() {
            // An address that is not always known is no link.
            let Some(value) = value.known() else {
                continue;
            };
            let named = form.name(register)?;
            if named == Named::Fixed(form.context.machine.isa.pc) || value.expr_width() != Some(32)
            {
                continue;
            }
            // Naming a hard-wired register discards the address.
            let used = negate(form.context.is_constant_register(register));
            let link = both(guard.clone(), equal(value.clone(), address.clone()));
            if form.implies(&[self.taken.clone(), used], &link)? {
                return Ok(Some(base(named)));
            }
        }
        Ok(None)
    }

    /// Whether `other` transfers in exactly the cases where this form does not,
    /// and is otherwise the same for equal operands.
    pub fn is_inverse(&self, other: &Self) -> Result<bool, String> {
        let (Some(transfer), Some(other_transfer)) = (&self.model.transfer, &other.model.transfer)
        else {
            return Ok(false);
        };
        let same_shape = transfer.conditional
            && other_transfer.conditional
            && transfer.target == other_transfer.target
            && matches!(
                transfer.target,
                Destination::Label(_) | Destination::Absolute(_) | Destination::Register(_)
            )
            && self.model.size == other.model.size
            && self.model.delay_slots == other.model.delay_slots
            && self.form.syntax.form.side_effects == other.form.syntax.form.side_effects
            && self.model.undefined.is_empty()
            && other.model.undefined.is_empty()
            && self.form.syntax.operands.len() == other.form.syntax.operands.len()
            && self.form.syntax.distinct == other.form.syntax.distinct;
        if !same_shape {
            return Ok(false);
        }
        for index in 0..self.form.syntax.operands.len() {
            let layout = |form: &Form| {
                let operand = form.operand(index);
                (operand.bits.len(), operand.operand.low_zeros)
            };
            let kinds = [&self.form, &other.form].map(|f| &f.operand(index).operand.kind);
            // Two fields of a rotated number can split the same bits differently.
            if layout(&self.form) != layout(&other.form)
                || kinds[0] != kinds[1]
                || matches!(kinds[0], OperandKind::Rotated { .. })
            {
                return Ok(false);
            }
            let values = [&self.form, &other.form].map(|f| f.allowed[index].clone());
            if values[0] != values[1] {
                let [ours, theirs] = values;
                let name = &self.form.syntax.form.name;
                let context = self.form.context;
                if !context.implies(name, &[], &[], &equal(ours, theirs), &[])? {
                    return Ok(false);
                }
            }
        }
        let opposite = equal(self.taken.clone(), not_expr(other.taken.clone()));
        if !self.form.implies(&[], &opposite)? {
            return Ok(false);
        }
        let pc = number(self.form.context.machine.isa.pc);
        let others = |form: &Form| -> Vec<Effect> {
            let effects = form.effects.iter();
            let kept = effects.filter(|e| e.is_memory() || *e.destination() != pc);
            kept.cloned().collect()
        };
        self.form
            .equivalent(&others(&self.form), &[], &others(&other.form))
    }
}

/// See [`InstructionModel::reads_no_flag`]. A value counts if the description has no read
/// of a flag any more after it is simplified for this value. This never asks the solver:
/// its time limit would make the answer, and so which rules are accepted, depend on how
/// busy the computer is. Whatever cannot be simplified reads a flag.
fn reads_no_flag(form: &Form) -> Vec<(usize, i64)> {
    let mut found = vec![];
    for (index, operand) in form.syntax.operands.iter().enumerate() {
        let OperandKind::Names(names) = &operand.operand.kind else {
            continue;
        };
        for (value, _) in names {
            let value = i64::from(*value);
            let mut chosen = vec![None; form.syntax.operands.len()];
            chosen[index] = operand.encode(value).ok();
            if chosen[index].is_some()
                && let Ok(Some(form)) = form.with_operands(&chosen)
                && !form.mentions_flag()
            {
                found.push((index, value));
            }
        }
    }
    found
}

fn base(named: Named) -> Base {
    match named {
        Named::Fixed(register) => Base::Fixed(register),
        Named::Operand(index) => Base::Operand(index),
    }
}

/// Refuses instructions that rename registers, as a call does with register
/// windows: they copy several registers that no operand names, to others. A
/// swap keeps every value under one of the same names, so it is allowed. So is
/// saving registers in ones that the ABI does not use, as traps can do.
fn check_windows(form: &Form) -> Result<(), String> {
    let context = form.context;
    let in_abi = |selector: &Expr| {
        let register = constant_value(selector).and_then(|number| context.register(number));
        register
            .is_some_and(|r| r != context.machine.isa.pc && context.abi.registers.get(r).is_some())
    };
    let (mut from, mut to) = (vec![], vec![]);
    for (_, register, value) in form.register_writes() {
        // A copy that happens only in some cases also counts, with a guard or because the
        // value is unknown in the others.
        let (RegisterValue::Known(value) | RegisterValue::KnownIf { value, .. }) = value;
        // Flags have one bit.
        if let Expr::ReadRegister {
            register: source,
            width: 32,
        } = value
            && source.as_ref() != register
            && in_abi(source)
            && in_abi(register)
        {
            from.push(source.as_ref());
            to.push(register);
        }
    }
    let renames = to.len() > 1 && from.iter().any(|source| !to.contains(source));
    if renames {
        return Err(format!(
            "it copies {} registers to others at once, as register windows do, but every name \
             must stand for one fixed register",
            to.len()
        ));
    }
    Ok(())
}

/// Bit N of a register list must stand for register N, because the assembler and the
/// disassembler take that for granted. So some access of this register must happen only if
/// the bit is set. This does not check that it happens whenever the bit is set. The effects
/// do not show the use of a register that always has the same value. Then no access of
/// another register may depend on the bit.
fn check_lists(form: &Form, reached: &[Reached]) -> Result<(), String> {
    let reads = reached.iter().filter_map(|reached| match &reached.read {
        Read::Register { selector, .. } => Some((selector, reached.path.clone())),
        _ => None,
    });
    let writes = form.register_writes();
    let writes = writes.map(|(guard, register, _)| (register, vec![guard.clone()]));
    let mut used = vec![];
    for (selector, path) in reads.chain(writes) {
        if let Named::Fixed(register) = form.name(selector)? {
            used.push((register, path));
        }
    }
    for (index, operand) in form.syntax.operands.iter().enumerate() {
        if operand.operand.kind != OperandKind::RegisterList {
            continue;
        }
        for &(bit, register) in &form.registers[index] {
            let is_constant = form.context.abi.registers.constant(register).is_some();
            let listed = form.listed(index, bit);
            let mut depends = false;
            for (_, path) in used.iter().filter(|(r, _)| is_constant || *r == register) {
                // A condition that never holds implies everything.
                depends = depends || form.implies(path, &listed)? && form.possible(path)?;
            }
            if depends == is_constant {
                let reason = match is_constant {
                    true => {
                        "that register always has the same value, and the effects use another \
                             one only if the bit is set"
                    }
                    false => "the effects have no use of that register that depends on the bit",
                };
                return Err(format!(
                    "operand `{}`: bit {bit} of a register list must stand for register {bit}, \
                     but {reason}. Correct the effects, or do not describe the operand as a \
                     register list",
                    operand.operand.name
                ));
            }
        }
    }
    Ok(())
}

/// Register accesses, by the operand or fixed register that they name.
struct Accesses<'f, 'a> {
    form: &'f Form<'a>,
    /// Conditions for each read and write.
    reads: Vec<(Named, Vec<Expr>)>,
    writes: Vec<(Named, Vec<Expr>)>,
}

impl<'f, 'a> Accesses<'f, 'a> {
    fn new(form: &'f Form<'a>, reached: &[Reached]) -> Result<Self, String> {
        let mut accesses = Self {
            form,
            reads: vec![],
            writes: vec![],
        };
        for Reached { read, path, .. } in reached {
            if let Read::Register { selector, .. } = read {
                let named = accesses.name(selector, path)?;
                accesses.reads.push((named, path.clone()));
            }
        }
        for (guard, register, _) in form.register_writes() {
            let is_constant = form.context.is_constant_register(register);
            if form.possible(&[guard.clone(), is_constant])? {
                return Err("it writes a register that the ABI says is hard-wired".into());
            }
            let path = vec![guard.clone()];
            let named = accesses.name(register, &path)?;
            accesses.writes.push((named, path));
        }
        Ok(accesses)
    }

    /// Like [`Form::name`], but a fixed register that is accessed only when a
    /// register list contains it belongs to the list.
    fn name(&self, selector: &Expr, path: &[Expr]) -> Result<Named, String> {
        let named = self.form.name(selector)?;
        if let Named::Fixed(register) = named {
            for (index, operand) in self.form.syntax.operands.iter().enumerate() {
                if operand.operand.kind != OperandKind::RegisterList {
                    continue;
                }
                let mut listed = self.form.registers[index].iter();
                if let Some((bit, _)) = listed.find(|(_, r)| *r == register)
                    && self.form.implies(path, &self.form.listed(index, *bit))?
                {
                    return Ok(Named::Operand(index));
                }
            }
        }
        Ok(named)
    }

    fn any_possible(&self, accesses: &[(Named, Vec<Expr>)], named: Named) -> Result<bool, String> {
        for (_, path) in accesses.iter().filter(|(other, _)| *other == named) {
            if self.form.possible(path)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// `selected` gives the registers that count, each with the condition under
    /// which it does.
    fn access(&self, named: Named, selected: &[(Expr, Expr)]) -> Result<Access, String> {
        let mut write = Write::Never;
        if self.any_possible(&self.writes, named)? {
            write = Write::Always;
            for (condition, register) in selected {
                let written = self.form.writes(register);
                if !self
                    .form
                    .implies(std::slice::from_ref(condition), &written)?
                {
                    write = Write::Sometimes;
                    break;
                }
            }
        }
        Ok(Access {
            read: self.any_possible(&self.reads, named)?,
            write,
        })
    }

    fn operand(&self, index: usize) -> Result<Access, String> {
        let form = self.form;
        let named = Named::Operand(index);
        let selected: Vec<_> = if form.selectors[index].is_some() {
            let selector = form.selector(named);
            vec![(
                negate(form.context.is_constant_register(&selector)),
                selector,
            )]
        } else {
            let listed = form.registers[index].iter();
            listed
                .map(|&(bit, register)| (form.listed(index, bit), number(register)))
                .collect()
        };
        self.access(named, &selected)
    }

    fn implicit(&self) -> Result<Vec<(ArchitecturalRegister, Access)>, String> {
        let context = self.form.context;
        let mut implicit = vec![];
        for &register in &context.registers {
            // Reads of hard-wired registers have become constants, and writes of
            // them are errors.
            if register == context.machine.isa.pc {
                continue;
            }
            let always = (bool_const(true), number(register));
            let access = self.access(Named::Fixed(register), &[always])?;
            if access != Access::default() {
                implicit.push((register, access));
            }
        }
        Ok(implicit)
    }
}

/// Memory accesses, with the address of each as an expression.
fn memory(form: &Form, reads: &[Reached]) -> Result<(Vec<MemoryModel>, Vec<Expr>), String> {
    struct Found {
        write: bool,
        address: Expr,
        width: u16,
        /// Conditions under which some effect makes the access.
        paths: Vec<Expr>,
        /// Whether the loaded value is kept.
        used: Vec<Expr>,
    }
    let mut found: Vec<Found> = vec![];
    let mut record = |write, address: &Expr, width, path: Expr, used: Expr| {
        let same = |f: &&mut Found| (f.write, &f.address, f.width) == (write, address, width);
        match found.iter_mut().find(same) {
            Some(known) => {
                known.paths.push(path);
                known.used.push(used);
            }
            None => found.push(Found {
                write,
                address: address.clone(),
                width,
                paths: vec![path],
                used: vec![used],
            }),
        }
    };
    let kept = bool_const(true);
    for reached in reads.iter().filter(|r| r.effect.is_none()) {
        if let Read::Memory { address, width } = &reached.read
            && form.possible(&reached.path)?
        {
            let path = all(reached.path.clone());
            record(false, address, *width, path, kept.clone());
        }
    }
    for (index, effect) in form.effects.iter().enumerate() {
        for reached in reads.iter().filter(|r| r.effect == Some(index)) {
            if let Read::Memory { address, width } = &reached.read
                && form.possible(&reached.path)?
            {
                let used = match effect {
                    Effect::WriteRegister { register, .. } => {
                        negate(form.context.is_constant_register(register))
                    }
                    Effect::WriteMemory { .. } => kept.clone(),
                };
                record(false, address, *width, all(reached.path.clone()), used);
            }
        }
        if let Effect::WriteMemory {
            guard,
            address,
            width,
            ..
        } = effect
            && form.possible(std::slice::from_ref(guard))?
        {
            record(true, address, *width, guard.clone(), kept.clone());
        }
    }
    let mut models = vec![];
    let mut addresses = vec![];
    for access in found {
        let path = any(access.paths);
        models.push(MemoryModel {
            write: access.write,
            bytes: (access.width / 8) as u8,
            definite: form.implies(&access.used, &path)?,
            address: address(form, &access.address, &[path], false)?,
        });
        addresses.push(access.address);
    }
    Ok((models, addresses))
}

/// Finds a base register, operand and constant whose sum is `expr` whenever
/// the premises hold. `is_target` requires this only of sums that are aligned
/// instruction addresses, because a jump may clear low bits.
fn address(
    form: &Form,
    expr: &Expr,
    premises: &[Expr],
    is_target: bool,
) -> Result<Option<Address>, String> {
    if expr.expr_width() != Some(32) {
        return Ok(None);
    }
    let mut bases = vec![];
    let mut error = None;
    reads_in(form.context, expr, &mut vec![], &mut |read, _| {
        // A shift through the carry flag also reads a narrower register.
        if let Read::Register {
            selector,
            width: 32,
        } = read
        {
            match form.name(&selector) {
                Ok(named) if !bases.contains(&named) => bases.push(named),
                Ok(_) => {}
                Err(e) => error = Some(e),
            }
        }
    });
    if let Some(error) = error {
        return Err(error);
    }
    let numeric = form.context.operands_in(expr).into_iter();
    let numeric = numeric.filter_map(|i| Some((Some(i), form.value(i)?)));
    let offsets: Vec<_> = std::iter::once((None, constant(0, 32)))
        .chain(numeric)
        .collect();
    let alignment = i64::from(form.context.machine.instruction_alignment);
    for named in bases {
        let value = form.context.read(form.selector(named), 32);
        for (operand, distance) in &offsets {
            let sum = match operand {
                Some(_) => add(value.clone(), distance.clone()),
                None => value.clone(),
            };
            for constant in constants(form, expr, &sum, premises, is_target, alignment)? {
                let sum = offset(sum.clone(), constant);
                let found = match is_target {
                    true => goes_to(form, expr, premises, &sum)?,
                    false => form.implies(premises, &equal(expr.clone(), sum))?,
                };
                if found {
                    return Ok(Some(Address {
                        base: base(named),
                        offset: *operand,
                        constant,
                    }));
                }
            }
        }
    }
    Ok(None)
}

/// Differences between `expr` and `sum` in a few states, most likely first. A
/// jump that clears low bits also shows differences that are not aligned.
fn constants(
    form: &Form,
    expr: &Expr,
    sum: &Expr,
    premises: &[Expr],
    is_target: bool,
    alignment: i64,
) -> Result<Vec<i64>, String> {
    let difference = sub(expr.clone(), sum.clone());
    let mut constants = vec![];
    for sample in &form.samples {
        if form.context.all_hold(premises, sample)? {
            let value = form.context.evaluate(&difference, sample)?.value as u32;
            constants.push(i64::from(value as i32));
        }
        // Without low bits to clear, every state gives the same constant.
        if constants.len() == if is_target { 8 } else { 1 } {
            break;
        }
    }
    if constants.is_empty() {
        constants.push(0);
    }
    constants.sort_by_key(|c| (c % alignment != 0, c.abs(), *c));
    constants.dedup();
    Ok(constants)
}

/// Whether an instruction can be at this address.
pub(crate) fn aligned(context: &Context, address: Expr) -> Expr {
    is_multiple(address, context.machine.instruction_alignment)
}

/// Whether an address is a multiple of `bytes`, which is a power of two.
pub fn is_multiple(address: Expr, bytes: u32) -> Expr {
    match bytes.trailing_zeros() as u16 {
        0 => bool_const(true),
        bits => equal(extract(address, bits - 1, 0), constant(0, bits)),
    }
}

/// Splits a guarded value or sum at the `Select`s in it.
fn cases(guard: Expr, value: &Expr) -> Vec<(Expr, Expr)> {
    match value {
        Expr::Select {
            condition,
            when_true,
            when_false,
        } => {
            let taken = both(guard.clone(), (**condition).clone());
            let other = both(guard, negate((**condition).clone()));
            [cases(taken, when_true), cases(other, when_false)].concat()
        }
        Expr::Add(a, b) => {
            let sums = cases(guard, a).into_iter().flat_map(|(guard, a)| {
                let sums = cases(guard, b).into_iter();
                sums.map(move |(guard, b)| (guard, add(a.clone(), b)))
            });
            sums.collect()
        }
        _ => vec![(guard, value.clone())],
    }
}

/// The address after the instruction and its delay slots. `None` if it depends
/// on which instructions are in the slots.
fn next_address(form: &Form) -> Result<Option<Expr>, String> {
    let size = form.syntax.pattern.len();
    let slots = usize::from(form.delay_slots()?);
    let mut others = form.context.machine.isa.instructions.iter();
    let known = slots == 0 || others.all(|instruction| instruction.width == size);
    let distance = (size / 8 * (slots + 1)) as i64;
    Ok(known.then(|| offset(form.own_address(), distance)))
}

/// When the instruction transfers control, and how.
fn transfer(
    form: &Form,
    memory: &[MemoryModel],
    addresses: &[Expr],
) -> Result<(Expr, Option<Transfer>), String> {
    let context = form.context;
    let pc = context.machine.isa.pc;
    let accesses = Accesses {
        form,
        reads: vec![],
        writes: vec![],
    };
    let own = form.own_address();
    let next = next_address(form)?;
    let mut taken = bool_const(false);
    let mut target: Option<Expr> = None;
    for (guard, register, value) in form.register_writes() {
        // Writes through an operand that names the PC are left to the operand.
        if accesses.name(register, std::slice::from_ref(guard))? != Named::Fixed(pc) {
            continue;
        }
        let value = value.known().ok_or("it can jump to an unknown address")?;
        // Some specifications write the next address when a branch is not taken.
        let mut jumps = vec![];
        let all = cases(guard.clone(), value);
        let count = all.len();
        for (guard, value) in all {
            let continues = match &next {
                Some(next) => form.implies(
                    std::slice::from_ref(&guard),
                    &equal(value.clone(), next.clone()),
                )?,
                None => false,
            };
            if !continues {
                jumps.push((guard, value));
            }
        }
        if jumps.len() == count {
            jumps = vec![(guard.clone(), value.clone())];
        }
        for (guard, value) in jumps {
            if !form.possible(std::slice::from_ref(&guard))? {
                continue;
            }
            target = Some(match target {
                None => value,
                Some(other) => select(guard.clone(), value, other),
            });
            taken = either(taken, guard);
        }
    }
    let Some(target) = target else {
        return Ok((taken, None));
    };
    let premises = [taken.clone(), aligned(context, own.clone())];
    let conditional = !form.implies(&[], &taken)?;
    let transfer = Transfer {
        target: destination(form, &target, &premises, &own, memory, addresses)?,
        conditional,
        link: None,
        inverse: None,
    };
    Ok((taken, Some(transfer)))
}

/// Whether a transfer goes to `claimed` if that is an aligned address, which it
/// must be in some state. Otherwise any claim about it would hold.
fn goes_to(form: &Form, target: &Expr, premises: &[Expr], claimed: &Expr) -> Result<bool, String> {
    let aligned = aligned(form.context, claimed.clone());
    let premises = [premises, &[aligned]].concat();
    let holds = form.implies(&premises, &equal(target.clone(), claimed.clone()))?;
    Ok(holds && form.possible(&premises)?)
}

fn destination(
    form: &Form,
    target: &Expr,
    premises: &[Expr],
    own: &Expr,
    memory: &[MemoryModel],
    addresses: &[Expr],
) -> Result<Destination, String> {
    let is_target = |claimed: &Expr| goes_to(form, target, premises, claimed);
    for index in form.context.operands_in(target) {
        let operand = form.operand(index).operand;
        let value = || form.value(index).expect("it is a number");
        match operand.kind {
            OperandKind::Immediate { .. } if is_target(&value())? => {
                return Ok(Destination::Absolute(index));
            }
            OperandKind::PcRelative { .. } => {}
            _ => continue,
        }
        let distance = value();
        let label = add(own.clone(), distance);
        if is_target(&label)? {
            return Ok(Destination::Label(index));
        }
        // A constant error can only be a mistake in the syntax table.
        for error in constants(form, target, &label, premises, false, 1)? {
            let actual = offset(label.clone(), error);
            if form.implies(premises, &equal(target.clone(), actual))? {
                return Err(format!(
                    "operand `{}` is {error} less than the distance to the target",
                    operand.name
                ));
            }
        }
    }
    if let Some(address) = address(form, target, premises, true)? {
        return Ok(Destination::Register(address));
    }
    for (index, (access, address)) in memory.iter().zip(addresses).enumerate() {
        if access.write || access.bytes != 4 {
            continue;
        }
        let loaded = read_memory(address.clone(), 32);
        if is_target(&loaded)? {
            return Ok(Destination::Memory(index));
        }
    }
    Ok(Destination::Other)
}

#[cfg(test)]
mod tests {
    use isa_abi::Abi;
    use isa_spec::{
        instruction_semantics::{
            and_expr, bool_const, derived_value, field_is, or_expr, zero_extend,
        },
        isa_specification::{Instruction, Undefined, dv},
        machine::Machine,
    };

    use super::*;
    use crate::{TargetModel, form::Read};

    fn public() -> Vec<(Machine, Abi)> {
        let mut all = toy_isas::all();
        all.extend([
            (isa_riscv::machine(), isa_riscv::abi::ilp32()),
            (isa_or1k::machine(), isa_or1k::abi::abi()),
            (isa_lanai::machine(), isa_lanai::abi::abi()),
            (isa_arm::machine(), isa_arm::abi::aapcs32()),
        ]);
        all
    }

    /// The operators of each instruction that reads no flag with them, by their names.
    fn without_flag(model: &TargetModel) -> Vec<(String, Vec<String>)> {
        let forms = model.syntax.forms.iter().zip(&model.instructions);
        let forms = forms.filter(|(_, facts)| !facts.reads_no_flag.is_empty());
        let forms = forms.map(|(form, facts)| {
            let names = facts.reads_no_flag.iter().map(|(operand, value)| {
                let OperandKind::Names(names) = &form.operands[*operand].operand.kind else {
                    panic!("only operands with names count");
                };
                let mut names = names.iter();
                let named = names.find(|(known, _)| i64::from(*known) == *value);
                named.expect("it has a name").1.clone()
            });
            (form.form.name.clone(), names.collect())
        });
        forms.collect()
    }

    /// For every other name, a flag is read in some case, and the solver knows it. So no name
    /// counts as a reader only because nobody could decide it.
    #[test]
    fn every_name_is_decided() {
        for (machine, abi) in public() {
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let context = Context::new(&machine, &abi, model.question_limit);
            let mut readers = 0;
            let forms = model.syntax.forms.iter().zip(&model.instructions);
            for (syntax, facts) in forms.filter(|(_, facts)| facts.can_read_flag()) {
                let form = Form::new(&context, syntax).unwrap();
                for (index, operand) in syntax.operands.iter().enumerate() {
                    let OperandKind::Names(names) = &operand.operand.kind else {
                        continue;
                    };
                    for (value, name) in names {
                        let value = i64::from(*value);
                        if facts.reads_no_flag.contains(&(index, value)) {
                            continue;
                        }
                        let mut chosen = vec![None; syntax.operands.len()];
                        chosen[index] = Some(operand.encode(value).unwrap());
                        let Some(form) = form.with_operands(&chosen).unwrap() else {
                            continue;
                        };
                        let reads = reads(&context, &form.effects, &form.undefined);
                        let mut flags = reads.iter().filter(|reached| {
                            matches!(reached.read, Read::Register { width: 1, .. })
                        });
                        let happens = flags.any(|reached| form.possible(&reached.path).unwrap());
                        assert!(happens, "{}: {} {name}", machine.name, syntax.form.name);
                        readers += 1;
                    }
                }
            }
            println!("{}: {readers} names read a flag", machine.name);
        }
    }

    #[test]
    fn only_lanai_has_names_that_decide_it() {
        for (machine, abi) in public() {
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let found = without_flag(&model);
            if machine.name != "lanai" {
                assert_eq!(found, [], "{}", machine.name);
                continue;
            }
            println!("{found:?}");
            for (form, names) in &found {
                // The conditions "always" and "never" need no flag either.
                let expected: &[&str] = match form.contains("_RRM") {
                    true => &["add", "sub", "and", "or", "xor"],
                    false => &["t", "f"],
                };
                assert_eq!(names, expected, "{form}");
            }
            let found = found.iter().filter(|(form, _)| form.contains("_RRM"));
            // All others, such as those that shift or use the base alone, never read a flag.
            let forms = model.syntax.forms.iter().zip(&model.instructions);
            let forms = forms.filter(|(form, _)| form.form.name.contains("_RRM"));
            let forms = forms.filter(|(_, facts)| facts.can_read_flag());
            assert_eq!(found.count(), forms.count());
        }
    }

    /// Wherever the description reads the flag for `add`, `add` counts as a reader, and
    /// nothing changes for the other operators.
    #[test]
    fn a_flag_counts_wherever_it_is_read() {
        let abi = isa_lanai::abi::abi();
        let usual = isa_lanai::machine();
        let names = |machine: &Machine| {
            let model = TargetModel::derive(machine, &abi).unwrap();
            let mut found = without_flag(&model).into_iter();
            found.find(|(form, _)| form == "ST_RRM").unwrap().1
        };
        assert_eq!(names(&usual), ["add", "sub", "and", "or", "xor"]);

        let model = TargetModel::derive(&usual, &abi).unwrap();
        let store = model.syntax.forms.iter().zip(&model.instructions);
        let (_, facts) = store
            .clone()
            .find(|(form, _)| form.form.name == "ST_RRM")
            .unwrap();
        let [(carry, _)] = facts.implicit[..] else {
            panic!("it reads only the carry flag");
        };
        let flag = || Expr::ReadRegister {
            register: Box::new(number(carry)),
            width: 1,
        };
        // The form for shifts has no operator.
        let with_is_add = |store: &mut Instruction| {
            for form in &mut store.forms {
                let value = match &*form.name {
                    "alu" => field_is("bbb", 0, 3),
                    _ => bool_const(false),
                };
                form.derived_values.push(dv("is_add", value));
            }
        };
        let changes: [(&str, fn(&mut Effect, Expr, Expr)); 3] = [
            ("guard", |effect, is_add, flag| {
                let (Effect::WriteMemory { guard, .. } | Effect::WriteRegister { guard, .. }) =
                    effect;
                *guard = and_expr(guard.clone(), or_expr(not_expr(is_add), flag));
            }),
            ("address", |effect, is_add, flag| {
                if let Effect::WriteMemory { address, .. } = effect {
                    let moved = add(address.clone(), zero_extend(flag, 32));
                    *address = select(is_add, moved, address.clone());
                }
            }),
            ("value", |effect, is_add, flag| {
                if let Effect::WriteMemory { value, width, .. } = effect
                    && *width == 32
                {
                    *value = select(is_add, zero_extend(flag, 32), value.clone());
                }
            }),
        ];
        for (place, change) in changes {
            let mut machine = usual.clone();
            let mut all = machine.isa.instructions.iter_mut();
            let store = all.find(|i| i.name == "rrm_store").unwrap();
            with_is_add(store);
            for effect in &mut store.effects {
                change(effect, derived_value("is_add"), flag());
            }
            assert_eq!(names(&machine), ["sub", "and", "or", "xor"], "{place}");
        }
        let mut machine = usual.clone();
        let mut all = machine.isa.instructions.iter_mut();
        let store = all.find(|i| i.name == "rrm_store").unwrap();
        with_is_add(store);
        for form in &mut store.forms {
            form.undefined.push(Undefined {
                condition: and_expr(derived_value("is_add"), flag()),
                reason: "the flag is set".into(),
            });
        }
        assert_eq!(names(&machine), ["sub", "and", "or", "xor"]);
    }

    /// A flag that may keep its old value counts as read, whatever the operator is.
    #[test]
    fn a_write_that_may_not_happen_needs_the_old_flag() {
        let (machine, abi) = (isa_lanai::machine(), isa_lanai::abi::abi());
        let mut model = TargetModel::derive(&machine, &abi).unwrap();
        let mut all = model.instructions.iter_mut();
        let facts = all.find(|facts| !facts.reads_no_flag.is_empty()).unwrap();
        let (operand, value) = facts.reads_no_flag[0];
        let chosen = |index| (index == operand).then_some(value);
        assert_eq!(facts.implicit_with(chosen), []);
        assert_eq!(facts.implicit_with(|_| None), facts.implicit);
        // The same number for another operand says nothing.
        let other = |index| (index != operand).then_some(value);
        assert_eq!(facts.implicit_with(other), facts.implicit);
        facts.implicit[0].1.write = Write::Sometimes;
        let [(_, access)] = facts.implicit_with(chosen)[..] else {
            panic!("the flag is still there");
        };
        assert!(access.read && access.needs_old_value());
    }
}
