//! Proves claims about resolved expressions for all operand values and states.
//!
//! An operand's raw bits are a virtual register, so one claim covers every
//! encoding of a form. The public evaluator and Z3 checker of `isa-spec` then
//! need no notion of an operand.
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    time::Duration,
};

use isa_abi::Abi;
use isa_spec::{
    decoded_program::Program,
    evaluator::{Fault, ReadState, evaluate_with_endianness},
    instruction_semantics::{
        Effect, Expr, and_expr, bool_const, constant, equal, not_expr, or_expr, read_register,
        select,
    },
    isa_specification::{
        ArchitecturalRegister, DecodedInstruction, ISA, Instruction, InstructionForm,
    },
    machine::Machine,
    semantic_matching::{BitWord, Equivalence, Z3EquivalenceManager},
};

/// Bounds one solver query. Exceeding it is an error, never an answer.
/// `Z3EquivalenceManager` stops after five seconds in any case.
const TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) struct Context<'a> {
    pub machine: &'a Machine,
    pub abi: &'a Abi,
    /// The ISA's registers and its PC.
    pub registers: Vec<ArchitecturalRegister>,
    /// Identifier width of the virtual registers that hold operands. Those of
    /// the ISA's registers are smaller.
    operand_width: u16,
    timeout: Duration,
    proved: RefCell<HashMap<Expr, bool>>,
}

/// A state, and an encoding given by the raw bits of its operands. Register and
/// memory contents are computed from `seed` when they are read.
#[derive(Clone, Debug)]
pub(crate) struct Sample {
    pub seed: u64,
    pub operands: Vec<BitWord>,
}

struct SampleState<'a> {
    context: &'a Context<'a>,
    sample: &'a Sample,
}

/// SplitMix64. Only the choice of samples depends on it, never a result.
pub(crate) fn mix(seed: u64, value: u64) -> u64 {
    let mut z = seed
        .wrapping_add(value.wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15))
        .wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl ReadState for SampleState<'_> {
    fn read_register(&self, selector: BitWord) -> Result<BitWord, Fault> {
        if selector.width == self.context.operand_width {
            return Ok(self.sample.operands[selector.value as usize]);
        }
        let register = self.context.register(selector).ok_or(Fault::Unmapped)?;
        let seed = self.sample.seed;
        let own = mix(seed, u64::from(register.identifier));
        let value = if register == self.context.machine.isa.pc {
            // An instruction's own address is always aligned.
            let alignment = u64::from(self.context.machine.instruction_alignment);
            (own / alignment * alignment).wrapping_add(self.context.machine.pc_read_offset.into())
        } else {
            // Equal and extreme values decide most comparisons.
            const EDGES: [u64; 8] = [0, 1, 2, 4, 0x7fff_ffff, 0x8000_0000, 0xffff_fffc, u64::MAX];
            match own >> 62 {
                0 => EDGES[(own >> 32) as usize % EDGES.len()],
                1 => mix(seed, u64::MAX),
                2 => own & 0xffff_fffc,
                _ => own,
            }
        };
        Ok(BitWord::new(value.into(), register.width.into()))
    }

    fn register_width(&self, selector: BitWord) -> Result<u16, Fault> {
        self.read_register(selector).map(|value| value.width)
    }

    fn read_byte(&self, address: u128) -> Result<u8, Fault> {
        Ok(mix(!self.sample.seed, address as u64) as u8)
    }

    fn check_store(&self, _address: u128) -> Result<(), Fault> {
        Ok(())
    }
}

pub(crate) fn constant_value(expr: &Expr) -> Option<BitWord> {
    match expr {
        Expr::Const { value, width } => Some(BitWord::new(*value, *width)),
        _ => None,
    }
}

fn is_bool(expr: &Expr, value: bool) -> bool {
    constant_value(expr) == Some(BitWord::bool(value))
}

/// Conjunction without constant parts.
pub(crate) fn both(a: Expr, b: Expr) -> Expr {
    match (&a, &b) {
        _ if is_bool(&a, false) || is_bool(&b, true) => a,
        _ if is_bool(&b, false) || is_bool(&a, true) => b,
        _ => and_expr(a, b),
    }
}

pub(crate) fn all(parts: impl IntoIterator<Item = Expr>) -> Expr {
    parts.into_iter().fold(bool_const(true), both)
}

pub(crate) fn either(a: Expr, b: Expr) -> Expr {
    match (&a, &b) {
        _ if is_bool(&a, true) || is_bool(&b, false) => a,
        _ if is_bool(&b, true) || is_bool(&a, false) => b,
        _ => or_expr(a, b),
    }
}

pub(crate) fn any(parts: impl IntoIterator<Item = Expr>) -> Expr {
    parts.into_iter().fold(bool_const(false), either)
}

pub(crate) fn negate(expr: Expr) -> Expr {
    match expr {
        Expr::Not(inner) => *inner,
        _ => match constant_value(&expr) {
            Some(value) => bool_const(value.value == 0),
            None => not_expr(expr),
        },
    }
}

/// Whether two register numbers name the same register. Numbers of different
/// widths never do.
pub(crate) fn same_register(a: &Expr, b: &Expr) -> Expr {
    if a == b {
        return bool_const(true);
    }
    match (constant_value(a), constant_value(b)) {
        (Some(a), Some(b)) => bool_const(a == b),
        _ if a.expr_width() != b.expr_width() => bool_const(false),
        _ => equal(a.clone(), b.clone()),
    }
}

/// Every expression inside `expr`, outermost first.
pub(crate) fn visit(expr: &Expr, found: &mut impl FnMut(&Expr)) {
    found(expr);
    expr.visit_children(|child| visit(child, found));
}

/// Splits conjunctions into facts without repeats.
fn conjuncts(expr: &Expr, facts: &mut Vec<Expr>) {
    match expr {
        Expr::And(a, b) if expr.expr_width() == Some(1) => {
            conjuncts(a, facts);
            conjuncts(b, facts);
        }
        _ if is_bool(expr, true) || facts.contains(expr) => {}
        _ => facts.push(expr.clone()),
    }
}

/// Whether one alternative of `expr` is a fact.
fn is_known(expr: &Expr, facts: &[Expr]) -> bool {
    match expr {
        Expr::Or(a, b) if expr.expr_width() == Some(1) => is_known(a, facts) || is_known(b, facts),
        Expr::Equal(a, b) if a == b => true,
        _ => is_bool(expr, true) || facts.contains(expr),
    }
}

impl<'a> Context<'a> {
    pub fn new(machine: &'a Machine, abi: &'a Abi) -> Self {
        let isa = &machine.isa;
        let mut registers = isa.registers.clone();
        if !registers.contains(&isa.pc) {
            registers.push(isa.pc);
        }
        let widths = registers.iter().map(|r| u16::from(r.identifier_width));
        // Holds any operand's index and the number 255.
        let operand_width = widths.fold(8, u16::max) + 1;
        Self {
            machine,
            abi,
            operand_width,
            registers,
            timeout: TIMEOUT,
            proved: RefCell::default(),
        }
    }

    pub fn register(&self, selector: BitWord) -> Option<ArchitecturalRegister> {
        let mut registers = self.registers.iter();
        let found = registers.find(|r| {
            u128::from(r.identifier) == selector.value
                && u16::from(r.identifier_width) == selector.width
        });
        found.copied()
    }

    /// The raw bits of an operand.
    pub fn operand(&self, index: usize, width: usize) -> Expr {
        read_register(constant(index as u128, self.operand_width), width as u16)
    }

    /// The operand whose raw bits `expr` reads directly.
    fn as_operand(&self, expr: &Expr) -> Option<usize> {
        let Expr::ReadRegister { register, .. } = expr else {
            return None;
        };
        let selector = constant_value(register)?;
        (selector.width == self.operand_width).then_some(selector.value as usize)
    }

    /// Operands that `expr` depends on.
    pub fn operands_in(&self, expr: &Expr) -> BTreeSet<usize> {
        let mut operands = BTreeSet::new();
        visit(expr, &mut |e| operands.extend(self.as_operand(e)));
        operands
    }

    /// Whether `expr` reads a register or memory.
    pub fn reads_state(&self, expr: &Expr) -> bool {
        let mut found = false;
        visit(expr, &mut |e| {
            found |= matches!(e, Expr::ReadMemory { .. })
                || matches!(e, Expr::ReadRegister { .. }) && self.as_operand(e).is_none();
        });
        found
    }

    /// Whether the ABI gives the register a hard-wired value.
    pub fn is_constant_register(&self, selector: &Expr) -> Expr {
        let constants = self.abi.registers.constants.iter();
        any(constants.map(|(register, _)| same_register(selector, &number(*register))))
    }

    /// The value of a register. The ABI says which ones are hard-wired.
    pub fn read(&self, selector: Expr, width: u16) -> Expr {
        self.read_if(selector, width, |_| true)
    }

    /// Like [`Self::read`], but leaves out the hard-wired registers for which
    /// `possible` refuses the condition that the selector names them.
    pub fn read_if(&self, selector: Expr, width: u16, possible: impl Fn(&Expr) -> bool) -> Expr {
        let read = read_register(selector.clone(), width);
        let constants = self.abi.registers.constants.iter().rev();
        constants.fold(read, |read, (register, value)| {
            let named = same_register(&selector, &number(*register));
            let value = || constant(u128::from(*value) & ((1 << width) - 1), width);
            match constant_value(&named) {
                Some(BitWord { value: 0, .. }) => read,
                Some(_) => value(),
                None if possible(&named) => select(named, value(), read),
                None => read,
            }
        })
    }

    pub fn evaluate(&self, expr: &Expr, sample: &Sample) -> Result<BitWord, String> {
        let state = SampleState {
            context: self,
            sample,
        };
        evaluate_with_endianness(expr, &state, self.machine.data_endianness)
            .map_err(|error| error.to_string())
    }

    fn holds(&self, expr: &Expr, sample: &Sample) -> Result<bool, String> {
        Ok(self.evaluate(expr, sample)?.value == 1)
    }

    /// Whether every premise holds. Later ones may be undefined if an earlier
    /// one is false, so they are not evaluated then.
    pub fn all_hold(&self, premises: &[Expr], sample: &Sample) -> Result<bool, String> {
        for premise in premises {
            if !self.holds(premise, sample)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether the premises imply the conclusion for all states and all operand
    /// values in `allowed`, which has a condition for each operand. The samples
    /// have such values. They can only refute. A timeout is an error.
    pub fn implies(
        &self,
        premises: &[Expr],
        allowed: &[Expr],
        conclusion: &Expr,
        samples: &[Sample],
    ) -> Result<bool, String> {
        let mut facts = vec![];
        for premise in premises {
            conjuncts(premise, &mut facts);
        }
        let contradiction =
            |fact: &Expr| is_bool(fact, false) || facts.contains(&negate(fact.clone()));
        if is_known(conclusion, &facts) || facts.iter().any(contradiction) {
            return Ok(true);
        }
        for sample in samples {
            if self.all_hold(&facts, sample)? && !self.holds(conclusion, sample)? {
                return Ok(false);
            }
        }
        let claim = either(negate(all(facts)), conclusion.clone());
        let allowed = all(allowed.iter().cloned());
        // Most claims hold without the limits on operands, which are the slow
        // part. If that is false or undecided, ask with them.
        Ok(self.valid(claim.clone()) == Ok(true) || self.valid(either(negate(allowed), claim))?)
    }

    /// Asks Z3 whether a one-bit expression is always 1.
    fn valid(&self, claim: Expr) -> Result<bool, String> {
        if let Some(&known) = self.proved.borrow().get(&claim) {
            return Ok(known);
        }
        // Two programs, which store the claim and 1.
        let result = ArchitecturalRegister {
            identifier: u8::MAX,
            identifier_width: self.operand_width as u8,
            width: 1,
        };
        let mut steps = Steps {
            first_width: self.operand_width + 1,
            effects: vec![],
            known: HashMap::new(),
        };
        let value = steps.split(claim.clone());
        let mut effects = steps.effects;
        effects.push(Effect::write_register(number(result), value));
        effects.push(Effect::write_register(number(result), bool_const(true)));
        let instructions = effects.into_iter().enumerate();
        let isa = ISA {
            registers: vec![],
            instructions: instructions
                .map(|(i, effect)| Instruction::new(i.to_string(), 0).effect(effect))
                .collect(),
            ..self.machine.isa
        };
        let run = |instructions: &[Instruction]| {
            let decoded = instructions.iter().map(|instruction| DecodedInstruction {
                name: instruction.name.clone(),
                form: InstructionForm::new("base"),
                bits: vec![],
                fields: vec![],
            });
            Program::from_instructions(decoded.collect())
        };
        let (one, claimed) = isa
            .instructions
            .split_last()
            .expect("there are two or more");
        let answer = Z3EquivalenceManager::from_instructions_with_live_out_registers(
            &run(claimed),
            &run(std::slice::from_ref(one)),
            &isa,
            vec![result],
        )
        .with_data_endianness(self.machine.data_endianness)
        .try_compare(self.timeout);
        let known = match answer {
            Some(Equivalence::Equal) => true,
            Some(Equivalence::Unequal(_)) => false,
            None => return Err("Z3 did not decide a claim in time".into()),
        };
        self.proved.borrow_mut().insert(claim, known);
        Ok(known)
    }
}

/// Calculates an expression in steps, each of which fills one more virtual
/// register. The checker rewrites every expression before it asks Z3, in a time
/// that is exponential in the depth of its operators.
struct Steps {
    /// Identifier widths from here on belong to no other register.
    first_width: u16,
    effects: Vec<Effect>,
    known: HashMap<Expr, Expr>,
}

impl Steps {
    fn split(&mut self, expr: Expr) -> Expr {
        let expr = expr.map_children(|child| self.split(child));
        let is_step = matches!(
            expr,
            Expr::Select { .. }
                | Expr::And(..)
                | Expr::Or(..)
                | Expr::Xor(..)
                | Expr::Add(..)
                | Expr::Sub(..)
                | Expr::Mul(..)
        );
        let (true, Some(width)) = (is_step, expr.expr_width()) else {
            return expr;
        };
        if let Some(step) = self.known.get(&expr) {
            return step.clone();
        }
        // The checker has an array for each identifier width, so many widths
        // keep the arrays small.
        let index = self.effects.len() as u16;
        let widths = 128 - self.first_width;
        let step = constant((index / widths).into(), self.first_width + index % widths);
        self.effects
            .push(Effect::write_register(step.clone(), expr.clone()));
        let step = read_register(step, width);
        self.known.insert(expr, step.clone());
        step
    }
}

/// A register's number as a constant.
pub(crate) fn number(register: ArchitecturalRegister) -> Expr {
    constant(register.identifier.into(), register.identifier_width.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use isa_spec::instruction_semantics::{mul, zero_extend};

    #[test]
    fn a_timeout_is_not_an_answer() {
        let (machine, abi) = (isa_or1k::machine(), isa_or1k::abi::abi());
        let mut context = Context::new(&machine, &abi);
        context.timeout = Duration::from_millis(20);
        // Finding the factors is slow.
        let [a, b] = [0, 1].map(|index| zero_extend(context.operand(index, 32), 64));
        let product = constant(2_147_483_647 * 2_147_483_629, 64);
        let claim = not_expr(equal(mul(a, b), product));
        let error = context.implies(&[], &[], &claim, &[]).unwrap_err();
        assert!(error.contains("in time"), "{error}");
    }
}
