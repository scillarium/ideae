//! A reviewer of the task's own: an agent that only reads, asked aside
//! (a question, workspace/steps_ui.rs) at each step its agent marks done,
//! at the end of each turn or before a push, as the project's layers say.
//! It reads the step's text, its diff and the check's output, and ends
//! with `report_findings`: a verdict, a summary, an order to read the
//! files in, and findings, which come into Changes as notes to keep or
//! drop. Kept ones go to the agent with Send, or by themselves for as many
//! rounds as the project says.

use super::*;
use crate::state::ReviewDone;

/// When the task's work is reviewed (`review_steps`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ReviewWhen {
    #[default]
    Off,
    Step,
    Turn,
    Push,
}

impl ReviewWhen {
    pub fn of(name: &str) -> Self {
        match name.trim() {
            "step" => ReviewWhen::Step,
            "turn" => ReviewWhen::Turn,
            "push" => ReviewWhen::Push,
            _ => ReviewWhen::Off,
        }
    }
}

/// What a review reads.
#[derive(Clone, Debug, PartialEq)]
pub enum Read {
    /// Steps done, from the worktree before the first (a tree) to the
    /// worktree at the last; `first` the first one's place in the steps.
    Steps { from: String, to: String, texts: Vec<String>, first: usize },
    /// What the agent's turns changed since the last such review; the
    /// step of its plan it was at.
    Turn { from: String, to: String, step: Option<String> },
    /// The branch, before it goes out.
    Push,
}

impl Read {
    /// What it reads, as the list of reviews names it.
    pub fn what(&self) -> String {
        match self {
            Read::Steps { texts, first, .. } if texts.len() == 1 => format!("Step {}: {}", first + 1, texts[0]),
            Read::Steps { texts, first, .. } => format!("Steps {}–{}", first + 1, first + texts.len()),
            Read::Turn { .. } => "The agent's last turn".into(),
            Read::Push => "Before a push".into(),
        }
    }

    /// Two asked while one goes on, read as one: from the first's start to
    /// the second's end. A push's review takes in any other.
    fn with(self, next: Read) -> Read {
        match (self, next) {
            (Read::Push, _) | (_, Read::Push) => Read::Push,
            (Read::Steps { from, mut texts, first, .. }, Read::Steps { to, texts: more, .. }) => {
                texts.extend(more);
                Read::Steps { from, to, texts, first }
            }
            (Read::Turn { from, .. }, Read::Turn { to, step, .. }) => Read::Turn { from, to, step },
            (_, next) => next,
        }
    }
}

/// The review going on.
struct Running {
    read: Read,
    /// Its question, once asked.
    question: Option<u32>,
    findings: u32,
}

/// What the task knows of its reviews while it is open; what they said and
/// cost is kept with its session (`crate::state::Reviews`).
#[derive(Default)]
pub struct Reviewer {
    pub when: ReviewWhen,
    /// Rounds the findings go to the agent by themselves; 0: by a click.
    rounds_most: u32,
    /// Those gone since a turn of yours.
    rounds: u32,
    /// The agent's turn now is one such a round started.
    fixing: bool,
    running: Option<Running>,
    /// Asked while one went on (or the check ran): started after it.
    waiting: Option<Read>,
    /// The question of the last review that started by itself: closed
    /// when the next one starts, so they do not pile up under the task.
    last_question: Option<u32>,
}

/// The most of a step's diff put in what the reviewer is told; past it,
/// it reads the diff itself.
const DIFF_TOLD: usize = 60_000;

/// What a reviewer of a step or a turn is told: what it reads, the diff,
/// the check, and how to answer.
pub fn review_prompt(read: &Read, diff: &str, check: &str) -> String {
    let (one, range) = match read {
        Read::Steps { texts, from, to, .. } => {
            let what = if texts.len() == 1 { "ONE completed plan step" } else { "completed plan steps" };
            let mut told = format!(
                "[Sent by ideae, not typed: a review of {}.]\nYou are an independent, read-only reviewer for {what} of the agent working in this worktree.",
                read.what()
            );
            told.push_str(&if texts.len() == 1 { format!("\n\nThe step, as its agent wrote it: \"{}\"", texts[0]) } else {
                format!("\n\nThe steps, as its agent wrote them:\n{}", texts.iter().enumerate().map(|(i, t)| format!("{}. {t}", i + 1)).collect::<Vec<_>>().join("\n"))
            });
            (told, (from.clone(), to.clone()))
        }
        Read::Turn { from, to, step } => {
            let mut told = "[Sent by ideae, not typed: a review of the agent's last turn.]\nYou are an independent, read-only reviewer for what the agent working in this worktree did in its last turn.".to_string();
            if let Some(step) = step {
                told.push_str(&format!("\n\nThe step of its plan it was at: \"{step}\""));
            }
            (told, (from.clone(), to.clone()))
        }
        Read::Push => return String::new(),
    };
    let mut told = one;
    told.push_str("\nYou did not write this work, and what its author says of it is no evidence. Leave the repository as it is: change no file, commit nothing, push nothing.");
    let short = |tree: &str| tree.get(..12).unwrap_or(tree).to_string();
    let command = format!("git diff {} {}", short(&range.0), short(&range.1));
    match diff_told(diff, DIFF_TOLD) {
        _ if diff.trim().is_empty() => told.push_str(&format!("\n\nIts diff (`{command}`) is empty.")),
        (whole, false) => told.push_str(&format!("\n\nIts diff (`{command}`):\n```diff\n{}\n```", whole.trim_end())),
        (start, true) => told.push_str(&format!("\n\nIts diff is long; its start is below, read the rest with `{command}`:\n```diff\n{}\n```", start.trim_end())),
    }
    told.push_str(&format!("\n\n{check}"));
    told.push_str(REVIEW_END);
    told
}

/// The most of `diff` told, `most` characters, and whether it was cut.
pub(super) fn diff_told(diff: &str, most: usize) -> (&str, bool) {
    match diff.char_indices().nth(most) {
        Some((cut, _)) => (diff.get(..cut).unwrap_or_default(), true),
        None => (diff, false),
    }
}

/// How a reviewer goes about it and answers: ThinkRail's strict answer,
/// through ideae's tool rather than in words.
pub const REVIEW_END: &str = "\n\nCheck in this order: does it do what it says; does it go beyond it (changes it did not need, in other places); then the rest: a bug, a case not handled, a risk, a test missing for what changed. \
Each finding starts with BUG:, RISK: or DEBT: and gives a concrete case where it fails. Try each before you keep it (the code around it, a quick test where there is one); leave out what you could refute.\n\n\
Answer with ONE call of report_findings (ideae's tool): verdict \"approve\" or \"changes\", summary (two or three lines), readingOrder (the changed files in the order to read them), and findings [{path, startLine, endLine, body}], an empty list when there are none. Nothing else is read: then stop.";

impl TaskView {
    pub fn set_review(&mut self, when: ReviewWhen, rounds: u32) {
        self.reviewer.when = when;
        self.reviewer.rounds_most = rounds;
    }

    pub fn review_when(&self) -> ReviewWhen {
        self.reviewer.when
    }

    /// Whether a review goes on, or waits for one to end.
    pub fn reviewing(&self) -> bool {
        self.reviewer.running.is_some() || self.reviewer.waiting.is_some()
    }

    /// The name of the task's reviewer when `who` is it (a question asked
    /// for a review): its agent's.
    pub fn reviewer_name(&self, who: Who) -> Option<String> {
        let Who::Question(n) = who else { return None };
        let ours = self.reviewer.running.as_ref().is_some_and(|r| r.question == Some(n)) || self.reviews.spent.contains_key(&n);
        ours.then(|| self.agent_of(who).and_then(|a| a.launch.as_ref()).map_or_else(|| "reviewer".to_string(), |l| l.profile.name.clone()))
    }

    /// A review asked: by the project's setting, or `by_hand` (the Plan
    /// panel). One at a time, and not while the check runs: its output is
    /// part of what the reviewer reads.
    pub fn ask_review(&mut self, read: Read, by_hand: bool, cx: &mut Context<Self>) {
        if !by_hand && self.reviewer.when == ReviewWhen::Off {
            return;
        }
        let read = match self.reviewer.waiting.take() {
            Some(before) => before.with(read),
            None => read,
        };
        let checking = self.auto.check.as_ref().is_some_and(|c| matches!(c.state, auto::RunState::Running));
        if self.reviewer.running.is_some() || checking {
            self.reviewer.waiting = Some(read);
            return cx.notify();
        }
        self.start_review(read, cx);
    }

    /// The one that waited, once nothing holds it.
    pub(super) fn review_waiting(&mut self, cx: &mut Context<Self>) {
        let checking = self.auto.check.as_ref().is_some_and(|c| matches!(c.state, auto::RunState::Running));
        if self.reviewer.running.is_none() && !checking && let Some(read) = self.reviewer.waiting.take() {
            self.start_review(read, cx);
        }
    }

    fn start_review(&mut self, read: Read, cx: &mut Context<Self>) {
        self.reviewer.running = Some(Running { read: read.clone(), question: None, findings: 0 });
        cx.notify();
        let (from, to) = match &read {
            Read::Push => return cx.emit(TaskEvent::ReviewBeforePush),
            Read::Steps { from, to, .. } | Read::Turn { from, to, .. } => (from.clone(), to.clone()),
        };
        let (root, check) = (self.root.clone(), self.check_told());
        cx.spawn(async move |this, cx| {
            let prompt = cx
                .background_spawn(async move {
                    let diff = git::git_status(&root, &["diff", &from, &to]).unwrap_or_default();
                    review_prompt(&read, &diff, &check)
                })
                .await;
            let _ = this.update(cx, |t, cx| {
                let Some(what) = t.reviewer.running.as_ref().filter(|r| r.question.is_none()).map(|r| r.read.what()) else { return };
                cx.emit(TaskEvent::Review { prompt, title: format!("Review · {what}") });
            });
        })
        .detach();
    }

    /// Its question asked (`n`), or none could be (no agent): the question
    /// of the automatic review before, to close, is given back.
    pub fn reviewer_asked(&mut self, n: Option<u32>, cx: &mut Context<Self>) -> Option<u32> {
        let Some(n) = n else {
            self.reviewer.running = None;
            self.reviewer.waiting = None;
            cx.notify();
            return None;
        };
        let Some(running) = self.reviewer.running.as_mut() else { return None };
        running.question = Some(n);
        let by_itself = !matches!(running.read, Read::Push);
        self.reviews.asked(n);
        cx.emit(TaskEvent::Changed);
        cx.notify();
        if by_itself { std::mem::replace(&mut self.reviewer.last_question, Some(n)) } else { None }
    }

    /// Findings of the reviewer put in Changes; with its verdict, the end.
    pub(super) fn reviewer_found(&mut self, who: Who, put: usize, verdict: Option<(String, String, Vec<String>)>, window: &mut Window, cx: &mut Context<Self>) {
        // A reviewer of before saying more: its findings are in, its review was over.
        let Some(running) = self.reviewer.running.as_mut().filter(|r| Who::Question(r.question.unwrap_or(0)) == who) else { return };
        running.findings += put as u32;
        if verdict.is_some() {
            self.review_ended(verdict, window, cx);
        }
    }

    /// The reviewer's question ended its turn, or was closed: its review
    /// is over, whether it said its verdict or not.
    pub fn reviewer_turn_over(&mut self, n: u32, window: &mut Window, cx: &mut Context<Self>) {
        if self.reviewer.running.as_ref().is_some_and(|r| r.question == Some(n)) {
            self.review_ended(None, window, cx);
        }
    }

    fn review_ended(&mut self, verdict: Option<(String, String, Vec<String>)>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(running) = self.reviewer.running.take() else { return };
        let (verdict, summary, reading_order) = verdict.unwrap_or_default();
        self.reviews.ended(ReviewDone {
            at: crate::state::now(),
            what: running.read.what(),
            verdict: verdict.clone(),
            summary,
            reading_order,
            findings: running.findings,
            question: running.question.unwrap_or(0),
        });
        cx.emit(TaskEvent::Changed);
        if running.findings > 0 {
            self.findings_back(running.findings, window, cx);
        }
        cx.notify();
        self.review_waiting(cx);
    }

    /// A review's findings to the agent by themselves, as many rounds in a
    /// row as the project says; then you are told.
    fn findings_back(&mut self, found: u32, window: &mut Window, cx: &mut Context<Self>) {
        let most = self.reviewer.rounds_most;
        let name = self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if most == 0 {
            let told = format!("{found} finding{} of the reviewer in Changes: keep or drop each.", if found == 1 { "" } else { "s" });
            return window.push_notification(Notification::info(told).title(format!("Review in {name}")), cx);
        }
        if self.reviewer.rounds >= most {
            let rounds = if most == 1 { "one round".to_string() } else { format!("{most} rounds") };
            return window.push_notification(Notification::warning(format!("The reviewer still finds something after {rounds}: your turn.")).title(format!("Review in {name}")), cx);
        }
        let round = self.reviewer.rounds + 1;
        let lead = format!("[Sent by ideae, not typed: what the task's reviewer found; round {round} of {most}.]\n");
        let sent = self.changes.update(cx, |c, _| c.findings_to_send(&lead));
        let Some(text) = sent else { return };
        if matches!(self.message_agent(text, window, cx), Told::Now | Told::Later) {
            self.reviewer.rounds = round;
            self.reviewer.fixing = true;
            self.job.action = Some((true, format!("The reviewer's findings went to the agent ({round} of {most})")));
        }
    }

    /// A turn of the task's own agent ended: one the reviewer's findings did
    /// not start starts the count of rounds again; a review of the turn,
    /// when the project asks for one.
    pub fn main_turn_over(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.reviewer.fixing) {
            self.reviewer.rounds = 0;
        }
        if self.reviewer.when != ReviewWhen::Turn {
            return;
        }
        let (root, branch, since) = (self.root.clone(), self.steps_branch(), self.reviews.turn_tree.clone());
        let step = self.steps.plan.iter().find(|(_, s)| s == "in_progress").map(|(t, _)| t.clone());
        cx.spawn(async move |this, cx| {
            let taken = cx
                .background_spawn(async move {
                    let now = steps::snapshot(&root, &branch)?;
                    // The first: what is not committed is what the turns did.
                    let from = match since.is_empty() || git::git_status(&root, &["cat-file", "-e", &since]).is_err() {
                        true => git::git_status(&root, &["rev-parse", "HEAD^{tree}"]).ok()?.trim().to_string(),
                        false => since,
                    };
                    Some((from, now))
                })
                .await;
            let _ = this.update(cx, |t, cx| {
                let Some((from, to)) = taken else { return };
                if from == to {
                    return;
                }
                t.reviews.turn_tree = to.clone();
                t.ask_review(Read::Turn { from, to, step }, false, cx);
            });
        })
        .detach();
    }

    /// What the reviews of the task took, in words; none before the first.
    pub fn reviews_told(&self) -> Option<String> {
        let runs = self.reviews.runs;
        if runs == 0 {
            return None;
        }
        let (tokens, cost) = self.reviews.total();
        let mut told = format!("Reviews: {runs} run{}", if runs == 1 { "" } else { "s" });
        if tokens > 0 {
            told.push_str(&format!(" · {} tokens", crate::usage::tokens(tokens)));
        }
        if cost > 0. {
            told.push_str(&format!(" · ${cost:.2}"));
        }
        Some(told)
    }

    /// What a question used so far, when it is a reviewer's: counted with
    /// the task's reviews. `tokens` from its transcript, `cost` (USD) from
    /// a chat agent's report.
    /// Whether that changed what is known.
    pub fn reviewer_used(&mut self, n: u32, tokens: Option<u64>, cost: Option<f64>) -> bool {
        let Some(used) = self.reviews.spent.get_mut(&n) else { return false };
        let now = (tokens.unwrap_or(used.0), cost.unwrap_or(used.1));
        std::mem::replace(used, now) != now
    }

    /// The reviews' line over the agent: one going on, or what the last said.
    pub(super) fn review_state(&self) -> Option<(String, bool)> {
        if let Some(running) = &self.reviewer.running {
            return Some((format!("Reviewing {}…", running.read.what()), false));
        }
        if self.reviewer.waiting.is_some() {
            return Some(("A review waits for the check".into(), false));
        }
        let last = self.reviews.done.last()?;
        let said = match last.verdict.as_str() {
            "approve" => "approved".to_string(),
            "" => "said no verdict".to_string(),
            _ => format!("asks for changes ({})", last.findings),
        };
        Some((format!("Reviewer {said}"), last.verdict != "approve" && !last.verdict.is_empty()))
    }
}

#[cfg(test)]
mod tests;
