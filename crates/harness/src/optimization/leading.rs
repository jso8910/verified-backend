//! What the orchestrator and the agent of the final report do, and what the runner needs for
//! it. The orchestrator starts no agent itself: the log says for which areas it wants one, and
//! the runner looks there. So nothing is lost if the program stops in between.
use std::{collections::BTreeSet, time::Duration};

use super::{Item, Optimization, Question, Work, quoted};
use crate::{
    areas::{Area, Areas},
    log::{OptimizationEvent as Happened, RoundEndedBy, RunnerEvent},
    measuring,
    shared::{first_part, fitting_beside},
    texts::{answer as text, fill},
    tools::{
        Answer, AreaState, ChangeAreasArguments, Choice, DecideArguments, Done, EndRunArguments,
        EndedRound, LeaderNews, OverviewArguments, ReportArguments, ReportOf, RunOverview,
        StartAgentArguments, SubmissionLine, SubmissionOf, WriteReportArguments,
    },
};

/// How long `wait_for_news` waits without news. It also returns when nobody works any more, and
/// when the run stops (Q461).
const NEWS_WAIT: Duration = Duration::from_secs(365 * 24 * 60 * 60);

/// Why an area has ended, if its agents have used up its limit. The runner writes this into
/// [`RunnerEvent::GroupEnded`].
pub const LIMIT_USED: &str = "the token limit is used up";

/// What the orchestrator may do. These are settings of the run, and none has a default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leading {
    pub rounds: usize,
    pub agents_in_a_round: usize,
    /// The limit of every area, in weighted tokens.
    pub limit: u64,
}

/// What the runner knows and the log does not. It is under a lock of its own, and nobody who
/// holds it takes another one.
#[derive(Default)]
pub(super) struct Outside {
    leading: Option<Leading>,
    used_percent: u64,
    has_enough_for_a_round: bool,
    pub(super) is_stopping: bool,
}

impl Outside {
    /// How many rounds can come after this many. None if too little of the budget is left.
    fn rounds_left(&self, begun: usize) -> usize {
        let all = self.leading.map_or(0, |leading| leading.rounds);
        match self.has_enough_for_a_round {
            true => all.saturating_sub(begun),
            false => 0,
        }
    }

    /// Whether the run would end early (Q647). Exactly half of the budget is not more than half.
    fn is_early(&self, begun: usize) -> bool {
        self.rounds_left(begun) > 0 && self.used_percent < 50
    }
}

/// An area for which the orchestrator wanted an agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub area: Area,
    pub limit: u64,
    /// Counts from 0.
    pub round: usize,
    /// Why no agent works on it any more.
    pub has_ended: Option<String>,
}

/// Who works on something, and whether somebody else did before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worker {
    pub agent: String,
    pub has_taken_over: bool,
}

/// What an agent works on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job<'a> {
    Area(&'a str),
    Orchestrator,
    Report,
}

/// What follows from the log about it.
#[derive(Default)]
pub(super) struct Lead {
    /// In the order of the log. Their names are all different.
    wanted: Vec<Wanted>,
    /// The places of the runner that belong to them.
    places: Vec<((usize, usize), String)>,
    /// The places of the runner for an orchestrator.
    outside: Vec<(usize, usize)>,
    /// One of them has ended, so no other orchestrator comes.
    is_abandoned: bool,
    /// The rounds that have ended.
    rounds: usize,
    /// The last time that the tool did not want to end the run yet.
    end_refused: Option<EndRefused>,
    /// The note, if the run has ended.
    ended: Option<String>,
    reports: Vec<ReportOf>,
    /// The final report.
    report: Option<String>,
}

struct EndRefused {
    line: u64,
    agent: String,
    /// The agent has made another call since then, or ended its turn by itself.
    has_arrived: bool,
}

impl Lead {
    /// Whether the orchestrator works no more, although agents still can.
    pub(super) fn is_abandoned(&self) -> bool {
        self.is_abandoned
    }

    /// The areas of this round that still need an agent, or have one.
    fn working(&self) -> Vec<String> {
        let working = self.wanted.iter().filter(|area| area.has_ended.is_none());
        working.map(|wanted| wanted.area.name.clone()).collect()
    }

    fn started(&self) -> usize {
        let in_round = |wanted: &&Wanted| wanted.round == self.rounds;
        self.wanted.iter().filter(in_round).count()
    }

    /// The rounds that have ended, and the one of now if an agent has started in it.
    fn begun(&self) -> usize {
        self.rounds + usize::from(self.started() > 0)
    }

    /// The agent makes another call or ends its turn, so it has the answers before that.
    pub(super) fn arrived(&mut self, agent: &str) {
        if let Some(refused) = self.end_refused.as_mut()
            && refused.agent == agent
        {
            refused.has_arrived = true;
        }
    }

    /// Whether this agent was refused the end of the run, and perhaps has not read it.
    pub(super) fn is_refusal_unheard(&self, agent: &str) -> bool {
        let refused = self.end_refused.as_ref();
        refused.is_some_and(|refused| refused.agent == agent && !refused.has_arrived)
    }

    /// No answer arrives at this agent any more. If nobody has read the refusal, it comes again.
    fn stopped(&mut self, agent: &str) {
        if self.is_refusal_unheard(agent) {
            self.end_refused = None;
        }
    }

    /// Whether the orchestrator can end something now.
    fn may_end(&self) -> Result<(), String> {
        if self.ended.is_some() {
            return Err(text("run ended").into());
        }
        // Q460: nothing of agents that still work is lost by mistake.
        match &*self.working() {
            [] => Ok(()),
            working => Err(fill("agents work", &[("areas", &quoted(working))])),
        }
    }
}

impl Work<'_> {
    pub(super) fn add_report(&mut self, line: u64, agent: &str, report: &ReportArguments) {
        // Not its own.
        if self
            .agents
            .get(agent)
            .is_some_and(|agent| agent.area.is_some())
        {
            self.tell_orchestrator(line, Item::Reported(agent.into()));
        }
        self.lead.reports.push(ReportOf {
            agent: agent.into(),
            report: report.clone(),
        });
    }

    /// The runner says when the last agent of an area has ended.
    pub(super) fn follow_runner(&mut self, line: u64, event: &RunnerEvent) {
        match event {
            RunnerEvent::Place {
                round,
                group,
                text,
                is_outside: false,
                is_report: false,
                ..
            } => self.lead.places.push(((*round, *group), text.clone())),
            RunnerEvent::Place {
                round,
                group,
                is_outside: true,
                ..
            } => self.lead.outside.push((*round, *group)),
            RunnerEvent::GroupEnded {
                round,
                group,
                reason,
            } => {
                let place = (*round, *group);
                if self.lead.outside.contains(&place) && !self.lead.is_abandoned {
                    self.lead.is_abandoned = true;
                    // The others are shown with their submissions.
                    let asked = self.questions.values();
                    let asked = asked.filter_map(|(_, question)| match question {
                        Question::Asked { agent, .. } => Some(agent.clone()),
                        Question::Rule { .. } => None,
                    });
                    for agent in asked.collect::<BTreeSet<_>>() {
                        self.tell(&agent, line, Item::NobodyAnswers);
                    }
                }
                let mut places = self.lead.places.iter();
                let Some((_, name)) = places.find(|(other, _)| *other == place) else {
                    return;
                };
                let mut wanted = self.lead.wanted.iter_mut();
                let Some(wanted) = wanted.find(|wanted| wanted.area.name == *name) else {
                    return;
                };
                wanted.has_ended = Some(reason.clone());
                let item = Item::AreaEnded {
                    area: name.clone(),
                    reason: reason.clone(),
                };
                self.tell_orchestrator(line, item);
            }
            _ => {}
        }
    }

    pub(super) fn tell_orchestrator(&mut self, line: u64, item: Item) {
        if let Some(name) = self.orchestrator().cloned() {
            self.tell(&name, line, item);
        }
    }

    /// What the orchestrator hears if it wants to end the run early: the areas of all rounds
    /// that ended at their limit, the newest first, with the names of their notes. The names have
    /// about `most` characters together.
    fn why_not_ended(&self, most: usize) -> String {
        let wanted = self.lead.wanted.iter().rev();
        let areas = wanted.filter(|wanted| wanted.has_ended.as_deref() == Some(LIMIT_USED));
        let areas: Vec<_> = areas.map(|wanted| &*wanted.area.name).collect();
        let most = most / areas.len().max(1);
        let areas = areas.into_iter().map(|area| {
            // Whoever takes over from an agent also gets its notes.
            let is_there = |agent: &String| self.agents[agent].area.as_deref() == Some(area);
            let notes = self.notes.keys().filter(|(agent, _)| is_there(agent));
            let notes: Vec<_> = notes.collect();
            let area = quoted(&[area.into()]);
            let Some((agent, _)) = notes.first() else {
                return fill("end refused, no notes", &[("area", &area)]);
            };
            let shown = first_part(notes.iter().map(|(_, name)| name.clone()), most);
            let more = match notes.len() - shown.len() {
                0 => String::new(),
                count => format!(" {}", fill("end refused, more notes", &[("count", &count)])),
            };
            let notes = format!("{}{more}", quoted(&shown));
            let values: [(&str, &dyn std::fmt::Display); 3] =
                [("area", &area), ("agent", agent), ("notes", &notes)];
            fill("end refused, notes", &values)
        });
        let areas: Vec<_> = areas.collect();
        let areas = match areas.is_empty() {
            true => String::new(),
            false => format!(
                "{} ",
                fill("end refused, areas", &[("areas", &areas.join("; "))])
            ),
        };
        fill("end refused", &[("areas", &areas)])
    }

    fn worker(&self, job: Job) -> Option<Worker> {
        let is_it = |agent: &super::Agent| match job {
            Job::Area(area) => agent.area.as_deref() == Some(area),
            Job::Orchestrator => agent.area.is_none() && !agent.is_reporter,
            Job::Report => agent.is_reporter,
        };
        let mut agents = self.agents.iter();
        let (name, agent) = agents.find(|(_, agent)| agent.gone.is_none() && is_it(agent))?;
        Some(Worker {
            agent: name.clone(),
            has_taken_over: agent.first != *name,
        })
    }
}

/// The names of areas and notes are also those of files or in sentences.
pub(super) fn is_plain_name(name: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    !name.is_empty() && name.len() <= 60 && name.chars().all(is_plain)
}

/// For the runner.
impl<'m> Optimization<'m> {
    /// Before the orchestrator begins. Without this, it can start nothing.
    pub fn lead_with(&self, leading: Leading) {
        let mut outside = self.harness.outside();
        outside.leading = Some(leading);
        outside.is_stopping = false;
    }

    /// Which share of the budget without the reserve is used, and whether the rest is enough
    /// for another round.
    pub fn budget_is(&self, used_percent: u64, has_enough_for_a_round: bool) {
        let mut outside = self.harness.outside();
        outside.used_percent = used_percent;
        outside.has_enough_for_a_round = has_enough_for_a_round;
    }

    /// Ends each call that waits for something, now and later. Otherwise the server, which
    /// waits for all calls, could never end.
    pub fn stop_waiting(&self) {
        self.harness.outside().is_stopping = true;
        self.bell.ring();
    }

    /// All areas for which the orchestrator wanted an agent, also of earlier rounds. Those of
    /// this round have their lists of now.
    pub fn wanted(&self) -> Result<Vec<Wanted>, String> {
        let state = self.state()?;
        let lead = &state.own.lead;
        let mut all = lead.wanted.clone();
        for wanted in all.iter_mut().filter(|wanted| wanted.round == lead.rounds) {
            wanted.area.entries = state.own.entries_of(&wanted.area.name).to_vec();
        }
        Ok(all)
    }

    pub fn worker(&self, job: Job) -> Result<Option<Worker>, String> {
        Ok(self.state()?.own.worker(job))
    }

    /// The round to which this work belongs, from 0. The final report belongs to the last one
    /// that had agents, and the orchestrator to the one of now.
    pub fn round_of(&self, job: Job) -> Result<usize, String> {
        let state = self.state()?;
        let lead = &state.own.lead;
        let mut wanted = lead.wanted.iter().rev();
        let found = match job {
            Job::Orchestrator => return Ok(lead.rounds),
            Job::Area(name) => wanted.find(|wanted| wanted.area.name == name),
            Job::Report => wanted.next(),
        };
        Ok(found.map_or(0, |wanted| wanted.round))
    }

    /// The last note of the orchestrator, after it has ended the run.
    pub fn last_note(&self) -> Result<Option<String>, String> {
        Ok(self.state()?.own.lead.ended.clone())
    }

    /// This agent writes the final report. If it is replaced, [`Self::take_over`] follows.
    pub fn begin_report(&self, agent: &str) -> Result<(), String> {
        let mut state = self.going_on()?;
        state.own.is_new(agent)?;
        if state.own.worker(Job::Report).is_some() {
            return Err("somebody writes the final report already".into());
        }
        let agent = agent.into();
        self.log(&mut state, Happened::ReportBegan { agent })?;
        Ok(())
    }

    pub fn report(&self) -> Result<Option<String>, String> {
        Ok(self.state()?.own.lead.report.clone())
    }
}

/// The tools.
impl<'m> Optimization<'m> {
    fn leading(&self) -> Result<Leading, String> {
        Ok(self.harness.outside().leading.ok_or(text("no limits"))?)
    }

    pub(super) fn start_agent(
        &self,
        agent: &str,
        arguments: StartAgentArguments,
    ) -> Result<Answer, String> {
        let leading = self.leading()?;
        let is_enough = self.harness.outside().has_enough_for_a_round;
        let StartAgentArguments {
            name,
            description,
            list,
            limit,
        } = arguments;
        if !is_plain_name(&name) {
            return Err(text("area name").into());
        }
        // It is never changed silently.
        if limit.is_some_and(|limit| limit != leading.limit) {
            return Err(fill("other limit", &[("limit", &leading.limit)]));
        }
        let limit = leading.limit;
        let mut state = self.working(agent)?;
        let lead = &state.own.lead;
        if lead.ended.is_some() {
            return Err(text("run ended").into());
        }
        if lead.rounds >= leading.rounds {
            return Err(text("no more rounds").into());
        }
        // The runner itself checks this before the first round.
        if lead.rounds > 0 && lead.started() == 0 && !is_enough {
            return Err(text("budget too small").into());
        }
        if lead.started() >= leading.agents_in_a_round {
            let most = leading.agents_in_a_round;
            return Err(fill("no more agents", &[("most", &most)]));
        }
        // Q463: also not in a later round, because notes and the report only have the name.
        if lead.wanted.iter().any(|wanted| wanted.area.name == name) {
            let area = quoted(&[name]);
            return Err(fill("area name taken", &[("area", &area)]));
        }
        let area = Area {
            name,
            description,
            entries: list,
        };
        let mut all = state.own.areas.areas().unwrap_or_default().to_vec();
        all.push(area.clone());
        // This has the same checks, and following the log cannot fail.
        Areas::new(self.model, true, all)?;
        self.log(&mut state, Happened::AgentWanted { area, limit })?;
        Ok(Answer::Done(Done { is_done: true }))
    }

    /// It waits as long as there can be news. The caller has got the last ones.
    pub(super) fn wait_for_news(&self, call: u64, agent: &str) -> Result<Answer, String> {
        let answer = self.wait_for(NEWS_WAIT, || {
            // Both from the same state: an agent whose end is in the news works no more.
            let mut state = self.working(agent)?;
            // The orchestrator may have a new process, which asks again.
            if call < state.own.agents[agent].stopped {
                return Err(text("stopping").into());
            }
            let working = state.own.lead.working();
            let news = self.news_in(&mut state, call, agent);
            let has_more = state.own.unread(agent).next().is_some();
            Ok((!news.is_empty() || working.is_empty()).then_some((news, has_more, working)))
        })?;
        let (news, has_more, working) = answer.unwrap_or_default();
        Ok(Answer::LeaderNews(LeaderNews {
            news,
            has_more,
            working,
            used_percent_of_budget: self.harness.outside().used_percent,
        }))
    }

    pub(super) fn change_lists(
        &self,
        agent: &str,
        arguments: ChangeAreasArguments,
    ) -> Result<Answer, String> {
        let mut state = self.working(agent)?;
        let mut areas = state.own.areas.areas().unwrap_or_default().to_vec();
        let mut changed = vec![];
        for new in arguments.areas {
            let name = quoted(std::slice::from_ref(&new.name));
            if changed.contains(&new.name) {
                return Err(fill("area twice", &[("area", &name)]));
            }
            let area = areas.iter_mut().find(|area| area.name == new.name);
            let area = area.ok_or_else(|| fill("no area", &[("area", &name)]))?;
            area.entries = new.list;
            changed.push(new.name);
        }
        self.set_areas(&mut state, areas)?;
        Ok(Answer::Done(Done { is_done: true }))
    }

    pub(super) fn answer_question(&self, arguments: &DecideArguments) -> Result<Answer, String> {
        let is_allowed = arguments.answer == Choice::InScope;
        self.decide(arguments.question, is_allowed, &arguments.reason)?;
        Ok(Answer::Done(Done { is_done: true }))
    }

    pub(super) fn leave_round(&self, agent: &str) -> Result<Answer, String> {
        let mut state = self.working(agent)?;
        let lead = &state.own.lead;
        lead.may_end()?;
        if lead.started() == 0 {
            return Err(text("nothing started").into());
        }
        // The new round has areas of its own. If the program is killed after this line, the
        // round has not ended, and the same call ends it.
        self.log(&mut state, Happened::AreasSet { areas: vec![] })?;
        let by = RoundEndedBy::Orchestrator;
        self.log(&mut state, Happened::RoundEnded { by })?;
        Ok(Answer::RoundEnded(EndedRound {
            is_done: true,
            rounds_left: self.harness.outside().rounds_left(state.own.lead.rounds),
        }))
    }

    pub(super) fn end_run(
        &self,
        call: u64,
        agent: &str,
        EndRunArguments { note }: EndRunArguments,
    ) -> Result<Answer, String> {
        let mut state = self.working(agent)?;
        let lead = &state.own.lead;
        lead.may_end()?;
        // A call from before the refusal does not know it.
        let asks_again = (lead.end_refused.as_ref()).is_some_and(|refused| refused.line < call);
        if !asks_again && self.harness.outside().is_early(lead.begun()) {
            let agent = agent.into();
            self.log(&mut state, Happened::EndRefused { agent })?;
            return Err(state.own.why_not_ended(self.settings.listed_characters));
        }
        self.log(&mut state, Happened::RunEnded { note })?;
        Ok(Answer::Done(Done { is_done: true }))
    }

    pub(super) fn hand_in(
        &self,
        agent: &str,
        WriteReportArguments { text: report }: WriteReportArguments,
    ) -> Result<Answer, String> {
        let mut state = self.working(agent)?;
        if state.own.lead.report.is_some() {
            return Err(text("report written").into());
        }
        let happened = Happened::ReportWritten {
            agent: agent.into(),
            text: report,
        };
        self.log(&mut state, happened)?;
        Ok(Answer::Done(Done { is_done: true }))
    }

    pub(super) fn overview(
        &self,
        reader: &str,
        is_reporter: bool,
        arguments: &OverviewArguments,
    ) -> Result<Answer, String> {
        let OverviewArguments { agent, submission } = arguments;
        if let Some(number) = submission {
            let agent = agent.as_deref().ok_or(text("needs agent"))?;
            let state = self.state()?;
            let mut all = state.own.submissions.iter();
            let found = all.find(|(_, one)| one.agent == agent && one.number == *number);
            let values: [(&str, &dyn std::fmt::Display); 2] =
                [("agent", &agent), ("number", number)];
            let (call, _) = found.ok_or_else(|| fill("no such submission", &values))?;
            return Ok(self.whole_submission(&state, reader, *call));
        }
        let state = self.state()?;
        let own = &state.own;
        let lead = &own.lead;
        let is_wanted = |name: &String| agent.as_ref().is_none_or(|agent| agent == name);
        // The report only begins when nobody works any more, but the budget can have ended before
        // an area.
        let nobody_works = || is_reporter.then(|| text("area not ended").to_owned());
        let areas = lead.wanted.iter().map(|wanted| {
            let name = &wanted.area.name;
            let mut agents = own.agents.iter();
            let last = agents
                .clone()
                .find(|(_, agent)| agent.area.as_ref() == Some(name) && agent.gone.is_none())
                .or_else(|| agents.rfind(|(_, agent)| agent.area.as_ref() == Some(name)));
            AreaState {
                name: name.clone(),
                round: wanted.round + 1,
                list: own.entries_of(name).to_vec(),
                limit: wanted.limit,
                agent: last.map(|(name, _)| name.clone()),
                has_ended: wanted.has_ended.clone().or_else(nobody_works),
            }
        });
        let submissions = own.submissions.iter();
        let submissions = submissions.filter(|(_, one)| is_wanted(&one.agent));
        let submissions: Vec<_> = submissions
            .map(|(call, one)| SubmissionOf {
                agent: one.agent.clone(),
                first_agent: one.first_agent.clone(),
                area: one.area.clone(),
                line: SubmissionLine {
                    submission: one.number,
                    note: one.note.name.clone(),
                    rules: one.new_names(),
                    state: own.shown(*call),
                    question: None,
                },
                totals: match own.compared(*call) {
                    Some(compared) => measuring::shown(compared).totals,
                    None => vec![],
                },
            })
            .collect();
        let reports: Vec<_> = lead
            .reports
            .iter()
            .filter(|one| is_wanted(&one.agent))
            .collect();
        let most = self.settings.shown_characters;
        let questions = own.shown_questions(self.model);
        let (all_submissions, all_reports) = (submissions.len(), reports.len());
        let all_questions = questions.len();
        // All lists together have one limit. The questions come after the submissions, because
        // they are news too.
        let mut used = 0;
        let removed = agent
            .is_none()
            .then(|| own.start_rules.removed(|_| true, most, &mut used));
        let submissions = submissions.into_iter().rev();
        let mut submissions = fitting_beside(submissions, most, &mut used);
        submissions.reverse();
        let open_questions = fitting_beside(questions.into_iter(), most, &mut used);
        let mut reports = fitting_beside(reports.into_iter().rev().cloned(), most, &mut used);
        reports.reverse();
        let (rounds_left, agents_left, used_percent_of_budget) = {
            let outside = self.harness.outside();
            let agents = outside
                .leading
                .map_or(0, |leading| leading.agents_in_a_round);
            (
                outside.rounds_left(lead.rounds + 1),
                agents.saturating_sub(lead.started()),
                outside.used_percent,
            )
        };
        Ok(Answer::RunOverview(Box::new(RunOverview {
            round: lead.rounds + 1,
            rounds_left,
            agents_left,
            used_percent_of_budget,
            areas: areas.collect(),
            questions_left_out: all_questions - open_questions.len(),
            open_questions,
            submissions_left_out: all_submissions - submissions.len(),
            submissions,
            reports_left_out: all_reports - reports.len(),
            reports,
            removed_before_the_agents: removed.flatten(),
        })))
    }
}

/// Whether the areas of the log can be followed, line by line.
pub(super) fn follow_areas(areas: &mut Vec<Area>, happened: &Happened) -> bool {
    match happened {
        Happened::AreasSet { areas: new } => new.clone_into(areas),
        Happened::AgentWanted { area, .. } => areas.push(area.clone()),
        _ => return false,
    }
    true
}

impl Work<'_> {
    /// The events of this file, except for the areas themselves.
    pub(super) fn follow_lead(&mut self, line: u64, happened: &Happened) {
        let lead = &mut self.lead;
        match happened {
            Happened::AgentWanted { area, limit } => lead.wanted.push(Wanted {
                area: area.clone(),
                limit: *limit,
                round: lead.rounds,
                has_ended: None,
            }),
            Happened::RoundEnded { .. } => lead.rounds += 1,
            Happened::EndRefused { agent } => {
                lead.end_refused = Some(EndRefused {
                    line,
                    agent: agent.clone(),
                    has_arrived: false,
                });
            }
            Happened::ProcessStopped {
                agent,
                by_itself: true,
            } => lead.arrived(agent),
            Happened::ProcessStopped { agent, .. } | Happened::TookOver { old: agent, .. } => {
                lead.stopped(agent);
            }
            Happened::RunEnded { note } => lead.ended = Some(note.clone()),
            Happened::ReportWritten { text, .. } => lead.report = Some(text.clone()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::optimization::tests::start;

    /// Two calls at once: the second one is from before the refusal of the first one, so it does
    /// not know it. Called with their lines, because threads would rarely be in this order.
    #[test]
    fn a_call_from_before_the_refusal_is_no_second_request() {
        let (run, _) = start("leading-two-calls");
        run.lead_with(Leading {
            rounds: 2,
            agents_in_a_round: 2,
            limit: 1,
        });
        run.budget_is(10, true);
        let end = |call| {
            let note = "n".into();
            run.end_run(call, "o", EndRunArguments { note })
        };
        // The agent of `start` still works.
        run.end_round().unwrap();
        for call in [1, 2] {
            let why = end(call).unwrap_err();
            assert!(why.starts_with("The run has not ended"), "{why}");
        }
        let refused = run
            .state()
            .unwrap()
            .own
            .lead
            .end_refused
            .as_ref()
            .unwrap()
            .line;
        assert!(refused > 2);
        end(refused + 1).unwrap();
    }
}
