//! The breakdown as Markdown.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};

use harness::{
    Group,
    log::{Event, Line, Reason, RunnerEvent, Tokens, word},
    tools::ProblemKind,
};
use rules::{Rule, operation::Operation, work_list::Entry};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Better, Called, End, Options, Origins, Reading, is_for, kind, length};
use crate::{
    Commit,
    progress::Place,
    report::{kinds, uncertain_ends},
    tokens::Weights,
};

/// Longer texts of agents are cut. The log has all of them.
const SHOWN: usize = 600;
const NOT_IN_LOG: &str = "the log does not say";

pub struct Text<'a> {
    run: &'a Reading<'a>,
    lines: &'a [Line],
    is_cut: bool,
    options: &'a Options<'a>,
    /// The rules at the end of the log.
    rules: &'a [Rule],
    hand_written: Option<&'a [Rule]>,
    /// The settings at each start of the program, and the weights in the first ones.
    starts: Vec<(u64, &'a Value)>,
    weights: Option<Weights>,
    text: String,
}

/// Entries that are counted together.
struct Row<'a> {
    name: String,
    entries: Vec<&'a Entry>,
}

impl<'a> Text<'a> {
    pub fn new(
        run: &'a Reading<'a>,
        lines: &'a [Line],
        is_cut: bool,
        options: &'a Options<'a>,
        rules: &'a [Rule],
        hand_written: Option<&'a [Rule]>,
    ) -> Self {
        let starts = lines.iter().filter_map(|line| match &line.event {
            Event::Runner(RunnerEvent::Began { settings, .. }) => {
                Some((line.number, &settings.as_ref()?.options))
            }
            _ => None,
        });
        let starts: Vec<_> = starts.collect();
        let weights = starts.first();
        let weights = weights.and_then(|(_, all)| Weights::deserialize(&all["weights"]).ok());
        Self {
            run,
            lines,
            is_cut,
            options,
            rules,
            hand_written,
            starts,
            weights,
            text: String::new(),
        }
    }

    pub fn write(mut self) -> String {
        self.head();
        self.setup();
        self.result();
        self.search();
        self.better_rules();
        self.budget();
        self.time();
        self.groups();
        self.entries();
        self.refusals();
        self.proofs();
        self.given_up();
        self.reports();
        self.failures();
        self.text
    }

    /// The first ones.
    fn settings(&self) -> Option<&'a Value> {
        self.starts.first().map(|(_, options)| *options)
    }

    fn say(&mut self, line: &str) {
        self.text += line;
        self.text.push('\n');
    }

    fn is_optimization(&self) -> bool {
        let first = self.lines.first().map(|line| &line.event);
        matches!(first, Some(Event::Optimizes(_)))
    }

    fn title(&mut self, title: &str) {
        self.say(&format!("\n## {title}\n"));
    }

    /// A text from the log that a person, an agent or another program wrote, in one line.
    fn quote(&self, line: u64, text: &str) -> String {
        let may_show = self.options.may_show;
        let withheld = format!("(withheld, see line {} of the log)", line + 1);
        if !may_show(text) {
            return withheld;
        }
        let mut words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some((end, _)) = words.char_indices().nth(SHOWN) {
            // A part of a word can be the beginning of a name.
            let end = match words[end..].starts_with(' ') {
                true => end,
                false => words[..end].rfind(' ').unwrap_or(0),
            };
            words.truncate(end);
            write!(words, " ... (cut, see line {} of the log)", line + 1).unwrap();
        }
        // The cut can make another word out of the last one.
        match may_show(&words) {
            true => cell(&words),
            false => withheld,
        }
    }

    fn head(&mut self) {
        let name = self.options.name;
        let isa = super::isa(self.lines).expect("it was read already");
        self.say(&format!("# The run {name} for {isa}\n"));
        if super::is_contradicted(self.lines) {
            self.say(
                "**The result of this run does not count,** because two answers about a rule \
                 contradict each other. The numbers are only here to find the mistake.\n",
            );
        }
        if let Origins::Mismatch(found) = self.options.origins {
            self.say(
                "**The result of this run does not count,** because its files do not match \
                 its log:\n",
            );
            for what in found {
                // It has names of rules.
                let what = match (self.options.may_show)(what) {
                    true => cell(what),
                    false => "(withheld)".into(),
                };
                self.say(&format!("- {what}"));
            }
            self.say("");
        }
        if let Some(why) = self.options.origins.not_checked() {
            self.say(&format!(
                "**The origins of its rules were not checked,** because {why}. The result of this \
                 run does not count as final until they are.\n"
            ));
        }
        if *self.options.origins == Origins::Same {
            self.say("The origins were compared with the log.\n");
        }
        for (line, program) in &self.run.wrong_measured {
            self.say(&format!(
                "**A compiled program gave a wrong result in a measurement: {}.** All of its rules \
                 are proved, so the tool has a mistake. The submission can never be accepted. The \
                 reason is in the log, in line {}.\n",
                self.quote(*line, program),
                line + 1
            ));
        }
        self.say(&format!(
            "Written by `vb breakdown {name}` from `$VB_RUNS/{name}/log.jsonl`. The numbers are \
             from this log. The entries of the work list, their kinds, and which of them a rule \
             is for are from the version of the tool that wrote this."
        ));
        self.say(
            "\n- **Nobody has checked yet whether the benchmark is representative.** So nothing \
             here supports general claims.\n\
             - **The search only tries sequences of one and two instructions.** So an open entry \
             does not mean that nothing can do it.\n\
             - A rule counts as accepted only after its proof. Whole programs are only tested.",
        );
        self.say(match self.is_optimization() {
            true => "- The log has measurements of programs, and this does not show them yet.",
            false => {
                "- The log has no results of program tests or benchmarks, so they are not here."
            }
        });
        if self.is_cut {
            self.say("- The last line of the log is not complete, and is left out.");
        }
    }

    fn setup(&mut self) {
        self.title("Setup");
        // The settings are in the same line as the versions. A run with only the search has no
        // settings, but the search says its versions.
        let searched = self.run.search.searched.last();
        let (first, versions) = match (self.starts.first(), searched) {
            (Some((line, options)), _) => (*line, options["versions"].clone()),
            (None, Some((line, searched))) => (*line, json!(searched.versions)),
            (None, None) => (0, Value::Null),
        };
        let version = |name: &str| versions[name].as_str();
        let or_not = |text: Option<&str>| match text {
            Some(text) => self.quote(first, text),
            None => NOT_IN_LOG.into(),
        };
        let mut tool = or_not(version("tool"));
        if version("tool").is_some() {
            tool += " (a hash of what the search depends on, not of the harness)";
        }
        let commit = self.settings().and_then(|options| options.get("commit"));
        let commit = match commit.map(Option::<Commit>::deserialize) {
            Some(Ok(Some(commit))) => self.quote(first, &commit.to_string()),
            Some(Ok(None)) => "not known, because the tool was not built in a git checkout".into(),
            _ => NOT_IN_LOG.into(),
        };
        let began = self.run.progress.began.clone();
        let began = began.as_ref();
        let all = [
            ("Tool", tool),
            ("Git commit of the tool", commit),
            ("Specification", or_not(version("specification"))),
            ("Z3", or_not(version("z3"))),
            ("Model", or_not(began.map(|began| &*began.model))),
            (
                "Effort",
                or_not(began.and_then(|began| began.effort.as_deref())),
            ),
            ("Claude Code", or_not(began.map(|began| &*began.version))),
        ];
        for (what, value) in all {
            self.say(&format!("- {what}: {value}"));
        }
        if let Some(Event::Optimizes(start)) = self.lines.first().map(|line| &line.event) {
            if let Some(again) = &start.searched_again {
                let summary = self.quote(0, &again.summary(&start.run));
                self.say(&format!("- {summary}"));
            }
            self.say(&format!("- {}", start.about_shares()));
            self.say(&format!(
                "- Limits: {} seconds for each way to prove a rule, {} seconds for a question \
                 about the work list",
                start.proof_seconds, start.question_seconds
            ));
            self.say(
                "- **This is an optimization, and the breakdown cannot count its submissions yet.** \
                 So the numbers of submissions and the states of entries below say nothing",
            );
        }
        for line in self.lines {
            let (what, proof, question) = match &line.event {
                Event::Started {
                    proof_seconds,
                    question_seconds,
                    ..
                } => ("Limits", proof_seconds, question_seconds),
                Event::Continued {
                    proof_seconds,
                    question_seconds,
                    ..
                } => ("Limits after continuing", proof_seconds, question_seconds),
                _ => continue,
            };
            self.say(&format!(
                "- {what}: {proof} seconds for each way to prove a rule, {question} seconds for a \
                 question about the work list"
            ));
        }
        if self.starts.is_empty() {
            self.say("- Other settings: the log does not have them");
        }
        // Each one that is new or has changed, such as another version of the tool.
        let mut known = BTreeMap::new();
        for (index, (line, options)) in self.starts.clone().into_iter().enumerate() {
            for (name, value) in options.as_object().into_iter().flatten() {
                let old = known.insert(name, value);
                let is_named = index == 0 && ["versions", "commit", "effort"].contains(&&**name);
                if old == Some(value) || is_named {
                    continue;
                }
                let value = self.quote(line, &value.to_string());
                let when = match index {
                    0 => String::new(),
                    _ => format!(", from line {} of the log", line + 1),
                };
                self.say(&format!("- `{name}`{when}: {value}"));
            }
        }
    }

    fn result(&mut self) {
        self.title("Result");
        let run = self.run;
        let end = match run.end {
            End::Finished => match run.progress.finishing {
                Some(true) => "The run ended because its budget was used up.".into(),
                Some(false) if run.progress.rounds.is_empty() => {
                    "The run ended. No entry was left for agents.".into()
                }
                Some(false) => "The run ended. Agents worked on all entries.".into(),
                None => "The run ended.".into(),
            },
            End::Contradicted(line, why) => format!(
                "**The run stopped for good because of a mistake in the tool:** {}",
                self.quote(line, why)
            ),
            End::WrongProgram(line, program) => format!(
                "**A compiled program gave a wrong result, so the run stopped: {}.** All of its \
                 rules are proved, so the tool has a mistake. The reason is in the log.",
                self.quote(line, program)
            ),
            _ if run.progress.budget_stopped => {
                "The run stopped because its budget was used up. It can go on with a larger one."
                    .into()
            }
            End::Stopped(line, why) => format!(
                "The run stopped before its end, and can go on: {}",
                self.quote(line, why)
            ),
            End::Unknown => "The log does not say that the run ended. It was killed, or still \
                             goes on."
                .into(),
        };
        self.say(&end);
        self.say(&format!(
            "\nTimes that it was continued: {}.\n",
            run.parts.len() - 1 - run.better.len()
        ));
        let required = run.entries.iter().filter(|entry| entry.is_required);
        let optional = run.entries.iter().filter(|entry| !entry.is_required);
        for (what, entries) in [
            ("Required", required.collect::<Vec<_>>()),
            ("Optional", optional.collect()),
        ] {
            let mut states = BTreeMap::<&str, usize>::new();
            for entry in &entries {
                *states.entry(self.state(entry)).or_default() += 1;
            }
            let states = states
                .iter()
                .map(|(state, count)| format!("{count} {state}"));
            let states: Vec<_> = states.collect();
            self.say(&format!(
                "- {what} entries: {} ({})",
                entries.len(),
                states.join(", ")
            ));
        }
        let added: usize = run.calls.values().map(|called| called.added).sum();
        let submissions = run.submissions().count();
        let accepted = run.submissions().filter(|(_, called)| called.is_changed);
        let better: usize = run.better.values().map(|better| better.left).sum();
        self.say(&format!(
            "- Submissions: {submissions}, and {} of them were accepted. Together they added {added} \
             rules, and {} are left at the end",
            accepted.count(),
            self.rules.len() - run.search.left - better
        ));
        let combines = self.rules.iter().filter(|rule| rule.is_combine()).count();
        if combines > 0 {
            self.say(&format!(
                "- `combine` rules at the end: {combines}. They change operations before \
                 instructions are chosen, so the tables below leave them out"
            ));
        }
        let names = run.helped.iter();
        let helped = names.filter(|name| self.rules.iter().any(|rule| rule.name == ***name));
        self.say(&format!(
            "- Rules at the end that needed the proof helper: {}",
            helped.count()
        ));
    }

    /// Its rules are never counted as those of agents.
    fn search(&mut self) {
        let search = &self.run.search;
        let Some((line, searched)) = search.searched.last() else {
            let began = self.run.progress.began.as_ref();
            if began.is_some_and(|began| !began.search) {
                self.title("The search without an LLM");
                self.say("This run is without the search. So agents started without any rules.");
            }
            return;
        };
        let has_states = search.checked.last();
        let has_states = has_states.is_some_and(|(_, checked)| checked.states.is_some());
        self.title("The search without an LLM");
        let one = searched.operations;
        self.say(&format!(
            "- It found {} rules for {} patterns with one operation. Candidates without an answer: \
             {}",
            one.proved, one.patterns, one.undecided
        ));
        self.say(&match searched.larger {
            Some(larger) => format!(
                "- It found {} rules for {} larger patterns. Candidates without an answer: {}",
                larger.proved, larger.patterns, larger.undecided
            ),
            None => "- The log is too old to say how many rules for larger patterns it found. The \
                     run did not take them"
                .into(),
        });
        self.say(&format!(
            "- It added {} rules to the run, and {} are left at the end. No other number of \
             accepted rules has them",
            search.added.len(),
            search.left
        ));
        if !search.added.is_empty() && !has_states {
            self.say(
                "- The log is too old to say which entries they cover. So the state of an entry is only \
                 known if a later change of an agent changed it",
            );
        }
        let versions = &searched.versions;
        let specification = versions.specification.as_deref();
        let specification = specification.map_or("not known".into(), |s| self.quote(*line, s));
        self.say(&format!(
            "- Versions: specification {specification}, tool {}, Z3 {}",
            self.quote(*line, &versions.tool),
            self.quote(*line, &versions.z3)
        ));
        let time = searched.milliseconds.map_or("not known".into(), seconds);
        let for_a_pattern = searched.pattern_limit_seconds;
        let for_a_pattern =
            for_a_pattern.map(|limit| format!(", and {limit} for all proofs of one pattern"));
        self.say(&format!(
            "- Time: {time}, with a limit of {} seconds for each candidate{}",
            searched.limit_seconds,
            for_a_pattern.unwrap_or_default()
        ));
        let Some((line, checked)) = search.checked.last() else {
            return self.say("- Its rules were not checked before the log ended");
        };
        self.say(&format!(
            "- Time for proving its rules again and choosing them: {}, with a limit of {} seconds \
             for each proof",
            seconds(checked.milliseconds),
            checked.proof_seconds
        ));
        self.say(&format!(
            "- Rules that it found and left out: {}",
            checked.left_out.len()
        ));
        for left_out in &checked.left_out {
            let rule = self.quote(*line, &left_out.rule);
            let reason = self.quote(*line, &left_out.reason);
            self.say(&format!("  - {rule}: {reason}"));
        }
        if !search.is_taken {
            self.say(
                "- The log ends before the run took its rules. So whoever continues it can still \
                 choose what happens with those for larger patterns",
            );
        } else if checked.larger_left_out > 0 {
            self.say(&format!(
                "- Rules for larger patterns that whoever ran it chose to leave out: {}",
                checked.larger_left_out
            ));
        }
    }

    /// Nor are these.
    fn better_rules(&mut self) {
        let run = self.run;
        let taken = run.better.iter().filter(|(_, better)| better.is_taken);
        for (line, Better { rules, left, .. }) in taken {
            self.title("Better rules of a later search without an LLM");
            self.say(&format!(
                "- After the run had ended, its part {} replaced {} rules with better ones of the \
                 search {}, and {left} of these are left at the end. No other number of accepted \
                 rules has them",
                self.quote(*line, &rules.part),
                rules.replaced.len(),
                self.quote(*line, &rules.search)
            ));
            if let Some(again) = &rules.searched_again {
                self.say(&format!(
                    "- The prover refused the rule {} then. The run has {} instead, from a search \
                     for the same pattern",
                    self.quote(*line, &again.old_name),
                    self.quote(*line, &again.new_name)
                ));
            }
            self.say(&format!(
                "- Rules that the compiler never used any more afterwards: {}",
                rules.never_used.len()
            ));
            for warning in &rules.never_used {
                self.say(&format!("  - {}", self.quote(*line, warning)));
            }
        }
    }

    fn state(&self, entry: &Entry) -> &'a str {
        let state = self.run.states[&*entry.name].as_deref();
        state.unwrap_or("not known, because the log does not say what a change did")
    }

    fn budget(&mut self) {
        self.title("Budget and tokens");
        let progress = &self.run.progress;
        if progress.began.is_none() {
            return self.say("The log has no agents and no budget.");
        }
        match progress.budget {
            Some(budget) => self.say(&format!("- Budget: {budget} weighted tokens")),
            None => self.say("- Budget: the log does not say"),
        }
        for (before, after) in &progress.budget_raises {
            self.say(&format!(
                "- The designer raised it from {before} to {after}"
            ));
        }
        let tokens = progress.tokens(|_| true);
        self.say(&format!("- {}", kinds(tokens)));
        if progress.wrong_ends > 0 {
            self.say(&format!(
                "- Processes whose last message had impossible numbers of tokens: {}. Only their \
                 answers and the estimates for summaries count, so other helper requests can be \
                 missing",
                progress.wrong_ends
            ));
        }
        if progress.uncertain_ends > 0 {
            self.say(&format!("- {}", uncertain_ends(progress.uncertain_ends)));
        }
        self.say(&format!(
            "- Waits of more than 5 minutes: {}",
            progress.waits.count
        ));
        let Some(weights) = self.weights else {
            return self
                .say("- Weighted tokens: not known, because the log does not have the weights");
        };
        let spent = weights.of(tokens);
        let share = progress.budget.map(|budget| 100.0 * spent / budget);
        let share = share.map_or(String::new(), |share| {
            format!(", {share:.1}% of the budget")
        });
        self.say(&format!("- Used: {spent:.0} weighted tokens{share}"));
        let price = self
            .settings()
            .and_then(|o| o["dollars_for_a_million"].as_f64());
        if let Some(price) = price {
            let dollars = spent / 1e6 * price;
            self.say(&format!("- At API prices: {dollars:.4} dollars"));
        }
        self.say(&format!(
            "- With a cache of 1 hour: {:.0} weighted tokens",
            weights.of(progress.tokens_with_one_hour())
        ));
        let second = progress.second_attempts(&weights, |name| self.run.is_covered(name));
        self.say(&format!("- {second}"));
        let added: usize = self.run.calls.values().map(|called| called.added).sum();
        match spent > 0.0 {
            true => self.say(&format!(
                "- Accepted rules for each million weighted tokens: {:.1}",
                added as f64 / (spent / 1e6)
            )),
            false => self.say("- Accepted rules for each million weighted tokens: none were used"),
        }
    }

    fn time(&mut self) {
        self.title("Time");
        let run = self.run;
        let parts = run
            .parts
            .iter()
            .map(|(first, last)| last.saturating_sub(*first));
        let worked: u64 = parts.sum();
        let all = run.parts.last().unwrap().1.saturating_sub(run.parts[0].0);
        self.say(&format!(
            "- From the first to the last line: {}",
            seconds(all)
        ));
        self.say(&format!(
            "- Without the time between a stop and continuing: {}. The proofs that are repeated \
             before a run continues count as such time",
            seconds(worked)
        ));
        self.say(&format!(
            "- Waiting for a rate limit: {}",
            seconds(run.paused)
        ));
    }

    /// The tokens of the agents that only had entries of this row, and of those that had
    /// others too. The log has tokens for each agent, and not for each entry.
    fn cost(&self, entries: &[&Entry]) -> String {
        let Some(weights) = self.weights else {
            return NOT_IN_LOG.into();
        };
        let progress = &self.run.progress;
        let is_here = |name: &String| entries.iter().any(|entry| entry.name == *name);
        let of = |place: Place| progress.rounds.get(place.0)?.get(place.1);
        let cost = |tokens: Tokens| format!("{:.0}", weights.of(tokens));
        let only = progress.tokens(|place| of(place).is_some_and(|all| all.iter().all(is_here)));
        let some = progress.tokens(|place| of(place).is_some_and(|all| all.iter().any(is_here)));
        let shared = some.zip(only, u64::saturating_sub);
        match shared == Tokens::default() {
            true => cost(only),
            false => format!("{}, and {} together with others", cost(only), cost(shared)),
        }
    }

    fn table(&mut self, title: &str, rows: Vec<Row>) {
        self.say(&format!(
            "\n### {title}\n\n\
             | | Required, covered | Optional, covered | Given to agents | Submissions | Weighted \
             tokens of their agents |\n|---|---|---|---|---|---|"
        ));
        let given: BTreeSet<_> = self
            .run
            .progress
            .rounds
            .iter()
            .flatten()
            .flatten()
            .collect();
        for Row { name, entries } in rows {
            let covered = |is_required| {
                let entries = entries.iter().filter(|e| e.is_required == is_required);
                let all: Vec<_> = entries.collect();
                let covered = all.iter().filter(|entry| self.run.is_covered(&entry.name));
                let unknown = all.iter().filter(|e| self.run.states[&*e.name].is_none());
                let unknown = match unknown.count() {
                    0 => String::new(),
                    count => format!(", {count} not known"),
                };
                format!("{} of {}{unknown}", covered.count(), all.len())
            };
            let submissions = self.run.submissions().filter(|(_, called)| {
                let names = called.entries();
                entries.iter().any(|entry| names.contains(&*entry.name))
            });
            let line = format!(
                "| {name} | {} | {} | {} | {} | {} |",
                covered(true),
                covered(false),
                entries.iter().filter(|e| given.contains(&e.name)).count(),
                submissions.count(),
                self.cost(&entries)
            );
            self.say(&line);
        }
    }

    fn groups(&mut self) {
        self.title("Entries by group");
        self.say(
            "A submission with rules for several rows counts in each of them. The log does not say \
             for which operations the ISA has no instruction, so there is no row for them.",
        );
        let entries = &self.run.entries;
        let mut kinds = BTreeMap::<Group, Vec<&Entry>>::new();
        let mut lengths = BTreeMap::<(bool, Option<usize>), Vec<&Entry>>::new();
        for entry in *entries {
            kinds.entry(Group::of(entry)).or_default().push(entry);
            let known = self
                .rules
                .iter()
                .chain(self.hand_written.unwrap_or_default());
            let known: Vec<_> = known.filter(|rule| solves(rule, entry)).collect();
            let shortest = known.iter().filter_map(|rule| length(rule)).min();
            let key = (known.is_empty(), shortest);
            lengths.entry(key).or_default().push(entry);
        }
        let kinds = kinds.into_iter().map(|(group, entries)| Row {
            name: group.name().into(),
            entries,
        });
        self.table("By kind", kinds.collect());
        let row = |is_required, name: &str| Row {
            name: name.into(),
            entries: entries
                .iter()
                .filter(|entry| entry.is_required == is_required)
                .collect(),
        };
        self.table(
            "Required and optional",
            vec![row(true, "required"), row(false, "optional")],
        );
        let lengths = lengths
            .into_iter()
            .map(|((is_unknown, length), entries)| Row {
                name: match (is_unknown, length) {
                    (true, _) => "no known rule".into(),
                    (_, None) => "only rewrites".into(),
                    (_, Some(1)) => "1 instruction".into(),
                    (_, Some(length)) => format!("{length} instructions"),
                },
                entries,
            });
        self.table("By the shortest known rule", lengths.collect());
        let known = match self.hand_written {
            Some(_) => "the rules of this run and the hand-written ones",
            None => "only the rules of this run, because no hand-written ones were given",
        };
        let search = match self.run.search.added.is_empty() {
            true => "",
            false => " Those of the search without an LLM count too.",
        };
        self.say(&format!(
            "\nKnown are {known}.{search} The shortest rule for an entry can be one that only works for \
             some numbers."
        ));
        let is_strange = |entry: &&Entry| {
            self.run.is_covered(&entry.name) && !self.rules.iter().any(|rule| solves(rule, entry))
        };
        let strange = entries.iter().filter(is_strange);
        let strange: Vec<_> = strange.map(|entry| cell(&entry.name)).collect();
        if !strange.is_empty() {
            self.say(&format!(
                "\nCovered without a rule of their own, because rules for other entries do it \
                 together: {}.",
                strange.join(", ")
            ));
        }
    }

    fn entries(&mut self) {
        self.title("All entries");
        self.say(
            "The lengths are the numbers of instructions of each rule for the entry. A rewrite has \
             none. A comparison such as `gtu` also has the rules for the same one with swapped \
             operands, `ltu`, because the compiler uses them for both. So it can be covered \
             without a submission of its own.\n",
        );
        self.say(
            "| Entry | Kind | Required | State | Submissions | Refused | Lengths | Hand-written \
             |\n|---|---|---|---|---|---|---|---|",
        );
        for entry in self.run.entries {
            let is_here = |called: &&Called| called.entries().contains(&*entry.name);
            let submissions = self.run.submissions().map(|(_, called)| called);
            let submissions: Vec<_> = submissions.filter(is_here).collect();
            let refused = submissions
                .iter()
                .filter(|called| !called.refused.is_empty());
            let line = format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} |",
                cell(&entry.name),
                kind(entry),
                if entry.is_required { "yes" } else { "no" },
                self.state(entry),
                submissions.len(),
                refused.count(),
                lengths(entry, self.rules),
                self.hand_written
                    .map_or("not given".into(), |rules| lengths(entry, rules)),
            );
            self.say(&line);
        }
        let unread = self.run.submissions();
        let unread = unread.filter(|(_, called)| called.rules.is_empty()).count();
        if unread > 0 {
            self.say(&format!(
                "\nSubmissions in no row, because nobody can read their rules: {unread}."
            ));
        }
    }

    fn refusals(&mut self) {
        self.title("Refused changes by reason");
        let refusals = self.run.refusals();
        self.say(&format!(
            "Calls of `submit_rule` or `remove_rule` that changed nothing: {}. One can have several \
             reasons.",
            refusals.len()
        ));
        let mut reasons = BTreeMap::<Reason, Vec<_>>::new();
        for refusal in &refusals {
            for reason in refusal.reasons {
                reasons.entry(*reason).or_default().push(refusal);
            }
        }
        if !reasons.is_empty() {
            self.say("\n| Reason | Calls | Lines of the log | First answer |\n|---|---|---|---|");
        }
        for (reason, refusals) in reasons {
            let numbers = refusals
                .iter()
                .map(|refusal| (refusal.line + 1).to_string());
            let numbers: Vec<_> = numbers.collect();
            let line = format!(
                "| `{}` | {} | {} | {} |",
                word(&reason),
                refusals.len(),
                numbers.join(", "),
                self.quote(refusals[0].line, &refusals[0].answer)
            );
            self.say(&line);
        }
    }

    fn proofs(&mut self) {
        self.title("Proofs without an answer");
        let run = self.run;
        self.say(&format!(
            "{} of {} proofs, also of `check` and those that were repeated. Questions whether a \
             result may be in the stack pointer without an answer in time: {}. The log has no \
             tokens for a single proof, and does not say which steps or facts a proof used.",
            run.unknown_proofs.len(),
            run.proofs,
            run.late_questions
        ));
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for proof in &run.unknown_proofs {
            groups.entry(&proof.entries).or_default().push(proof);
        }
        if !groups.is_empty() {
            self.say("\n| Entries | Attempts | Time | First reason |\n|---|---|---|---|");
        }
        for (entries, proofs) in groups {
            let names: Vec<_> = entries.iter().map(|name| cell(name)).collect();
            let names = match names.is_empty() {
                true => "for no entry".into(),
                false => names.join(", "),
            };
            let time = proofs.iter().map(|proof| proof.milliseconds).sum();
            let line = format!(
                "| {names} | {} | {} | {} |",
                proofs.len(),
                seconds(time),
                self.quote(proofs[0].line, proofs[0].reason)
            );
            self.say(&line);
        }
    }

    fn given_up(&mut self) {
        self.title("Entries that agents gave up, and that are open or not known");
        let run = self.run;
        for (title, is_limit) in [
            ("Because of the limit for new values in stack frames", true),
            ("For another reason", false),
        ] {
            let wanted = |kind| (kind == ProblemKind::TooManyValues) == is_limit;
            let reports = run.given_up(wanted);
            self.say(&format!("{title}: {}", reports.len()));
            for report in reports {
                let entry = report.arguments.entry.as_deref().unwrap_or_default();
                let text = self.quote(report.line, &report.arguments.text);
                let is_unknown = run.states.get(entry).is_some_and(Option::is_none);
                let unknown = if is_unknown { " (state not known)" } else { "" };
                self.say(&format!("- {}{unknown}: {text}", cell(entry)));
            }
            self.say("");
        }
    }

    fn reports(&mut self) {
        self.title("Reports from agents");
        let run = self.run;
        self.say(&format!(
            "Reports: {}. Those with the same words are together. Grouping others, and counting \
             which missing features would have helped, needs somebody who reads them.\n",
            run.reports.len()
        ));
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for report in &run.reports {
            let kind = word(&report.arguments.kind);
            let key = (kind, &report.arguments.entry, &report.arguments.text);
            groups.entry(key).or_default().push(report);
        }
        for ((kind, entry, text), reports) in groups {
            let agents: BTreeSet<_> = reports.iter().map(|report| report.agent).collect();
            let agents: Vec<_> = agents.into_iter().collect();
            let entry = entry.iter().map(|entry| format!(", {}", cell(entry)));
            let line = format!(
                "- `{kind}`{} ({}): {}",
                entry.collect::<String>(),
                agents.join(", "),
                self.quote(reports[0].line, text)
            );
            self.say(&line);
        }
    }

    /// What went wrong with agents, and not with rules.
    fn failures(&mut self) {
        self.title("Agents");
        let mut groups = BTreeMap::<(&str, &str), (usize, u64)>::new();
        let mut agents = 0;
        for line in self.lines {
            let Event::Runner(event) = &line.event else {
                continue;
            };
            let what = match event {
                RunnerEvent::Agent { .. } => {
                    agents += 1;
                    continue;
                }
                RunnerEvent::GroupEnded { reason, .. } => ("A group ended", &**reason),
                RunnerEvent::Failed { reason, .. } => ("An agent failed", &**reason),
                RunnerEvent::Lost { reason, .. } => ("A session was lost", &**reason),
                RunnerEvent::Stopped { reason } => ("All agents stopped", &**reason),
                RunnerEvent::Replaced { .. } => {
                    ("An agent was replaced", "its conversation was too long")
                }
                _ => continue,
            };
            groups.entry(what).or_insert((0, line.number)).0 += 1;
        }
        self.say(&format!("Agents that started: {agents}.\n"));
        for ((what, reason), (count, line)) in groups {
            let reason = self.quote(line, reason);
            self.say(&format!("- {what}, {count} times: {reason}"));
        }
        let mut tools = BTreeMap::<&str, usize>::new();
        for called in self.run.calls.values() {
            *tools.entry(called.call.tool()).or_default() += 1;
        }
        let tools = tools
            .iter()
            .map(|(tool, count)| format!("`{tool}` {count}"));
        let tools: Vec<_> = tools.collect();
        self.say(&format!("- Calls: {}", tools.join(", ")));
        let is_open = |called: &&Called| called.answer.is_none();
        let open = self.run.calls.values().filter(is_open).count();
        self.say(&format!(
            "- Calls that nobody could read, or that were over a limit: {}. Calls without an \
             answer: {open}",
            self.run.not_read.len()
        ));
        let failures = &self.run.compiler_failures;
        if let Some((line, why)) = failures.first() {
            let why = self.quote(*line, why);
            self.say(&format!(
                "- `compile` or a measurement failed {} times without a mistake of an agent. The \
                 first time: {why}",
                failures.len()
            ));
        }
        for (program, line) in &self.run.stopped_programs {
            let program = self.quote(*line, program);
            self.say(&format!(
                "- **`compile` stopped a program at its limit of instructions: {program}.** So \
                 nobody compared its output. It may be slow, or never end because of a mistake \
                 in the tool"
            ));
        }
    }
}

/// Whether the compiler can use the rule for this entry. A rule for `ltu` also covers `gtu`,
/// which is the same with its operands swapped, although nobody submitted a rule for it.
fn solves(rule: &Rule, entry: &Entry) -> bool {
    let operation = entry.operation();
    is_for(entry, rule)
        || !rule.is_combine()
            && matches!(operation, Operation::Compare(_))
            && rule.serves(operation)
}

/// The lengths of all rules for an entry, each once.
fn lengths(entry: &Entry, rules: &[Rule]) -> String {
    let rules: Vec<_> = rules.iter().filter(|rule| solves(rule, entry)).collect();
    let lengths: BTreeSet<_> = rules.iter().map(|rule| length(rule)).collect();
    let lengths = lengths
        .into_iter()
        .map(|length| length.map_or("rewrite".into(), |length| length.to_string()));
    match rules.is_empty() {
        true => "no rule".into(),
        false => lengths.collect::<Vec<_>>().join(", "),
    }
}

fn seconds(milliseconds: u64) -> String {
    format!("{:.1} s", milliseconds as f64 / 1000.0)
}

/// So that a text cannot end a cell of a table.
fn cell(text: &str) -> String {
    text.replace('|', "\\|")
}
