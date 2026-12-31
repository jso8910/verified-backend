//! Looks for a state in which all assumptions of a claim are true.
//!
//! If the solver runs out of time at the question whether they contradict each other, one
//! such state answers it. Only [`is_example`] decides about a state, with the evaluator.
//! [`find`] starts anywhere and changes one input at a time, so that fewer assumptions are
//! false. If it finds nothing, that says nothing.
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
};

use isa_spec::{
    claim::{Defined, Definition, Example},
    evaluator::{EvalError, Fault, ReadState, evaluate_with_endianness},
    instruction_semantics::Expr,
    machine::Endianness,
    semantic_matching::BitWord,
};

use crate::context::{constant_value, mix, visit};

/// How often one input changes. A count and no time, so that the same rule always gets the
/// same answer.
const CHANGES: u64 = 4000;

/// Whether every assumption is true in this state. What the example does not say has no
/// value, so nothing that depends on it is true.
pub fn is_example(
    example: &Example,
    assumptions: &[Expr],
    definitions: &[Definition],
    order: Endianness,
) -> bool {
    let Ok(defined) = Defined::new(example, definitions, order) else {
        return false;
    };
    let mut all = assumptions.iter();
    all.all(|expr| evaluate_with_endianness(expr, &defined, order) == Ok(BitWord::bool(true)))
}

/// An example for `assumptions`. `parts` are the conjunctions of these taken apart, each with
/// the definitions that it needs. They only show better what is still false.
pub fn find(
    assumptions: &[Expr],
    parts: Vec<(Expr, Vec<Definition>)>,
    definitions: &[Definition],
    order: Endianness,
) -> Option<Example> {
    let mut search = Search::new(parts, order);
    let mut false_parts = search.calculate_all()?;
    for change in 0..CHANGES {
        if false_parts.is_empty() {
            break;
        }
        search.change_one(change, &mut false_parts);
    }
    // With everything that the assumptions themselves read.
    let state = &search.state;
    state.read.take();
    let defined = Defined::new(state, definitions, order).ok()?;
    for assumption in assumptions {
        evaluate_with_endianness(assumption, &defined, order).ok()?;
    }
    let read = state.read.take();
    let registers = read.registers.into_iter();
    let registers = registers.map(|(width, value)| {
        let selector = BitWord::new(value, width);
        Some((selector, state.read_register(selector).ok()?))
    });
    let bytes = read.bytes.into_iter();
    let example = Example {
        registers: registers.collect::<Option<_>>()?,
        memory: bytes
            .map(|address| (address, state.byte(address)))
            .collect(),
    };
    is_example(&example, assumptions, definitions, order).then_some(example)
}

/// What an evaluation has read.
#[derive(Default)]
struct Inputs {
    /// Width and value of each selector.
    registers: BTreeSet<(u16, u128)>,
    bytes: BTreeSet<u128>,
}

/// One input that can change.
#[derive(Clone, Copy)]
enum Input {
    Register(BitWord),
    /// Address and width of a value in memory.
    Memory(BitWord, u16),
}

/// A state with a value for everything. What nobody has chosen is arbitrary.
struct State {
    registers: HashMap<BitWord, BitWord>,
    bytes: HashMap<u128, u8>,
    /// The width of each register that a constant selects.
    fixed: HashMap<BitWord, u16>,
    /// That of the others, by the width of their selector.
    computed: HashMap<u16, u16>,
    read: RefCell<Inputs>,
}

impl State {
    fn byte(&self, address: u128) -> u8 {
        let chosen = self.bytes.get(&address).copied();
        chosen.unwrap_or_else(|| mix(1, address as u64) as u8)
    }
}

impl ReadState for State {
    fn read_register(&self, selector: BitWord) -> Result<BitWord, Fault> {
        let fixed = self.fixed.get(&selector);
        let width = fixed.or_else(|| self.computed.get(&selector.width));
        let width = *width.ok_or(Fault::Unmapped)?;
        let mut read = self.read.borrow_mut();
        read.registers.insert((selector.width, selector.value));
        let chosen = self.registers.get(&selector).copied();
        Ok(chosen.unwrap_or_else(|| {
            let value = mix(selector.width.into(), selector.value as u64);
            BitWord::new(value.into(), width)
        }))
    }

    fn register_width(&self, selector: BitWord) -> Result<u16, Fault> {
        self.read_register(selector).map(|value| value.width)
    }

    fn read_byte(&self, address: u128) -> Result<u8, Fault> {
        self.read.borrow_mut().bytes.insert(address);
        Ok(self.byte(address))
    }

    fn check_store(&self, _: u128) -> Result<(), Fault> {
        Ok(())
    }
}

struct Part {
    expr: Expr,
    definitions: Vec<Definition>,
    /// At the last evaluation. Nothing else can change the value.
    read: Inputs,
}

struct Search {
    parts: Vec<Part>,
    state: State,
    order: Endianness,
}

impl Search {
    fn new(parts: Vec<(Expr, Vec<Definition>)>, order: Endianness) -> Self {
        let mut state = State {
            registers: HashMap::new(),
            bytes: HashMap::new(),
            fixed: HashMap::new(),
            computed: HashMap::new(),
            read: RefCell::default(),
        };
        for (expr, definitions) in &parts {
            let is_name = |register| definitions.iter().any(|d| d.name == register);
            let values = definitions.iter().map(|definition| &definition.value);
            for expr in values.chain([expr]) {
                visit(expr, &mut |expr| {
                    let Expr::ReadRegister { register, width } = expr else {
                        return;
                    };
                    match constant_value(register) {
                        Some(register) if is_name(register) => {}
                        Some(register) => drop(state.fixed.insert(register, *width)),
                        None => {
                            let selector = register.expr_width().unwrap_or_default();
                            state.computed.insert(selector, *width);
                        }
                    }
                });
            }
        }
        let parts = parts.into_iter().map(|(expr, definitions)| Part {
            expr,
            definitions,
            read: Inputs::default(),
        });
        Self {
            parts: parts.collect(),
            state,
            order,
        }
    }

    /// Whether a part is true, and what that depends on.
    fn calculate(&self, part: &Part) -> Result<(bool, Inputs), EvalError> {
        self.state.read.take();
        let defined = Defined::new(&self.state, &part.definitions, self.order)?;
        let value = evaluate_with_endianness(&part.expr, &defined, self.order)?;
        Ok((value == BitWord::bool(true), self.state.read.take()))
    }

    /// The numbers of the parts that are false. `None` if one has no value.
    fn calculate_all(&mut self) -> Option<BTreeSet<usize>> {
        self.calculate_some(&Vec::from_iter(0..self.parts.len()))
    }

    fn calculate_some(&mut self, parts: &[usize]) -> Option<BTreeSet<usize>> {
        let mut all_false = BTreeSet::new();
        for &index in parts {
            let (is_true, read) = self.calculate(&self.parts[index]).ok()?;
            self.parts[index].read = read;
            if !is_true {
                all_false.insert(index);
            }
        }
        Some(all_false)
    }

    /// Gives one input of a false part the value with which the fewest parts are false.
    fn change_one(&mut self, change: u64, false_parts: &mut BTreeSet<usize>) {
        let random = |what: u64, count: usize| (mix(change, what) % count as u64) as usize;
        let chosen = random(0, false_parts.len());
        let index = *false_parts.iter().nth(chosen).expect("one is false");
        let mut best = vec![];
        let mut fewest = usize::MAX;
        for (input, values) in self.candidates(index, change) {
            let depends = |part: &Part| match input {
                Input::Register(register) => {
                    let register = (register.width, register.value);
                    part.read.registers.contains(&register)
                }
                Input::Memory(..) => !part.read.bytes.is_empty(),
            };
            let affected = self.parts.iter().enumerate();
            let affected = affected.filter(|(_, part)| depends(part));
            let affected: Vec<_> = affected.map(|(index, _)| index).collect();
            let old = self.value(input);
            for value in values {
                if value == old.value {
                    continue;
                }
                self.set(input, value);
                let results = affected.iter().map(|i| self.calculate(&self.parts[*i]));
                let count = results.filter(|r| !matches!(r, Ok((true, _)))).count();
                // Those that do not depend on it stay as they are.
                let others = false_parts.iter().filter(|i| !affected.contains(i));
                let count = count + others.count();
                if count < fewest {
                    fewest = count;
                    best.clear();
                }
                if count == fewest {
                    best.push((input, value, affected.clone()));
                }
            }
            self.set(input, old.value);
        }
        if best.is_empty() {
            return;
        }
        let (input, value, affected) = best.swap_remove(random(1, best.len()));
        let old = self.value(input).value;
        self.set(input, value);
        match self.calculate_some(&affected) {
            Some(now_false) => {
                false_parts.retain(|index| !affected.contains(index));
                false_parts.extend(now_false);
            }
            // A part has no value any more.
            None => {
                self.set(input, old);
                self.calculate_some(&affected);
            }
        }
    }

    /// The inputs of a part, each with values for it: those of everything in the part, because
    /// most assumptions compare two of them, and some near these. All are cut to its width.
    fn candidates(&self, index: usize, change: u64) -> Vec<(Input, BTreeSet<u128>)> {
        let part = &self.parts[index];
        let registers = part.read.registers.iter();
        let registers =
            registers.map(|(width, value)| Input::Register(BitWord::new(*value, *width)));
        let mut inputs: Vec<_> = registers.collect();
        let mut found = BTreeSet::new();
        if let Ok(defined) = Defined::new(&self.state, &part.definitions, self.order) {
            let values = part.definitions.iter().map(|definition| &definition.value);
            for expr in values.chain([&part.expr]) {
                visit(expr, &mut |expr| {
                    let value = |expr| evaluate_with_endianness(expr, &defined, self.order).ok();
                    if let Expr::ReadMemory { address, width } = expr
                        && let Some(address) = value(address)
                    {
                        inputs.push(Input::Memory(address, *width));
                    }
                    if let Some(value) = value(expr) {
                        found.insert(value.value);
                    }
                });
            }
        }
        let near = |input: Input| {
            let old = self.value(input);
            let short = |value: u128| BitWord::new(value, old.width).value;
            let random = mix(change, 2).into();
            let bit = 1 << (mix(change, 3) % u64::from(old.width));
            let mut values = BTreeSet::from([0, short(random), bit, short(!0), old.value ^ bit]);
            for value in &found {
                let near = [
                    *value,
                    value.wrapping_add(1),
                    value.wrapping_sub(1),
                    old.value.wrapping_sub(*value),
                    old.value.wrapping_add(*value),
                ];
                values.extend(near.map(short));
            }
            (input, values)
        };
        inputs.into_iter().map(near).collect()
    }

    fn value(&self, input: Input) -> BitWord {
        match input {
            Input::Register(selector) => {
                let value = self.state.read_register(selector);
                value.expect("a part has read it")
            }
            Input::Memory(address, width) => {
                let bytes = self.bytes(address, width);
                let value = bytes.fold(0, |value, (address, low)| {
                    value | u128::from(self.state.byte(address)) << low
                });
                BitWord::new(value, width)
            }
        }
    }

    /// The address of each byte of a value in memory, and its lowest bit in the value.
    fn bytes(&self, address: BitWord, width: u16) -> impl Iterator<Item = (u128, usize)> {
        let count = usize::from(width / 8);
        let order = self.order;
        (0..count).map(move |index| {
            let own = BitWord::new(address.value.wrapping_add(index as u128), address.width);
            (own.value, 8 * order.byte_position(index, count))
        })
    }

    fn set(&mut self, input: Input, value: u128) {
        match input {
            Input::Register(selector) => {
                let width = self.value(input).width;
                let value = BitWord::new(value, width);
                self.state.registers.insert(selector, value);
            }
            Input::Memory(address, width) => {
                let bytes = Vec::from_iter(self.bytes(address, width));
                for (address, low) in bytes {
                    self.state.bytes.insert(address, (value >> low) as u8);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use isa_spec::instruction_semantics::{
        add, and_expr, constant, equal, mul, read_memory, read_register, unsigned_less_than,
        zero_extend,
    };

    use super::*;
    use crate::context::{any, negate};

    const ORDERS: [Endianness; 2] = [Endianness::Little, Endianness::Big];

    fn unknown(number: u128, width: u16) -> Expr {
        read_register(constant(number, 9), width)
    }

    fn number(value: u128) -> Expr {
        constant(value, 32)
    }

    /// Without definitions.
    fn find_all(assumptions: &[Expr], order: Endianness) -> Option<Example> {
        let parts = assumptions.iter().map(|part| (part.clone(), vec![]));
        find(assumptions, parts.collect(), &[], order)
    }

    /// Values in as many registers as the class has.
    fn all_differ(values: u128) -> Vec<Expr> {
        let values: Vec<_> = (0..values).map(|number| unknown(number, 5)).collect();
        let pairs = values.iter().enumerate();
        let pairs = pairs.flat_map(|(index, a)| values[..index].iter().map(move |b| (a, b)));
        pairs
            .map(|(a, b)| negate(equal(a.clone(), b.clone())))
            .collect()
    }

    #[test]
    fn finds_what_the_assumptions_of_rules_are_like() {
        let [a, b, c, address] = [0, 1, 2, 3].map(|number| unknown(number, 32));
        let selector = unknown(4, 5);
        let candidates = [3, 7, 12].map(|number| equal(selector.clone(), constant(number, 5)));
        let low = |value: &Expr| and_expr(value.clone(), number(0xfff));
        let chosen = read_register(selector.clone(), 32);
        // The conditions of rules compare 64 bits.
        let long = |value: &Expr| zero_extend(value.clone(), 64);
        for assumptions in [
            all_differ(32),
            vec![any(candidates), equal(chosen, number(5))],
            vec![
                equal(and_expr(address.clone(), number(3)), number(0)),
                equal(read_memory(address.clone(), 32), a.clone()),
                equal(read_memory(address, 16), constant(0x1234, 16)),
            ],
            vec![
                equal(low(&a), number(0)),
                unsigned_less_than(number(0x7fff_0000), a.clone()),
                unsigned_less_than(a.clone(), number(0x8000_0000)),
            ],
            vec![
                unsigned_less_than(constant(100, 64), long(&a)),
                unsigned_less_than(long(&a), constant(102, 64)),
            ],
            vec![
                equal(add(a.clone(), b.clone()), number(77)),
                equal(b, c.clone()),
                negate(equal(c, number(0))),
            ],
        ] {
            for order in ORDERS {
                let example = find_all(&assumptions, order).expect("there is one");
                assert!(is_example(&example, &assumptions, &[], order));
            }
        }
    }

    #[test]
    fn a_contradiction_has_no_example() {
        let [a, address] = [0, 1].map(|number| unknown(number, 32));
        let loaded = |width| read_memory(address.clone(), width);
        for assumptions in [
            all_differ(33),
            vec![constant(0, 1)],
            vec![equal(a.clone(), number(1)), equal(a.clone(), number(2))],
            vec![
                unsigned_less_than(a.clone(), number(5)),
                unsigned_less_than(number(4), a.clone()),
            ],
            vec![
                equal(loaded(16), constant(0x1111, 16)),
                equal(loaded(8), constant(0x12, 8)),
            ],
            // A square is no 2 modulo 4.
            vec![equal(and_expr(mul(a.clone(), a), number(3)), number(2))],
        ] {
            for order in ORDERS {
                assert_eq!(find_all(&assumptions, order), None, "{assumptions:?}");
            }
        }
    }

    /// The evaluator gets the assumptions themselves, also if the parts say less.
    #[test]
    fn every_assumption_counts() {
        let a = unknown(0, 32);
        let assumptions = [equal(a.clone(), number(1)), equal(a.clone(), number(2))];
        let parts = vec![(assumptions[0].clone(), vec![])];
        assert_eq!(find(&assumptions, parts, &[], Endianness::Little), None);

        let is_one = &assumptions[..1];
        let one = Example {
            registers: HashMap::from([(BitWord::new(0, 9), BitWord::new(1, 32))]),
            memory: HashMap::new(),
        };
        let is_true = |example: &Example, assumptions: &[Expr], definitions: &[Definition]| {
            is_example(example, assumptions, definitions, Endianness::Little)
        };
        assert!(is_true(&one, is_one, &[]));
        assert!(!is_true(&one, &assumptions, &[]));
        // Without a value, nothing is true.
        assert!(!is_true(&Example::default(), is_one, &[]));
        let any_value = [equal(a.clone(), a.clone())];
        assert!(!is_true(&Example::default(), &any_value, &[]));

        // The value of a name comes from its definition.
        let name = BitWord::new(0, 70);
        let named = [equal(Definition::read(name, 32), number(3))];
        for (value, expected) in [(2, true), (1, false)] {
            let definitions = [Definition {
                name,
                value: add(a.clone(), number(value)),
            }];
            assert_eq!(is_true(&one, &named, &definitions), expected);
        }
        let never = Definition {
            name,
            value: zero_extend(constant(0, 1), 32),
        };
        let part = vec![(named[0].clone(), vec![never.clone()])];
        assert_eq!(find(&named, part, &[never], Endianness::Little), None);
    }
}
