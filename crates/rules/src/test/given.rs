//! Runs instructions on given values, and shows what each one does. This uses the
//! evaluator of the random tester, and proves nothing.
//!
//! No value is made up. [`missing`] lists those that the instructions need and that nobody
//! gave. If a byte of memory is missing, or if the manual does not define an instruction,
//! the run stops there.
use std::collections::BTreeSet;

use super::*;
use crate::select::holds_numbers;

/// The value before an instruction, if nobody knows it.
const UNKNOWN: &str = "unknown";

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

/// Every value that the instructions need and that is not there, as an agent writes it.
/// Leaves out memory, because the instructions calculate its addresses.
pub fn missing(model: &TargetModel, steps: &[Step], values: &Values) -> BTreeSet<String> {
    let known = values.places.iter().map(|(place, _)| place.clone());
    let mut known: Vec<_> = known.collect();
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
        if values.pc.is_none() && (facts.reads_pc || has_pool) {
            missing.insert("pc".into());
        }
        known.extend(outputs(model, step));
    }
    missing
}

/// Runs the instructions in order. `registers` has the register of each operand of each
/// instruction, `None` if it is no register. Returns a line for each instruction, and the
/// last one says why the run stopped there, if it did.
pub fn run(
    model: &TargetModel,
    steps: &[Step],
    values: &Values,
    registers: Vec<Vec<Option<ArchitecturalRegister>>>,
) -> Result<Vec<String>, String> {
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
    let mut run = Run {
        model,
        decoder: &decoder,
        rule: &rule,
        case: case(model, steps, values, registers),
        loaded: vec![],
        stack_pointer: vec![],
        rng: StdRng::seed_from_u64(SEED),
    };
    let mut pools = vec![];
    let words = (0..steps.len()).map(|index| {
        let word = run.encode(index, &mut pools);
        word.map_err(|stop| {
            let (Stop::Skip(why) | Stop::Mistake(why) | Stop::Error(why)) = stop;
            format!("instruction {} cannot be encoded: {why}", index + 1)
        })
    });
    let words = words.collect::<Result<Vec<_>, _>>()?;
    let mut state = Partial {
        model,
        state: run.case.before.clone(),
    };
    let mut places = values.places.clone();
    let mut lines = vec![];
    for (index, (step, word)) in steps.iter().zip(words).enumerate() {
        let name = &model.syntax.forms[step.form].form.name;
        let known = |places: &[_], place: &Place| {
            let constant = match place {
                Place::Fixed(register) => model.abi.registers.constant(*register),
                Place::Virtual(_) => None,
            };
            held(places, place).or(constant)
        };
        let mut parts = vec![];
        for place in inputs(model, step) {
            let value = known(&places, &place).expect("no value is missing");
            parts.push(format!("{}={value:#x}", show(model, &place)));
        }
        if model.instructions[step.form].reads_pc {
            parts.push(format!("pc={:#x}", run.case.placements[index].address));
        }
        if let Some(first) = parts.first_mut() {
            first.insert_str(0, "reads ");
        }
        let memory = state.state.clone();
        let old = places.clone();
        let ran = run.step(index, word, &mut state, &mut places);
        let ran = match ran {
            Ok(ran) => ran,
            Err(NotRun::Error(error)) => return Err(format!("instruction {}: {error}", index + 1)),
            Err(error) => {
                let why = match error {
                    NotRun::NoInstruction => "it is no instruction with these operands".into(),
                    NotRun::Undefined(reason) => {
                        format!("the manual does not define it if {reason}")
                    }
                    NotRun::Failed(EvalError::Memory {
                        address,
                        fault: Fault::Unmapped,
                    }) => format!("the byte of memory at {address:#x} is missing"),
                    NotRun::Failed(error) => error.to_string(),
                    NotRun::Error(_) => unreachable!("handled before"),
                };
                let undefined = outputs(model, step).into_iter();
                let undefined = undefined.map(|place| show(model, &place) + ": undefined");
                parts.extend(undefined);
                parts.push(format!("STOPPED: {why}"));
                lines.push(line(index, name, &parts));
                break;
            }
        };
        for place in outputs(model, step) {
            let before = known(&old, &place).map_or(UNKNOWN.into(), |value| format!("{value:#x}"));
            let after = held(&places, &place).expect("the instruction wrote it");
            parts.push(format!("{}: {before} -> {after:#x}", show(model, &place)));
        }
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
        if model.instructions[step.form].transfer.is_some() {
            parts.push(match ran.target {
                Some(target) => format!("goes to {target:#x}"),
                None => "does not jump".into(),
            });
        }
        lines.push(line(index, name, &parts));
    }
    Ok(lines)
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
        Placement { address, pool }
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
    }
}

/// Everything that an instruction needs from a register, each once. A register that may
/// keep its old value counts.
fn inputs(model: &TargetModel, step: &Step) -> Vec<Place> {
    let operands = step.operands.iter().filter_map(|operand| match operand {
        Operand::Register { input, .. } => input.clone(),
        _ => None,
    });
    let implicit = model.instructions[step.form].implicit.iter();
    let implicit = implicit.filter(|(_, access)| access.needs_old_value());
    each_once(operands.chain(implicit.map(|(register, _)| Place::Fixed(*register))))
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
        Place::Fixed(register) => {
            let role = model.abi.registers.get(*register);
            role.map_or("pc".into(), |role| role.name.clone())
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
        let mut registers = self.model.machine.isa.registers.iter();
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
