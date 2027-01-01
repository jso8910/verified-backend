//! Decides whether a rule is correct for all inputs.
//!
//! [`decide`] tries random inputs first, and then calls [`prove`]. Tests of the
//! solver call `prove` alone. `docs/prover.md` says what a proof means and what
//! it trusts. This crate only puts the claim together:
//!
//! - `model::sequence` says what instructions do, and asks the solver.
//! - `rules::tree` says what patterns and replacements do, and when that is
//!   undefined.
//! - `rules::registers` says which registers LLVM can choose.
//! - `rules::test` runs every counterexample again in the evaluator.
//!
//! Whatever a claim assumes makes more rules look correct. So every assumption is
//! added with [`question::Question::assume`], beside a comment that says why it
//! always holds.
mod division;
mod method;
mod question;
mod rewrite;
mod select;
mod steps;
pub mod whole;

use std::{fmt, time::Duration};

use model::TargetModel;
use rules::{
    Action, Rule, RuleSet, check,
    stack_pointer::{StackPointer, is_in_one_step, is_open},
    steps::Proof,
    test::{self, About, test_within},
};

use method::Budget;
use question::Failure;
pub use question::{End, Search};

pub use method::Times;
pub use rules::steps::Method;
use steps::Help;
pub use steps::StepSettings;

/// What is known about a rule. Only one of these lets it be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// It is correct for all inputs to which it applies.
    Proved,
    /// It is wrong for the inputs in this text. The evaluator has confirmed that.
    Wrong(String),
    /// The solver did not decide it in time. It may be correct or wrong.
    Unknown(Open),
    /// It uses something that the prover cannot describe.
    Unsupported(String),
}

impl Answer {
    /// What an answer of [`stack_pointer()`] means for the compiler.
    pub fn for_stack_pointer(&self) -> StackPointer {
        match self {
            Self::Proved => StackPointer::May,
            Self::Wrong(_) | Self::Unsupported(_) => StackPointer::MustNot,
            Self::Unknown(_) => StackPointer::Unknown,
        }
    }
}

/// Why the solver did not decide something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    /// For people, with the time limit and an operation that whole numbers do not know.
    pub reason: String,
    /// The same without the limit and the method, which an LLM that writes rules must not
    /// see.
    pub for_agents: String,
}

/// For a reason without a limit and a method.
impl From<&str> for Open {
    fn from(reason: &str) -> Self {
        Self {
            reason: reason.into(),
            for_agents: reason.into(),
        }
    }
}

impl fmt::Display for Open {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.reason)
    }
}

/// The error of [`prove`] if no inputs fit a rule.
pub const NEVER: &str = "it can never apply";

/// In every error of [`decide`] that says that the solver and the evaluator contradict
/// each other, and in no other one. The evaluator runs the random inputs, and also each
/// example of the solver.
const CONTRADICTION: &str = "so the random tester or the prover has a mistake";

/// The error for two answers that cannot both be right.
fn contradicts(what: &str, answers: &str) -> String {
    format!("{what}, {CONTRADICTION}. {answers}")
}

/// Whether an error of [`decide`] is a [`contradiction`], or says that the evaluator finds
/// nothing wrong for the solver's own example, in the claim or in the rule. Then nobody can trust the prover any more,
/// and all work must stop.
pub fn is_contradiction(error: &str) -> bool {
    error.contains(CONTRADICTION)
}

/// The answer for a rule, and what the random inputs showed before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub tested: Result<test::Inputs, test::Failure>,
    pub answer: Answer,
    /// Of the solver, for `answer`.
    pub times: Times,
    /// The answer of [`stack_pointer()`], if the rule is proved, and the solver's
    /// times for it. The error is always a [`contradiction`], see [`decide_each`].
    pub stack_pointer: Option<Result<(Answer, Times), String>>,
}

impl Decision {
    /// The contradiction that only the question about the stack pointer has.
    pub fn stack_pointer_contradiction(&self) -> Option<&str> {
        let about = self.stack_pointer.as_ref()?;
        about.as_ref().err().map(|error| &**error)
    }
}

/// Everything that Z3 reports about its version, for results that depend on it. It is
/// the library that this program has loaded, which an update of the system can change
/// without a new build.
pub fn solver_version() -> &'static str {
    z3::full_version()
}

/// Lets the program hear Ctrl-C itself during a proof. Otherwise, Z3 replaces its handler
/// for SIGINT during each question: the program misses the signal, and the question ends
/// without an answer. This holds for every solver in this program, and changes no answer.
pub fn leave_interrupts_to_the_program() {
    z3::set_global_param("ctrl_c", "false");
}

/// For each rule, to find out whether its result may be in the stack pointer. The same
/// everywhere, so that a run of an LLM and `vb generate` get the same answers.
pub const STACK_POINTER_LIMIT: Duration = Duration::from_secs(60);

/// How many random inputs a rule gets before the solver.
const RUNS: usize = 1000;
/// For all of them together.
const RANDOM_LIMIT: Duration = Duration::from_secs(1);

/// Decides about one rule. The solver only runs if random inputs show nothing
/// wrong. `method` and `limit` are those of [`solve_with`].
///
/// Random inputs never make a rule count as proved.
pub fn decide(
    model: &TargetModel,
    rule: &Rule,
    method: Option<Method>,
    limit: Duration,
) -> Result<Decision, String> {
    let decision = decide_each(model, rule, method, limit)?;
    match decision.stack_pointer_contradiction() {
        Some(error) => Err(error.into()),
        None => Ok(decision),
    }
}

/// Like [`decide`], for whoever stores the answers and reports each contradiction: if only
/// the question about the stack pointer has one, the rule is still proved, and
/// [`Decision::stack_pointer`] has the error.
pub fn decide_each(
    model: &TargetModel,
    rule: &Rule,
    method: Option<Method>,
    limit: Duration,
) -> Result<Decision, String> {
    decide_with(model, rule, |about| {
        solve_with(model, rule, about, method, limit)
    })
}

/// Like [`decide_each`], with the steps of an agent for both questions, as in
/// [`solve_in_steps`]. Also returns the times of the facts, with their names. There are none
/// if random inputs show that the rule is wrong.
pub fn decide_in_steps(
    model: &TargetModel,
    rule: &Rule,
    proof: &Proof,
    settings: StepSettings,
    limit: Duration,
) -> Result<(Decision, Vec<(String, Times)>), String> {
    let mut facts = vec![];
    let decision = decide_with(model, rule, |about| {
        let result = solve_in_steps(model, rule, about, proof, settings, limit)?;
        // The facts are the same for both questions.
        if about == About::Rule {
            facts = result.facts;
        }
        Ok((result.answer, result.times))
    })?;
    Ok((decision, facts))
}

/// `solve` asks the solver one of the two questions.
fn decide_with(
    model: &TargetModel,
    rule: &Rule,
    mut solve: impl FnMut(About) -> Result<(Answer, Times), String>,
) -> Result<Decision, String> {
    let (tested, answer, times) = ask_with(model, rule, About::Rule, || solve(About::Rule))?;
    let stack_pointer = match answer {
        Answer::Proved => {
            let solve = || solve(About::StackPointer);
            keep_contradiction(stack_pointer_with(model, rule, solve))?
        }
        _ => None,
    };
    Ok(Decision {
        tested,
        answer,
        times,
        stack_pointer,
    })
}

/// Every other error stays one of the whole decision.
fn keep_contradiction<T>(
    answer: Result<Option<T>, String>,
) -> Result<Option<Result<T, String>>, String> {
    match answer {
        Err(error) if is_contradiction(&error) => Ok(Some(Err(error))),
        answer => answer.map(|answer| answer.map(Ok)),
    }
}

/// Asks the random tester, and the solver if that shows nothing wrong. This is one of
/// the two questions of [`decide`], for whoever asks them at different times. The rule
/// must have no answer in [`Rule::moves_sp`], because the prover would believe it.
pub fn ask(
    model: &TargetModel,
    rule: &Rule,
    about: About,
    method: Option<Method>,
    limit: Duration,
) -> Result<Asked, String> {
    ask_with(model, rule, about, || {
        solve_with(model, rule, about, method, limit)
    })
}

/// Like [`ask`], with the steps of an agent, as in [`solve_in_steps`]. Also returns the times
/// of the facts, with their names.
pub fn ask_in_steps(
    model: &TargetModel,
    rule: &Rule,
    about: About,
    proof: &Proof,
    settings: StepSettings,
    limit: Duration,
) -> Result<(Asked, Vec<(String, Times)>), String> {
    let mut facts = vec![];
    let asked = ask_with(model, rule, about, || {
        let result = solve_in_steps(model, rule, about, proof, settings, limit)?;
        facts = result.facts;
        Ok((result.answer, result.times))
    })?;
    Ok((asked, facts))
}

/// What the random inputs showed, and the answer with the times of the solver.
pub type Asked = (Result<test::Inputs, test::Failure>, Answer, Times);

fn ask_with(
    model: &TargetModel,
    rule: &Rule,
    about: About,
    solve: impl FnOnce() -> Result<(Answer, Times), String>,
) -> Result<Asked, String> {
    check(model, rule)?;
    let tested = random_inputs(model, rule, about);
    let mut times = Times::default();
    let answer = combine(&tested, || {
        let (answer, used) = solve()?;
        times = used;
        Ok(answer)
    })?;
    Ok((tested, answer, times))
}

/// The random inputs that [`ask`] tries first, the same ones each time. For whoever
/// wants to refuse a wrong rule before it asks the solver anything.
pub fn random_inputs(
    model: &TargetModel,
    rule: &Rule,
    about: About,
) -> Result<test::Inputs, test::Failure> {
    test_within(model, rule, about, RUNS, RANDOM_LIMIT)
}

/// The answer after random inputs. Asks the solver if they show nothing wrong. Both
/// must agree, so the error says so if they do not.
fn combine(
    tested: &Result<test::Inputs, test::Failure>,
    solve: impl FnOnce() -> Result<Answer, String>,
) -> Result<Answer, String> {
    if let Err(test::Failure::Example(example)) = tested {
        return Ok(Answer::Wrong(example.clone()));
    }
    let proved = solve();
    let shown = match tested {
        Ok(inputs) => inputs.to_string(),
        Err(failure) => failure.to_string(),
    };
    if let Some(what) = contradiction(tested, &proved) {
        let answer = match proved {
            Ok(answer) => format!("{answer:?}"),
            Err(error) => error,
        };
        let answers = format!("Random inputs: {shown}. Solver: {answer}");
        return Err(contradicts(what, &answers));
    }
    // The solver may have an answer of its own, however little the inputs show.
    proved.map_err(|error| match tested {
        Err(test::Failure::Error(_)) => format!("{error}. Random inputs: {shown}"),
        _ => error,
    })
}

/// Why the answers of the random tester and the solver cannot both be right. Then
/// one of them has a mistake, and `docs/prover.md` says what to do.
pub fn contradiction(
    tested: &Result<test::Inputs, test::Failure>,
    proved: &Result<Answer, String>,
) -> Option<&'static str> {
    use test::Failure::{Error, Example, NearlyAllSkipped, NeverApplied, Timeout};

    let applied = match tested {
        Ok(_) | Err(Example(_) | NearlyAllSkipped(_)) => true,
        Err(Timeout(inputs)) => inputs.passed > 0,
        Err(NeverApplied(_) | Error(_)) => false,
    };
    match (tested, proved) {
        (Err(Example(_)), Ok(Answer::Proved)) => Some("a proved rule is wrong"),
        (Err(Error(_)), Ok(Answer::Proved)) => Some("the tester cannot run a proved rule"),
        (_, Err(never)) if never == NEVER && applied => Some("a rule that can never apply did"),
        _ => None,
    }
}

/// Decides about one rule with the solver alone. See [`solve_with`], without a
/// chosen method.
pub fn prove(model: &TargetModel, rule: &Rule, limit: Duration) -> Result<Answer, String> {
    solve(model, rule, About::Rule, limit)
}

/// Like [`prove`], for either question.
pub fn solve(
    model: &TargetModel,
    rule: &Rule,
    about: About,
    limit: Duration,
) -> Result<Answer, String> {
    solve_with(model, rule, about, None, limit).map(|(answer, _)| answer)
}

/// Decides about one rule with the solver alone, for either question, and says how
/// long that took.
///
/// Without a chosen method, the solver gets bits. If they need more than `limit` for a
/// `rewrite` or `combine` rule, whole numbers get up to `limit` again for what is still open. A
/// chosen method is the only one.
///
/// An error means that there is no answer: the rule can never apply, it is not a
/// rule at all, or the prover itself has a mistake.
pub fn solve_with(
    model: &TargetModel,
    rule: &Rule,
    about: About,
    method: Option<Method>,
    limit: Duration,
) -> Result<(Answer, Times), String> {
    solve_with_help(model, rule, about, method, &Help::default(), limit)
}

/// The answer of [`solve_in_steps`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InSteps {
    /// If a fact has no proof, it is unknown, and names the fact.
    pub answer: Answer,
    /// Of the proof of the rule itself. Empty if a fact has none.
    pub times: Times,
    /// Of each fact that was tried, with its name.
    pub facts: Vec<(String, Times)>,
}

/// Like [`solve_with`] without a chosen method, with the steps of an agent: first proves
/// each helper fact for all values, and then the rule, for which the solver may use them,
/// also in cases and with unknown values.
/// The claim comes from the rule alone. `limit` is for each fact, and again for the rule. All
/// facts together get it [`StepSettings::fact_limits`] times.
///
/// Steps that do not fit the rule are an error.
pub fn solve_in_steps(
    model: &TargetModel,
    rule: &Rule,
    about: About,
    proof: &Proof,
    settings: StepSettings,
    limit: Duration,
) -> Result<InSteps, String> {
    check(model, rule)?;
    proof.check(model, rule)?;
    if !settings.has_built_in_fact && proof.uses_built_in() {
        return Err("a step uses a built-in fact, but they are switched off".into());
    }
    let total = limit.saturating_mul(settings.fact_limits);
    let (proved, facts) = steps::prove(model, proof, limit, total);
    let (answer, times) = match proved {
        Err(Failure::Unknown(open)) => (Answer::Unknown(open), Times::default()),
        Err(failure) => return Err(failure.text()),
        Ok(proved) => {
            let help = Help {
                leaves_out_division: !settings.has_built_in_fact,
                proved,
                steps: &proof.steps,
                cases: &proof.cases,
            };
            solve_with_help(model, rule, about, None, &help, limit)?
        }
    };
    Ok(InSteps {
        answer,
        times,
        facts,
    })
}

fn solve_with_help(
    model: &TargetModel,
    rule: &Rule,
    about: About,
    method: Option<Method>,
    help: &Help,
    limit: Duration,
) -> Result<(Answer, Times), String> {
    let method = match rule.action {
        // The designer decided this: an agent can choose whole numbers, but the tool
        // does not try them by itself.
        Action::Select(_) => method.or(Some(Method::Bits)),
        Action::Rewrite(_) | Action::Combine(_) => method,
    };
    let budget = Budget::new(method, limit);
    let answer = solve_within(model, rule, about, help, &budget)?;
    Ok((answer, budget.times()))
}

fn solve_within(
    model: &TargetModel,
    rule: &Rule,
    about: About,
    help: &Help,
    budget: &Budget,
) -> Result<Answer, String> {
    check(model, rule)?;
    let answer = match &rule.action {
        Action::Select(steps) => select::prove(model, rule, steps, about, help, budget),
        // The same claim. Both see each operand as one number, and the compiler must
        // guarantee that for both.
        Action::Rewrite(replacement) | Action::Combine(replacement) => {
            rewrite::prove(model, rule, replacement, help, budget)
        }
    };
    match answer {
        Ok(()) => Ok(Answer::Proved),
        Err(Failure::Wrong(example)) => Ok(Answer::Wrong(example)),
        Err(Failure::Unknown(reason)) => Ok(Answer::Unknown(budget.explain(reason))),
        Err(Failure::Unsupported(reason)) => Ok(Answer::Unsupported(reason)),
        Err(Failure::Error(error)) => Err(error),
    }
}

/// Asks the solver for inputs to which a proved rule applies and for which its pattern
/// has a defined result: up to `count` that differ, and as many at each edge of what
/// the rule applies to. `limit` is for each question. Each answer comes with what was
/// asked for, which is empty for any input.
///
/// This is for tests of the prover, when random inputs say next to nothing about a
/// rule. The solver only proposes the inputs. [`rules::test::Case::judge`] decides
/// about each, and everything but `Counted` is a contradiction.
pub fn find_inputs(
    model: &TargetModel,
    rule: &Rule,
    about: About,
    count: usize,
    limit: Duration,
) -> Result<Vec<(String, Search)>, String> {
    let found = match &rule.action {
        Action::Select(steps) => select::find(model, rule, steps, about, count, limit),
        Action::Rewrite(_) | Action::Combine(_) => rewrite::find(model, rule, count, limit),
    };
    found.map_err(Failure::text)
}

/// Whether the compiler may put the result of a rule in the stack pointer, which is
/// so if this is proved. See [`rules::stack_pointer`]. `None` if there is nothing to
/// ask: the result cannot be there, or it gets there in one step.
pub fn stack_pointer(
    model: &TargetModel,
    rule: &Rule,
    method: Option<Method>,
    limit: Duration,
) -> Result<Option<(Answer, Times)>, String> {
    stack_pointer_with(model, rule, || {
        solve_with(model, rule, About::StackPointer, method, limit)
    })
}

/// The same with the steps of an agent, as in [`solve_in_steps`].
pub fn stack_pointer_in_steps(
    model: &TargetModel,
    rule: &Rule,
    proof: &Proof,
    settings: StepSettings,
    limit: Duration,
) -> Result<Option<(Answer, Times)>, String> {
    let about = About::StackPointer;
    stack_pointer_with(model, rule, || {
        let result = solve_in_steps(model, rule, about, proof, settings, limit)?;
        Ok((result.answer, result.times))
    })
}

fn stack_pointer_with(
    model: &TargetModel,
    rule: &Rule,
    solve: impl FnOnce() -> Result<(Answer, Times), String>,
) -> Result<Option<(Answer, Times)>, String> {
    if !is_open(model, rule)? {
        return Ok(None);
    }
    match ask_with(model, rule, About::StackPointer, solve) {
        Ok((_, answer, times)) => Ok(Some((answer, times))),
        // The rule applies only to other registers.
        Err(error) if error.starts_with(NEVER) => {
            Ok(Some((Answer::Unsupported(error), Times::default())))
        }
        Err(error) => Err(error),
    }
}

/// What the answer of [`stack_pointer()`] means for [`Rule::moves_sp`].
pub fn moves_sp(model: &TargetModel, rule: &Rule, answer: Option<&Answer>) -> StackPointer {
    match answer {
        Some(answer) => answer.for_stack_pointer(),
        None if is_in_one_step(model, rule) => StackPointer::May,
        None => StackPointer::MustNot,
    }
}

/// Writes [`Rule::moves_sp`] for each rule, which the generator and the work list need.
/// Asks the solver only about rules with more than one step to the stack pointer, with
/// `limit` as in [`solve_with`]. An answer that takes longer is [`StackPointer::Unknown`].
pub fn mark(model: &TargetModel, set: &mut RuleSet, limit: Duration) -> Result<(), String> {
    for rule in &mut set.rules {
        mark_rule(model, rule, limit)?;
    }
    Ok(())
}

fn mark_rule(model: &TargetModel, rule: &mut Rule, limit: Duration) -> Result<(), String> {
    // The prover would believe it, also that there is no answer.
    rule.moves_sp = None;
    let answer = stack_pointer(model, rule, None, limit);
    let answer = answer.map_err(|error| format!("{}: {error}", rule.name))?;
    let answer = answer.map(|(answer, _)| answer);
    rule.moves_sp = Some(moves_sp(model, rule, answer.as_ref()));
    Ok(())
}

/// Like [`mark`], but asks only about rules without an answer.
pub fn mark_missing(model: &TargetModel, set: &mut RuleSet, limit: Duration) -> Result<(), String> {
    for rule in set.rules.iter_mut().filter(|rule| has_no_mark(rule)) {
        mark_rule(model, rule, limit)?;
    }
    Ok(())
}

fn has_no_mark(rule: &Rule) -> bool {
    matches!(rule.moves_sp, None | Some(StackPointer::Unknown))
}

/// For tests. Like [`mark_missing`], but names the rules that still have no answer in an
/// error. Otherwise the compiler would never put their results in the stack pointer, and
/// the tests would check less without saying so.
pub fn mark_all(model: &TargetModel, set: &mut RuleSet, limit: Duration) -> Result<(), String> {
    mark_missing(model, set, limit)?;
    let missing = set.rules.iter().filter(|rule| has_no_mark(rule));
    let missing: Vec<_> = missing.map(|rule| &*rule.name).collect();
    match missing[..] {
        [] => Ok(()),
        _ => Err(format!(
            "it is not known whether these results may be in the stack pointer, because the \
             solver had no answer within {limit:?}: {}",
            missing.join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, collections::BTreeSet};

    use isa_abi::Abi;
    use isa_spec::{
        claim::{self, Claim},
        instruction_semantics::{
            Effect, Expr, OperandRef, add, bool_const, constant, equal, not_expr,
            read_register_field, register_field, select,
        },
        machine::Machine,
    };

    use super::*;

    const LIMIT: Duration = Duration::from_secs(60);

    fn bits(claim: &Claim, limit: Duration) -> Result<claim::Answer, whole::Refusal> {
        claim.check(limit).map_err(whole::Refusal::Error)
    }

    /// What bits leave open is asked about the same registers, conditions and
    /// undefined values. Here, bits have no time, and the second attempt is Z3 with bits
    /// again. So it must give the same answers, also for rules that are wrong only for
    /// one choice of registers.
    #[test]
    fn a_second_attempt_gets_the_same_questions() {
        let number = |field: &str| Expr::Operand(OperandRef::ImmediateField(field.into()));
        let same = |a, b| equal(number(a), number(b));
        // `add`, which gives 0 for some choices of registers.
        let toymin = |is_wrong: Expr| {
            let (mut machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
            let [a, b] = ["ra", "rb"].map(|field| read_register_field(field, 32));
            let value = select(is_wrong, constant(0, 32), add(a, b));
            let instructions = &mut machine.isa.instructions;
            let changed = instructions.iter_mut().find(|i| i.name == "add").unwrap();
            changed.effects = vec![Effect::write_register(register_field("rd"), value)];
            (machine, abi)
        };
        let right = || toymin(bool_const(false));
        let is_sp = || equal(number("ra"), constant(14, 4));
        let riscv = || (isa_riscv::machine(), isa_riscv::abi::ilp32());
        let arm = || (isa_arm::machine(), isa_arm::abi::aapcs32());

        let sum = "(add $a $b)\n ADD rd=$dst ra=$a rb=$b";
        let twice = "(shl $a 1)\n ADD rd=$dst ra=$a rb=$a";
        let copied = "(shl $a 1)\n MOV rd=$t ra=$a\n ADD rd=$dst ra=$t rb=$a";
        // The other value is there first.
        let chosen = "(select (eq $a $b) $c $d)\n CMP_R rn=$a rm=$b\n \
                      MOV_R_COND rd=$d -> $dst rm=$c cond=eq";
        let steps = |first: &str| {
            format!(
                "(add sp #c) -> sp\n if c <= -40 && c >= -100\n ADDI rd=sp ra=sp imm={first}\n \
                 ADDI rd=sp ra=sp imm=c - {first}"
            )
        };
        let rule = About::Rule;
        let sp = About::StackPointer;
        type Target = (Machine, Abi);
        // What the answer contains.
        let cases: Vec<(Target, About, String, &str)> = vec![
            (right(), rule, sum.into(), "Proved"),
            (right(), rule, twice.into(), "Proved"),
            (right(), rule, copied.into(), "Proved"),
            // `$a` and `$b` share a register.
            (toymin(same("ra", "rb")), rule, sum.into(), "gives 0x0"),
            // The result is in the register of `$a`, or not.
            (toymin(same("rd", "ra")), rule, sum.into(), "gives 0x0"),
            // Only with registers of its own for each instruction: `$t` in that of `$a`,
            // and the stack pointer in place of its copy
            (toymin(same("ra", "rb")), rule, copied.into(), "gives 0x0"),
            (toymin(is_sp()), rule, copied.into(), "$t in r14"),
            // Only with a register of its own for each operand
            (
                toymin(not_expr(same("ra", "rb"))),
                rule,
                twice.into(),
                "gives 0x0",
            ),
            // Conditions
            (
                right(),
                rule,
                "(add $a #c)\n if c == 5\n ADDI rd=$dst ra=$a imm=5".into(),
                "Proved",
            ),
            (
                right(),
                rule,
                "(add $a #c)\n if c == 5 || c == 0x12345\n ADDI rd=$dst ra=$a imm=5".into(),
                "instead of 0x12345",
            ),
            // Undefined values. A shift by 32 has none, and a division by 0 is not run.
            (
                riscv(),
                rule,
                "(shl $a $b)\n SLL rd=$dst rs1=$a rs2=$b".into(),
                "Proved",
            ),
            (
                riscv(),
                rule,
                "(shl $a (and $b 63))\n SLL rd=$dst rs1=$a rs2=$b".into(),
                "Proved",
            ),
            (
                riscv(),
                rule,
                "(shl $a (and $b 31))\n ADDI rd=$t rs1=$b imm=1\n SLL rd=$dst rs1=$a rs2=$t".into(),
                "instead of",
            ),
            // Two steps of the stack pointer, of which one can go too far
            (right(), rule, steps("-40"), "Proved"),
            (right(), rule, steps("-104"), "in unsafe steps"),
            // The other question about the stack pointer
            (
                arm(),
                sp,
                "(add $a sp)\n CMP_R rn=$a rm=$a\n ADD_R_COND rd=$a -> $dst rn=$a rm=sp cond=eq"
                    .into(),
                "Proved",
            ),
            (arm(), rule, chosen.into(), "Proved"),
            (arm(), sp, chosen.into(), "in unsafe steps"),
        ];
        for ((machine, abi), about, text, expected) in cases {
            let model = TargetModel::derive(&machine, &abi).unwrap();
            let set = RuleSet::parse(&model, &format!("select rule\n {text}")).expect(&text);
            let rule = &set.rules[0];
            let first = Budget::new(Some(Method::Bits), LIMIT);
            for budget in [first, Budget::only(bits, LIMIT)] {
                let answer = solve_within(&model, rule, about, &Help::default(), &budget);
                let answer = format!("{answer:?}");
                assert!(answer.contains(expected), "{answer} for {about:?}: {text}");
            }
            // Whole numbers refuse registers that are not known, and memory, so they never
            // prove such a rule. They do not guess either: if they find a mistake, it is
            // the same one.
            let whole = solve_with(&model, rule, about, Some(Method::WholeNumbers), LIMIT);
            let (whole, _) = whole.unwrap();
            let is_expected = match &whole {
                Answer::Unknown(open) => open.reason.contains("do not know"),
                Answer::Wrong(reason) => reason.contains(expected),
                _ => false,
            };
            assert!(is_expected, "{whole:?} for {about:?}: {text}");
        }
    }

    /// Without a choice, whole numbers get what bits leave open of a `rewrite` rule, and
    /// nothing of a `select` rule. Somebody can choose them for both.
    #[test]
    fn select_rules_get_whole_numbers_only_by_choice() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let ask = |rule: &str, about, method, limit| {
            let set = RuleSet::parse(&model, rule).unwrap();
            solve_with(&model, &set.rules[0], about, method, limit).unwrap()
        };
        let select = "select rule\n (add sp #c) -> sp\n ADDI rd=sp ra=sp imm=c + 4";
        let rewrite = "rewrite rule\n (add $a #c)\n (add $a #(c + 4))";
        for (rule, has_second) in [(select, false), (rewrite, true)] {
            // Bits have no time.
            let (answer, times) = ask(rule, About::Rule, None, Duration::ZERO);
            assert!(matches!(answer, Answer::Unknown(_)), "{answer:?}");
            assert_eq!(times.whole_numbers.is_some(), has_second, "{rule}");
            let whole = Some(Method::WholeNumbers);
            let (answer, times) = ask(rule, About::Rule, whole, LIMIT);
            assert!(matches!(answer, Answer::Wrong(_)), "{answer:?}");
            assert_eq!(times.bits, None);
        }
        let (_, times) = ask(select, About::StackPointer, None, Duration::ZERO);
        assert_eq!(times.whole_numbers, None);
    }

    thread_local! {
        /// How many questions [`some_answers`] got.
        static ASKED: Cell<usize> = const { Cell::new(0) };
        /// The first and the last question that it leaves open.
        static OPEN: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    }

    fn some_answers(claim: &Claim, limit: Duration) -> Result<claim::Answer, whole::Refusal> {
        let number = ASKED.get() + 1;
        ASKED.set(number);
        let (first, last) = OPEN.get();
        if (first..=last).contains(&number) {
            let reason = claim::Reason::TimeLimit(limit);
            return Ok(claim::Answer::Unknown(claim::Unknown::Conclusion(reason)));
        }
        bits(claim, limit)
    }

    /// The answer about a rule if the solver leaves these questions open, and how many it got.
    fn with_open(
        model: &TargetModel,
        text: &str,
        open: (usize, usize),
    ) -> (Result<Answer, String>, usize) {
        let set = RuleSet::parse(model, text).unwrap();
        ASKED.set(0);
        OPEN.set(open);
        let budget = Budget::only(some_answers, LIMIT);
        let answer = solve_within(model, &set.rules[0], About::Rule, &Help::default(), &budget);
        (answer, ASKED.get())
    }

    /// Without time for the question whether the assumptions of a claim contradict each
    /// other, or for the last one, whether the pattern can have a result.
    fn late(claim: &Claim, limit: Duration) -> Result<claim::Answer, whole::Refusal> {
        let reason = claim::Reason::TimeLimit(limit);
        let answer = match bits(claim, limit)? {
            claim::Answer::Counterexample(_) if *claim.conclusion == bool_const(false) => {
                claim::Unknown::Conclusion(reason)
            }
            claim::Answer::AlwaysTrue | claim::Answer::Contradiction => {
                claim::Unknown::Assumptions(reason)
            }
            answer => return Ok(answer),
        };
        Ok(claim::Answer::Unknown(answer))
    }

    /// If the solver runs out of time, an example can show that a rule has inputs, and
    /// nothing else. A rule without any stays unknown.
    #[test]
    fn an_example_only_shows_that_there_are_inputs() {
        let ask = |machine: &Machine, abi: &Abi, text: &str| {
            let model = TargetModel::derive(machine, abi).unwrap();
            let set = RuleSet::parse(&model, text).unwrap();
            let budget = Budget::only(late, LIMIT);
            let help = Help::default();
            solve_within(&model, &set.rules[0], About::Rule, &help, &budget)
        };
        let toymin = |text| ask(&toy_isas::toymin::machine(), &toy_isas::toymin::abi(), text);
        let toyshort = |text| {
            ask(
                &toy_isas::toyshort::machine(),
                &toy_isas::toyshort::abi(),
                text,
            )
        };
        for text in [
            "select add\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b",
            "select add\n (add $a #c)\n if c > 100 && c < 103\n ADDI rd=$dst ra=$a imm=c",
            "rewrite division\n (divu $a $b)\n (divu $a (add $b 0))",
            "rewrite one\n (value #c)\n if c == 0x12345678\n (value 0x12345678)",
        ] {
            assert_eq!(toymin(text), Ok(Answer::Proved), "{text}");
        }
        let word = "select word\n (value #c)\n LDPC rd=$dst target=pool(c)";
        assert_eq!(toyshort(word), Ok(Answer::Proved));
        for text in [
            "select never\n (value #c)\n if c < 0 && c > 0\n LUI rd=$dst imm=c",
            // No constant like this fits in the instruction.
            "select never\n (add $a #c)\n if c > 0x10000\n ADDI rd=$dst ra=$a imm=c",
            // These have no result.
            "rewrite never\n (shl $a 32)\n (sub $a $a)",
            "rewrite never\n (divu $a 0)\n (sub $a $a)",
        ] {
            // It is an error if the solver has shown that there is no result.
            let answer = toymin(text);
            let is_refused = match &answer {
                Ok(answer) => matches!(answer, Answer::Unknown(_)),
                Err(error) => error == NEVER,
            };
            assert!(is_refused, "{text}: {answer:?}");
        }
        let wrong = toymin("rewrite wrong\n (add $a $b)\n (sub $a $b)");
        assert!(matches!(wrong, Ok(Answer::Wrong(_))), "{wrong:?}");
    }

    /// A proof needs every answer but the last one: that the pattern can have a result. An
    /// example shows this too, here for the second choice of registers.
    #[test]
    fn one_open_question_is_no_proof() {
        let model = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&model.0, &model.1).unwrap();
        let text = "select add\n (add $a $b)\n ADD rd=$dst ra=$a rb=$b";
        let (answer, questions) = with_open(&model, text, (0, 0));
        assert_eq!(answer, Ok(Answer::Proved));
        assert!(questions >= 2, "{questions}");
        let last = (questions, questions);
        assert_eq!(with_open(&model, text, last).0, Ok(Answer::Proved));
        for first in 1..questions {
            let (answer, _) = with_open(&model, text, (first, usize::MAX));
            assert!(
                matches!(answer, Ok(Answer::Unknown(_))),
                "{first}: {answer:?}"
            );
        }
        // These have no result, and only the last question shows it. An example of their
        // inputs is no proof then.
        for text in [
            "rewrite never\n (shl $a 32)\n (sub $a $a)",
            "rewrite never\n (divu $a 0)\n (sub $a $a)",
        ] {
            let (answer, questions) = with_open(&model, text, (0, 0));
            assert_eq!(answer, Err(NEVER.into()), "{text}");
            let (answer, _) = with_open(&model, text, (questions, questions));
            assert!(
                matches!(answer, Ok(Answer::Unknown(_))),
                "{text}: {answer:?}"
            );
        }
    }

    /// Q420. If nobody knows whether the linker accepts every address of a symbol, there is no
    /// proof, although every other question has its answer.
    #[test]
    fn an_open_question_about_an_address_is_no_proof() {
        let (machine, abi) = (isa_lanai::machine(), isa_lanai::abi::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let right = "select symbol\n (value @s)\n OR_RI_HI rs1=r0 imm=reloc(\"hi\", @s) rd=$t\n \
                     OR_RI_LO rs1=$t imm=reloc(\"lo\", @s) rd=$dst";
        assert_eq!(with_open(&model, right, (0, 0)).0, Ok(Answer::Proved));
        // This reaches only the lowest addresses.
        let wrong = "select symbol\n (value @s)\n SLI imm=@s rd=$dst";
        let (answer, _) = with_open(&model, wrong, (0, 0));
        let Ok(Answer::Wrong(example)) = answer else {
            panic!("{answer:?}");
        };
        let (_, address) = example.split_once("for example 0x").expect(&example);
        let digits = address.split(|c: char| !c.is_ascii_hexdigit()).next();
        let address = u32::from_str_radix(digits.unwrap(), 16).unwrap();
        // It has 21 bits for the address.
        assert!(address >= 1 << 21, "{example}");
        for (text, open) in [(right, 1), (right, 2), (wrong, 1)] {
            let (answer, _) = with_open(&model, text, (open, open));
            let Ok(Answer::Unknown(reason)) = answer else {
                panic!("{text}, {open}: {answer:?}");
            };
            let place = "whether the linker accepts every address of `@s` in instruction";
            assert!(reason.reason.contains(place), "{}", reason.reason);
        }
    }

    /// An open requirement is named with its instruction, and the first one is 1.
    #[test]
    fn an_open_requirement_names_its_instruction() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let text =
            "select load\n (load32 (add $a $b))\n ADD rd=$t ra=$a rb=$b\n LW rd=$dst imm=0 ra=$t";
        let (answer, questions) = with_open(&model, text, (0, 0));
        assert_eq!(answer, Ok(Answer::Proved));
        let mut named = BTreeSet::new();
        for open in 1..questions {
            if let (Ok(Answer::Unknown(open)), _) = with_open(&model, text, (open, usize::MAX))
                && let Some((_, place)) = open.reason.split_once("(requirement ")
            {
                named.insert(place.to_owned());
            }
        }
        // Only the load needs an aligned address.
        assert_eq!(named, ["Aligned of instruction 2)".to_owned()].into());
    }

    /// Steps in between and the question whether the cases cover everything get half of the
    /// time, and the answer says so.
    #[test]
    fn open_steps_had_half_of_the_time() {
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let text = "rewrite sum\n (add $a $b)\n (add $b $a)";
        let set = RuleSet::parse(&model, text).unwrap();
        for (steps, expected) in [
            ("then (add $b $a)", "step"),
            ("case (eq $a 0)\n  case else", "cover everything"),
        ] {
            let proof = format!("proof sum\n  {steps}");
            let proof = rules::steps::proofs(&model, &proof).unwrap().remove(0);
            let help = Help {
                steps: &proof.steps,
                cases: &proof.cases,
                ..Help::default()
            };
            ASKED.set(0);
            OPEN.set((1, usize::MAX));
            let budget = Budget::only(some_answers, LIMIT);
            let answer = solve_within(&model, &set.rules[0], About::Rule, &help, &budget);
            let Ok(Answer::Unknown(open)) = answer else {
                panic!("{steps}: {answer:?}");
            };
            assert!(open.reason.contains(expected), "{}", open.reason);
            assert!(open.reason.contains("30s"), "{}", open.reason);
        }
    }

    /// The question about the stack pointer uses the method that was chosen.
    #[test]
    fn the_stack_pointer_question_has_a_method() {
        let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let text = "select add\n (add $a sp)\n CMP_R rn=$a rm=$a\n \
                    ADD_R_COND rd=$a -> $dst rn=$a rm=sp cond=eq";
        let set = RuleSet::parse(&model, text).unwrap();
        let ask = |method| {
            let answer = stack_pointer(&model, &set.rules[0], Some(method), LIMIT);
            answer.unwrap().expect("there is a question")
        };
        let (answer, times) = ask(Method::Bits);
        assert_eq!(answer, Answer::Proved);
        assert!(times.bits.is_some() && times.whole_numbers.is_none());
        let (answer, times) = ask(Method::WholeNumbers);
        assert!(matches!(answer, Answer::Unknown(_)), "{answer:?}");
        assert!(times.bits.is_none(), "{times:?}");
    }

    /// Usually, the example is checked before the rule runs with it. This must not be a
    /// normal error, because then a run would go on.
    #[test]
    fn a_claim_that_holds_for_the_example_is_a_contradiction() {
        // A mistake in the translation: the solver gets the opposite.
        let opposite = |claim: &Claim, limit: Duration| {
            let translated = Claim {
                conclusion: &not_expr(claim.conclusion.clone()),
                ..*claim
            };
            whole::check_translated(claim, &translated, limit)
        };
        // Whole numbers do not know the registers of instructions.
        let nothing_wrong =
            |_: &Claim, _: Duration| Err(whole::Refusal::NothingWrong("text".into()));
        // For example without a value.
        let no_value = |_: &Claim, _: Duration| {
            let error = claim::ClaimError::Disagreement("text".into());
            Err(whole::Refusal::Error(error))
        };
        let (machine, abi) = (toy_isas::toymin::machine(), toy_isas::toymin::abi());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let sum = "rewrite sum\n (add $a $b)\n (add $b $a)";
        let moved = "select moved\n (add sp #c) -> sp\n ADDI rd=sp ra=sp imm=c\n \
                     ADDI rd=sp ra=sp imm=0";
        type Second = fn(&Claim, Duration) -> Result<claim::Answer, whole::Refusal>;
        let cases: [(&str, About, Second, bool); 5] = [
            (sum, About::Rule, opposite, true),
            (sum, About::Rule, whole::check, false),
            (moved, About::Rule, nothing_wrong, true),
            (moved, About::StackPointer, nothing_wrong, true),
            (moved, About::Rule, no_value, false),
        ];
        for (text, about, second, is_expected) in cases {
            let rule = &RuleSet::parse(&model, text).unwrap().rules[0];
            let answer = solve_within(
                &model,
                rule,
                about,
                &Help::default(),
                &Budget::only(second, LIMIT),
            );
            // The random inputs find nothing wrong, and do not hide it.
            let answer = combine(&Ok(test::Inputs::default()), || answer);
            let found = matches!(&answer, Err(error) if is_contradiction(error));
            assert_eq!(found, is_expected, "{answer:?} for {about:?}: {text}");
            // About the stack pointer, it leaves the rule proved, and is stored.
            let kept = keep_contradiction(answer.clone().map(Some));
            assert_eq!(matches!(kept, Ok(Some(Err(_)))), found, "{text}");
            if found {
                assert!(answer.unwrap_err().contains("The example: "));
            }
        }
    }

    #[test]
    fn only_the_solver_proves() {
        let unknown = || Ok(Answer::Unknown("time".into()));
        let proved = || Ok(Answer::Proved);
        let inputs = test::Inputs::default;
        for undecided in [
            Ok(inputs()),
            Err(test::Failure::NeverApplied(inputs())),
            Err(test::Failure::NearlyAllSkipped(inputs())),
            Err(test::Failure::Timeout(inputs())),
        ] {
            assert_eq!(combine(&undecided, unknown), unknown());
            assert_eq!(combine(&undecided, proved), proved());
        }

        let example = Err(test::Failure::Example("example".into()));
        let answer = combine(&example, || panic!("the solver has nothing to do"));
        assert_eq!(answer, Ok(Answer::Wrong("example".into())));
    }

    #[test]
    fn both_answers_count() {
        let passed = |passed| test::Inputs {
            passed,
            ..Default::default()
        };
        let stuck = Err(test::Failure::Error("stuck".into()));
        let late = |count| Err(test::Failure::Timeout(passed(count)));
        let unsupported = || Ok(Answer::Unsupported("product".into()));
        let wrong = || Ok(Answer::Wrong("solver".into()));
        let failed = || Err("Z3 failed".to_owned());
        let never = || Err(NEVER.to_owned());
        let few = Err(test::Failure::NearlyAllSkipped(passed(3)));
        let none = Err(test::Failure::NeverApplied(passed(0)));

        for tested in [&Ok(passed(5)), &stuck, &late(5), &few, &none] {
            assert_eq!(combine(tested, wrong), wrong());
            assert_eq!(combine(tested, unsupported), unsupported());
        }
        for tested in [&Ok(passed(5)), &late(5), &few, &none, &stuck] {
            let error = combine(tested, failed).unwrap_err();
            assert_eq!(error == "Z3 failed", tested != &stuck);
            assert!(!is_contradiction(&error), "{error}");
        }
        for tested in [&late(0), &none] {
            assert_eq!(combine(tested, never), never());
        }
        // Nobody reads only one half of these.
        for (tested, solve, parts) in [
            (
                &Ok(passed(5)),
                never as fn() -> _,
                ["did, so", "5 passed", NEVER],
            ),
            (&late(5), never, ["did, so", "5 passed", NEVER]),
            (&few, never, ["did, so", "3 passed", NEVER]),
            (
                &stuck,
                || Ok(Answer::Proved),
                ["a proved rule, so", "stuck", "Proved"],
            ),
            (&stuck, failed, ["Z3 failed", "Random inputs", "stuck"]),
            (&stuck, never, [NEVER, "Random inputs", "stuck"]),
        ] {
            let error = combine(tested, solve).unwrap_err();
            assert!(parts.iter().all(|part| error.contains(part)), "{error}");
            let is_expected = contradiction(tested, &solve()).is_some();
            assert_eq!(is_contradiction(&error), is_expected, "{error}");

            // About the stack pointer, only a contradiction leaves the rule proved.
            let about = keep_contradiction(Err::<Option<()>, _>(error.clone()));
            let expected = match is_expected {
                true => Ok(Some(Err(error))),
                false => Err(error),
            };
            assert_eq!(about, expected);
        }
        assert_eq!(keep_contradiction(Ok(Some(1))), Ok(Some(Ok(1))));
        assert_eq!(keep_contradiction(Ok(None::<u8>)), Ok(None));
    }
}
