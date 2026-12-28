//! The operations that rules translate, and what they mean.
//!
//! They are what is left of a C program after LLVM's legalizer has split 64-bit
//! values and called library functions. Meanings are expressions of `isa-spec`,
//! so the evaluator and the solver treat both sides of a rule alike.
use isa_spec::instruction_semantics::{
    Expr, add, and_expr, arithmetic_shift_right, bool_const, constant, equal, extract,
    logical_shift_right, mul, not_expr, or_expr, read_memory, riscv_signed_divide,
    riscv_signed_remainder, shift_left, sign_extend, signed_less_than, sub, unsigned_divide,
    unsigned_less_than, unsigned_remainder, xor_expr, zero_extend,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Operation {
    /// The value of its operand, which is a constant or the address of a symbol.
    Value,
    Copy,
    Binary(Binary),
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

/// Every operation, by the name that rule files use.
pub const OPERATIONS: [(&str, Operation); 39] = {
    use Binary::*;
    use Comparison::*;
    use Operation::{Branch, Compare, Copy, Load, Select, SignExtend, Store, Value};
    const fn load(bits: u8, signed: bool) -> Operation {
        Load { bits, signed }
    }
    [
        ("value", Value),
        ("copy", Copy),
        ("add", Operation::Binary(Add)),
        ("sub", Operation::Binary(Sub)),
        ("mul", Operation::Binary(Mul)),
        ("mulhu", Operation::Binary(MulHighUnsigned)),
        ("mulhs", Operation::Binary(MulHighSigned)),
        ("divu", Operation::Binary(DivUnsigned)),
        ("divs", Operation::Binary(DivSigned)),
        ("remu", Operation::Binary(RemUnsigned)),
        ("rems", Operation::Binary(RemSigned)),
        ("and", Operation::Binary(And)),
        ("or", Operation::Binary(Or)),
        ("xor", Operation::Binary(Xor)),
        ("shl", Operation::Binary(ShiftLeft)),
        ("shru", Operation::Binary(ShiftRightLogical)),
        ("shrs", Operation::Binary(ShiftRightArithmetic)),
        ("sext8", SignExtend(8)),
        ("sext16", SignExtend(16)),
        ("eq", Compare(Eq)),
        ("ne", Compare(Ne)),
        ("ltu", Compare(LessUnsigned)),
        ("leu", Compare(LessEqualUnsigned)),
        ("gtu", Compare(GreaterUnsigned)),
        ("geu", Compare(GreaterEqualUnsigned)),
        ("lts", Compare(LessSigned)),
        ("les", Compare(LessEqualSigned)),
        ("gts", Compare(GreaterSigned)),
        ("ges", Compare(GreaterEqualSigned)),
        ("select", Select),
        ("load8u", load(8, false)),
        ("load8s", load(8, true)),
        ("load16u", load(16, false)),
        ("load16s", load(16, true)),
        ("load32", load(32, false)),
        ("store8", Store(8)),
        ("store16", Store(16)),
        ("store32", Store(32)),
        ("branch", Branch),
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

impl Operation {
    pub fn named(name: &str) -> Option<Self> {
        let mut operations = OPERATIONS.iter();
        operations.find(|(n, _)| *n == name).map(|(_, o)| *o)
    }

    pub fn name(self) -> &'static str {
        let mut operations = OPERATIONS.iter();
        operations
            .find(|(_, o)| *o == self)
            .expect("OPERATIONS has all")
            .0
    }

    pub fn operands(self) -> usize {
        match self {
            Self::Value | Self::Copy | Self::SignExtend(_) | Self::Load { .. } => 1,
            Self::Binary(_) | Self::Compare(_) | Self::Store(_) | Self::Branch => 2,
            Self::Select => 3,
        }
    }

    pub fn has_value(self) -> bool {
        !matches!(self, Self::Store(_) | Self::Branch)
    }

    /// Whether the operands can change places.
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
            Self::Binary(binary) => binary.meaning(operand(0), operand(1)),
            Self::SignExtend(bits) => sign_extend(extract(operand(0), u16::from(bits) - 1, 0), 32),
            Self::Compare(comparison) => {
                zero_extend(comparison.meaning(operand(0), operand(1)), 32)
            }
            Self::Select => {
                isa_spec::instruction_semantics::select(is_true(), operand(1), operand(2))
            }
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

    /// When C and LLVM give the operation a result. A rule may do anything in
    /// other cases.
    pub fn is_defined(self, operands: &[Expr]) -> Expr {
        let operand = |i: usize| operands[i].clone();
        let is = |i: usize, value: u32| equal(operand(i), constant(value.into(), 32));
        match self {
            Self::Binary(Binary::DivUnsigned | Binary::RemUnsigned) => not_expr(is(1, 0)),
            Self::Binary(Binary::DivSigned | Binary::RemSigned) => and_expr(
                not_expr(is(1, 0)),
                not_expr(and_expr(is(0, 1 << 31), is(1, u32::MAX))),
            ),
            Self::Binary(
                Binary::ShiftLeft | Binary::ShiftRightLogical | Binary::ShiftRightArithmetic,
            ) => unsigned_less_than(operand(1), constant(32, 32)),
            Self::Load { bits, .. } | Self::Store(bits) if bits > 8 => {
                // Every access is aligned. The legalizer splits others.
                let zeros = bits.ilog2() as u16 - 3;
                equal(extract(operand(0), zeros - 1, 0), constant(0, zeros))
            }
            _ => bool_const(true),
        }
    }
}

impl Binary {
    fn meaning(self, a: Expr, b: Expr) -> Expr {
        let high = |extend: fn(Expr, u16) -> Expr| {
            let product = mul(extend(a.clone(), 64), extend(b.clone(), 64));
            extract(product, 63, 32)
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
