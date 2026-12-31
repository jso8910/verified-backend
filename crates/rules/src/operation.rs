//! The operations that rules translate, and what they mean.
//!
//! They are operations of LLVM's Generic Machine IR (gMIR),
//! <https://llvm.org/docs/GlobalISel/GMIR.html>. GlobalISel uses it after LLVM IR
//! and before instructions are selected. The short names, such as `ctlznz`, are
//! ours, and `docs/rules.md` has a table of them all.
//!
//! What rules see is left of a C program after LLVM's legalizer has split 64-bit
//! values and called library functions. Meanings are expressions of `isa-spec`,
//! so the evaluator and the solver treat both sides of a rule alike.
//!
//! The list has the operations of gMIR that calculate one 32-bit integer from
//! 32-bit integers. docs/work-list.md says which ones are left out, and why.
//! The meanings come from LLVM's documentation, in `llvm/docs`:
//! `GlobalISel/GenericOpcode.rst`, also at
//! <https://llvm.org/docs/GlobalISel/GenericOpcode.html>, describes the `G_` operations, except funnel
//! shifts, and `LangRef.md` the intrinsic functions that most of them come from,
//! often in more detail. Comments in
//! `llvm/include/llvm/CodeGen/ISDOpcodes.h` describe the same operations for
//! LLVM's older instruction selection.
use isa_spec::instruction_semantics::{
    Expr, add, and_expr, arithmetic_shift_right, bool_const, concat, constant, count_ones, equal,
    extract, logical_shift_right, mul, not_expr, or_expr, read_memory, riscv_signed_divide,
    riscv_signed_remainder, rotate_right, select, shift_left, sign_extend, signed_less_than, sub,
    unsigned_divide, unsigned_less_than, unsigned_remainder, xor_expr, zero_extend,
};
use isa_spec::{
    evaluator::evaluate_with_endianness, machine::Endianness, semantic_matching::MachineState,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Operation {
    /// The value of its operand, which is a constant or the address of a symbol.
    Value,
    Copy,
    Unary(Unary),
    Binary(Binary),
    Ternary(Ternary),
    /// The low bits, sign-extended.
    SignExtend(u8),
    /// 1 or 0.
    Compare(Comparison),
    /// `(select condition a b)`, where the condition is a comparison.
    Select,
    /// Of this many bits.
    Load {
        bits: u8,
        signed: bool,
    },
    /// `(store address value)`
    Store(u8),
    /// `(branch condition label)`, where the condition is a comparison.
    Branch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Unary {
    /// Of a signed number. That of the smallest number is itself
    /// (GenericOpcode.rst, `G_ABS`).
    Absolute,
    /// 32 for 0 (LangRef, `llvm.ctlz`).
    LeadingZeros,
    /// 32 for 0 (LangRef, `llvm.cttz`).
    TrailingZeros,
    /// Not defined for 0 (GenericOpcode.rst, `G_CTLZ_ZERO_POISON`).
    LeadingZerosOfNonzero,
    TrailingZerosOfNonzero,
    /// How many bits after the sign bit are equal to it, so 31 for 0 and -1
    /// (GenericOpcode.rst, `G_CTLS`, and ISDOpcodes.h, `CTLS`).
    LeadingSignBits,
    /// How many bits are 1.
    CountOnes,
    SwapBytes,
    ReverseBits,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Binary {
    Add,
    Sub,
    Mul,
    /// The upper half of the 64-bit product.
    MulHighUnsigned,
    MulHighSigned,
    DivUnsigned,
    DivSigned,
    RemUnsigned,
    RemSigned,
    And,
    Or,
    Xor,
    ShiftLeft,
    ShiftRightLogical,
    ShiftRightArithmetic,
    /// By any distance, modulo 32 (ISDOpcodes.h, `ROTL` and `ROTR`).
    /// GenericOpcode.rst does not mention distances of 32 and more.
    RotateLeft,
    RotateRight,
    MinSigned,
    MaxSigned,
    MinUnsigned,
    MaxUnsigned,
    /// `trunc(abs(ext(a) - ext(b)))` (GenericOpcode.rst, `G_ABDS`). As a signed
    /// number, the result can be negative.
    DifferenceSigned,
    DifferenceUnsigned,
    /// `trunc(shr(ext(a) + ext(b), 1))` (GenericOpcode.rst, `G_UAVGFLOOR`). This
    /// rounds down, also for negative numbers.
    AverageFloorUnsigned,
    AverageFloorSigned,
    /// `trunc(shr(ext(a) + ext(b) + 1, 1))` (ISDOpcodes.h, `AVGCEILU`). This
    /// rounds up, also for negative numbers.
    AverageCeilUnsigned,
    AverageCeilSigned,
    /// The nearest number that 32 bits can hold (LangRef, `llvm.uadd.sat` and
    /// the five like it).
    AddSaturatingUnsigned,
    AddSaturatingSigned,
    SubSaturatingUnsigned,
    SubSaturatingSigned,
    /// Not defined for distances of 32 and more.
    ShiftLeftSaturatingUnsigned,
    ShiftLeftSaturatingSigned,
    /// -1 if `a` is less, 0 if both are equal, and 1 if `a` is greater
    /// (GenericOpcode.rst, `G_SCMP`).
    ThreeWaySigned,
    ThreeWayUnsigned,
    /// The lower half of a product whose additions are exclusive ors (LangRef,
    /// `llvm.clmul`).
    MulCarryless,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Ternary {
    /// The upper half of `a` and `b` in a row, shifted left. The distance counts
    /// modulo 32, so a distance of 0 or 32 gives `a` (LangRef, `llvm.fshl`).
    FunnelShiftLeft,
    /// The lower half, shifted right. A distance of 0 or 32 gives `b` (LangRef,
    /// `llvm.fshr`).
    FunnelShiftRight,
    /// `(bfxu a lsb width)`: this many bits of `a` from bit `lsb` up. Defined if
    /// `lsb < lsb + width <= 32` without overflow (GenericOpcode.rst, `G_SBFX`).
    ExtractUnsigned,
    ExtractSigned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Comparison {
    Eq,
    Ne,
    LessUnsigned,
    LessEqualUnsigned,
    GreaterUnsigned,
    GreaterEqualUnsigned,
    LessSigned,
    LessEqualSigned,
    GreaterSigned,
    GreaterEqualSigned,
}

/// Every operation, by the name that rule files use. The third part is LLVM's
/// operation, if there is one with the same operands in the same order. The C++
/// code gets the others from several operations, types or flags.
pub const OPERATIONS: [(&str, Operation, Option<&str>); 73] = {
    use Binary::*;
    use Comparison::*;
    use Operation::{Branch, Compare, Copy, Load, Select, SignExtend, Store, Value};
    use Ternary::*;
    use Unary::*;
    const fn load(bits: u8, signed: bool) -> Operation {
        Load { bits, signed }
    }
    const fn unary(operation: Unary) -> Operation {
        Operation::Unary(operation)
    }
    const fn binary(operation: Binary) -> Operation {
        Operation::Binary(operation)
    }
    const fn ternary(operation: Ternary) -> Operation {
        Operation::Ternary(operation)
    }
    [
        ("value", Value, None),
        ("copy", Copy, None),
        ("add", binary(Add), Some("G_ADD")),
        ("sub", binary(Sub), Some("G_SUB")),
        ("mul", binary(Mul), Some("G_MUL")),
        ("mulhu", binary(MulHighUnsigned), Some("G_UMULH")),
        ("mulhs", binary(MulHighSigned), Some("G_SMULH")),
        ("divu", binary(DivUnsigned), Some("G_UDIV")),
        ("divs", binary(DivSigned), Some("G_SDIV")),
        ("remu", binary(RemUnsigned), Some("G_UREM")),
        ("rems", binary(RemSigned), Some("G_SREM")),
        ("and", binary(And), Some("G_AND")),
        ("or", binary(Or), Some("G_OR")),
        ("xor", binary(Xor), Some("G_XOR")),
        ("shl", binary(ShiftLeft), Some("G_SHL")),
        ("shru", binary(ShiftRightLogical), Some("G_LSHR")),
        ("shrs", binary(ShiftRightArithmetic), Some("G_ASHR")),
        ("rotl", binary(RotateLeft), Some("G_ROTL")),
        ("rotr", binary(RotateRight), Some("G_ROTR")),
        ("fshl", ternary(FunnelShiftLeft), Some("G_FSHL")),
        ("fshr", ternary(FunnelShiftRight), Some("G_FSHR")),
        ("mins", binary(MinSigned), Some("G_SMIN")),
        ("maxs", binary(MaxSigned), Some("G_SMAX")),
        ("minu", binary(MinUnsigned), Some("G_UMIN")),
        ("maxu", binary(MaxUnsigned), Some("G_UMAX")),
        ("abs", unary(Absolute), Some("G_ABS")),
        ("abds", binary(DifferenceSigned), Some("G_ABDS")),
        ("abdu", binary(DifferenceUnsigned), Some("G_ABDU")),
        (
            "avgflooru",
            binary(AverageFloorUnsigned),
            Some("G_UAVGFLOOR"),
        ),
        ("avgceilu", binary(AverageCeilUnsigned), Some("G_UAVGCEIL")),
        ("avgfloors", binary(AverageFloorSigned), Some("G_SAVGFLOOR")),
        ("avgceils", binary(AverageCeilSigned), Some("G_SAVGCEIL")),
        ("addsatu", binary(AddSaturatingUnsigned), Some("G_UADDSAT")),
        ("addsats", binary(AddSaturatingSigned), Some("G_SADDSAT")),
        ("subsatu", binary(SubSaturatingUnsigned), Some("G_USUBSAT")),
        ("subsats", binary(SubSaturatingSigned), Some("G_SSUBSAT")),
        (
            "shlsatu",
            binary(ShiftLeftSaturatingUnsigned),
            Some("G_USHLSAT"),
        ),
        (
            "shlsats",
            binary(ShiftLeftSaturatingSigned),
            Some("G_SSHLSAT"),
        ),
        ("ctlz", unary(LeadingZeros), Some("G_CTLZ")),
        ("cttz", unary(TrailingZeros), Some("G_CTTZ")),
        (
            "ctlznz",
            unary(LeadingZerosOfNonzero),
            Some("G_CTLZ_ZERO_POISON"),
        ),
        (
            "cttznz",
            unary(TrailingZerosOfNonzero),
            Some("G_CTTZ_ZERO_POISON"),
        ),
        ("ctls", unary(LeadingSignBits), Some("G_CTLS")),
        ("ctpop", unary(CountOnes), Some("G_CTPOP")),
        ("bswap", unary(SwapBytes), Some("G_BSWAP")),
        ("bitreverse", unary(ReverseBits), Some("G_BITREVERSE")),
        ("cmps", binary(ThreeWaySigned), Some("G_SCMP")),
        ("cmpu", binary(ThreeWayUnsigned), Some("G_UCMP")),
        ("clmul", binary(MulCarryless), Some("G_CLMUL")),
        ("bfxu", ternary(ExtractUnsigned), Some("G_UBFX")),
        ("bfxs", ternary(ExtractSigned), Some("G_SBFX")),
        ("sext8", SignExtend(8), None),
        ("sext16", SignExtend(16), None),
        ("eq", Compare(Eq), None),
        ("ne", Compare(Ne), None),
        ("ltu", Compare(LessUnsigned), None),
        ("leu", Compare(LessEqualUnsigned), None),
        ("gtu", Compare(GreaterUnsigned), None),
        ("geu", Compare(GreaterEqualUnsigned), None),
        ("lts", Compare(LessSigned), None),
        ("les", Compare(LessEqualSigned), None),
        ("gts", Compare(GreaterSigned), None),
        ("ges", Compare(GreaterEqualSigned), None),
        ("select", Select, None),
        ("load8u", load(8, false), None),
        ("load8s", load(8, true), None),
        ("load16u", load(16, false), None),
        ("load16s", load(16, true), None),
        ("load32", load(32, false), None),
        ("store8", Store(8), None),
        ("store16", Store(16), None),
        ("store32", Store(32), None),
        ("branch", Branch, None),
    ]
};

/// What an operation does, given its operands as 32-bit expressions.
pub enum Meaning {
    Value(Expr),
    Store {
        address: Expr,
        value: Expr,
    },
    /// Goes to the label if this is true.
    Branch(Expr),
}

/// What is undefined for some operands of an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undefined {
    /// Only the result. The operation does nothing else, so it can run if nothing
    /// uses its result.
    Result,
    /// Everything. The program must never do this, and an instruction may trap.
    Behavior,
}

impl Operation {
    pub fn named(name: &str) -> Option<Self> {
        let mut operations = OPERATIONS.iter();
        operations.find(|(n, ..)| *n == name).map(|(_, o, _)| *o)
    }

    pub fn name(self) -> &'static str {
        let mut operations = OPERATIONS.iter();
        operations
            .find(|(_, o, _)| *o == self)
            .expect("OPERATIONS has all")
            .0
    }

    pub fn operands(self) -> usize {
        match self {
            Self::Value | Self::Copy | Self::Unary(_) | Self::SignExtend(_) | Self::Load { .. } => {
                1
            }
            Self::Binary(_) | Self::Compare(_) | Self::Store(_) | Self::Branch => 2,
            Self::Select | Self::Ternary(_) => 3,
        }
    }

    pub fn has_value(self) -> bool {
        !matches!(self, Self::Store(_) | Self::Branch)
    }

    /// The operation that is the same with its operands in the other order.
    pub fn swapped(self) -> Self {
        match self {
            Self::Compare(comparison) => Self::Compare(comparison.swapped()),
            _ => self,
        }
    }

    /// Whether the operands can change places if the operation becomes [`Self::swapped`]:
    /// it commutes, or is a comparison.
    pub fn can_swap(self) -> bool {
        self.commutes() || matches!(self, Self::Compare(_))
    }

    /// Whether the operands can change places in the same operation.
    pub fn commutes(self) -> bool {
        match self {
            Self::Binary(b) => matches!(
                b,
                Binary::Add
                    | Binary::Mul
                    | Binary::MulHighUnsigned
                    | Binary::MulHighSigned
                    | Binary::And
                    | Binary::Or
                    | Binary::Xor
                    | Binary::MinSigned
                    | Binary::MaxSigned
                    | Binary::MinUnsigned
                    | Binary::MaxUnsigned
                    | Binary::DifferenceSigned
                    | Binary::DifferenceUnsigned
                    | Binary::AverageFloorUnsigned
                    | Binary::AverageFloorSigned
                    | Binary::AverageCeilUnsigned
                    | Binary::AverageCeilSigned
                    | Binary::AddSaturatingUnsigned
                    | Binary::AddSaturatingSigned
                    | Binary::MulCarryless
            ),
            Self::Compare(c) => c.swapped() == c,
            _ => false,
        }
    }

    /// Panics on a wrong number of operands.
    pub fn meaning(self, operands: &[Expr]) -> Meaning {
        let operand = |i: usize| operands[i].clone();
        let is_true = || not_expr(equal(operand(0), constant(0, 32)));
        Meaning::Value(match self {
            Self::Value | Self::Copy => operand(0),
            Self::Unary(unary) => unary.meaning(operand(0)),
            Self::Binary(binary) => binary.meaning(operand(0), operand(1)),
            Self::Ternary(ternary) => ternary.meaning(operand(0), operand(1), operand(2)),
            Self::SignExtend(bits) => sign_extend(extract(operand(0), u16::from(bits) - 1, 0), 32),
            Self::Compare(comparison) => {
                zero_extend(comparison.meaning(operand(0), operand(1)), 32)
            }
            Self::Select => select(is_true(), operand(1), operand(2)),
            Self::Load { bits, signed } => {
                let value = read_memory(operand(0), bits.into());
                match signed {
                    true => sign_extend(value, 32),
                    false => zero_extend(value, 32),
                }
            }
            Self::Store(bits) => {
                return Meaning::Store {
                    address: operand(0),
                    value: extract(operand(1), u16::from(bits) - 1, 0),
                };
            }
            Self::Branch => return Meaning::Branch(is_true()),
        })
    }

    /// The result for these operands if it is defined, for an operation that has
    /// one and reads no memory.
    pub fn calculate(self, operands: &[u32]) -> Result<Option<u32>, String> {
        let operands: Vec<_> = operands.iter().map(|o| constant((*o).into(), 32)).collect();
        let evaluate = |expression: &Expr| {
            let state = MachineState::default();
            let value = evaluate_with_endianness(expression, &state, Endianness::Little);
            value.map_err(|error| error.to_string())
        };
        let Meaning::Value(meaning) = self.meaning(&operands) else {
            return Err(format!("`{}` has no value", self.name()));
        };
        // It reads no memory, so alignment does not matter.
        let is_defined = evaluate(&self.is_defined(&operands, true))?.value != 0;
        let value = evaluate(&meaning)?.value as u32;
        Ok(is_defined.then_some(value))
    }

    /// When C and LLVM define the operation. `definedness` says what a rule may do
    /// in other cases.
    pub fn is_defined(self, operands: &[Expr], strict_alignment: bool) -> Expr {
        let condition = self.definedness(operands, strict_alignment);
        condition.map_or(bool_const(true), |(is_defined, _)| is_defined)
    }

    /// When the operation is defined, and what is undefined otherwise. Returns
    /// nothing if it is always defined.
    ///
    /// `strict_alignment` is that of the machine. Without it, the legalizer keeps
    /// unaligned accesses, so rules must be right for them.
    pub fn definedness(
        self,
        operands: &[Expr],
        strict_alignment: bool,
    ) -> Option<(Expr, Undefined)> {
        let operand = |i: usize| operands[i].clone();
        let is = |i: usize, value: u32| equal(operand(i), constant(value.into(), 32));
        Some(match self {
            Self::Binary(Binary::DivUnsigned | Binary::RemUnsigned) => {
                (not_expr(is(1, 0)), Undefined::Behavior)
            }
            Self::Binary(Binary::DivSigned | Binary::RemSigned) => {
                let overflows = and_expr(is(0, 1 << 31), is(1, u32::MAX));
                let is_defined = and_expr(not_expr(is(1, 0)), not_expr(overflows));
                (is_defined, Undefined::Behavior)
            }
            Self::Binary(
                Binary::ShiftLeft
                | Binary::ShiftRightLogical
                | Binary::ShiftRightArithmetic
                | Binary::ShiftLeftSaturatingUnsigned
                | Binary::ShiftLeftSaturatingSigned,
            ) => {
                let is_defined = unsigned_less_than(operand(1), constant(32, 32));
                (is_defined, Undefined::Result)
            }
            Self::Unary(Unary::LeadingZerosOfNonzero | Unary::TrailingZerosOfNonzero) => {
                (not_expr(is(0, 0)), Undefined::Result)
            }
            Self::Ternary(Ternary::ExtractUnsigned | Ternary::ExtractSigned) => {
                // LLVM's documentation gives this range, but not what happens
                // outside it. LLVM only makes constants inside, and treats the
                // operations as free of side effects. Decided in "Legalization" in
                // docs/decisions.md.
                // If the sum overflows, it is less than `lsb`.
                let end = add(operand(1), operand(2));
                let is_defined = and_expr(
                    unsigned_less_than(operand(1), end.clone()),
                    unsigned_less_than(end, constant(33, 32)),
                );
                (is_defined, Undefined::Result)
            }
            Self::Load { bits, .. } | Self::Store(bits) if bits > 8 && strict_alignment => {
                // The legalizer has split all others.
                let zeros = bits.ilog2() as u16 - 3;
                let is_defined = equal(extract(operand(0), zeros - 1, 0), constant(0, zeros));
                (is_defined, Undefined::Behavior)
            }
            _ => return None,
        })
    }

    /// Whether LLVM ever makes the operation, from LLVM IR or in its own rules for
    /// gMIR. If not, a rule that selects it has no effect, unless another rule of
    /// ours makes it.
    pub fn is_made_by_llvm(self) -> bool {
        !matches!(
            self,
            Self::Binary(
                Binary::MulCarryless | Binary::DifferenceSigned | Binary::DifferenceUnsigned
            )
        )
    }
}

/// One bit of a number.
fn bit(value: &Expr, index: u16) -> Expr {
    extract(value.clone(), index, index)
}

/// How many bits come before the first one that is 1.
fn zeros_before_one(bits: impl DoubleEndedIterator<Item = Expr> + ExactSizeIterator) -> Expr {
    let all = constant(bits.len() as u128, 32);
    bits.enumerate().rfold(all, |rest, (index, bit)| {
        select(bit, constant(index as u128, 32), rest)
    })
}

/// The number without its sign.
fn magnitude(value: Expr, width: u16) -> Expr {
    let zero = constant(0, width);
    let is_negative = signed_less_than(value.clone(), zero.clone());
    select(is_negative, sub(zero, value.clone()), value)
}

/// The nearest number that 32 bits can hold, for a signed number of `width`
/// bits.
fn saturate(value: Expr, width: u16, is_signed: bool) -> Expr {
    let (min, max) = match is_signed {
        true => (1 << 31, u32::MAX >> 1),
        false => (0, u32::MAX),
    };
    let extend = if is_signed { sign_extend } else { zero_extend };
    let limit = |limit: u32| extend(constant(limit.into(), 32), width);
    let is_less = signed_less_than(value.clone(), limit(min));
    let is_greater = signed_less_than(limit(max), value.clone());
    let low = extract(value, 31, 0);
    let low = select(is_greater, constant(max.into(), 32), low);
    select(is_less, constant(min.into(), 32), low)
}

impl Unary {
    fn meaning(self, a: Expr) -> Expr {
        match self {
            Self::Absolute => magnitude(a, 32),
            Self::LeadingZeros | Self::LeadingZerosOfNonzero => {
                zeros_before_one((0..32).map(|index| bit(&a, 31 - index)))
            }
            Self::TrailingZeros | Self::TrailingZerosOfNonzero => {
                zeros_before_one((0..32).map(|index| bit(&a, index)))
            }
            Self::LeadingSignBits => {
                let differs = |index: u16| xor_expr(bit(&a, 30 - index), bit(&a, 31));
                zeros_before_one((0..31).map(differs))
            }
            Self::CountOnes => count_ones(a),
            Self::SwapBytes => concat([0, 8, 16, 24].map(|low| extract(a.clone(), low + 7, low))),
            Self::ReverseBits => concat((0..32).map(|index| bit(&a, index))),
        }
    }
}

impl Ternary {
    fn meaning(self, a: Expr, b: Expr, c: Expr) -> Expr {
        // Both numbers in a row, and the distance modulo 32.
        let row = || concat([a.clone(), b.clone()]);
        let distance = || zero_extend(and_expr(c.clone(), constant(31, 32)), 64);
        // Moves the highest bit of a part to the top, and then the lowest one to
        // the bottom.
        let part = |shift_right: fn(Expr, Expr) -> Expr| {
            let above = sub(constant(32, 32), add(b.clone(), c.clone()));
            let unused = sub(constant(32, 32), c.clone());
            shift_right(shift_left(a.clone(), above), unused)
        };
        match self {
            Self::FunnelShiftLeft => extract(shift_left(row(), distance()), 63, 32),
            Self::FunnelShiftRight => extract(logical_shift_right(row(), distance()), 31, 0),
            Self::ExtractUnsigned => part(logical_shift_right),
            Self::ExtractSigned => part(arithmetic_shift_right),
        }
    }
}

impl Binary {
    fn meaning(self, a: Expr, b: Expr) -> Expr {
        let high = |extend: fn(Expr, u16) -> Expr| {
            let product = mul(extend(a.clone(), 64), extend(b.clone(), 64));
            extract(product, 63, 32)
        };
        // Sums and differences of two numbers, and those plus 1, fit 34 bits as
        // signed numbers, also if the operands are unsigned.
        let wide = |is_signed, operation: fn(Expr, Expr) -> Expr| {
            let extend = if is_signed { sign_extend } else { zero_extend };
            operation(extend(a.clone(), 34), extend(b.clone(), 34))
        };
        let saturating = |is_signed, operation| saturate(wide(is_signed, operation), 34, is_signed);
        let difference = |is_signed| extract(magnitude(wide(is_signed, sub), 34), 31, 0);
        // Leaving out the lowest bit halves the sum.
        let average = |is_signed, rounding| {
            let sum = add(wide(is_signed, add), constant(rounding, 34));
            extract(sum, 32, 1)
        };
        let three_way = |less: fn(Expr, Expr) -> Expr| {
            let is_greater = zero_extend(less(b.clone(), a.clone()), 32);
            let is_less = less(a.clone(), b.clone());
            select(is_less, constant(u32::MAX.into(), 32), is_greater)
        };
        // Defined distances never move a bit out of 64.
        let shift_saturating = |is_signed| {
            let extend = if is_signed { sign_extend } else { zero_extend };
            let shifted = shift_left(extend(a.clone(), 64), zero_extend(b.clone(), 64));
            saturate(shifted, 64, is_signed)
        };
        match self {
            Self::MulHighUnsigned => high(zero_extend),
            Self::MulHighSigned => high(sign_extend),
            Self::Add => add(a, b),
            Self::Sub => sub(a, b),
            Self::Mul => mul(a, b),
            Self::DivUnsigned => unsigned_divide(a, b),
            Self::DivSigned => riscv_signed_divide(a, b, 32),
            Self::RemUnsigned => unsigned_remainder(a, b),
            Self::RemSigned => riscv_signed_remainder(a, b, 32),
            Self::And => and_expr(a, b),
            Self::Or => or_expr(a, b),
            Self::Xor => xor_expr(a, b),
            Self::ShiftLeft => shift_left(a, b),
            Self::ShiftRightLogical => logical_shift_right(a, b),
            Self::ShiftRightArithmetic => arithmetic_shift_right(a, b),
            Self::RotateLeft => rotate_right(a, sub(constant(0, 32), b)),
            Self::RotateRight => rotate_right(a, b),
            Self::MinSigned => select(signed_less_than(a.clone(), b.clone()), a, b),
            Self::MaxSigned => select(signed_less_than(a.clone(), b.clone()), b, a),
            Self::MinUnsigned => select(unsigned_less_than(a.clone(), b.clone()), a, b),
            Self::MaxUnsigned => select(unsigned_less_than(a.clone(), b.clone()), b, a),
            Self::DifferenceSigned => difference(true),
            Self::DifferenceUnsigned => difference(false),
            Self::AverageFloorUnsigned => average(false, 0),
            Self::AverageFloorSigned => average(true, 0),
            Self::AverageCeilUnsigned => average(false, 1),
            Self::AverageCeilSigned => average(true, 1),
            Self::AddSaturatingUnsigned => saturating(false, add),
            Self::AddSaturatingSigned => saturating(true, add),
            Self::SubSaturatingUnsigned => saturating(false, sub),
            Self::SubSaturatingSigned => saturating(true, sub),
            Self::ShiftLeftSaturatingUnsigned => shift_saturating(false),
            Self::ShiftLeftSaturatingSigned => shift_saturating(true),
            Self::ThreeWaySigned => three_way(signed_less_than),
            Self::ThreeWayUnsigned => three_way(unsigned_less_than),
            Self::MulCarryless => {
                let terms = (0..32).map(|index| {
                    let term = shift_left(a.clone(), constant(index.into(), 32));
                    select(bit(&b, index), term, constant(0, 32))
                });
                terms.reduce(xor_expr).expect("there are 32 terms")
            }
        }
    }
}

impl Comparison {
    fn meaning(self, a: Expr, b: Expr) -> Expr {
        match self {
            Self::Eq => equal(a, b),
            Self::LessUnsigned => unsigned_less_than(a, b),
            Self::LessSigned => signed_less_than(a, b),
            Self::GreaterUnsigned | Self::GreaterSigned => self.swapped().meaning(b, a),
            Self::Ne
            | Self::LessEqualUnsigned
            | Self::GreaterEqualUnsigned
            | Self::LessEqualSigned
            | Self::GreaterEqualSigned => not_expr(self.opposite().meaning(a, b)),
        }
    }

    /// The comparison that gives the same result with its operands swapped.
    pub fn swapped(self) -> Self {
        match self {
            Self::Eq => Self::Eq,
            Self::Ne => Self::Ne,
            Self::LessUnsigned => Self::GreaterUnsigned,
            Self::GreaterUnsigned => Self::LessUnsigned,
            Self::LessEqualUnsigned => Self::GreaterEqualUnsigned,
            Self::GreaterEqualUnsigned => Self::LessEqualUnsigned,
            Self::LessSigned => Self::GreaterSigned,
            Self::GreaterSigned => Self::LessSigned,
            Self::LessEqualSigned => Self::GreaterEqualSigned,
            Self::GreaterEqualSigned => Self::LessEqualSigned,
        }
    }

    /// The comparison that is true in exactly the other cases.
    pub fn opposite(self) -> Self {
        match self {
            Self::Eq => Self::Ne,
            Self::Ne => Self::Eq,
            Self::LessUnsigned => Self::GreaterEqualUnsigned,
            Self::GreaterEqualUnsigned => Self::LessUnsigned,
            Self::GreaterUnsigned => Self::LessEqualUnsigned,
            Self::LessEqualUnsigned => Self::GreaterUnsigned,
            Self::LessSigned => Self::GreaterEqualSigned,
            Self::GreaterEqualSigned => Self::LessSigned,
            Self::GreaterSigned => Self::LessEqualSigned,
            Self::LessEqualSigned => Self::GreaterSigned,
        }
    }
}
