//! Proves claims about resolved expressions for all operand values and states.
//!
//! An operand's raw bits are a virtual register, so one claim covers every
//! encoding of a form. The public evaluator and Z3 checker of `isa-spec` then
//! need no notion of an operand.
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use isa_abi::Abi;
use isa_spec::{
    claim::{Answer, Claim, ClaimError, Reason, Unknown},
    evaluator::{Fault, ReadState, evaluate_with_endianness},
    instruction_semantics::{
        Expr, and_expr, bool_const, constant, equal, not_expr, or_expr, read_register, select,
    },
    isa_specification::ArchitecturalRegister,
    machine::Machine,
    semantic_matching::BitWord,
};

/// Bounds one question to the solver while a target is generated, if nothing else
/// is chosen. It is not for proofs of rules. No answer in time is an error, never an
/// answer.
pub const QUESTION_LIMIT: Duration = Duration::from_secs(60);

/// How much of an expression an error shows. Some would fill many pages.
const SHOWN: usize = 2000;

/// How [`no_answer`] names the limit.
fn after(limit: Duration) -> String {
    format!(" after {} seconds", limit.as_secs_f64())
}

/// An error of [`no_answer`] without the limit, for an LLM that must not see any time.
/// Every other error stays the same.
pub fn hide_limit(error: &str, limit: Duration) -> String {
    error.replacen(&after(limit), "", 1)
}

/// The error for a question to the solver that has no answer.
pub fn no_answer(isa: &str, reason: &Reason, question: &str, expression: &Expr) -> String {
    let why = match reason {
        Reason::TimeLimit(limit) => format!(
            "the solver has no answer, because the time for one question ran out{}",
            after(*limit)
        ),
        reason => format!("the solver has no answer: {reason}"),
    };
    let expression = format!("{expression:?}");
    let shown: String = expression.chars().take(SHOWN).collect();
    let rest = match shown.len() < expression.len() {
        true => " ...",
        false => "",
    };
    format!("{isa}: {why}. The question was {question}: {shown}{rest}")
}

/// Number of the next [name](Context::new_name) or [unknown value](Context::new_unknown). It is shared by everything in
/// the process, because an expression does not say which sequence it belongs to.
/// If two values had the same name, they would look equal.
static NEXT_NAME: AtomicU64 = AtomicU64::new(0);

pub(crate) struct Context<'a> {
    pub machine: &'a Machine,
    pub abi: &'a Abi,
    /// The ISA's registers and its PC.
    pub registers: Vec<ArchitecturalRegister>,
    /// Identifier width of the virtual registers that hold operands. Those of
    /// the ISA's registers are smaller.
    operand_width: u16,
    /// Those of the virtual registers that hold [unknown values](Self::unknown).
    unknown_width: u16,
    /// Those of the [names for values](Self::new_name) that a sequence calculates.
    name_width: u16,
    /// Those of the values that an instruction [leaves unknown](Self::new_unknown).
    left_unknown_width: u16,
    limit: Duration,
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

pub(crate) fn is_bool(expr: &Expr, value: bool) -> bool {
    constant_value(expr) == Some(BitWord::bool(value))
}

/// Conjunction without constant parts.
pub fn both(a: Expr, b: Expr) -> Expr {
    match (&a, &b) {
        _ if is_bool(&a, false) || is_bool(&b, true) => a,
        _ if is_bool(&b, false) || is_bool(&a, true) => b,
        _ => and_expr(a, b),
    }
}

pub fn all(parts: impl IntoIterator<Item = Expr>) -> Expr {
    parts.into_iter().fold(bool_const(true), both)
}

pub fn either(a: Expr, b: Expr) -> Expr {
    match (&a, &b) {
        _ if is_bool(&a, true) || is_bool(&b, false) => a,
        _ if is_bool(&b, true) || is_bool(&a, false) => b,
        _ => or_expr(a, b),
    }
}

pub fn any(parts: impl IntoIterator<Item = Expr>) -> Expr {
    parts.into_iter().fold(bool_const(false), either)
}

pub fn negate(expr: Expr) -> Expr {
    match expr {
        Expr::Not(inner) => *inner,
        _ => match constant_value(&expr) {
            Some(value) => bool_const(value.value == 0),
            None => not_expr(expr),
        },
    }
}

/// Whether two numbers, of registers or addresses, are the same. Those of
/// different widths never are.
pub fn same_number(a: &Expr, b: &Expr) -> Expr {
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
pub(crate) fn conjuncts(expr: &Expr, facts: &mut Vec<Expr>) {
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
    pub fn new(machine: &'a Machine, abi: &'a Abi, limit: Duration) -> Self {
        let isa = &machine.isa;
        let mut registers = isa.registers.clone();
        if !registers.contains(&isa.pc) {
            registers.push(isa.pc);
        }
        let widths = registers.iter().map(|r| u16::from(r.identifier_width));
        // Holds any operand's index and the number 255.
        let operand_width = widths.fold(8, u16::max) + 1;
        // Each kind has its own width, so that no number stands for two things.
        let unknown_width = operand_width + 16;
        // Enough for every number of a name.
        let name_width = unknown_width + 64;
        Self {
            unknown_width,
            name_width,
            left_unknown_width: name_width + 1,
            machine,
            abi,
            operand_width,
            registers,
            limit,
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

    /// A value that nothing is known about, the same one for the same number.
    pub fn unknown(&self, number: u16, width: u16) -> Expr {
        read_register(constant(number.into(), self.unknown_width), width)
    }

    /// A name for a definition, which nothing else has.
    pub fn new_name(&self) -> BitWord {
        let number = NEXT_NAME.fetch_add(1, Ordering::Relaxed);
        BitWord::new(number.into(), self.name_width)
    }

    /// A value that nothing is known about, and another one each time. An instruction
    /// leaves one in a register if the ISA does not say what the register holds then.
    /// Like [`Self::unknown`], it has no definition, so a claim about it must hold for
    /// every value.
    pub fn new_unknown(&self, width: u16) -> Expr {
        let number = NEXT_NAME.fetch_add(1, Ordering::Relaxed);
        read_register(constant(number.into(), self.left_unknown_width), width)
    }

    /// The registers that a selector can name, as far as its form shows.
    pub fn nameable(&self, selector: &Expr) -> impl Iterator<Item = ArchitecturalRegister> {
        let registers = self.registers.iter().copied();
        registers.filter(|r| !is_bool(&same_number(selector, &number(*r)), false))
    }

    /// The operand whose raw bits `expr` reads directly.
    pub fn as_operand(&self, expr: &Expr) -> Option<usize> {
        self.as_virtual(expr, self.operand_width)
            .map(|index| index as usize)
    }

    /// Number of the virtual register that `expr` reads directly, if it is of
    /// the kind with this identifier width.
    fn as_virtual(&self, expr: &Expr, width: u16) -> Option<u128> {
        let Expr::ReadRegister { register, .. } = expr else {
            return None;
        };
        let selector = constant_value(register)?;
        (selector.width == width).then_some(selector.value)
    }

    /// Numbers of the [names](Self::new_name) in `expr`. A value uses only names
    /// with smaller numbers than its own.
    pub fn names_in(&self, expr: &Expr) -> BTreeSet<u128> {
        let mut names = BTreeSet::new();
        visit(expr, &mut |e| {
            names.extend(self.as_virtual(e, self.name_width))
        });
        names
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
        any(constants.map(|(register, _)| same_number(selector, &number(*register))))
    }

    /// The value of a register. The ABI says which ones are hard-wired.
    pub fn read(&self, selector: Expr, width: u16) -> Expr {
        self.read_if(selector, width, |_| true)
    }

    /// Like [`Self::read`], but leaves out the hard-wired registers for which
    /// `possible` refuses the condition that the selector names them.
    pub fn read_if(&self, selector: Expr, width: u16, possible: impl Fn(&Expr) -> bool) -> Expr {
        let read = read_register(selector.clone(), width);
        self.unless_constant(selector, read, width, possible)
    }

    /// `read`, or the value of the hard-wired register that `selector` names.
    pub fn unless_constant(
        &self,
        selector: Expr,
        read: Expr,
        width: u16,
        possible: impl Fn(&Expr) -> bool,
    ) -> Expr {
        let constants = self.abi.registers.constants.iter().rev();
        constants.fold(read, |read, (register, value)| {
            let named = same_number(&selector, &number(*register));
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
    /// have such values. They can only refute. A timeout is an error, which names
    /// the instruction that the question is about.
    pub fn implies(
        &self,
        instruction: &str,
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
        // part. If that is false or has no answer, ask with them. Without them,
        // an operand can also name registers of another width, for example.
        match self.valid(&claim) {
            Ok(true) => return Ok(true),
            Err(NoAnswer::Error(error @ ClaimError::Disagreement(_))) => {
                return Err(error.to_string());
            }
            _ => {}
        }
        let limited = either(negate(allowed), claim);
        self.valid(&limited).map_err(|error| match error {
            NoAnswer::Undecided(reason) => {
                let question = format!("whether this always holds for `{instruction}`");
                no_answer(&self.machine.name, &reason, &question, &limited)
            }
            NoAnswer::Error(error) => error.to_string(),
        })
    }

    /// Asks Z3 whether a one-bit expression is always 1.
    fn valid(&self, claim: &Expr) -> Result<bool, NoAnswer> {
        if let Some(&known) = self.proved.borrow().get(claim) {
            return Ok(known);
        }
        let question = Claim {
            definitions: &[],
            assumptions: &[],
            conclusion: claim,
            data_endianness: self.machine.data_endianness,
        };
        let known = match question.check(self.limit).map_err(NoAnswer::Error)? {
            Answer::AlwaysTrue => true,
            Answer::Counterexample(_) => false,
            Answer::Unknown(Unknown::Conclusion(reason) | Unknown::Assumptions(reason)) => {
                return Err(NoAnswer::Undecided(reason));
            }
            Answer::Contradiction => unreachable!("there are no assumptions"),
        };
        self.proved.borrow_mut().insert(claim.clone(), known);
        Ok(known)
    }
}

/// Why it is not known whether a claim is valid.
#[derive(Debug)]
enum NoAnswer {
    Undecided(Reason),
    Error(ClaimError),
}

/// A register's number, which finds the register in a machine state.
pub fn selector(register: ArchitecturalRegister) -> BitWord {
    BitWord::new(register.identifier.into(), register.identifier_width.into())
}

/// A register's number as a constant.
pub fn number(register: ArchitecturalRegister) -> Expr {
    let BitWord { value, width } = selector(register);
    constant(value, width)
}

#[cfg(test)]
mod tests {
    use super::*;
    use isa_spec::instruction_semantics::{mul, zero_extend};

    #[test]
    fn a_timeout_is_not_an_answer() {
        let (machine, abi) = (isa_or1k::machine(), isa_or1k::abi::abi());
        let context = Context::new(&machine, &abi, Duration::from_millis(20));
        // Finding the factors is slow.
        let [a, b] = [0, 1].map(|index| zero_extend(context.operand(index, 32), 64));
        let product = constant(2_147_483_647 * 2_147_483_629, 64);
        let claim = not_expr(equal(mul(a, b), product));
        let error = context.implies("l.mul", &[], &[], &claim, &[]).unwrap_err();
        let start = "or1k: the solver has no answer, because the time for one question ran out \
             after 0.02 seconds. The question was whether this always holds for `l.mul`: Not(";
        assert!(error.starts_with(start), "{error}");
        let hidden = hide_limit(&error, Duration::from_millis(20));
        assert!(
            hidden.contains("ran out. The question was whether"),
            "{hidden}"
        );
        let other = no_answer("or1k", &Reason::Solver("incomplete".into()), "it", &claim);
        assert!(!other.contains("time"), "{other}");
        assert!(other.contains("incomplete"), "{other}");
    }

    /// Without the limits, the operand can name a flag, which has one bit.
    #[test]
    fn a_register_of_another_width_needs_the_limits() {
        let (mut machine, abi) = (isa_or1k::machine(), isa_or1k::abi::abi());
        let width = machine.isa.sp.register.identifier_width;
        let flag = ArchitecturalRegister {
            identifier: 31,
            identifier_width: width,
            width: 1,
        };
        machine
            .isa
            .registers
            .retain(|r| (r.identifier, r.identifier_width) != (31, width));
        machine.isa.registers.push(flag);
        let context = Context::new(&machine, &abi, QUESTION_LIMIT);
        let operand = context.operand(0, width.into());
        let word = read_register(operand.clone(), 32);
        let set = read_register(number(flag), 1);
        let is_flag = equal(operand, number(flag));
        let is_5 = equal(word, constant(5, 32));
        let claim = negate(all([is_flag.clone(), set, is_5]));
        let error = context.implies("l.add", &[], &[], &claim, &[]).unwrap_err();
        assert!(error.contains("1 and 32 bits") || error.contains("32 and 1 bits"));
        let limits = [negate(is_flag)];
        assert_eq!(
            context.implies("l.add", &[], &limits, &claim, &[]),
            Ok(true)
        );
    }
}
