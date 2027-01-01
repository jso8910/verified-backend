//! Runs instructions on given values, and shows what each one does. This uses the
//! evaluator of the random tester, and proves nothing.
//!
//! No value is made up. [`missing`] lists those that the instructions need and that nobody
//! gave. If a byte of memory is missing, or if the manual does not define an instruction,
//! the run stops there. It also stops before an instruction that reads what another one left
//! unknown.
use std::collections::BTreeSet;

use super::*;
use crate::{check::check_given, parse, select::holds_numbers};

/// A value that nobody knows.
const UNKNOWN: &str = "unknown";

/// The name of the PC, which has none in the ABI.
const PC: &str = "pc";

/// The values before the first instruction.
#[derive(Clone, Debug, Default)]
pub struct Values {
    pub places: Vec<(Place, u32)>,
    /// Signed 32-bit numbers, as in a rule.
    pub constants: Constants,
    /// Of symbols and labels.
    pub addresses: BTreeMap<String, u32>,
    /// The address of the first instruction.
    pub pc: Option<u32>,
    pub memory: BTreeMap<u32, u8>,
}

impl Values {
    /// Adds a value with its name as in a rule: `$a`, `#c`, `@s`, the ABI name of a
    /// register or flag, or `pc` for the address of the first instruction. A negative
    /// number is one with 32 bits.
    pub fn add(&mut self, model: &TargetModel, name: &str, value: i64) -> Result<(), String> {
        if !(i64::from(i32::MIN)..=i64::from(u32::MAX)).contains(&value) {
            return Err(format!("the value of `{name}` does not fit in 32 bits"));
        }
        let value = value as u32;
        match name.split_at_checked(1) {
            Some(("$", name)) if !name.is_empty() => {
                self.places.push((Place::Virtual(name.into()), value));
                return Ok(());
            }
            Some(("#", name)) if !name.is_empty() => {
                self.constants.insert(name.into(), (value as i32).into());
                return Ok(());
            }
            Some(("@", name)) if !name.is_empty() => {
                self.addresses.insert(name.into(), value);
                return Ok(());
            }
            _ => {}
        }
        if name == PC {
            return self.add_pc(model, value);
        }
        let abi = &model.abi.registers;
        let role = abi.named(name).ok_or_else(|| {
            format!(
                "`{name}` is no name of a value. Write `$a`, `#c` or `@s` as in a rule, the ABI \
                 name of a register or flag, or `{PC}` for the address of the first instruction"
            )
        })?;
        let register = role.register;
        if register == model.machine.isa.pc {
            return self.add_pc(model, value);
        }
        if let Some(constant) = abi.constant(register).filter(|constant| *constant != value) {
            return Err(format!("`{name}` is always {constant:#x}"));
        }
        if register.width < 32 && value >> register.width != 0 {
            return Err(format!("`{name}` has only {} bits", register.width));
        }
        let place = Place::Fixed(register);
        if held(&self.places, &place).is_some() {
            return Err(format!(
                "the register `{name}` is given twice, with two names"
            ));
        }
        self.places.push((place, value));
        Ok(())
    }

    fn add_pc(&mut self, model: &TargetModel, value: u32) -> Result<(), String> {
        let alignment = model.machine.instruction_alignment;
        if !value.is_multiple_of(alignment) {
            return Err(format!("`{PC}` must be a multiple of {alignment}"));
        }
        match self.pc.replace(value) {
            Some(_) => Err(format!("`{PC}` is given twice, with two names")),
            None => Ok(()),
        }
    }

    /// Adds bytes in the order of their addresses, such as `78 56 34 12`.
    pub fn add_memory(&mut self, address: u32, bytes: &str) -> Result<(), String> {
        for (offset, text) in (0..).zip(bytes.split_whitespace()) {
            let is_byte = text.len() == 2 && text.bytes().all(|c| c.is_ascii_hexdigit());
            let byte = u8::from_str_radix(text, 16).ok().filter(|_| is_byte);
            let byte = byte.ok_or_else(|| {
                format!("`{text}` is no byte. Write each byte with two digits, as in `78 56 34 12`")
            })?;
            let address = address.wrapping_add(offset);
            if self.memory.insert(address, byte).is_some() {
                return Err(format!("the byte of memory at {address:#x} is given twice"));
            }
        }
        Ok(())
    }
}

/// Reads instructions, written as in a rule. [`run`] says whether they can run.
pub fn read(model: &TargetModel, text: &str) -> Result<Vec<Step>, String> {
    let steps = parse::steps(model, text)?;
    match steps.is_empty() {
        true => Err("there are no instructions".into()),
        false => Ok(steps),
    }
}

/// Every value that the instructions need and that is not there, as an agent writes it.
/// Leaves out memory, because the instructions calculate its addresses.
fn missing(model: &TargetModel, steps: &[Step], values: &Values) -> BTreeSet<String> {
    let known = values.places.iter().map(|(place, _)| place.clone());
    let pc = Place::Fixed(model.machine.isa.pc);
    let mut known: Vec<_> = known.chain([pc.clone()]).collect();
    let mut missing = BTreeSet::new();
    for step in steps {
        let facts = &model.instructions[step.form];
        for place in inputs(model, step) {
            let is_constant = matches!(&place, Place::Fixed(register)
                if model.abi.registers.constant(*register).is_some());
            if !is_constant && !known.contains(&place) {
                missing.insert(show(model, &place));
            }
        }
        for operand in &step.operands {
            let (number, symbol) = match operand {
                Operand::Number(number)
                | Operand::Named(number)
                | Operand::Pool(PoolValue::Number(number)) => (Some(number), None),
                Operand::Symbol { symbol, .. } | Operand::Pool(PoolValue::Symbol(symbol)) => {
                    (None, Some(symbol))
                }
                Operand::Register { .. } => (None, None),
            };
            let constants = number.into_iter().flat_map(|number| number.constants());
            let constants = constants.filter(|name| !values.constants.contains_key(*name));
            missing.extend(constants.map(|name| format!("#{name}")));
            let symbol = symbol.filter(|name| !values.addresses.contains_key(*name));
            missing.extend(symbol.map(|name| format!("@{name}")));
        }
        let has_pool = step.operands.iter().any(|o| matches!(o, Operand::Pool(_)));
        if values.pc.is_none() && (facts.reads_pc || has_pool || inputs(model, step).contains(&pc))
        {
            missing.insert(PC.into());
        }
        known.extend(outputs(model, step));
    }
    missing
}

/// Runs instructions in order, and refuses only those that cannot run. In each instruction, different names are in
/// different registers, and between instructions each name keeps its value. Returns a line for each instruction, and the
/// last one says why the run stopped there, if it did.
pub fn run(model: &TargetModel, steps: &[Step], values: &Values) -> Result<Vec<String>, String> {
    check_given(model, steps)?;
    let missing = missing(model, steps, values);
    if !missing.is_empty() {
        let missing = Vec::from_iter(missing).join(", ");
        return Err(format!("these values are missing: {missing}"));
    }
    for (number, step) in (1..).zip(steps) {
        if !holds_numbers(model, step, Some(&values.constants))? {
            let name = &model.syntax.forms[step.form].form.name;
            return Err(format!(
                "instruction {number}, `{name}`, cannot hold its numbers"
            ));
        }
    }
    let registers = steps.iter().map(|step| choose_registers(model, step));
    let registers = registers.collect::<Result<_, _>>()?;
    let decoder = model.machine.isa.decode_index();
    // Only the steps count, and a number has no inputs.
    let rule = Rule {
        name: "instructions".into(),
        pattern: Node::Number(Number::Literal(0)),
        into: None,
        condition: None,
        action: Action::Select(steps.to_vec()),
        moves_sp: None,
    };
    let case = case(model, steps, values, registers);
    let mut run = Run::new(model, &decoder, &rule, None, vec![], case, SEED);
    let mut pools = vec![];
    let numbers = (0..steps.len()).map(|index| {
        let numbers = run.numbers(index, &mut pools);
        numbers.map_err(|stop| {
            let pool = run.case.placements[index].pool;
            let mut bytes = pool
                .into_iter()
                .flat_map(|word| (0..4).map(move |i| word.wrapping_add(i)));
            match (stop, bytes.find(|byte| values.memory.contains_key(byte))) {
                (Stop::Skip(why), Some(byte)) => format!(
                    "instruction {}: {why}: `memory` has a byte at {byte:#x}. Give another `{PC}`, or \
                     other addresses",
                    index + 1
                ),
                (stop, _) => cannot_encode(index, stop),
            }
        })
    });
    let numbers = numbers.collect::<Result<Vec<_>, _>>()?;
    let mut state = Partial {
        model,
        state: run.case.before.clone(),
    };
    // Those that the caller gave come last, so they count.
    let constants = model.abi.registers.constants.iter();
    let constants = constants.map(|(register, value)| (Place::Fixed(*register), *value));
    let mut places: Vec<_> = constants.chain(values.places.iter().cloned()).collect();
    let mut lines = vec![];
    for (index, (step, numbers)) in steps.iter().zip(&numbers).enumerate() {
        let name = &model.syntax.forms[step.form].form.name;
        // An operand can name the PC. Its value is the address of the instruction, also if
        // the ISA adds something when it is read.
        let address = run.case.placements[index].address;
        places.push((Place::Fixed(model.machine.isa.pc), address));
        let mut parts = vec![];
        let mut unknown = vec![];
        for place in inputs(model, step) {
            let shown = show(model, &place);
            // Each value that was not given is one that an instruction writes.
            parts.push(match held(&places, &place) {
                Some(value) => format!("{shown}={value:#x}"),
                None => {
                    unknown.push(format!("`{shown}`"));
                    format!("{shown}={UNKNOWN}")
                }
            });
        }
        if model.instructions[step.form].reads_pc {
            parts.push(format!("{PC}={address:#x}"));
        }
        if let Some(first) = parts.first_mut() {
            first.insert_str(0, "reads ");
        }
        if !unknown.is_empty() {
            let results = outputs(model, step).into_iter();
            parts.extend(results.map(|place| format!("{}: {UNKNOWN}", show(model, &place))));
            parts.push(format!(
                "STOPPED: an instruction before gave {} a value that the manual does not say",
                unknown.join(" and ")
            ));
            lines.push(line(index, name, &parts));
            break;
        }
        let memory = state.state.clone();
        let old = places.clone();
        let ran = run.step(index, numbers, &mut state, &mut places);
        let ran = match ran {
            Ok(ran) => ran,
            Err(NotRun::Stopped(stop)) => return Err(cannot_encode(index, stop)),
            Err(error) => {
                // Otherwise, the instruction has a result, and only nobody knows it.
                let result = match error {
                    NotRun::Undefined(_) => "undefined",
                    _ => UNKNOWN,
                };
                let why = match error {
                    NotRun::NoInstruction(_) => "it is no instruction with these operands".into(),
                    NotRun::Undefined(reason) => {
                        format!("the manual does not define it if {reason}")
                    }
                    NotRun::Failed(EvalError::Memory {
                        address,
                        fault: Fault::Unmapped,
                    }) => format!("the byte of memory at {address:#x} is missing"),
                    NotRun::Failed(error) => error.to_string(),
                    NotRun::Stopped(_) => unreachable!("handled before"),
                };
                let results = outputs(model, step).into_iter();
                let results = results.map(|place| format!("{}: {result}", show(model, &place)));
                parts.extend(results);
                parts.push(format!("STOPPED: {why}"));
                lines.push(line(index, name, &parts));
                break;
            }
        };
        for place in outputs(model, step) {
            let before = held(&old, &place).map_or(UNKNOWN.into(), |value| format!("{value:#x}"));
            let after = match ran.unknown.contains(&place) {
                true => UNKNOWN.into(),
                false => {
                    let after = held(&places, &place).expect("the instruction wrote it");
                    format!("{after:#x}")
                }
            };
            parts.push(format!("{}: {before} -> {after}", show(model, &place)));
        }
        // The state has some value there, but nobody may take it for the right one.
        places.retain(|(place, _)| !ran.unknown.contains(place));
        for (address, bytes, is_store) in ran.accesses {
            let before = bytes_at(&memory, address, bytes);
            parts.push(match is_store {
                true => {
                    let after = bytes_at(&state.state, address, bytes);
                    format!("memory at {address:#x}: {before} -> {after}")
                }
                false => format!("loads {before} at {address:#x}"),
            });
        }
        if ran.target.is_some() || model.instructions[step.form].transfer.is_some() {
            parts.push(match ran.target {
                Some(target) => format!("goes to {target:#x}"),
                None => "does not jump".into(),
            });
        }
        lines.push(line(index, name, &parts));
    }
    Ok(lines)
}

fn cannot_encode(index: usize, stop: Stop) -> String {
    let (Stop::Skip(why) | Stop::Mistake(why) | Stop::Error(why)) = stop;
    format!("instruction {} cannot be encoded: {why}", index + 1)
}

/// A register for each operand, `None` if it is no register. Different names are in
/// different registers, and none is in one that the instruction uses besides.
fn choose_registers(
    model: &TargetModel,
    step: &Step,
) -> Result<Vec<Option<ArchitecturalRegister>>, String> {
    let facts = &model.instructions[step.form];
    let places: Vec<_> = step.operands.iter().map(Operand::register).collect();
    let fixed = inputs(model, step).into_iter().chain(outputs(model, step));
    let fixed = fixed.filter_map(|place| match place {
        Place::Fixed(register) => Some(register),
        Place::Virtual(_) => None,
    });
    let fixed: Vec<_> = fixed.collect();
    // Every name with the registers that all of its operands can name.
    let mut names: Vec<(&str, Vec<ArchitecturalRegister>)> = vec![];
    for (place, facts) in places.iter().zip(&facts.operands) {
        let Some(Place::Virtual(name)) = place else {
            continue;
        };
        let can_be = |register: &_| facts.registers.iter().any(|(_, known)| known == register);
        match names.iter_mut().find(|(known, _)| known == name) {
            Some((_, registers)) => registers.retain(can_be),
            None => {
                let registers = facts.registers.iter().map(|(_, register)| *register);
                let is_free = |r: &_| model.is_allocatable(*r) && !fixed.contains(r);
                names.push((name, registers.filter(is_free).collect()));
            }
        }
    }
    let chosen = different(&names).ok_or_else(|| {
        let name = &model.syntax.forms[step.form].form.name;
        format!("`{name}` has too few registers for all of its names")
    })?;
    let registers = places.into_iter().map(|place| match place? {
        Place::Fixed(register) => Some(*register),
        Place::Virtual(name) => {
            let index = names.iter().position(|(known, _)| known == name);
            Some(chosen[index.expect("every name is in the list")])
        }
    });
    Ok(registers.collect())
}

/// One register for each name, all of them different.
fn different(names: &[(&str, Vec<ArchitecturalRegister>)]) -> Option<Vec<ArchitecturalRegister>> {
    let Some(((_, registers), others)) = names.split_last() else {
        return Some(vec![]);
    };
    // An instruction has few operands, so this is fast.
    registers.iter().find_map(|register| {
        let others = others.iter().map(|(name, registers)| {
            let rest = registers.iter().filter(|other| *other != register);
            (*name, rest.copied().collect())
        });
        let mut chosen = different(&others.collect::<Vec<_>>())?;
        chosen.push(*register);
        Some(chosen)
    })
}

fn line(index: usize, name: &str, parts: &[String]) -> String {
    let text = format!("{} {name}: {}", index + 1, parts.join(", "));
    text.trim_end_matches(": ").into()
}

/// One instruction after the other from the PC on, and then the words that they load from
/// near the code.
fn case(
    model: &TargetModel,
    steps: &[Step],
    values: &Values,
    registers: Vec<Vec<Option<ArchitecturalRegister>>>,
) -> Case {
    let mut before = MachineState::default();
    for register in &model.machine.isa.registers {
        if let Some(value) = model.abi.registers.constant(*register) {
            set(&mut before, *register, value);
        }
    }
    for (place, value) in &values.places {
        if let Place::Fixed(register) = place {
            set(&mut before, *register, *value);
        }
    }
    for (address, byte) in &values.memory {
        before.write_byte((*address).into(), *byte);
    }
    // Without a PC, no instruction depends on it, and no line shows an address.
    let mut next = values.pc.unwrap_or(0);
    let addresses = steps.iter().map(|step| {
        let address = next;
        next = next.wrapping_add(model.instructions[step.form].size.into());
        address
    });
    let addresses: Vec<_> = addresses.collect();
    let mut word = next.wrapping_add(3) & !3;
    let placements = steps.iter().zip(addresses).map(|(step, address)| {
        let has_pool = step.operands.iter().any(|o| matches!(o, Operand::Pool(_)));
        let pool = has_pool.then_some(word);
        if has_pool {
            word = word.wrapping_add(4);
        }
        Placement {
            address,
            pool,
            ..Placement::default()
        }
    });
    let placements = placements.collect();
    Case {
        about: About::Rule,
        placements,
        registers: Chosen::ForEachOperand(registers),
        values: BTreeMap::new(),
        constants: values.constants.clone(),
        addresses: values.addresses.clone(),
        before,
        unknown: vec![],
    }
}

/// Everything that an instruction needs from a register, each once. A register that may
/// keep its old value counts.
fn inputs(model: &TargetModel, step: &Step) -> Vec<Place> {
    let operands = step.operands.iter().filter_map(|operand| match operand {
        Operand::Register { input, .. } => input.clone(),
        _ => None,
    });
    let implicit = step.implicit(model).into_iter();
    let implicit = implicit.filter(|(_, access)| access.needs_old_value());
    each_once(operands.chain(implicit.map(|(register, _)| Place::Fixed(register))))
}

/// Every register that an instruction writes, or may write, each once.
fn outputs(model: &TargetModel, step: &Step) -> Vec<Place> {
    let operands = step.operands.iter().filter_map(|operand| match operand {
        Operand::Register { output, .. } => output.clone(),
        _ => None,
    });
    let implicit = model.instructions[step.form].implicit.iter();
    let implicit = implicit.filter(|(_, access)| access.write != Write::Never);
    each_once(operands.chain(implicit.map(|(register, _)| Place::Fixed(*register))))
}

fn each_once(places: impl Iterator<Item = Place>) -> Vec<Place> {
    let mut all = vec![];
    for place in places {
        if !all.contains(&place) {
            all.push(place);
        }
    }
    all
}

/// As in a rule.
fn show(model: &TargetModel, place: &Place) -> String {
    match place {
        Place::Virtual(name) => format!("${name}"),
        Place::Fixed(register) if *register == model.machine.isa.pc => PC.into(),
        Place::Fixed(register) => {
            let role = model.abi.registers.get(*register);
            role.map_or(PC.into(), |role| role.name.clone())
        }
    }
}

/// In the order of their addresses, `??` for one without a value.
fn bytes_at(state: &MachineState, address: u32, bytes: u16) -> String {
    let bytes = (0..bytes).map(|offset| {
        let byte = state.read_byte(address.wrapping_add(offset.into()).into());
        byte.map_or("??".into(), |byte| format!("{byte:02x}"))
    });
    bytes.collect::<Vec<_>>().join(" ")
}

/// A state in which registers and memory can have no value yet. Every register can be
/// written, and every byte of memory.
struct Partial<'m> {
    model: &'m TargetModel<'m>,
    state: MachineState,
}

impl ReadState for Partial<'_> {
    fn read_register(&self, selector: BitWord) -> Result<BitWord, Fault> {
        let value = self.state.read_register(selector);
        value.map_err(|_| Fault::Uninitialized)
    }

    fn register_width(&self, selector: BitWord) -> Result<u16, Fault> {
        let isa = &self.model.machine.isa;
        // The list has no PC.
        let mut registers = isa.registers.iter().chain([&isa.pc]);
        let register = registers.find(|register| self::selector(**register) == selector);
        register.map_or(Err(Fault::Unmapped), |register| Ok(register.width.into()))
    }

    fn read_byte(&self, address: u128) -> Result<u8, Fault> {
        self.state.read_byte(address)
    }

    fn check_store(&self, _address: u128) -> Result<(), Fault> {
        Ok(())
    }
}

impl State for Partial<'_> {
    fn write_register(&mut self, selector: BitWord, value: BitWord) {
        self.state.write_register(selector, value);
    }

    fn write_byte(&mut self, address: u128, value: u8) {
        self.state.write_byte(address, value);
    }
}
