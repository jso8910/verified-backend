//! Turns a sequence of instructions into expressions.
//!
//! This is the only code that does so. The effects of each instruction come from
//! [`crate::form`], like those that the model is derived from.
//!
//! The state before the sequence is unknown: a register is a `ReadRegister` of
//! the ISA's register number, and memory is a `ReadMemory`. Everything else is
//! an expression over this state and over the caller's unknown values.
//!
//! The expressions are only right if the sequence meets some requirements.
//! [`Semantics::prove`] shows these before it uses the expressions, so it is the
//! way to prove anything about sequences.
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fmt,
    ops::Range,
    ptr,
    rc::Rc,
    slice,
    time::{Duration, Instant},
};

use isa_spec::{
    claim::{Answer, Claim, ClaimError, Defined, Definition, Example, Reason, Unknown},
    evaluator::{EvalError, ReadState, evaluate_with_endianness},
    instruction_semantics::{
        Effect, Expr, RegisterValue, bool_const, concat, constant, equal, extract, read_memory,
        read_register, sub, unsigned_less_than,
    },
    isa_specification::ArchitecturalRegister,
    semantic_matching::BitWord,
    syntax::OperandKind,
};

use crate::{
    TargetModel, accesses,
    context::{
        Context, all, any, both, conjuncts, constant_value, either, is_bool, negate, number,
        same_number,
    },
    form::{
        Reached, Read, Resolved, choose, chosen, encodable, encodable_after_linking, fold, offset,
        reads, resolve, written_value,
    },
    inputs,
    instruction::is_multiple,
    products::{self, Shared},
    refuse_undescribed_effect,
    relocation::{Relocated, relocated},
    unknown::{self, replace},
};

/// For showing that the factors of two products are equal. This takes milliseconds
/// or does not work.
const FACTORS: Duration = Duration::from_secs(2);

/// What the instructions of a target do, for sequences of them.
pub struct Semantics<'a> {
    model: &'a TargetModel<'a>,
    context: Context<'a>,
}

impl<'a> Semantics<'a> {
    pub fn new(model: &'a TargetModel<'a>) -> Self {
        Self {
            model,
            context: Context::new(model.machine, model.abi, model.question_limit),
        }
    }

    /// A value that nothing is known about, for an operand or for anything else
    /// that a claim is about. The same number is always the same value.
    pub fn unknown(&self, number: u16, width: u16) -> Expr {
        self.context.unknown(number, width)
    }

    /// Whether the ISA has an encoding of a form with these raw operands, for some
    /// choice of those that are `None`.
    pub fn encodable(&self, form: usize, operands: &[Option<Expr>]) -> Expr {
        encodable(&self.model.syntax.forms[form], operands)
    }

    /// The raw bits that a relocation leaves in an operand for a value of 32 bits,
    /// which is what the relocation's formula gives. `relocation` is an index in
    /// the ABI's list, and one of those that the model names for the operand.
    pub fn relocated(
        &self,
        form: usize,
        operand: usize,
        relocation: usize,
        value: &Expr,
    ) -> Result<Relocated, String> {
        let known = &self.model.instructions[form].operands[operand].relocations;
        if !known.contains(&relocation) || value.expr_width() != Some(32) {
            return Err("the operand cannot hold such an address".into());
        }
        let form = &self.model.syntax.forms[form];
        let relocation = &self.model.abi.elf.relocations[relocation];
        Ok(relocated(&self.context, form, operand, relocation, value))
    }

    /// The empty sequence, in a state that nothing is known about.
    pub fn sequence(&self) -> Sequence<'_> {
        Sequence {
            semantics: self,
            length: 0,
            start: read_register(number(self.context.machine.isa.pc), 32),
            size: 0,
            definitions: vec![],
            given: None,
            names: HashMap::new(),
            possible: bool_const(true),
            register_writes: vec![],
            unknown_writes: vec![],
            memory_writes: vec![],
            memory_reads: vec![],
            requirements: vec![],
        }
    }

    /// Asks whether the conclusion is true whenever all assumptions are, for
    /// sequences that each start in the same state. For example, that two of
    /// them leave the same value in a register.
    ///
    /// First shows, under the assumptions, that every sequence meets its
    /// [requirements](Sequence::requirements). Then asks about each part of the
    /// conclusion by itself, if it is a conjunction. `limit` is for all of this
    /// together. The conclusion is only about what a compiler can do with
    /// [`Sequence::place`].
    ///
    /// These are errors:
    ///
    /// - A value of a sequence that is not in the list. Its requirements would
    ///   not be shown. Every value that a sequence gives has a name, so this is
    ///   always noticed, also for constants and for the common part of a copy.
    /// - An assumption about a value that an instruction calculates. Such a value
    ///   means nothing until the requirements hold, so it must not help to show
    ///   them. An assumption can be about the state before, also with values of
    ///   an empty sequence, and about [unknown values](Self::unknown).
    ///
    /// Two things to know about a claim:
    ///
    /// - An unknown register number says nothing about registers with another
    ///   width than the one asked for, such as flags. To show something about all
    ///   registers, go through them one by one, with constant numbers.
    /// - A plain `ReadRegister` knows nothing of hard-wired registers. RISC-V's
    ///   `x0` could be 5 there, so an assumption that says so is no
    ///   contradiction. Get the state before from an empty sequence instead,
    ///   which must then be in the list.
    pub fn prove(
        &self,
        sequences: &[&Sequence],
        assumptions: &[Expr],
        conclusion: &Expr,
        limit: Duration,
    ) -> Result<Verdict, String> {
        let nothing_more = |_: &Claim, _: &[Optional]| Ok(None);
        self.prove_with(
            sequences,
            assumptions,
            Help::default(),
            conclusion,
            limit,
            &nothing_more,
        )
        .map_err(|error| error.to_string())
    }

    /// Like [`Self::prove`], with help for the solver.
    ///
    /// `otherwise` gets each question that is still open when the time is over, and the
    /// uses that it may add to the assumptions. It must answer exactly this question, or
    /// say `None`. So its time comes on top of `limit`.
    pub fn prove_with(
        &self,
        sequences: &[&Sequence],
        assumptions: &[Expr],
        help: Help,
        conclusion: &Expr,
        limit: Duration,
        otherwise: Otherwise,
    ) -> Result<Verdict, NoVerdict> {
        let conclusion = Conclusion {
            claim: conclusion,
            has_time: true,
            otherwise,
        };
        let conclusions = slice::from_ref(&conclusion);
        self.prove_each(sequences, assumptions, help, conclusions, limit, otherwise)
            .map(|(verdict, _)| verdict)
    }

    /// Like [`Self::prove_with`] for all of these conclusions together. They are shown one
    /// after the other, up to the first that is not. Also says how many of them are shown.
    ///
    /// `otherwise` is for the requirements. The time that it takes, or that of a conclusion,
    /// does not count for `limit`.
    pub fn prove_each(
        &self,
        sequences: &[&Sequence],
        assumptions: &[Expr],
        help: Help,
        conclusions: &[Conclusion],
        limit: Duration,
        otherwise: Otherwise,
    ) -> Result<(Verdict, usize), NoVerdict> {
        if conclusions.is_empty() {
            return Err("a claim has no conclusion".into());
        }
        let deadline = Instant::now().checked_add(limit);
        let mut sources = sequences.iter();
        if !sources.all(|s| ptr::eq(s.semantics.model, self.model)) {
            return Err("a sequence of another target cannot be in this claim".into());
        }
        let given = || sequences.iter().flat_map(|sequence| sequence.given());
        let facts = help.facts;
        let known_before: Vec<_> = assumptions.iter().chain(facts).cloned().collect();
        self.needed(&known_before, given()).ok_or(
            "an assumption or a fact uses a value that an instruction calculates, or one of a \
             sequence that is not in the claim",
        )?;
        let defined = || sequences.iter().flat_map(|sequence| &sequence.definitions);
        let steps = Steps::new(help);
        self.needed(&steps.exprs(), defined())
            .ok_or("a used fact has a value of a sequence that is not in the claim")?;
        let is_before = |expr: &Expr| self.needed(slice::from_ref(expr), given()).is_some();
        let steps_before = steps.before(is_before);
        let requirements = sequences.iter().enumerate().flat_map(|(index, sequence)| {
            let all = sequence.requirements.iter();
            all.map(move |requirement| (Some((index, requirement)), &requirement.holds, 0, None))
        });
        let each = conclusions.iter().map(|conclusion| {
            let mut parts = vec![];
            conjuncts(conclusion.claim, &mut parts);
            if parts.is_empty() {
                // It is always true, but the assumptions can still be a contradiction.
                parts.push(conclusion.claim.clone());
            }
            (conclusion, parts)
        });
        let each: Vec<_> = each.collect();
        // Each part comes with the number of conclusions before it.
        let each = each.iter().enumerate();
        let each = each.flat_map(|(before, (conclusion, parts))| {
            let parts = parts.iter();
            parts.map(move |part| (None, part, before, Some(*conclusion)))
        });
        let parts: Vec<_> = requirements.chain(each).collect();
        // These have values that instructions calculate. So they can only be
        // assumptions once the requirements hold. Each requirement already says
        // that it is about what was possible up to its instruction.
        let possible = sequences.iter().map(|sequence| sequence.possible.clone());
        let possible: Vec<_> = assumptions.iter().cloned().chain(possible).collect();
        if let Some(cases) = help.cases
            && !(cases.assumptions == assumptions
                && cases.possible.iter().all(|part| possible.contains(part)))
        {
            return Err("the cases are shown to cover another claim".into());
        }
        let needed = |parts: &[&Expr]| {
            let used: Vec<_> = possible
                .iter()
                .chain(parts.iter().copied())
                .cloned()
                .collect();
            self.needed(&used, defined())
                .ok_or("the claim uses a value of a sequence that is not in it")
        };
        // Before any answer, so that this mistake is always an error.
        needed(&Vec::from_iter(parts.iter().map(|(_, part, ..)| *part)))?;
        // For each list of assumptions, what was asked about factors, and whether it is true.
        // The parts ask the same again and again. A name means the same in all of them, and
        // no two have the same new names for products.
        let asked: RefCell<HashMap<Vec<Expr>, HashMap<Expr, bool>>> = RefCell::default();
        // For each list of assumptions, states in which these are true and two values were
        // different. They answer most questions about two values that are not equal.
        let examples: RefCell<HashMap<Vec<Expr>, Vec<Example>>> = RefCell::default();
        // How long `otherwise` took. A later conclusion still needs the time that is left.
        let elsewhere = Cell::new(Duration::ZERO);
        let left_for_all = || {
            let deadline = deadline.and_then(|deadline| deadline.checked_add(elsewhere.get()));
            deadline.map_or(limit, |deadline| {
                deadline.saturating_duration_since(Instant::now())
            })
        };
        // Each was shown to be possible: some state makes all of it true.
        let possible_lists: RefCell<HashSet<PossibleList>> = RefCell::default();
        for (requirement, part, shown, conclusion) in parts {
            let has_time = conclusion.is_none_or(|conclusion| conclusion.has_time);
            let left = || match has_time {
                true => left_for_all(),
                false => Duration::ZERO,
            };
            let otherwise = |claim: &Claim, optional: &[Optional]| {
                let otherwise = conclusion.map_or(otherwise, |conclusion| conclusion.otherwise);
                let start = Instant::now();
                let answer = otherwise(claim, optional);
                elsewhere.set(elsewhere.get() + start.elapsed());
                answer
            };
            let mut definitions = needed(&[part])?;
            // Without products, the facts say nothing about the claim.
            let has_products = products::are_in(slice::from_ref(part), &definitions);
            let facts = match has_products {
                true => facts,
                false => &[],
            };
            if !facts.is_empty() {
                definitions = needed(&Vec::from_iter([part].into_iter().chain(facts)))?;
            }
            let (assumptions, steps) = match requirement {
                Some(_) => (assumptions, &steps_before),
                None => (&possible[..], &steps),
            };
            let ask =
                |definitions: &[Definition], assumptions: &[Expr], conclusion: &Expr, limit| {
                    let claim = Claim {
                        definitions,
                        assumptions,
                        conclusion,
                        data_endianness: self.model.machine.data_endianness,
                    };
                    claim
                        .check(limit)
                        .map_err(|error| NoVerdict::new(&claim, error))
                };
            let check = |definitions: &[Definition], conclusion: &Expr, limit| {
                let claim = Claim {
                    definitions,
                    assumptions,
                    conclusion,
                    data_endianness: self.model.machine.data_endianness,
                };
                self.check(&claim, &possible_lists, limit)
            };
            // Whether two values are equal wherever these assumptions are true.
            let remember =
                |assumptions: &[Expr],
                 are_equal: &Expr,
                 ask: &dyn Fn() -> Result<Answer, NoVerdict>| {
                    let known = asked.borrow().get(assumptions).and_then(|asked| {
                        let answer: Option<&bool> = asked.get(are_equal);
                        answer.copied()
                    });
                    if let Some(answer) = known {
                        return answer;
                    }
                    let is_true = decided(&ask());
                    if let Some(is_true) = is_true {
                        let mut asked = asked.borrow_mut();
                        let asked = asked.entry(assumptions.to_vec()).or_default();
                        asked.insert(are_equal.clone(), is_true);
                    }
                    is_true == Some(true)
                };
            // Fewer assumptions than there are only leave more factors different.
            //
            // `with_products` are more assumptions, for a question with steps. Each counts as
            // soon as everything in it has its new form. Then the products have any value
            // here too. In every state of the claim, all of this is true for the real ones.
            //
            // `left` says how much time there still is, here and in `prepare`.
            let share = |definitions: &[Definition],
                         facts: &[Expr],
                         assumptions: &[Expr],
                         with_products: Option<&[Expr]>,
                         left: &dyn Fn() -> Duration| {
                let are_equal = |done: &[Definition], conditions: &[Expr], a: &Expr, b: &Expr| {
                    // Even a question without time costs some, and there can be thousands.
                    let limit = left().min(FACTORS);
                    if limit.is_zero() {
                        return false;
                    }
                    // A fact has the names of products themselves, and the claim can
                    // hide them in definitions. So comparing the two needs both. For
                    // other claims, a name of a product says nothing here. That shows
                    // more than needed.
                    let done = if facts.is_empty() { &[] } else { done };
                    let is_ready = |assumption: &&Expr| {
                        let assumption = slice::from_ref(*assumption);
                        !products::are_in(assumption, &[])
                            && self.needed(assumption, done).is_some()
                    };
                    let ready = with_products.iter().copied().flatten().filter(is_ready);
                    let assumptions: Vec<_> = assumptions.iter().chain(ready).cloned().collect();
                    let is_general = with_products.is_some();
                    let is_kept = |done: &&Definition| {
                        !is_general || !products::are_in(&[], slice::from_ref(*done))
                    };
                    // The assumptions can need any definition.
                    let is_open = |open: &&Definition| done.iter().all(|d| d.name != open.name);
                    let open = definitions.iter().filter(is_open);
                    let done = done.iter().filter(is_kept);
                    let definitions: Vec<_> = done.chain(open).cloned().collect();
                    let applies = all(conditions.iter().cloned());
                    let are_equal = either(negate(applies), equal(a.clone(), b.clone()));
                    let ask = || ask(&definitions, &assumptions, &are_equal, limit);
                    remember(&assumptions, &are_equal, &ask)
                };
                let new_name = || self.context.new_name();
                Shared::new(definitions, part, facts, new_name, are_equal)
            };
            // Whether the assumptions can be true must not depend on products that nothing
            // is known about.
            let is_general = !products::are_in(assumptions, &needed(&[])?);
            // The same question for one of the cases, with all steps that help there. Each
            // part of it is true for the real products and unknown values if it is true in
            // the claim itself, because the names only stand where these values were.
            let prepare = |case: &Case,
                           left: &dyn Fn() -> Duration|
             -> Result<Prepared, NoVerdict> {
                let has_products = |assumption: &Expr| {
                    let assumption = slice::from_ref(assumption);
                    let needed = self.needed(assumption, defined());
                    needed.is_none_or(|needed| products::are_in(assumption, &needed))
                };
                let condition = slice::from_ref(&case.condition);
                let condition = condition.iter().filter(|_| !steps.cases.is_empty());
                let assumptions: Vec<_> = assumptions.iter().chain(condition).cloned().collect();
                let (others, simple): (Vec<_>, Vec<_>) = self
                    .split(&assumptions, defined())
                    .into_iter()
                    .partition(has_products);
                let uses = [&steps.uses[..], &case.uses].concat();
                let unknown = [&steps.unknown[..], &case.unknown].concat();
                // About an unknown value, only the uses say something.
                let facts = if unknown.is_empty() { facts } else { &[] };
                let known = [facts, &uses, &others, &unknown].concat();
                let all_parts = [part].into_iter().chain(&known).chain(&simple);
                let definitions = needed(&Vec::from_iter(all_parts))?;
                let (definitions, general, known, conclusion) =
                    match share(&definitions, &known, &simple, Some(&others), left) {
                        Some(shared) => {
                            let general = shared.without_products();
                            (shared.definitions, general, shared.facts, shared.conclusion)
                        }
                        None => (definitions.clone(), definitions, known, part.clone()),
                    };
                let (known, unknown) = known.split_at(known.len() - unknown.len());
                let mut prepared = Prepared {
                    definitions,
                    general,
                    known: [&simple, known].concat(),
                    facts: simple.len()..simple.len() + facts.len(),
                    uses: uses.len(),
                    conclusion,
                    is_case: !steps.cases.is_empty(),
                    has_unknown: !unknown.is_empty(),
                };
                if unknown.is_empty() {
                    return Ok(prepared);
                }
                let order = self.model.machine.data_endianness;
                // Without the uses, which nobody needs for this.
                let assumed = [&simple, &known[facts.len() + uses.len()..]].concat();
                let general = &prepared.general;
                let names = general.iter().map(|d| (d.name, &d.value));
                let names: HashMap<_, _> = names.collect();
                let is_shown = |conditions: &[Expr], a: &Expr, b: &Expr| {
                    let limit = left().min(FACTORS);
                    if limit.is_zero() {
                        return false;
                    }
                    let applies = all(conditions.iter().cloned());
                    let are_equal = either(negate(applies), equal(a.clone(), b.clone()));
                    let is_different = |example: &Example| {
                        evaluate_with_endianness(&are_equal, example, order)
                            == Ok(BitWord::bool(false))
                    };
                    let known = examples.borrow();
                    if known
                        .get(&assumed)
                        .is_some_and(|known| known.iter().any(is_different))
                    {
                        return false;
                    }
                    drop(known);
                    remember(&assumed, &are_equal, &|| {
                        let answer = ask(general, &assumed, &are_equal, limit);
                        if let Ok(Answer::Counterexample(example)) = &answer {
                            // With the values of all names, for the next questions.
                            let mut all = example.clone();
                            if let Ok(defined) = Defined::new(example, general, order) {
                                let values = names.keys();
                                let values = values
                                    .filter_map(|n| Some((*n, defined.read_register(*n).ok()?)));
                                all.registers.extend(values);
                            }
                            let mut examples = examples.borrow_mut();
                            examples.entry(assumed.clone()).or_default().push(all);
                        }
                        answer
                    })
                };
                let with_products = prepared.definitions.iter();
                let with_products: HashMap<_, _> =
                    with_products.map(|d| (d.name, &d.value)).collect();
                let product = |last_name: &Expr| value_of(last_name, &with_products);
                let are_equal = |conditions: &[Expr], a: &Expr, b: &Expr| {
                    // Most values only have several names.
                    let [whole_a, whole_b] = [a, b];
                    let [a, b] = [a, b].map(|expr| last_name(expr, &names));
                    if a == b {
                        return true;
                    }
                    // Nothing is known about a product here, but its operands are. In an arm,
                    // they can be equal without having the same name.
                    let operands = |a: &Expr, b: &Expr| is_shown(conditions, a, b);
                    match (product(a), product(b)) {
                        (Some(a), Some(b)) if products::have_equal_operands(a, b, operands) => true,
                        // The same question with the last names can take Z3 twice as long.
                        _ => is_shown(conditions, whole_a, whole_b),
                    }
                };
                let names = unknown.iter().map(|value| {
                    let width = value.expr_width();
                    let width = width.ok_or("an unknown value has no width")?;
                    Ok(unknown::Unknown {
                        value: value.clone(),
                        name: Definition::read(self.context.new_name(), width),
                    })
                });
                let names: Vec<_> = names.collect::<Result<_, NoVerdict>>()?;
                let mut exprs = prepared.known.clone();
                exprs.push(prepared.conclusion.clone());
                let (definitions, mut exprs) =
                    replace(&prepared.definitions, &exprs, &names, are_equal);
                let conclusion = exprs.pop().expect("the conclusion is the last one");
                let kept: HashSet<_> = prepared.general.iter().map(|d| d.name).collect();
                let general = definitions.iter().filter(|d| kept.contains(&d.name));
                prepared.general = general.cloned().collect();
                prepared.definitions = definitions;
                prepared.known = exprs;
                prepared.conclusion = conclusion;
                Ok(prepared)
            };
            // Whoever asks again gets the same names, also when there is no time any more.
            let prepared: RefCell<Vec<Rc<Prepared>>> = RefCell::default();
            // `is_shown` for all cases, or for the only one.
            let in_each_case =
                |left: &dyn Fn() -> Duration,
                 is_shown: &dyn Fn(&Prepared) -> Result<bool, NoVerdict>| {
                    let only = Case {
                        condition: bool_const(true),
                        uses: vec![],
                        unknown: vec![],
                    };
                    let cases = match steps.cases.is_empty() {
                        true => slice::from_ref(&only),
                        false => &steps.cases[..],
                    };
                    for (index, case) in cases.iter().enumerate() {
                        let known = prepared.borrow().get(index).cloned();
                        let question = match known {
                            Some(known) => known,
                            None => {
                                let new = Rc::new(prepare(case, left)?);
                                prepared.borrow_mut().push(new.clone());
                                new
                            }
                        };
                        if !is_shown(&question)? {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                };
            // Only shows that the claim is true. If it does not, that says nothing.
            let is_true_with_steps = |limit: Duration| -> Result<bool, NoVerdict> {
                if steps.is_empty() {
                    return Ok(false);
                }
                let start = Instant::now();
                let left = || limit.saturating_sub(start.elapsed());
                in_each_case(&left, &|question| {
                    let Prepared {
                        general,
                        definitions,
                        known,
                        conclusion,
                        ..
                    } = question;
                    // For any products first.
                    let has_second = general.len() < definitions.len()
                        && (question.has_unknown || question.is_case);
                    let first = if has_second { left() / 2 } else { left() };
                    if question.is_shown(&ask(general, known, conclusion, first)?) {
                        return Ok(true);
                    }
                    Ok(has_second
                        && question.is_shown(&ask(definitions, known, conclusion, left())?))
                })
            };
            // The same for the other solver. The rule itself has this question already if
            // the uses are the only steps.
            let is_true_otherwise = || -> Result<bool, NoVerdict> {
                if steps.unknown.is_empty() && steps.cases.is_empty() {
                    return Ok(false);
                }
                in_each_case(&left, &|question| {
                    // With the real products, the facts say nothing new.
                    let (before, rest) = question.known.split_at(question.facts.start);
                    let (uses, after) = rest[question.facts.len()..].split_at(question.uses);
                    let assumptions = [before, after].concat();
                    let all_parts = assumptions.iter().chain([&question.conclusion]);
                    let claim = Claim {
                        definitions: &self.used(all_parts, &question.definitions),
                        assumptions: &assumptions,
                        conclusion: &question.conclusion,
                        data_endianness: self.model.machine.data_endianness,
                    };
                    let optional = uses.iter().map(|used| Optional {
                        definitions: self.used([used], &question.definitions),
                        assumption: used.clone(),
                    });
                    let answer = otherwise(&claim, &Vec::from_iter(optional))?;
                    Ok(answer.is_some_and(|answer| question.is_shown(&answer)))
                })
            };
            // If an assumption has products, comparing factors takes long. So the steps come
            // before it.
            let is_shown = has_products && !is_general && is_true_with_steps(left() / 2)?;
            let shared = (!is_shown).then(|| share(&definitions, facts, assumptions, None, &left));
            let answer = match shared.flatten() {
                _ if is_shown => Answer::AlwaysTrue,
                None if steps.is_empty() => check(&definitions, part, left())?,
                None => match check(&definitions, part, left() / 2)? {
                    Answer::Unknown(_) if is_true_with_steps(left())? => Answer::AlwaysTrue,
                    answer => answer,
                },
                Some(shared) => {
                    let conclusion = &shared.conclusion;
                    let general = is_general.then(|| {
                        let definitions = shared.without_products();
                        // The facts are true for the real products, so what follows
                        // from them for any products is true for the real ones.
                        // With the real ones, they would say nothing new.
                        let known = [assumptions, &shared.facts].concat();
                        ask(&definitions, &known, conclusion, left() / 2)
                    });
                    match general.transpose()? {
                        Some(Answer::AlwaysTrue) => Answer::AlwaysTrue,
                        _ if is_general && is_true_with_steps(left() / 2)? => Answer::AlwaysTrue,
                        _ => match check(&shared.definitions, conclusion, left())? {
                            // The products are only equal where the assumptions are
                            // true. So an example must come from the claim itself.
                            Answer::Counterexample(_) => check(&definitions, part, left())?,
                            answer => answer,
                        },
                    }
                }
            };
            let answer = match answer {
                Answer::Unknown(
                    Unknown::Conclusion(Reason::TimeLimit(_))
                    | Unknown::Assumptions(Reason::TimeLimit(_)),
                ) if is_true_otherwise()? => Answer::AlwaysTrue,
                Answer::Unknown(
                    Unknown::Conclusion(Reason::TimeLimit(_))
                    | Unknown::Assumptions(Reason::TimeLimit(_)),
                ) => {
                    let claim = Claim {
                        definitions: &needed(&[part])?,
                        assumptions,
                        conclusion: part,
                        data_endianness: self.model.machine.data_endianness,
                    };
                    let optional = steps.uses.iter().map(|used| {
                        Ok(Optional {
                            definitions: needed(&[used])?,
                            assumption: used.clone(),
                        })
                    });
                    let optional: Vec<_> = optional.collect::<Result<_, NoVerdict>>()?;
                    otherwise(&claim, &optional)?.unwrap_or(answer)
                }
                answer => answer,
            };
            // The claim itself is shown. Only whether its assumptions contradict each other is
            // open, and any state in which they are true answers that.
            let answer = match answer {
                Answer::Unknown(Unknown::Assumptions(Reason::TimeLimit(_)))
                    // Whole numbers can have the uses as assumptions too.
                    if self
                        .inputs(&[assumptions, &steps.uses].concat(), &[], defined())
                        .is_some() =>
                {
                    let list = PossibleList::new(self, assumptions, &needed(&[part])?);
                    possible_lists.borrow_mut().extend(list);
                    Answer::AlwaysTrue
                }
                answer => answer,
            };
            let requirement = requirement.map(|(index, requirement)| (index, requirement.clone()));
            let verdict = match (answer, requirement) {
                (Answer::AlwaysTrue, _) => continue,
                (Answer::Contradiction, _) => Verdict::Contradiction,
                (Answer::Counterexample(example), None) => Verdict::Refuted(example),
                (Answer::Counterexample(example), Some((sequence, requirement))) => {
                    Verdict::Broken {
                        sequence,
                        requirement,
                        example,
                    }
                }
                (Answer::Unknown(reason), requirement) => {
                    let reason = with_limit(reason, limit);
                    Verdict::Unknown {
                        requirement,
                        reason,
                    }
                }
            };
            return Ok((verdict, shown));
        }
        Ok((Verdict::Proved, conclusions.len()))
    }

    /// Shows that at least one of these cases holds wherever all assumptions do, so that a
    /// proof can go through them one by one. An impossible case is allowed: it is not needed
    /// to cover anything.
    ///
    /// This is a claim like that of [`Self::prove_with`], about the same sequences or fewer.
    /// Every verdict but `Proved` means that there are no cases, and is the reason.
    pub fn cover(
        &self,
        sequences: &[&Sequence],
        assumptions: &[Expr],
        help: Help,
        cases: Vec<Case>,
        limit: Duration,
        otherwise: Otherwise,
    ) -> Result<Result<Cases, Verdict>, NoVerdict> {
        if help.cases.is_some() {
            return Err("cases cannot cover each other".into());
        }
        let one_holds = any(cases.iter().map(|case| case.condition.clone()));
        let verdict =
            self.prove_with(sequences, assumptions, help, &one_holds, limit, otherwise)?;
        Ok(match verdict {
            Verdict::Proved => {
                let possible = sequences.iter().map(|sequence| sequence.possible.clone());
                let possible = possible.filter(|possible| !is_bool(possible, true));
                Ok(Cases {
                    cases,
                    assumptions: assumptions.to_vec(),
                    possible: possible.collect(),
                })
            }
            verdict => Err(verdict),
        })
    }

    /// Asks the solver about a claim: whether its assumptions imply the conclusion, and whether
    /// they are possible at all. It gets the second question only once for each list.
    fn check(
        &self,
        claim: &Claim,
        possible: &RefCell<HashSet<PossibleList>>,
        limit: Duration,
    ) -> Result<Answer, NoVerdict> {
        let ask = |claim: &Claim| {
            let answer = claim.check(limit);
            answer.map_err(|error| NoVerdict::new(claim, error))
        };
        let list = PossibleList::new(self, claim.assumptions, claim.definitions);
        if let Some(list) = &list
            && possible.borrow().contains(list)
        {
            let assumed = all(claim.assumptions.iter().cloned());
            return ask(&Claim {
                assumptions: &[],
                conclusion: &either(negate(assumed), claim.conclusion.clone()),
                ..*claim
            });
        }
        let answer = ask(claim)?;
        // An example has shown both that the conclusion is false and that they are possible.
        if let Answer::AlwaysTrue | Answer::Counterexample(_) = answer {
            possible.borrow_mut().extend(list);
        }
        Ok(answer)
    }

    /// Looks for a state in which the evaluator finds all of `wanted` true, without the
    /// solver, for example if this ran out of time. `None` says nothing.
    ///
    /// `wanted` can have values of the sequences. If every requirement of these is shown, the
    /// example is one for their claims. It must agree with them, or there is none.
    pub fn example(&self, sequences: &[&Sequence], wanted: &[Expr]) -> Option<Example> {
        let possible = sequences.iter().map(|sequence| sequence.possible.clone());
        let wanted: Vec<_> = wanted.iter().cloned().chain(possible).collect();
        let requirements = sequences.iter().flat_map(|sequence| &sequence.requirements);
        let shown: Vec<_> = requirements.map(|r| r.holds.clone()).collect();
        let defined = sequences.iter().flat_map(|sequence| &sequence.definitions);
        self.inputs(&wanted, &shown, defined)
    }

    /// The same for expressions with these definitions. Nobody looks for a state in which
    /// `shown` is true, but it must be.
    fn inputs<'d>(
        &self,
        wanted: &[Expr],
        shown: &[Expr],
        known: impl Iterator<Item = &'d Definition> + Clone,
    ) -> Option<Example> {
        let all = [wanted, shown].concat();
        let definitions = self.needed(&all, known.clone())?;
        let parts = self.split(wanted, known).into_iter().map(|part| {
            let used = self.used([&part], &definitions);
            (part, used)
        });
        let order = self.model.machine.data_endianness;
        inputs::find(&all, parts.collect(), &definitions, order)
    }

    /// The definitions that these expressions depend on, in their old order. A name that has
    /// none stands for any value.
    fn used<'e>(
        &self,
        exprs: impl IntoIterator<Item = &'e Expr>,
        definitions: &[Definition],
    ) -> Vec<Definition> {
        let names = exprs
            .into_iter()
            .flat_map(|expr| self.context.names_in(expr));
        let mut names: BTreeSet<_> = names.collect();
        let mut used = vec![];
        for definition in definitions.iter().rev() {
            if names.contains(&definition.name.value) {
                names.extend(self.context.names_in(&definition.value));
                used.push(definition.clone());
            }
        }
        used.reverse();
        used
    }

    /// The parts of conjunctions, also of those that only have a name here.
    fn split<'d>(
        &self,
        exprs: &[Expr],
        known: impl IntoIterator<Item = &'d Definition>,
    ) -> Vec<Expr> {
        let known: HashMap<_, _> = known.into_iter().map(|d| (d.name, &d.value)).collect();
        let mut open = exprs.to_vec();
        let mut parts = vec![];
        while let Some(expr) = open.pop() {
            let mut found = vec![];
            conjuncts(&expr, &mut found);
            for part in found {
                match value_of(&part, &known) {
                    Some(value) => open.push(value.clone()),
                    None => parts.push(part),
                }
            }
        }
        parts
    }

    /// The definitions that these expressions depend on, in an order in which
    /// each uses only earlier ones. `None` if `known` lacks one.
    fn needed<'d>(
        &self,
        exprs: &[Expr],
        known: impl IntoIterator<Item = &'d Definition>,
    ) -> Option<Vec<Definition>> {
        let known = known.into_iter().map(|d| (d.name.value, d));
        let known: BTreeMap<_, _> = known.collect();
        let mut needed = BTreeMap::new();
        let mut open: Vec<&Expr> = exprs.iter().collect();
        while let Some(expr) = open.pop() {
            for name in self.context.names_in(expr) {
                let definition = known.get(&name).copied()?;
                if needed.insert(name, definition.clone()).is_none() {
                    open.push(&definition.value);
                }
            }
        }
        Some(needed.into_values().collect())
    }
}

/// Gets each question that is still open when the time is over, and the uses that it may add
/// to the assumptions. It must answer exactly this question, or say `None`.
pub type Otherwise<'o> = &'o dyn Fn(&Claim, &[Optional]) -> Result<Option<Answer>, NoVerdict>;

/// One of several for [`Semantics::prove_each`].
#[derive(Clone, Copy)]
pub struct Conclusion<'c> {
    pub claim: &'c Expr,
    /// If not, only `otherwise` can show it.
    pub has_time: bool,
    pub otherwise: Otherwise<'c>,
}

/// What is true in every state, whatever the assumptions of a claim are. The solver does
/// not find it by itself. The caller must have a proof of each, and nothing here checks
/// that. An example against a claim never comes from these.
#[derive(Clone, Copy, Default)]
pub struct Help<'h> {
    /// About products, quotients and remainders. Like an assumption, none can be about a
    /// value that an instruction calculates.
    pub facts: &'h [Expr],
    /// About any values, for a claim that is open without them. One about a value that an
    /// instruction calculates is left out until all requirements are shown.
    ///
    /// With these, a contradiction between assumptions about products can go unnoticed,
    /// because the claim is shown without them. So ask for an example too.
    pub uses: &'h [Expr],
    /// Values of the claim about which the solver knows nothing but the uses. They get a new
    /// name wherever the solver shows that a part of the claim has this value. This only
    /// serves to show a claim: if it fails, the claim is asked without that too.
    pub unknown: &'h [Expr],
    /// The claim is shown for each of them.
    pub cases: Option<&'h Cases>,
}

/// What holds in one case, and what helps to show a claim there. Both `uses` and `unknown`
/// come on top of those in [`Help`].
#[derive(Clone, Debug)]
pub struct Case {
    pub condition: Expr,
    pub uses: Vec<Expr>,
    pub unknown: Vec<Expr>,
}

/// Cases of which at least one always holds. Only [`Semantics::cover`] gives them.
#[derive(Debug)]
pub struct Cases {
    cases: Vec<Case>,
    /// Where one of them holds. These two are for the claim that uses the cases to compare.
    assumptions: Vec<Expr>,
    /// The same for values that instructions calculate.
    possible: Vec<Expr>,
}

/// The [help](Help) of an agent that one part of a claim can use.
struct Steps {
    uses: Vec<Expr>,
    unknown: Vec<Expr>,
    /// Empty if there is only one.
    cases: Vec<Case>,
    /// Whether the cases cover everything for every value that an instruction calculates.
    /// Before the requirements hold, nothing else is known about these.
    cover_before: bool,
}

impl Steps {
    fn new(help: Help) -> Self {
        Self {
            uses: help.uses.to_vec(),
            unknown: help.unknown.to_vec(),
            cases: help.cases.map_or(vec![], |cases| cases.cases.clone()),
            cover_before: help.cases.is_none_or(|cases| cases.possible.is_empty()),
        }
    }

    fn is_empty(&self) -> bool {
        self.uses.is_empty() && self.unknown.is_empty() && self.cases.is_empty()
    }

    fn exprs(&self) -> Vec<Expr> {
        let cases = self.cases.iter().flat_map(|case| {
            let condition = [&case.condition].into_iter();
            condition.chain(&case.uses).chain(&case.unknown)
        });
        let exprs = self.uses.iter().chain(&self.unknown).chain(cases);
        exprs.cloned().collect()
    }

    /// Only what is about the state before the sequences. If one case is not, all are left
    /// out, because the others do not cover everything.
    fn before(&self, is_before: impl Fn(&Expr) -> bool) -> Self {
        let only_before = |exprs: &[Expr]| -> Vec<Expr> {
            let exprs = exprs.iter().filter(|expr| is_before(expr));
            exprs.cloned().collect()
        };
        let mut conditions = self.cases.iter().map(|case| &case.condition);
        let cases = match self.cover_before && conditions.all(&is_before) {
            true => &self.cases[..],
            false => &[],
        };
        let cases = cases.iter().map(|case| Case {
            condition: case.condition.clone(),
            uses: only_before(&case.uses),
            unknown: only_before(&case.unknown),
        });
        Self {
            uses: only_before(&self.uses),
            unknown: only_before(&self.unknown),
            cases: cases.collect(),
            ..*self
        }
    }
}

/// A list of assumptions with everything that decides whether some state makes them true.
#[derive(PartialEq, Eq, Hash)]
struct PossibleList {
    assumptions: Vec<Expr>,
    /// Name and value of each definition that they need, also through others.
    definitions: Vec<(BitWord, Expr)>,
}

impl PossibleList {
    /// `None` if a name in it has no definition here. Then it stands for any value, such as
    /// that of a product, and what is possible for any value says nothing about the real one.
    fn new(
        semantics: &Semantics,
        assumptions: &[Expr],
        definitions: &[Definition],
    ) -> Option<Self> {
        let needed = semantics.needed(assumptions, definitions)?.into_iter();
        Some(Self {
            assumptions: assumptions.to_vec(),
            definitions: needed.map(|d| (d.name, d.value)).collect(),
        })
    }
}

/// A question in which products and unknown values have names.
struct Prepared {
    definitions: Vec<Definition>,
    /// The same without those of products.
    general: Vec<Definition>,
    /// Everything that is assumed.
    known: Vec<Expr>,
    /// Where the facts are in `known`. The uses come right after them.
    facts: Range<usize>,
    /// How many uses there are.
    uses: usize,
    conclusion: Expr,
    is_case: bool,
    has_unknown: bool,
}

impl Prepared {
    /// Whether this answer shows the claim. In an impossible case, there is nothing to show.
    /// That is no reason to believe anything without cases, and [`Cases`] cover everything.
    fn is_shown(&self, answer: &Answer) -> bool {
        match answer {
            Answer::AlwaysTrue => true,
            Answer::Contradiction => self.is_case,
            Answer::Counterexample(_) | Answer::Unknown(_) => false,
        }
    }
}

/// An assumption that is true in every state, so a claim means the same without it. Whoever
/// cannot understand it may leave it out. Then only less can be proved.
#[derive(Clone, Debug)]
pub struct Optional {
    /// Everything that it needs, also what the claim defines already.
    pub definitions: Vec<Definition>,
    pub assumption: Expr,
}

/// The answer of [`Semantics::prove`]. Only one of them is a proof.
///
/// An example has every register and byte that this part of the claim depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Whenever the assumptions are true, all requirements hold and the
    /// conclusion is true.
    ///
    /// Without [help](Help::uses) of an agent, there is also a state in which the
    /// assumptions are true, if they do not read a hard-wired register
    /// [without a sequence](Semantics::prove). With such help, nothing says so.
    Proved,
    /// No state makes all assumptions true. This says nothing about the
    /// sequences.
    Contradiction,
    /// The requirements hold, but the conclusion is false in this state.
    Refuted(Example),
    /// In this state, a sequence does not do what its expressions say, because it
    /// breaks a requirement.
    Broken {
        /// Position in the list of sequences.
        sequence: usize,
        /// Copies of the sequence can share its name in `holds`. They all have
        /// this instruction.
        requirement: Requirement,
        example: Example,
    },
    /// The solver could not decide about a requirement of the sequence with this
    /// position, or about the conclusion if there is none here.
    Unknown {
        requirement: Option<(usize, Requirement)>,
        reason: Unknown,
    },
}

/// A write to a register, also to the PC, which gets the target of a jump.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegisterWrite {
    /// Position in the sequence.
    pub instruction: usize,
    /// The write happens if this one-bit expression is 1.
    pub condition: Expr,
    /// The register's number, which can depend on unknown operands.
    pub register: Expr,
    pub value: Expr,
    /// Whether [`Sequence::place`] did this, just before the instruction.
    is_placed: bool,
}

/// A value that an instruction can leave in a register without anybody knowing it. The
/// [write](RegisterWrite) has it too, and everything after it. See
/// [`RegisterValue`](isa_spec::instruction_semantics::RegisterValue).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownWrite {
    /// Position in the sequence.
    pub instruction: usize,
    /// The register gets this value if this one-bit expression is 1. Otherwise the value
    /// means nothing.
    pub condition: Expr,
    /// The register's number.
    pub register: Expr,
    /// Reads a register that no ISA has. Each one that an instruction leaves is another.
    pub value: Expr,
}

/// A store, wherever it goes. Stores to the stack are like all others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryWrite {
    pub instruction: usize,
    pub condition: Expr,
    pub address: Expr,
    /// Has 8 bits for each byte, in the byte order of the machine.
    pub value: Expr,
    pub bytes: u16,
}

/// A load, also if the sequence itself has stored the bytes before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryRead {
    pub instruction: usize,
    pub condition: Expr,
    pub address: Expr,
    pub bytes: u16,
}

/// Something without which the expressions do not describe the sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requirement {
    pub instruction: usize,
    pub kind: RequirementKind,
    /// A one-bit expression that must be 1.
    pub holds: Expr,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RequirementKind {
    /// The ISA has an encoding with these operands.
    Encodable,
    /// The instruction, which is not the last one, does not write the PC.
    Continues,
    /// The instruction writes no register and no byte twice. The ISA does not say
    /// which value would stay.
    DistinctWrites,
    /// Every access that the instruction makes is aligned, if the machine needs
    /// that.
    Aligned,
    /// The effects have every access to memory that the instruction makes. The
    /// specification leaves out a load into a register that never changes, but a
    /// processor may still make it.
    Accesses,
    /// No value is [placed](Sequence::place) in the PC before the instruction.
    Placed,
    /// A manual defines what the instruction does, for the operands and the state
    /// that it gets. Otherwise nothing about its effects may be relied on, even if
    /// nobody uses its result. The text says when it is not defined, such as "the
    /// divisor in rB is 0". An instruction can have several of these. See
    /// [`Undefined`](isa_spec::isa_specification::Undefined).
    Defined(String),
}

/// Instructions that run one after another, and what they do.
///
/// The expressions describe a run only if all [requirements](Self::requirements)
/// hold. They are not assumptions that a proof may simply make, and
/// [`Semantics::prove`] shows them.
///
/// Large values have names, so that expressions stay small however long the
/// sequence is. Every value that the methods return has a new name, even a
/// constant. So an expression shows which sequences it depends on, and
/// [`Semantics::prove`] can refuse a claim that lacks one.
///
/// Before an instruction runs, the PC has the instruction's own address, and the
/// instruction reads that plus the machine's offset. Delay slots are not
/// modelled. A jump writes the PC at once, so the instructions in its slots are
/// not part of the sequence.
///
/// The instructions stand one after another in memory, unless
/// [`Sequence::place`] says otherwise.
#[derive(Clone)]
pub struct Sequence<'s> {
    semantics: &'s Semantics<'s>,
    /// Number of instructions.
    length: usize,
    /// The address of the first instruction, or of the first one after
    /// [`Self::place`].
    start: Expr,
    /// The size in bytes of the instructions from there on.
    size: i64,
    definitions: Vec<Definition>,
    /// How many of them are from before the first instruction. `None` if there is
    /// nothing after that yet.
    given: Option<usize>,
    /// The name of each value that has one.
    names: HashMap<Expr, Expr>,
    /// Whether every register gets only one value in each [`Self::place`]. The
    /// [requirements](Self::requirements) and conclusions are only about this case.
    possible: Expr,
    /// In the order in which they happen.
    register_writes: Vec<RegisterWrite>,
    unknown_writes: Vec<UnknownWrite>,
    memory_writes: Vec<MemoryWrite>,
    memory_reads: Vec<MemoryRead>,
    requirements: Vec<Requirement>,
}

impl Sequence<'_> {
    /// Definitions that depend on no instruction.
    fn given(&self) -> &[Definition] {
        &self.definitions[..self.given.unwrap_or(self.definitions.len())]
    }

    /// What the names in its expressions stand for. Each uses only earlier ones.
    pub fn definitions(&self) -> &[Definition] {
        &self.definitions
    }

    /// A state before the sequence, with which the evaluator can calculate every
    /// expression of the sequence.
    pub fn in_state<'a, S: ReadState>(&self, state: &'a S) -> Result<Defined<'a, S>, EvalError> {
        let order = self.semantics.context.machine.data_endianness;
        Defined::new(state, &self.definitions, order)
    }

    /// Every write of an instruction to a register, in the order in which they
    /// happen.
    pub fn register_writes(&mut self) -> Vec<RegisterWrite> {
        let writes = self.register_writes.clone().into_iter();
        let writes = writes.filter(|write| !write.is_placed);
        let writes = writes.map(|write| RegisterWrite {
            condition: self.result(write.condition),
            register: self.result(write.register),
            value: self.result(write.value),
            ..write
        });
        writes.collect()
    }

    /// Every value that an instruction can leave unknown. A claim about the sequence holds
    /// whatever these are, and an example against one needs them to run it.
    pub fn unknown_writes(&self) -> &[UnknownWrite] {
        &self.unknown_writes
    }

    /// Every write to memory, in the order in which they happen.
    pub fn memory_writes(&mut self) -> Vec<MemoryWrite> {
        let writes = self.memory_writes.clone().into_iter();
        let writes = writes.map(|write| MemoryWrite {
            instruction: write.instruction,
            condition: self.result(write.condition),
            address: self.result(write.address),
            value: self.result(write.value),
            bytes: write.bytes,
        });
        writes.collect()
    }

    /// Every read of memory. A load that the ISA makes only if its result is
    /// kept has a condition that says so.
    pub fn memory_reads(&mut self) -> Vec<MemoryRead> {
        let reads = self.memory_reads.clone().into_iter();
        let reads = reads.map(|read| MemoryRead {
            instruction: read.instruction,
            condition: self.result(read.condition),
            address: self.result(read.address),
            bytes: read.bytes,
        });
        reads.collect()
    }

    /// What [`Semantics::prove`] shows. Leaves out those that clearly hold.
    pub fn requirements(&mut self) -> Vec<Requirement> {
        let requirements = self.requirements.clone().into_iter();
        let requirements = requirements.map(|requirement| Requirement {
            holds: self.result(requirement.holds),
            ..requirement
        });
        requirements.collect()
    }

    /// The address after the last instruction. If that is not a jump, the PC has
    /// this value.
    pub fn next_address(&mut self) -> Expr {
        self.result(self.end())
    }

    fn end(&self) -> Expr {
        offset(self.start.clone(), self.size)
    }

    /// The value of a register after the sequence. Its number can be unknown.
    /// Then the value is right only for numbers of registers with this width.
    /// For the number of any other register, such as a flag, it means nothing,
    /// and a proof about it says nothing about that register, not even that it
    /// keeps its value. To cover all registers, ask for each with its own number
    /// and width.
    ///
    /// Fails if the selector can name no register with this width. Nothing would
    /// have written that, so it would seem to keep its value.
    pub fn register(&mut self, selector: &Expr, width: u16) -> Result<Expr, String> {
        let mut nameable = self.semantics.context.nameable(selector);
        if !nameable.any(|register| u16::from(register.width) == width) {
            return Err(format!("{selector:?} names no register with {width} bits"));
        }
        let selector = self.name(selector.clone());
        let value = self.read(&selector, width, self.end());
        let context = &self.semantics.context;
        let value = context.unless_constant(selector, value, width, |_| true);
        Ok(self.result(value))
    }

    /// `bytes` bytes of memory after the sequence, as a load would read them.
    ///
    /// Fails if a load could not read them, for example because the address does
    /// not have 32 bits. No store has another kind of address, so memory would
    /// seem to keep its value there.
    pub fn memory(&mut self, address: &Expr, bytes: u16) -> Result<Expr, String> {
        check_access(address, bytes.saturating_mul(8))?;
        let address = self.name(address.clone());
        let value = self.load(&address, bytes);
        Ok(self.result(value))
    }

    /// A new name for a value that leaves the sequence. A constant or a register
    /// of the state before needs one too: it says what the sequence does only if
    /// the requirements hold. A copy of the sequence gives its own names, also to
    /// what the two have in common.
    fn result(&mut self, value: Expr) -> Expr {
        let width = value.expr_width().expect("the evaluator has checked it");
        let name = self.semantics.context.new_name();
        self.definitions.push(Definition { name, value });
        Definition::read(name, width)
    }

    /// The same value in a short form. Without a name, an expression that uses a
    /// value twice contains it twice. This is for the caller's own expressions,
    /// and says nothing about the sequence.
    pub fn name(&mut self, value: Expr) -> Expr {
        let is_short = match &value {
            Expr::Const { .. } => true,
            Expr::ReadRegister { register, .. } => constant_value(register).is_some(),
            _ => false,
        };
        if is_short {
            return value;
        }
        if let Some(name) = self.names.get(&value) {
            return name.clone();
        }
        let read = self.result(value.clone());
        self.names.insert(value, read.clone());
        read
    }

    /// Adds an instruction at the end. `form` is an index in the syntax table,
    /// and `operands` has the raw bits of each operand, as
    /// [`ResolvedOperand::encode`](isa_spec::syntax::ResolvedOperand::encode)
    /// gives them. A constant can stand beside any other expression over the
    /// state before the sequence and unknown values, but not over the names of
    /// another sequence.
    ///
    /// After an error, the sequence is as before.
    pub fn push(&mut self, form: usize, operands: &[Expr]) -> Result<(), String> {
        self.push_linked(form, operands, &[])
    }

    /// Like [`Self::push`], for an instruction in which the linker has filled the
    /// operands with the positions in `linked`. Those can have a value that the
    /// assembler would write as another instruction.
    pub fn push_linked(
        &mut self,
        form: usize,
        operands: &[Expr],
        linked: &[usize],
    ) -> Result<(), String> {
        let model = self.semantics.model;
        let context = &self.semantics.context;
        let syntax = &model.syntax.forms[form];
        let at = |problem: &str| format!("{}: {problem}", syntax.form.name);
        refuse_undescribed_effect(syntax.form)?;
        let widths = syntax.operands.iter().map(|o| Some(o.bits.len() as u16));
        if !widths.eq(operands.iter().map(Expr::expr_width)) {
            return Err(at("the operands do not have the widths of its fields"));
        }
        let chosen: Vec<_> = operands.iter().map(chosen).collect();
        let resolved = resolve(context, syntax, &chosen)?;
        let Resolved {
            effects, undefined, ..
        } = resolved.ok_or_else(|| at("the ISA does not allow these operands"))?;
        let kept = accesses::conditions(context, syntax, &chosen)?;
        let reads = reads(context, &effects, &undefined);
        let operands_named = |index: usize| {
            let kind = &syntax.operands[index].operand.kind;
            let registers = &model.instructions[form].operands[index].registers;
            (*kind == OperandKind::Register).then_some(&registers[..])
        };
        check_widths(context, operands_named, &effects, &reads).map_err(|e| at(&e))?;
        let pc = number(context.machine.isa.pc);
        let leaves_pc_unknown = |effect: &Effect| match effect {
            Effect::WriteRegister {
                register, value, ..
            } => value.known().is_none() && !is_bool(&same_number(register, &pc), false),
            Effect::WriteMemory { .. } => false,
        };
        if effects.iter().any(leaves_pc_unknown) {
            return Err(at("it can jump to an address that nobody knows"));
        }

        self.given.get_or_insert(self.definitions.len());
        self.require_that_the_last_one_continues();
        let instruction = self.length;
        let operands = operands.iter().map(|operand| self.name(operand.clone()));
        let operands: Vec<_> = operands.collect();
        let encodable = encodable_after_linking(context, syntax, &operands, linked);
        self.require(instruction, RequirementKind::Encodable, encodable);

        // All reads are from the state before the instruction, so its own writes
        // are added at the end.
        let mut accesses = vec![];
        for reached in reads {
            let Read::Memory { address, width } = reached.read else {
                continue;
            };
            let path = reached.path.iter().map(|part| self.insert(part, &operands));
            let condition = all(path.collect::<Vec<_>>());
            let address = self.insert(&address, &operands);
            let read = MemoryRead {
                instruction,
                condition: self.name(condition),
                address: self.name(address),
                bytes: width / 8,
            };
            if constant_value(&read.condition) != Some(BitWord::bool(false))
                && !accesses.contains(&read)
            {
                accesses.push(read);
            }
        }
        let (mut registers, mut memory, mut unknown) = (vec![], vec![], vec![]);
        for effect in &effects {
            let mut part = |expr: &Expr| {
                let part = self.insert(expr, &operands);
                self.name(part)
            };
            let (Effect::WriteRegister { guard, .. } | Effect::WriteMemory { guard, .. }) = effect;
            let condition = part(guard);
            if constant_value(&condition) == Some(BitWord::bool(false)) {
                continue;
            }
            match effect {
                Effect::WriteRegister {
                    register, value, ..
                } => {
                    let register = part(register);
                    let value = match value.map(part) {
                        RegisterValue::Known(value) => value,
                        RegisterValue::KnownIf {
                            condition: is_known,
                            value,
                        } => {
                            let width = value.expr_width().expect("the widths are checked");
                            let left = context.new_unknown(width);
                            let happens = both(condition.clone(), negate(is_known.clone()));
                            unknown.push(UnknownWrite {
                                instruction,
                                condition: self.name(happens),
                                register: register.clone(),
                                value: left.clone(),
                            });
                            self.name(choose(is_known, value, left))
                        }
                    };
                    registers.push(RegisterWrite {
                        instruction,
                        condition,
                        register,
                        value,
                        is_placed: false,
                    });
                }
                Effect::WriteMemory {
                    address,
                    value,
                    width,
                    ..
                } => memory.push(MemoryWrite {
                    instruction,
                    condition,
                    address: part(address),
                    value: part(value),
                    bytes: width / 8,
                }),
            }
        }
        let distinct = distinct(&registers, &memory);
        self.require(instruction, RequirementKind::DistinctWrites, distinct);
        if context.machine.strict_alignment {
            let reads = accesses.iter().map(|r| (&r.condition, &r.address, r.bytes));
            let writes = memory.iter().map(|w| (&w.condition, &w.address, w.bytes));
            let aligned = reads.chain(writes).map(|(condition, address, bytes)| {
                let aligned = is_multiple(address.clone(), bytes.into());
                either(negate(condition.clone()), aligned)
            });
            self.require(instruction, RequirementKind::Aligned, all(aligned));
        }
        // These are about the state before the instruction, which does not have
        // its writes yet.
        let kept = kept.iter().map(|part| self.insert(part, &operands));
        let kept = all(kept.collect::<Vec<_>>());
        self.require(instruction, RequirementKind::Accesses, kept);
        for case in undefined {
            let condition = self.insert(&case.condition, &operands);
            let kind = RequirementKind::Defined(case.reason);
            self.require(instruction, kind, negate(condition));
        }
        self.memory_reads.extend(accesses);
        self.register_writes.extend(registers);
        self.unknown_writes.extend(unknown);
        self.memory_writes.extend(memory);
        self.length += 1;
        self.size += i64::from(model.instructions[form].size);
        Ok(())
    }

    /// Lets a compiler insert other instructions before the next one, which is
    /// then at `address`. They put each of `values` in the register with the
    /// number in front of it, all at the same time. This includes values that are
    /// there already. A register can be a flag, and then its value has one bit.
    ///
    /// Two of the numbers can be the same, but the compiler never puts different
    /// values into one register. So nothing has to hold where that would happen.
    ///
    /// What the inserted instructions do otherwise must not matter: to the
    /// compiler, only the registers with these numbers are in use.
    pub fn place(&mut self, address: &Expr, values: &[(Expr, Expr)]) -> Result<(), String> {
        for (register, value) in values {
            let width = value.expr_width();
            let mut nameable = self.semantics.context.nameable(register);
            if !nameable.any(|r| Some(r.width.into()) == width) {
                return Err(format!("{register:?} cannot hold the value"));
            }
        }
        if address.expr_width() != Some(32) {
            return Err("an address must have 32 bits".into());
        }
        self.given.get_or_insert(self.definitions.len());
        self.require_that_the_last_one_continues();
        let named = values.iter().map(|(register, value)| {
            let [register, value] = [register, value].map(|part| self.name(part.clone()));
            (register, value)
        });
        let named: Vec<_> = named.collect();
        for (index, (a, first)) in named.iter().enumerate() {
            let others = named[index + 1..].iter();
            // A register has only one width, so two of these are different registers.
            let others = others.filter(|(_, second)| second.expr_width() == first.expr_width());
            for (b, second) in others {
                let same_value = same_number(first, second);
                let agree = either(negate(same_number(a, b)), same_value);
                self.possible = both(self.possible.clone(), agree);
            }
        }
        self.possible = self.name(self.possible.clone());
        let pc = number(self.semantics.context.machine.isa.pc);
        let is_pc = any(named.iter().map(|(register, _)| same_number(register, &pc)));
        self.require(self.length, RequirementKind::Placed, negate(is_pc));
        let writes = named.into_iter().map(|(register, value)| RegisterWrite {
            instruction: self.length,
            condition: bool_const(true),
            register,
            value,
            is_placed: true,
        });
        self.register_writes.extend(writes);
        self.start = self.name(address.clone());
        self.size = 0;
        Ok(())
    }

    fn require(&mut self, instruction: usize, kind: RequirementKind, holds: Expr) {
        let holds = either(negate(self.possible.clone()), holds);
        if constant_value(&holds) != Some(BitWord::bool(true)) {
            let holds = self.result(holds);
            self.requirements.push(Requirement {
                instruction,
                kind,
                holds,
            });
        }
    }

    /// The next instruction runs only if the last one did not jump.
    fn require_that_the_last_one_continues(&mut self) {
        let Some(last) = self.length.checked_sub(1) else {
            return;
        };
        let pc = number(self.semantics.context.machine.isa.pc);
        let writes = self.register_writes.iter();
        let jumps = any(writes
            .filter(|write| write.instruction == last)
            .map(|write| both(write.condition.clone(), same_number(&write.register, &pc))));
        self.require(last, RequirementKind::Continues, negate(jumps));
    }

    /// Replaces the operands and the state in an expression of the next
    /// instruction by what they are at this point.
    fn insert(&mut self, expr: &Expr, operands: &[Expr]) -> Expr {
        let context = &self.semantics.context;
        if let Some(index) = context.as_operand(expr) {
            return operands[index].clone();
        }
        match expr {
            Expr::ReadRegister { register, width } => {
                let selector = self.insert(register, operands);
                let selector = self.name(selector);
                let read_offset = context.machine.pc_read_offset;
                let pc = offset(self.end(), read_offset.into());
                // The effects already have the values of hard-wired registers.
                let value = self.read(&selector, *width, pc);
                self.name(value)
            }
            Expr::ReadMemory { address, width } => {
                let address = self.insert(address, operands);
                let address = self.name(address);
                let value = self.load(&address, width / 8);
                self.name(value)
            }
            Expr::Select {
                condition,
                when_true,
                when_false,
            } => {
                let [condition, when_true, when_false] =
                    [condition, when_true, when_false].map(|part| self.insert(part, operands));
                choose(condition, when_true, when_false)
            }
            _ => {
                let inserted = expr
                    .clone()
                    .map_children(|child| self.insert(&child, operands));
                fold(inserted).expect("the evaluator has checked the widths")
            }
        }
    }

    /// A register after the instructions so far, if it is not hard-wired. A read
    /// of the PC gives `pc`, unless the last instruction has written it.
    fn read(&self, selector: &Expr, width: u16, pc: Expr) -> Expr {
        let context = &self.semantics.context;
        let is_pc = match width {
            32 => same_number(selector, &number(context.machine.isa.pc)),
            _ => bool_const(false),
        };
        let before = choose(is_pc, pc, read_register(selector.clone(), width));
        let writes = self.register_writes.iter();
        let writes = writes.map(|write| (&write.condition, &write.register, &write.value));
        written_value(writes, selector, width, before)
    }

    /// Memory after the instructions so far. Every byte can come from another
    /// store, and addresses wrap around.
    fn load(&self, address: &Expr, bytes: u16) -> Expr {
        if self.memory_writes.is_empty() {
            return read_memory(address.clone(), 8 * bytes);
        }
        let order = self.semantics.context.machine.data_endianness;
        let count = usize::from(bytes);
        // The most significant byte comes first.
        let loaded = (0..count).rev().map(|position| {
            let distance = order.byte_position(position, count);
            self.load_byte(offset(address.clone(), distance as i64))
        });
        match bytes {
            1 => self.load_byte(address.clone()),
            _ => concat(loaded),
        }
    }

    fn load_byte(&self, address: Expr) -> Expr {
        let order = self.semantics.context.machine.data_endianness;
        let before = read_memory(address.clone(), 8);
        // The last store that covers the address counts.
        self.memory_writes.iter().fold(before, |before, write| {
            let count = usize::from(write.bytes);
            (0..count).fold(before, |before, index| {
                let stored = offset(write.address.clone(), index as i64);
                let here = both(write.condition.clone(), same_number(&stored, &address));
                let low = 8 * order.byte_position(index, count) as u16;
                let byte = match count {
                    1 => write.value.clone(),
                    _ => extract(write.value.clone(), low + 7, low),
                };
                choose(here, byte, before)
            })
        })
    }
}

/// Why [`Semantics::prove_with`] has no verdict, not even that the solver does not know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoVerdict {
    /// The solver has an example against the claim, and the evaluator says that the claim
    /// holds for it. So one of them has a mistake.
    NothingWrong(String),
    Error(String),
}

impl NoVerdict {
    /// What an error of [`Claim::check`] means for this claim.
    ///
    /// `Disagreement` also stands for an example that has no value for a register, and for
    /// one that the evaluator cannot calculate. Only its text tells them apart: `isa-spec`
    /// writes the condition, its value and the example. A new version can change this, and
    /// the first case would then be a normal error.
    fn new(claim: &Claim, error: ClaimError) -> Self {
        let text = error.to_string();
        let ClaimError::Disagreement(what) = error else {
            return Self::Error(text);
        };
        // The claim also holds where an assumption is false.
        let assumptions = claim.assumptions.iter().map(|expr| (expr, 0));
        let mut holds = assumptions.chain([(claim.conclusion, 1)]);
        match holds.any(|(expr, value)| what.starts_with(&format!("{expr:?} is {value} in "))) {
            true => Self::NothingWrong(text),
            false => Self::Error(text),
        }
    }
}

impl From<&str> for NoVerdict {
    fn from(error: &str) -> Self {
        Self::Error(error.into())
    }
}

impl fmt::Display for NoVerdict {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (Self::NothingWrong(text) | Self::Error(text)) = self;
        f.write_str(text)
    }
}

/// The reason with the whole limit, and not only what one question got of it.
pub fn with_limit(reason: Unknown, limit: Duration) -> Unknown {
    let whole = |reason| match reason {
        Reason::TimeLimit(_) => Reason::TimeLimit(limit),
        Reason::Solver(_) => reason,
    };
    match reason {
        Unknown::Conclusion(reason) => Unknown::Conclusion(whole(reason)),
        Unknown::Assumptions(reason) => Unknown::Assumptions(whole(reason)),
    }
}

/// Whether the enabled writes of one instruction have different places.
fn distinct(registers: &[RegisterWrite], memory: &[MemoryWrite]) -> Expr {
    let mut clashes = vec![];
    for (index, a) in registers.iter().enumerate() {
        for b in &registers[index + 1..] {
            clashes.push(all([
                same_number(&a.register, &b.register),
                a.condition.clone(),
                b.condition.clone(),
            ]));
        }
    }
    for (index, a) in memory.iter().enumerate() {
        for b in &memory[index + 1..] {
            // Two areas overlap if one of them contains the start of the other.
            let starts_in = |inner: &MemoryWrite, outer: &MemoryWrite| {
                let distance = sub(inner.address.clone(), outer.address.clone());
                unsigned_less_than(distance, constant(outer.bytes.into(), 32))
            };
            clashes.push(all([
                either(starts_in(a, b), starts_in(b, a)),
                a.condition.clone(),
                b.condition.clone(),
            ]));
        }
    }
    negate(any(clashes))
}

/// Refuses an access that no expression describes: the address must have 32
/// bits, and the number of bytes must be 1, 2, 4, 8 or 16.
fn check_access(address: &Expr, width: u16) -> Result<(), String> {
    match address.expr_width() {
        _ if !width.is_multiple_of(8) || !(width / 8).is_power_of_two() || width > 128 => {
            Err(format!("it accesses {width} bits at once"))
        }
        Some(32) => Ok(()),
        _ => Err("its addresses do not have 32 bits".to_owned()),
    }
}

/// Refuses what the expressions could not describe. Z3 would take a register
/// that is accessed with another width for a different one. `named` has the
/// registers that a register operand can name.
fn check_widths<'r>(
    context: &Context,
    named: impl Fn(usize) -> Option<&'r [(i64, ArchitecturalRegister)]>,
    effects: &[Effect],
    reads: &[Reached],
) -> Result<(), String> {
    let check_register = |selector: &Expr, width: Option<u16>| {
        // An operand that some encoding has never names the others, and every
        // claim about the sequence requires such an encoding.
        let by_operand = match Vec::from_iter(context.operands_in(selector))[..] {
            [index] => named(index),
            _ => None,
        };
        let registers: Vec<_> = match by_operand {
            Some(named) => named.iter().map(|(_, register)| *register).collect(),
            None => context.nameable(selector).collect(),
        };
        let mut widths = registers.iter().map(|r| Some(u16::from(r.width)));
        match !registers.is_empty() && widths.all(|known| known == width) {
            true => Ok(()),
            false => Err("it uses a register with a width that is not its own".to_owned()),
        }
    };
    for effect in effects {
        match effect {
            Effect::WriteRegister {
                register, value, ..
            } => check_register(register, value.width())?,
            Effect::WriteMemory { address, width, .. } => check_access(address, *width)?,
        }
    }
    for reached in reads {
        match &reached.read {
            Read::Register { selector, width } => check_register(selector, Some(*width))?,
            Read::Memory { address, width } => check_access(address, *width)?,
        }
    }
    Ok(())
}

/// The value that a definition gives this name. `None` for anything else.
fn value_of<'e>(expr: &Expr, definitions: &HashMap<BitWord, &'e Expr>) -> Option<&'e Expr> {
    match expr {
        Expr::ReadRegister { register, .. } => {
            constant_value(register).and_then(|name| definitions.get(&name).copied())
        }
        _ => None,
    }
}

/// The name that others only repeat. Anything but a name stays as it is.
fn last_name<'e>(expr: &'e Expr, definitions: &HashMap<BitWord, &'e Expr>) -> &'e Expr {
    let mut last = expr;
    while let Some(value) = value_of(last, definitions)
        && matches!(value, Expr::ReadRegister { .. })
    {
        last = value;
    }
    last
}

/// Whether a claim is true, if this answer decides it. Any other answer, such as one without
/// enough time, says nothing, so nobody may remember it.
fn decided(answer: &Result<Answer, NoVerdict>) -> Option<bool> {
    match answer {
        Ok(Answer::AlwaysTrue) => Some(true),
        Ok(Answer::Counterexample(_)) => Some(false),
        Ok(Answer::Contradiction | Answer::Unknown(_)) | Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use isa_spec::{
        instruction_semantics::{add, zero_extend},
        syntax::AsmForm,
    };

    use super::*;
    use crate::context::visit;

    #[test]
    fn only_an_answer_decides_a_claim() {
        let out_of_time = || Reason::TimeLimit(Duration::ZERO);
        for (answer, expected) in [
            (Ok(Answer::AlwaysTrue), Some(true)),
            (Ok(Answer::Counterexample(Example::default())), Some(false)),
            (Ok(Answer::Contradiction), None),
            (
                Ok(Answer::Unknown(Unknown::Conclusion(out_of_time()))),
                None,
            ),
            (
                Ok(Answer::Unknown(Unknown::Assumptions(out_of_time()))),
                None,
            ),
            (Err("no verdict".into()), None),
        ] {
            assert_eq!(decided(&answer), expected, "{answer:?}");
        }
    }

    /// A list of assumptions is only shown to be possible once, but another list needs an
    /// answer of its own, also if only a definition differs.
    #[test]
    fn each_list_of_assumptions_is_shown_to_be_possible() {
        const LIMIT: Duration = Duration::from_secs(20);
        let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let semantics = Semantics::new(&model);
        let possible = RefCell::default();
        let a = semantics.unknown(0, 32);
        let number = |value| constant(value, 32);
        let [first, second] = [(); 2].map(|()| semantics.context.new_name());
        let define = |name, value| Definition { name, value };
        let read = |name| Definition::read(name, 32);
        let check = |definitions: &[Definition], assumptions: &[Expr], conclusion: &Expr| {
            let claim = Claim {
                definitions,
                assumptions,
                conclusion,
                data_endianness: machine.data_endianness,
            };
            semantics.check(&claim, &possible, LIMIT).unwrap()
        };
        let known = || possible.borrow().len();
        let small = unsigned_less_than(a.clone(), number(5));
        let large = unsigned_less_than(number(5), a.clone());
        let below = |limit| unsigned_less_than(a.clone(), number(limit));

        // First alone.
        let never = [small.clone(), large.clone()];
        let nothing = bool_const(false);
        for conclusion in [&nothing, &below(9), &bool_const(true)] {
            assert_eq!(check(&[], &never, conclusion), Answer::Contradiction);
            assert_eq!(known(), 0);
        }
        // And after parts with possible ones, which still need every other answer.
        let small = [small];
        for (limit, is_true) in [(9, true), (6, true), (4, false), (5, true)] {
            let answer = check(&[], &small, &below(limit));
            assert_eq!(answer == Answer::AlwaysTrue, is_true, "{answer:?}");
            assert_eq!(matches!(answer, Answer::Counterexample(_)), !is_true);
            assert_eq!(known(), 1);
        }
        assert_eq!(check(&[], &[large], &bool_const(true)), Answer::AlwaysTrue);
        assert_eq!(check(&[], &never, &nothing), Answer::Contradiction);
        assert_eq!(known(), 2);

        // The same assumption about a name, which gets its value through another one.
        let is_seven = [equal(read(second), number(7))];
        let through = |value| {
            let increased = add(read(first), number(1));
            [define(first, value), define(second, increased)]
        };
        let is_true = bool_const(true);
        assert_eq!(check(&through(a), &is_seven, &is_true), Answer::AlwaysTrue);
        assert_eq!(known(), 3);
        for value in [5, 7] {
            let answer = check(&through(number(value)), &is_seven, &nothing);
            assert_eq!(answer, Answer::Contradiction);
        }
        // Without a definition, a name stands for any value, such as that of a product.
        let any_value = [equal(read(first), number(3))];
        let answer = check(&[], &any_value, &is_true);
        assert_eq!(answer, Answer::AlwaysTrue);
        assert_eq!(known(), 3);
        let answer = check(&[define(first, number(4))], &any_value, &nothing);
        assert_eq!(answer, Answer::Contradiction);
    }

    /// The texts are those of `replay` and `add_inputs` in `isa-spec`.
    #[test]
    fn only_a_claim_that_holds_has_nothing_wrong() {
        let [a, b] = [1, 2].map(|number| read_register(constant(number, 5), 32));
        let (assumption, conclusion) = (equal(a.clone(), b.clone()), equal(a.clone(), b));
        let claim = Claim {
            definitions: &[],
            assumptions: &[negate(assumption.clone())],
            conclusion: &conclusion,
            data_endianness: isa_spec::machine::Endianness::Little,
        };
        let example = Example::default();
        let assumption = &claim.assumptions[0];
        for (what, holds) in [
            (format!("{conclusion:?} is 1 in {example:?}"), true),
            (format!("{assumption:?} is 0 in {example:?}"), true),
            (format!("{conclusion:?} is 0 in {example:?}"), false),
            (format!("Z3 has no value for {a:?}"), false),
            (format!("a register is not there in {example:?}"), false),
        ] {
            let error = NoVerdict::new(&claim, ClaimError::Disagreement(what.clone()));
            assert_eq!(matches!(error, NoVerdict::NothingWrong(_)), holds, "{what}");
            assert!(error.to_string().contains(&what), "{error}");
        }
        let error = NoVerdict::new(&claim, ClaimError::Ambiguous("text".into()));
        assert_eq!(error, NoVerdict::Error("text".into()));
    }

    /// RV32IM has no such instruction, so the effects are made up. The flag is
    /// numbered like the general registers, and the operand cannot name it.
    #[test]
    fn accesses_that_no_expression_describes_are_refused() {
        let (mut machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
        let register = |identifier, identifier_width, width| ArchitecturalRegister {
            identifier,
            identifier_width,
            width,
        };
        let flag = register(31, 5, 1);
        let isa = &mut machine.isa;
        isa.registers.retain(|r| *r != register(31, 5, 32));
        isa.registers.push(flag);
        let context = Context::new(&machine, &abi, crate::QUESTION_LIMIT);
        let named = [(1, register(1, 5, 32)), (2, register(2, 5, 32))];
        let with_flag = [(1, register(1, 5, 32)), (31, flag)];
        let [operand, other, anything] = [0, 1, 2].map(|index| context.operand(index, 5));
        let x1 = constant(1, 5);
        let read = |selector: &Expr, width| read_register(selector.clone(), width);
        let word = || read(&x1, 32);
        let half = || constant(0, 16);
        let store = |address, value, width| Effect::write_memory(address, value, width);
        let set = |selector: &Expr, value| Effect::write_register(selector.clone(), value);
        let load = |address, width| {
            let loaded = read_memory(address, width);
            set(
                &x1,
                if width < 32 {
                    zero_extend(loaded, 32)
                } else {
                    loaded
                },
            )
        };
        let good = [
            set(&x1, word()),
            set(&operand, read(&operand, 32)),
            set(&number(flag), read(&number(flag), 1)),
            store(word(), word(), 32),
            load(add(word(), word()), 16),
        ];
        let register_width = "width that is not its own";
        let bad = [
            (set(&x1, half()), register_width),
            (set(&x1, zero_extend(read(&x1, 16), 32)), register_width),
            (set(&operand, half()), register_width),
            // It can name the flag too, or anything.
            (set(&other, word()), register_width),
            (set(&anything, word()), register_width),
            (set(&number(flag), word()), register_width),
            // No register has this number.
            (set(&constant(1, 6), word()), register_width),
            (store(half(), word(), 32), "do not have 32 bits"),
            (load(half(), 16), "do not have 32 bits"),
            (store(word(), constant(0, 24), 24), "24 bits at once"),
            (load(word(), 24), "24 bits at once"),
        ];
        let check = |effect| {
            let effects = [effect];
            let named = |index| [Some(&named[..]), Some(&with_flag[..]), None][index];
            check_widths(&context, named, &effects, &reads(&context, &effects, &[]))
        };
        for effect in good {
            assert_eq!(check(effect.clone()), Ok(()), "{effect:?}");
        }
        for (effect, message) in bad {
            let error = check(effect.clone()).unwrap_err();
            assert!(error.contains(message), "{error} for {effect:?}");
        }
    }

    #[test]
    fn a_refused_instruction_changes_nothing() {
        let (machine, abi) = (isa_arm::machine(), isa_arm::abi::aapcs32());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let semantics = Semantics::new(&model);
        let mut sequence = semantics.sequence();
        let address = sequence.end();
        let forms = &model.syntax.forms;
        let find = |found: fn(&AsmForm) -> bool| forms.iter().position(|form| found(form.form));
        let with_effects = find(|form| form.side_effects.is_some()).unwrap();
        let copy = find(|form| form.name == "MOV_R").unwrap();
        let register = |number| constant(number, 4);
        for (form, operands, why) in [
            (with_effects, vec![], "does not describe"),
            (copy, vec![register(0)], "widths of its fields"),
            (
                copy,
                vec![constant(0, 5), register(0)],
                "widths of its fields",
            ),
            // Another form has the PC as its destination.
            (copy, vec![register(15), register(0)], "does not allow"),
        ] {
            let error = sequence.push(form, &operands).unwrap_err();
            assert!(error.contains(why), "{error}");
            assert!(sequence.definitions.is_empty());
            assert_eq!(sequence.end(), address);
        }
        sequence.push(copy, &[register(0), register(0)]).unwrap();
        assert_ne!(sequence.end(), address);
    }

    /// Without names, the last value would have 2^100 parts.
    #[test]
    fn long_sequences_stay_small() {
        let (machine, abi) = (isa_riscv::machine(), isa_riscv::abi::ilp32());
        let model = TargetModel::derive(&machine, &abi).unwrap();
        let semantics = Semantics::new(&model);
        let mut sequence = semantics.sequence();
        let mut push = |name: &str, operands: [Expr; 3]| {
            let mut forms = model.syntax.forms.iter();
            let form = forms.position(|form| form.form.name == name).unwrap();
            sequence.push(form, &operands).unwrap();
        };
        let unknown = || semantics.unknown(0, 5);
        for _ in 0..100 {
            push("ADD", [unknown(), unknown(), unknown()]);
        }
        // Every store can be the one that the last load reads.
        let register = |number| constant(number, 5);
        let none = || constant(0, 12);
        for number in 1..20 {
            push("SW", [register(number), none(), register(number + 1)]);
        }
        push("LW", [register(31), none(), register(20)]);
        let mut size = 0;
        for definition in &sequence.definitions {
            visit(&definition.value, &mut |_| size += 1);
        }
        assert!(size < 100_000, "{size} parts");
    }
}
