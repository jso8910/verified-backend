//! What the search of a run did, for a person. It has times and limits, so no agent may
//! see it.
use std::{collections::BTreeMap, fmt::Write};

use rules::{
    stack_pointer::StackPointer,
    work_list::{Entry, Search, SearchState, State as EntryState},
};
use search::{Found, SHAPE_LIMIT, TRIED, Undecided};

use super::Run;
use crate::{Group, log::LeftOut, proved::View};

impl Run<'_> {
    /// The report of a run whose search is complete.
    pub fn search_report(&self) -> Result<String, String> {
        let state = self.state()?;
        let progress = &state.own.search;
        let (Some((line, searched)), Some(checked)) = (&progress.searched, &progress.checked)
        else {
            return Err("the search of this run is not complete".into());
        };
        let mut text = String::new();
        let mut say = |line: &str| {
            text += line;
            text.push('\n');
        };
        let versions = &searched.versions;
        let specification = versions.specification.as_deref();
        say(&format!(
            "The search of the run {} for {}.",
            self.name, self.model.machine.name
        ));
        say(&format!(
            "Only {TRIED} were tried. So an open entry does not mean that nothing can do it."
        ));
        say(&format!(
            "Versions: isa-spec {}, search {}, Z3 {}.",
            specification.unwrap_or("unknown, from a folder"),
            versions.tool,
            versions.z3
        ));
        let pattern = searched.pattern_limit_seconds;
        let pattern =
            pattern.map(|limit| format!(", {limit} seconds for all proofs of one pattern"));
        say(&format!(
            "Limits: {} seconds for each candidate of the search{}, {} seconds for looking for the \
             sequences for all patterns of one shape, and {} seconds for each proof of a rule \
             that it found.",
            searched.limit_seconds,
            pattern.unwrap_or_default(),
            SHAPE_LIMIT.as_secs(),
            checked.proof_seconds
        ));
        let time = |milliseconds: u64| format!("{:.1} s", milliseconds as f64 / 1000.0);
        say(&format!(
            "Times: {} for the search, {} for the proofs and the choice of its rules. If the run \
             was stopped, only the last attempt of each counts.",
            searched.milliseconds.map_or("unknown".into(), time),
            time(checked.milliseconds)
        ));
        let views = state.rules.views();
        let taken: Vec<_> = views.filter(|view| view.number == *line).collect();
        let one = searched.operations;
        say(&format!(
            "Rules for one operation: {} found for {} patterns. {} candidates were not decided.",
            one.proved, one.patterns, one.undecided
        ));
        say(&match searched.larger {
            Some(larger) => format!(
                "Rules for larger patterns, only looked for with one instruction: {} found for {} \
                 patterns. {} candidates were not decided.",
                larger.proved, larger.patterns, larger.undecided
            ),
            None => "Rules for larger patterns: not known, because the log is too old. At that \
                     time, a run did not take them."
                .into(),
        });
        say(&format!(
            "Of all these rules, {} were taken and {} left out.",
            taken.len(),
            checked.left_out.len()
        ));
        if checked.larger_left_out > 0 {
            say(&format!(
                "Besides, all {} rules for larger patterns were left out, because whoever ran this \
                 chose that.",
                checked.larger_left_out
            ));
        }
        let is_late = |view: &&View| view.rule.moves_sp == Some(StackPointer::Unknown);
        say(&format!(
            "The solver had no answer in time whether the results of {} of the taken rules may be \
             in the stack pointer. The compiler never puts them there.",
            taken.iter().filter(is_late).count()
        ));

        let entries = &state.own.list.entries;
        // Covered and all, for required and for optional entries.
        let mut groups = BTreeMap::<Group, [[usize; 2]; 2]>::new();
        for entry in entries {
            let counts = &mut groups.entry(Group::of(entry)).or_default();
            let [covered, all] = &mut counts[usize::from(!entry.is_required)];
            *covered += usize::from(entry.state == EntryState::Covered);
            *all += 1;
        }
        say("\nCovered entries:");
        for (group, [required, optional]) in &groups {
            let of = |[covered, all]: &[usize; 2]| format!("{covered} of {all}");
            say(&format!(
                "- {}: {} required, {} optional",
                group.name(),
                of(required),
                of(optional)
            ));
        }
        let mut open: Vec<_> = entries
            .iter()
            .filter(|entry| entry.state != EntryState::Covered)
            .collect();
        // Those that make the compiler fail come first.
        open.sort_by_key(|entry| !entry.is_error());
        let found = self.harness.searches.get().map(|usable| &usable.found);
        let open = open.into_iter().map(|entry| describe(entry, found));
        list(&mut say, "Open entries:", open);
        let rules = checked.left_out.iter();
        let rules = rules.map(|LeftOut { rule, reason }| with_reason(rule, reason));
        list(&mut say, "Found, but left out:", rules);
        match self.harness.searches.get() {
            Some(usable) => {
                let found = &usable.found;
                let all = found.compared.iter().chain(&found.larger);
                let undecided = all.flat_map(|compared| &compared.undecided);
                let undecided =
                    undecided.map(|Undecided { rule, reason }| with_reason(rule, reason));
                list(&mut say, "Not decided:", undecided);
                list(&mut say, "Not compared:", found.gaps().into_iter());
                let title = "Larger patterns with a proved rule:";
                list(&mut say, title, found.larger_patterns().into_iter());
                let unread = found.unread_by_reason().into_iter();
                list(&mut say, "Instructions without a larger pattern:", unread);
            }
            None => say(
                "\nThe saved result of the search is missing, damaged, changed or of another version. So \
                 this report cannot say what it found for the open entries, which candidates were \
                 not decided, not compared or not read, and which larger patterns there are.",
            ),
        }
        Ok(text)
    }
}

/// An open entry, and what the search says about it. `found` is `None` if its result is
/// missing.
fn describe(entry: &Entry, found: Option<&Found>) -> String {
    let kind = match entry.is_required {
        true => "required",
        false => "optional",
    };
    let state = match entry.state {
        EntryState::Covered => "covered",
        EntryState::Open => "open",
        EntryState::Undecided => "the tool cannot say whether it is covered",
        EntryState::Broken => "broken",
    };
    let mut text = format!("{} ({kind}, {state})", entry.name);
    if let Some(problem) = &entry.problem {
        write!(text, ": {problem}").expect("writing to a string");
    }
    let Some(search) = &entry.search else {
        return text;
    };
    let Search {
        state,
        instructions,
        only_with_numbers,
        undecided,
        undecided_with_numbers,
    } = search;
    text += match state {
        SearchState::NotSearched => ". Not searched",
        SearchState::Found => ". The search found rules for it",
        SearchState::NothingFits => ". Nothing that was tried fits",
        // Then candidates were left out without being compared.
        SearchState::Undecided if undecided.is_empty() => {
            ". Nothing that was compared fits, but not everything was compared"
        }
        SearchState::Undecided => ". The search did not decide about some candidates",
    };
    let not_searched = found.map(|found| found.not_searched_for(&entry.served_by));
    if let Some(forms) = not_searched.filter(|forms| !forms.is_empty()) {
        let forms = forms.join(", ");
        write!(text, "; the time was over for {forms}").expect("writing to a string");
    }
    for (what, names) in [
        ("found", instructions),
        ("only for certain numbers", only_with_numbers),
        ("not decided", undecided),
        ("not decided for certain numbers", undecided_with_numbers),
    ] {
        if !names.is_empty() {
            write!(text, "; {what}: {}", names.join(", ")).expect("writing to a string");
        }
    }
    text
}

fn with_reason(rule: &str, reason: &str) -> String {
    let lines = rule.trim_end().lines();
    let rule: String = lines.map(|line| format!("\n    {line}")).collect();
    format!("{}{rule}", reason.replace('\n', " "))
}

fn list(say: &mut impl FnMut(&str), title: &str, lines: impl Iterator<Item = String>) {
    let lines: Vec<_> = lines.map(|line| format!("- {line}")).collect();
    match lines.is_empty() {
        true => say(&format!("\n{title} none")),
        false => say(&format!("\n{title}\n{}", lines.join("\n"))),
    }
}
