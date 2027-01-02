//! Decides whether a measured submission may change the accepted rules. Nothing here has a side
//! effect, and nothing uses a floating-point number: the means that people and agents see are
//! rounded, and never decide.
use std::{cmp::Ordering, ops::Rem};

use crate::log::{BrokenFunction, ComparedProgram, ComparedRules, ProgramProblem, ProgramResult};

/// The index of `-O2` in [`ComparedProgram::levels`]. The cycles count there.
const SPEED: usize = 0;
/// The index of `-Os`. The bytes count there.
const SIZE: usize = 1;

/// What a decision depends on.
#[derive(Clone, Copy)]
pub struct Case<'a> {
    /// All programs with the accepted rules and with the submission, measured with the rules
    /// that are accepted now.
    pub programs: &'a [ComparedProgram],
    /// Whether it has new rules, also if they only replace others. Otherwise it only removes.
    pub has_new: bool,
    /// The required entries that would have no rule.
    pub missing: &'a [String],
    /// The library functions that only compile with the accepted rules.
    pub lost_functions: &'a [BrokenFunction],
    /// The library functions at the limit of combining steps, with the submission.
    pub limited_functions: &'a [BrokenFunction],
    /// If other rules have changed since the agent wanted to accept it: the result that it saw
    /// then.
    pub seen: Option<&'a [ComparedProgram]>,
    /// If no program notices it: whether the costs allow it.
    pub is_right_by_costs: bool,
}

/// Why a submission is not accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    /// The compiler reached its limit of combining steps, for a program or a library function.
    StepLimit,
    /// A program failed, at any level and with any of the two sets of rules.
    Failed,
    /// A required entry would have no rule.
    Missing,
    /// A library function would not compile any more.
    LostFunction,
    /// There are no means, or something has no cycles or bytes, which cannot be true. Or the
    /// groups have so many different sizes that nothing can be calculated exactly.
    NoMean,
    /// More cycles at `-O2`.
    Slower,
    /// The same cycles at `-O2`, but more bytes at `-Os`.
    Larger,
    /// It is good enough, but not as good as what the agent saw.
    WorseThanSeen,
    /// No program notices it, and the costs do not allow it either.
    NotNoticed,
    /// New rules without fewer cycles, and without fewer bytes at the same cycles.
    NotBetter,
}

/// Whether a submission may change the accepted rules. The most serious reason comes first.
pub fn decide(case: &Case) -> Result<(), No> {
    // Before other failures, because it tells the agent what to do. A wrong result comes
    // before this function.
    if reaches_limit(case.programs) || !case.limited_functions.is_empty() {
        return Err(No::StepLimit);
    }
    if has_failure(case.programs) {
        return Err(No::Failed);
    }
    if !case.missing.is_empty() {
        return Err(No::Missing);
    }
    // Q439: the final compiler could be worse for other programs.
    if !case.lost_functions.is_empty() {
        return Err(No::LostFunction);
    }
    let means = Means::of(case.programs)?;
    match (means.cycles.compare(), means.bytes.compare()) {
        (Ordering::Greater, _) => return Err(No::Slower),
        (Ordering::Equal, Ordering::Greater) => return Err(No::Larger),
        _ => {}
    }
    // A result with a failure has no mean, so nothing can be worse than it.
    if let Some(seen) = case.seen
        && !has_failure(seen)
    {
        let seen = Means::of(seen)?;
        let cycles = means.cycles.against(seen.cycles).compare();
        if cycles.then_with(|| means.bytes.against(seen.bytes).compare()) == Ordering::Greater {
            return Err(No::WorseThanSeen);
        }
    }
    if is_unnoticed(case.programs) {
        return match case.is_right_by_costs {
            true => Ok(()),
            false => Err(No::NotNoticed),
        };
    }
    // Q438: only removing may leave both means the same.
    if case.has_new && means.cycles.compare() == Ordering::Equal {
        return match means.bytes.compare() {
            Ordering::Less => Ok(()),
            _ => Err(No::NotBetter),
        };
    }
    Ok(())
}

/// Whether the cycles at `-O2` are the reason to refuse this (Q646). A required entry without a
/// rule does not matter here.
pub fn is_slower(compared: &ComparedRules) -> bool {
    let case = Case {
        programs: &compared.programs,
        has_new: true,
        missing: &[],
        lost_functions: &compared.broken_functions,
        limited_functions: &compared.limited_functions,
        seen: None,
        is_right_by_costs: false,
    };
    decide(&case) == Err(No::Slower)
}

/// How much better both means get, if they do. This is for the rules that the tool removes by
/// itself before the agents start (Q644), and is stricter than [`decide`]: that lets an agent
/// remove rules if nothing changes.
pub struct Gain(Means);

impl Gain {
    /// `None` if one of the means stays the same or gets worse, or if there is none.
    pub fn of(programs: &[ComparedProgram]) -> Option<Self> {
        let means = Means::of(programs).ok()?;
        let is_better = |mean: &Ratio| mean.compare() == Ordering::Less;
        (is_better(&means.cycles) && is_better(&means.bytes)).then_some(Self(means))
    }

    /// The larger one comes first: cycles at `-O2`, and then bytes at `-Os` (Q654). Both must be
    /// about the same programs in the same groups, with the same old numbers.
    pub fn compare(&self, Self(other): &Self) -> Ordering {
        let Self(own) = self;
        let compare = |own: &Ratio, other: &Ratio| own.against(other.clone()).compare();
        compare(&own.cycles, &other.cycles).then_with(|| compare(&own.bytes, &other.bytes))
    }
}

/// The programs that need more cycles at `-O2`, with both numbers. They are no reason to
/// refuse anything.
pub fn slower(programs: &[ComparedProgram]) -> impl Iterator<Item = (&str, [u64; 2])> {
    programs.iter().filter_map(|program| {
        let numbers = both(&program.levels[SPEED], cycles)?;
        (numbers[1] > numbers[0]).then_some((&*program.name, numbers))
    })
}

fn has_failure(programs: &[ComparedProgram]) -> bool {
    let results = programs.iter().flat_map(|program| &program.levels);
    let mut results = results.flatten();
    results.any(|result| matches!(result, ProgramResult::Failed { .. }))
}

/// With the submission. What the accepted rules do is another failure.
fn reaches_limit(programs: &[ComparedProgram]) -> bool {
    let mut results = programs.iter().flat_map(|program| &program.levels);
    results.any(|[_, new]| {
        matches!(new, ProgramResult::Failed { problem, .. } if *problem == ProgramProblem::StepLimit)
    })
}

/// Then only the costs can say whether a submission is right.
pub fn is_unnoticed(programs: &[ComparedProgram]) -> bool {
    !programs.iter().any(is_noticed)
}

/// Only programs of a group count (Q436). Any difference in cycles or bytes is enough,
/// at both levels.
fn is_noticed(program: &ComparedProgram) -> bool {
    let differs =
        |[old, new]: &[ProgramResult; 2]| cycles(old) != cycles(new) || bytes(old) != bytes(new);
    program.group.is_some() && program.levels.iter().any(differs)
}

pub fn cycles(result: &ProgramResult) -> Option<u64> {
    match result {
        ProgramResult::Numbers { cycles, .. } => Some(*cycles),
        ProgramResult::Failed { .. } => None,
    }
}

pub fn bytes(result: &ProgramResult) -> Option<u64> {
    match result {
        ProgramResult::Numbers { bytes, .. } => Some(*bytes),
        ProgramResult::Failed { .. } => None,
    }
}

fn both(
    results: &[ProgramResult; 2],
    number: fn(&ProgramResult) -> Option<u64>,
) -> Option<[u64; 2]> {
    let [old, new] = results;
    Some([number(old)?, number(new)?])
}

/// The geometric means over the groups of the geometric means of their programs.
struct Means {
    cycles: Ratio,
    bytes: Ratio,
}

impl Means {
    fn of(programs: &[ComparedProgram]) -> Result<Self, No> {
        let ratio = |level: usize, number| {
            let numbers = programs.iter().filter_map(|program| {
                let group = program.group?;
                Some(both(&program.levels[level], number).map(|numbers| (group, numbers)))
            });
            let numbers: Option<Vec<_>> = numbers.collect();
            // Q437: without a group, there is no mean.
            Ratio::of_groups(&numbers.unwrap_or_default()).ok_or(No::NoMean)
        };
        Ok(Self {
            cycles: ratio(SPEED, cycles)?,
            bytes: ratio(SIZE, bytes)?,
        })
    }
}

/// A power of a mean of new divided by old: the product of all `number ^ exponent`, where the
/// old numbers have negative exponents. It is above, below or exactly 1 like the mean itself,
/// which has roots and so no exact value.
#[derive(Clone, Debug)]
struct Ratio(Vec<(u64, i128)>);

impl Ratio {
    /// From the group of each program and its old and new number. With `n` programs in a group,
    /// each of them has the weight `1 / n`, so with the least common multiple `L` of all `n` it
    /// gets the exponent `L / n`. `None` without programs, for a 0, and if `L` has more than 32
    /// bits, which leaves enough room for the calculations.
    fn of_groups(programs: &[(usize, [u64; 2])]) -> Option<Self> {
        let count = |group: usize| {
            let same = programs.iter().filter(|(other, _)| *other == group);
            same.count() as u64
        };
        let mut all = 1_u64;
        for (group, _) in programs {
            let count = count(*group);
            all = all / gcd(all, count) * count;
            u32::try_from(all).ok()?;
        }
        let mut factors = vec![];
        for (group, [old, new]) in programs {
            if *old == 0 || *new == 0 {
                return None;
            }
            let exponent = i128::from(all / count(*group));
            factors.extend([(*new, exponent), (*old, -exponent)]);
        }
        (!factors.is_empty()).then_some(Self(factors))
    }

    /// This divided by an earlier one of the same programs. Their groups are the same, so both
    /// are the same power of their means.
    fn against(&self, Self(earlier): Self) -> Self {
        let turned = earlier.into_iter();
        let turned = turned.map(|(number, exponent)| (number, -exponent));
        Self(self.0.iter().copied().chain(turned).collect())
    }

    /// The same product with numbers above 1 of which no two have a common factor, and without
    /// exponents of 0. So it is 1 only if nothing is left. The exponents have no common divisor
    /// either: this takes a root of the product, which is on the same side of 1.
    fn reduced(&self) -> Vec<(u64, i128)> {
        let mut rest = self.0.clone();
        let mut reduced: Vec<(u64, i128)> = vec![];
        // Each step divides the product of all numbers here, so it ends.
        while let Some((number, exponent)) = rest.pop() {
            if number == 1 || exponent == 0 {
                continue;
            }
            let found = reduced
                .iter()
                .position(|(other, _)| gcd(number, *other) > 1);
            let Some(found) = found else {
                reduced.push((number, exponent));
                continue;
            };
            let (other, other_exponent) = reduced.swap_remove(found);
            let common = gcd(number, other);
            rest.extend([
                (number / common, exponent),
                (other / common, other_exponent),
                (common, exponent + other_exponent),
            ]);
        }
        let divisor = reduced.iter().fold(0, |divisor, (_, exponent)| {
            // `of_groups` leaves enough room for this.
            gcd(divisor, exponent.abs())
        });
        for (_, exponent) in &mut reduced {
            *exponent /= divisor;
        }
        reduced
    }

    /// Whether it is below, exactly or above 1.
    fn compare(&self) -> Ordering {
        let reduced = self.reduced();
        if reduced.is_empty() {
            return Ordering::Equal;
        }
        let (above, below): (Vec<_>, Vec<_>) =
            reduced.into_iter().partition(|(_, exponent)| *exponent > 0);
        let [above, below] = [above, below].map(|side| {
            let side = side.into_iter();
            let side = side.map(|(number, exponent)| (number, exponent.unsigned_abs()));
            side.collect::<Vec<_>>()
        });
        let [new, old] = [&above, &below].map(|side| Bounds::product(side));
        if new.high < old.low {
            return Ordering::Less;
        }
        if new.low > old.high {
            return Ordering::Greater;
        }
        // They differ by less than the bounds can tell, so all digits count.
        exact(&above).cmp(&exact(&below))
    }
}

fn gcd<T: Copy + Default + PartialEq + Rem<Output = T>>(mut a: T, mut b: T) -> T {
    while b != T::default() {
        (a, b) = (b, a % b);
    }
    a
}

/// A whole number that is not 0, rounded to 64 binary digits: `digits * 2 ^ shift`. The first
/// digit is always 1, so comparing the fields in this order compares the numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Rounded {
    shift: u64,
    digits: u64,
}

impl Rounded {
    fn new(number: u64) -> Self {
        // `shift` is never below 0: it counts from 2^-63.
        let zeros = number.leading_zeros();
        Self {
            shift: 63 - u64::from(zeros),
            digits: number << zeros,
        }
    }

    fn times(self, other: Self, is_up: bool) -> Self {
        let product = u128::from(self.digits) * u128::from(other.digits);
        // It has 127 or 128 digits.
        let carry = 1 - product.leading_zeros();
        let left_out = 63 + carry;
        let shift = self.shift + other.shift + u64::from(carry);
        let digits = (product >> left_out) as u64;
        let is_exact = product.trailing_zeros() >= left_out;
        match digits.checked_add(u64::from(is_up && !is_exact)) {
            Some(digits) => Self { shift, digits },
            None => Self {
                shift: shift + 1,
                digits: 1 << 63,
            },
        }
    }
}

/// A product lies between these two, also if it has millions of digits.
struct Bounds {
    low: Rounded,
    high: Rounded,
}

impl Bounds {
    /// Of all numbers with their exponents.
    fn product(factors: &[(u64, u128)]) -> Self {
        let rounded = |is_up: bool| {
            let mut all = Rounded::new(1);
            for (number, exponent) in factors {
                let (mut power, mut exponent) = (Rounded::new(*number), *exponent);
                while exponent > 0 {
                    if exponent % 2 == 1 {
                        all = all.times(power, is_up);
                    }
                    exponent /= 2;
                    if exponent > 0 {
                        power = power.times(power, is_up);
                    }
                }
            }
            all
        };
        Self {
            low: rounded(false),
            high: rounded(true),
        }
    }
}

/// All digits of such a product.
fn exact(factors: &[(u64, u128)]) -> Whole {
    let mut all = Whole(vec![1]);
    for (number, exponent) in factors {
        for _ in 0..*exponent {
            all.multiply(*number);
        }
    }
    all
}

/// A whole number of any size, in digits of 64 bits. The lowest one comes first, and the
/// highest one is not 0.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Whole(Vec<u64>);

impl Whole {
    /// By a number that is not 0.
    fn multiply(&mut self, factor: u64) {
        let mut carry = 0;
        for digit in &mut self.0 {
            // Never too large: (2^64 - 1)^2 + 2^64 - 1 is below 2^128.
            let product = u128::from(*digit) * u128::from(factor) + carry;
            *digit = product as u64;
            carry = product >> 64;
        }
        if carry > 0 {
            self.0.push(carry as u64);
        }
    }

    fn cmp(&self, other: &Self) -> Ordering {
        let length = self.0.len().cmp(&other.0.len());
        length.then_with(|| self.0.iter().rev().cmp(other.0.iter().rev()))
    }
}

#[cfg(test)]
mod tests {
    use rand::{RngExt, SeedableRng, rngs::StdRng};

    use super::*;

    fn numbers(cycles: u64, bytes: u64) -> ProgramResult {
        ProgramResult::Numbers {
            cycles,
            instructions: cycles,
            bytes,
        }
    }

    fn failed() -> ProgramResult {
        ProgramResult::Failed {
            problem: crate::log::ProgramProblem::NotBuilt,
            why: String::new(),
        }
    }

    /// A program in a group with these cycles at `-O2` and bytes at `-Os`, old and new. The
    /// other numbers stay the same.
    fn program(group: usize, cycles: [u64; 2], bytes: [u64; 2]) -> ComparedProgram {
        ComparedProgram {
            name: format!("in {group}"),
            group: Some(group),
            levels: [
                cycles.map(|cycles| numbers(cycles, 7)),
                bytes.map(|bytes| numbers(9, bytes)),
            ],
        }
    }

    fn case(programs: &[ComparedProgram]) -> Case<'_> {
        Case {
            programs,
            has_new: true,
            missing: &[],
            lost_functions: &[],
            limited_functions: &[],
            seen: None,
            is_right_by_costs: false,
        }
    }

    const SAME: [u64; 2] = [100, 100];

    #[test]
    fn the_tool_removes_rules_only_if_both_means_get_better() {
        let gain = |cycles, bytes| Gain::of(&[program(0, cycles, bytes), program(1, SAME, SAME)]);
        let (better, worse) = ([100, 99], [100, 101]);
        assert!(gain(better, better).is_some());
        for (cycles, bytes) in [
            (better, SAME),
            (SAME, better),
            (SAME, SAME),
            (better, worse),
            (worse, better),
        ] {
            assert!(gain(cycles, bytes).is_none(), "{cycles:?} {bytes:?}");
        }
        // The mean of 2/3, and of 9/4 and 1, is exactly 1. Rounded, it could be below.
        let nearly = |last: u64| {
            Gain::of(&[
                program(0, [3_000_000, 2_000_000], better),
                program(1, [4_000_000, last], SAME),
                program(1, SAME, SAME),
            ])
        };
        assert!(nearly(9_000_000).is_none());
        assert!(nearly(8_999_999).is_some());
        // Without a mean, nothing is better.
        let mut fails = program(0, better, better);
        fails.levels[1][1] = failed();
        assert!(Gain::of(&[fails]).is_none());
        let mut alone = program(0, better, better);
        alone.group = None;
        assert!(Gain::of(&[alone]).is_none());
    }

    #[test]
    fn the_largest_gain_has_the_fewest_cycles_and_then_the_fewest_bytes() {
        let gain = |cycles, bytes| {
            let programs = [
                program(0, [1_000_000, cycles], [1000, bytes]),
                program(1, SAME, SAME),
                program(1, SAME, SAME),
            ];
            Gain::of(&programs).unwrap()
        };
        let all = [
            gain(900_000, 999),
            gain(900_001, 1),
            gain(900_001, 2),
            gain(999_999, 1),
        ];
        for (index, one) in all.iter().enumerate() {
            for (other, two) in all.iter().enumerate() {
                assert_eq!(one.compare(two), index.cmp(&other));
            }
        }
    }

    #[test]
    fn exactly_1_is_not_above_1() {
        // 2/3 alone in its group, and the mean of 9/4 and 1 is 3/2.
        let same = |last: u64| {
            [
                program(0, [3_000_000, 2_000_000], [10, 9]),
                program(1, [4_000_000, last], SAME),
                program(1, SAME, SAME),
            ]
        };
        assert_eq!(decide(&case(&same(9_000_000))), Ok(()));
        assert_eq!(decide(&case(&same(9_000_001))), Err(No::Slower));
        assert_eq!(decide(&case(&same(8_999_999))), Ok(()));
        // With the same size, only fewer cycles are an improvement.
        let mut same_size = same(9_000_000);
        same_size[0].levels[1] = [numbers(9, 10), numbers(9, 10)];
        assert_eq!(decide(&case(&same_size)), Err(No::NotBetter));
        // Three programs: the logarithms of these do not add up to exactly 0.
        let thirds = [
            program(0, [10, 11], [10, 9]),
            program(0, [11, 13], SAME),
            program(0, [13, 10], SAME),
        ];
        assert_eq!(decide(&case(&thirds)), Ok(()));
    }

    #[test]
    fn one_cycle_counts_also_for_very_large_numbers() {
        let most = u64::MAX;
        for (new, expected) in [(most - 1, Err(No::Slower)), (most - 3, Ok(()))] {
            let one = [program(0, [most - 2, new], SAME), program(1, SAME, SAME)];
            assert_eq!(decide(&case(&one)), expected);
        }
        // The product is nearly the same: x^2 against (x - 1) * (x + 1).
        let x = 1 << 40;
        let nearly = |[first, second]: [[u64; 2]; 2]| {
            decide(&case(&[program(0, first, SAME), program(0, second, SAME)]))
        };
        assert_eq!(nearly([[x, x - 1], [x, x + 1]]), Ok(()));
        assert_eq!(nearly([[x - 1, x], [x + 1, x]]), Err(No::Slower));
    }

    #[test]
    fn the_first_reason_is_the_most_serious_one() {
        let good = [program(0, [100, 99], SAME)];
        let entry = ["add".to_string()];
        let mut bad = case(&good);
        assert_eq!(decide(&bad), Ok(()));
        let function = [BrokenFunction {
            name: "__divsi3".into(),
            why: String::new(),
        }];
        bad.lost_functions = &function;
        assert_eq!(decide(&bad), Err(No::LostFunction));
        bad.missing = &entry;
        assert_eq!(decide(&bad), Err(No::Missing));
        // A failure at each level, on each side, and also of a program without a group.
        for at in 0..8 {
            let mut other = program(0, SAME, SAME);
            other.group = (at < 4).then_some(0);
            other.levels[at / 2 % 2][at % 2] = failed();
            let all = [good[0].clone(), other];
            let bad = Case {
                programs: &all,
                ..bad
            };
            assert_eq!(decide(&bad), Err(No::Failed), "{at}");
        }
        // The limit comes first, for a program at each level, but only with the submission.
        let limited = Case {
            limited_functions: &function,
            ..bad
        };
        assert_eq!(decide(&limited), Err(No::StepLimit));
        for at in 0..4 {
            let mut other = program(0, SAME, SAME);
            other.group = None;
            other.levels[at / 2][at % 2] = ProgramResult::Failed {
                problem: ProgramProblem::StepLimit,
                why: String::new(),
            };
            let expected = [No::Failed, No::StepLimit][at % 2];
            assert_eq!(decide(&case(&[other])), Err(expected), "{at}");
        }
    }

    #[test]
    fn without_a_mean_nothing_is_accepted() {
        assert_eq!(decide(&case(&[])), Err(No::NoMean));
        let mut other = program(0, [100, 99], SAME);
        other.group = None;
        assert_eq!(decide(&case(&[other])), Err(No::NoMean));
        for numbers in [[0, 0], [100, 0], [0, 100]] {
            let programs = [program(0, numbers, SAME)];
            assert_eq!(decide(&case(&programs)), Err(No::NoMean));
            let programs = [program(0, SAME, numbers)];
            assert_eq!(decide(&case(&programs)), Err(No::NoMean));
        }
    }

    #[test]
    fn size_counts_only_if_the_cycles_are_the_same() {
        for (cycles, bytes, expected) in [
            ([100, 99], [100, 200], Ok(())),
            (SAME, [100, 101], Err(No::Larger)),
            (SAME, [100, 99], Ok(())),
            ([100, 101], [100, 1], Err(No::Slower)),
            (SAME, SAME, Err(No::NotNoticed)),
        ] {
            let programs = [program(0, cycles, bytes)];
            assert_eq!(decide(&case(&programs)), expected, "{cycles:?} {bytes:?}");
        }
    }

    #[test]
    fn the_costs_count_only_if_no_program_notices_it() {
        let programs = [program(0, SAME, SAME), program(1, SAME, SAME)];
        let turned = [program(0, [100, 99], SAME), program(0, [99, 100], SAME)];
        let slower = [program(0, [100, 101], SAME)];
        for has_new in [false, true] {
            let decide = |programs: &[ComparedProgram]| {
                super::decide(&Case {
                    has_new,
                    is_right_by_costs: true,
                    ..case(programs)
                })
            };
            assert_eq!(decide(&programs), Ok(()));
            assert_eq!(decide(&turned).is_ok(), !has_new);
            assert_eq!(decide(&slower), Err(No::Slower));
        }
    }

    #[test]
    fn a_change_needs_a_program_that_notices_it() {
        let mut programs = [program(0, SAME, SAME), program(1, SAME, SAME)];
        let decide = |programs: &[ComparedProgram]| {
            let has_new = false;
            super::decide(&Case {
                has_new,
                ..case(programs)
            })
        };
        assert_eq!(decide(&programs), Err(No::NotNoticed));
        // The cycles at -Os are in no mean.
        programs[1].levels[1][1] = numbers(10, 100);
        assert_eq!(decide(&programs), Ok(()));
        programs[1].group = None;
        assert_eq!(decide(&programs), Err(No::NotNoticed));
        // Both means are the same, but not the programs.
        let turned = [program(0, [100, 99], SAME), program(0, [99, 100], SAME)];
        assert_eq!(decide(&turned), Ok(()));
        assert_eq!(super::decide(&case(&turned)), Err(No::NotBetter));
    }

    #[test]
    fn a_new_result_must_be_as_good_as_the_one_that_the_agent_saw() {
        let result = |cycles: [u64; 2], bytes: [u64; 2]| [program(0, cycles, bytes)];
        let seen = result([1000, 900], [100, 90]);
        for (new, expected) in [
            // The accepted rules are better now, and the mean is the same.
            (result([500, 450], [100, 90]), Ok(())),
            (result([500, 451], [100, 90]), Err(No::WorseThanSeen)),
            (result([500, 449], [100, 99]), Ok(())),
            (result([500, 450], [100, 91]), Err(No::WorseThanSeen)),
            (result([500, 450], [200, 179]), Ok(())),
            (result([500, 501], [100, 90]), Err(No::Slower)),
        ] {
            let seen = Some(&seen[..]);
            let case = Case { seen, ..case(&new) };
            assert_eq!(decide(&case), expected, "{new:?}");
        }
        // It had no mean, so there is nothing to compare.
        let mut before = seen.clone();
        before[0].levels[1][1] = failed();
        let new = result([1000, 999], SAME);
        let case = Case {
            seen: Some(&before),
            ..case(&new)
        };
        assert_eq!(decide(&case), Ok(()));
    }

    #[test]
    fn names_the_slower_programs() {
        let programs = [program(0, [5, 6], [9, 1]), program(1, [5, 4], [1, 9])];
        assert_eq!(slower(&programs).collect::<Vec<_>>(), [("in 0", [5, 6])]);
    }

    /// Small numbers, so that a second calculation has room, and often exactly 1.
    #[test]
    fn a_slow_calculation_says_the_same() {
        let mut random = StdRng::seed_from_u64(4);
        let mut found = [0; 3];
        for _ in 0..20_000 {
            let mut programs = vec![];
            for group in 0..random.random_range(1..4) {
                for _ in 0..random.random_range(1..4) {
                    let numbers = [(); 2].map(|()| random.random_range(1..7));
                    programs.push((group, numbers));
                }
            }
            // All sizes divide 6.
            let product = |side: usize| {
                let factors = programs.iter().map(|(group, numbers)| {
                    let size = programs.iter().filter(|(other, _)| other == group).count();
                    u128::from(numbers[side]).pow(6 / size as u32)
                });
                factors.product::<u128>()
            };
            let expected = product(1).cmp(&product(0));
            let ratio = Ratio::of_groups(&programs).unwrap();
            assert_eq!(ratio.compare(), expected, "{programs:?}");
            found[(expected as i8 + 1) as usize] += 1;
        }
        assert!(found.iter().all(|count| *count > 100), "{found:?}");
    }

    /// The bounds only save time, so they must say the same as all digits.
    #[test]
    fn the_bounds_contain_the_product() {
        let mut random = StdRng::seed_from_u64(5);
        for _ in 0..2000 {
            let factors: Vec<_> = (0..random.random_range(1..5))
                .map(|_| {
                    let number = random.random::<u64>() >> random.random_range(0..64);
                    (number.max(1), random.random_range(1..9))
                })
                .collect();
            let Whole(digits) = exact(&factors);
            let bounds = Bounds::product(&factors);
            // The same number, rounded down and up at once.
            let last = digits.len() - 1;
            let zeros = digits[last].leading_zeros();
            let next = if last > 0 { digits[last - 1] } else { 0 };
            let highest = (u128::from(digits[last]) << 64 | u128::from(next)) << zeros;
            let down = Rounded {
                shift: 64 * last as u64 + 63 - u64::from(zeros),
                digits: (highest >> 64) as u64,
            };
            assert!(bounds.low <= down, "{factors:?}");
            let is_exact = highest as u64 == 0 && digits[..last.max(1) - 1].iter().all(|d| *d == 0);
            match is_exact {
                true => assert!(bounds.high >= down, "{factors:?}"),
                false => assert!(bounds.high > down, "{factors:?}"),
            }
        }
    }

    /// Only one program changes, twice by one cycle, so the bounds cannot tell. The sizes of the
    /// groups would give it an exponent of 323,323.
    #[test]
    fn the_sizes_of_other_groups_cost_nothing() {
        let x = 1 << 40;
        let result = |old, new| {
            let mut all = vec![];
            for (group, size) in [5, 7, 11, 13, 17, 19].into_iter().enumerate() {
                all.extend((0..size).map(|_| (group, [1000, 1000])));
            }
            all[0].1 = [old, new];
            Ratio::of_groups(&all).unwrap()
        };
        let (seen, new) = (result(x, x - 1), result(x - 1, x - 2));
        let ratio = new.against(seen.clone());
        let mut exponents: Vec<_> = ratio
            .reduced()
            .iter()
            .map(|(_, exponent)| *exponent)
            .collect();
        exponents.sort();
        exponents.dedup();
        assert!(
            exponents.iter().all(|exponent| exponent.abs() < 100),
            "{exponents:?}"
        );
        assert_eq!(ratio.compare(), Ordering::Less);
        assert_eq!(seen.against(new).compare(), Ordering::Greater);
    }

    /// Prints how long all digits take: `cargo test -p harness all_digits -- --ignored --nocapture`.
    #[test]
    #[ignore = "it only measures"]
    fn how_long_all_digits_take() {
        for sizes in [
            &[10, 20][..],
            &[19, 23, 7],
            &[11, 13, 17, 19],
            &[5, 7, 11, 13, 17],
        ] {
            // Bounds can only fail if every changed number is large. Here one program of each
            // group changes, twice by one cycle, and every second one gets slower.
            let result = |step: u64| {
                let mut all = vec![];
                for (group, size) in sizes.iter().enumerate() {
                    let x = (1 << 40) + 1000 * group as u64;
                    let numbers = match group % 2 {
                        0 => [x - step, x - step - 1],
                        _ => [x + step, x + step + 1],
                    };
                    all.push((group, numbers));
                    all.extend((1..*size).map(|_| (group, [1000, 1000])));
                }
                Ratio::of_groups(&all).unwrap()
            };
            let ratio = result(1).against(result(0));
            let exponents = ratio.reduced().into_iter();
            let most = exponents.map(|(_, exponent)| exponent.abs()).max();
            let start = std::time::Instant::now();
            let order = ratio.compare();
            println!(
                "{sizes:?}: {order:?}, exponents up to {most:?}, {:?}",
                start.elapsed()
            );
        }
    }

    #[test]
    fn many_groups_of_different_sizes_are_no_problem() {
        let mut random = StdRng::seed_from_u64(6);
        let mut programs = vec![];
        for group in 0..20 {
            for _ in 0..=group {
                let old = random.random_range(1 << 20..1 << 40);
                programs.push((group, [old, old + 1]));
            }
        }
        let ratio = Ratio::of_groups(&programs).unwrap();
        assert_eq!(ratio.compare(), Ordering::Greater);
        // The exponents are up to 232,792,560.
        assert_eq!(ratio.against(ratio.clone()).compare(), Ordering::Equal);
    }
}
