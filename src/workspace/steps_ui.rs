//! The task's reviewer asked (task/reviewer.rs): a question in the task,
//! beside its agent, of the project's reviewer agent or the task's own. A
//! review before a push reads what goes out, step by step where the agent
//! kept a plan (task/steps.rs); one of a step or a turn is told its diff.

use super::*;
use crate::state::Steps;

/// What the reviewer before a push is told.
pub(super) fn review_prompt(steps: &Steps, base: &str, check: &str) -> String {
    let base = if base.trim().is_empty() { "the remote's default branch".to_string() } else { format!("`{}`", base.trim()) };
    let mut told = format!(
        "[Sent by ideae, not typed: a review before this branch is pushed.]\n\
         You are an independent, read-only reviewer: you did not write this branch, and what its author says of it is no evidence. \
         Leave the repository as it is: change no file, commit nothing, push nothing.\n\n\
         What goes out: the commits not on the remote yet (`git log -p @{{upstream}}..HEAD`; with no upstream, those since {base}) \
         and what is not committed (`git diff HEAD`)."
    );
    let mut from = steps.base.clone();
    if !steps.done.is_empty() && !from.is_empty() {
        told.push_str("\n\nIts agent kept a plan; each step done, with the worktree as it was then:");
        for (ix, step) in steps.done.iter().enumerate() {
            told.push_str(&format!("\n{}. {} (`git diff {} {}`){}", ix + 1, step.text, short(&from), short(&step.tree), if step.mixed { ", with edits of the user's" } else { "" }));
            from = step.tree.clone();
        }
        told.push_str("\nFor each step: does it do what it says, does it go beyond it.");
    }
    told.push_str(&format!("\n\n{check}"));
    told.push_str(crate::task::reviewer::REVIEW_END);
    told
}

fn short(tree: &str) -> &str {
    tree.get(..12).unwrap_or(tree)
}

impl Workspace {
    /// Its plan, as its agent writes it: each step done has the worktree taken (task/steps.rs). The task's own
    /// agent's alone: a question's list or a subagent's is its own errand.
    pub(super) fn plan_heard(&mut self, event: &agent::HookEvent, cx: &mut Context<Self>) {
    if let (None, None, None, Some((plan, text))) = (&event.agent, &event.sub.child, event.replayed, event.plan.as_deref().and_then(ideae_core::plan::of_report).filter(|(p, _)| !p.is_empty()))
        && let Some(view) = self.entry_mut(&event.task).and_then(|e| e.live.view.clone())
    {
        let from = if event.event == "PostToolUse" { crate::task::steps::PlanFrom::Approved } else { crate::task::steps::PlanFrom::Kept("todo") };
        view.update(cx, |t, cx| {
            t.plan_changed(plan, from, cx);
            if let Some(text) = text.filter(|_| from == crate::task::steps::PlanFrom::Approved) {
                t.keep_approved_plan(text, cx);
            }
        });
    }
    }

    /// The task's Push held: its reviewer asked, in view.
    pub(super) fn review_before_push(&mut self, root: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some((pi, ti)) = self.find(root) else { return };
        let Some(view) = self.projects[pi].tasks[ti].live.view.clone() else { return };
        let (steps, check) = view.read_with(cx, |t, _| (t.steps_standing(), t.check_told()));
        let prompt = review_prompt(&steps, &self.projects[pi].values().base, &check);
        self.start_reviewer(root, prompt, "Review before push".to_string(), false, window, cx);
    }

    /// A reviewer asked in the task at `root`, of the project's reviewer
    /// agent (its layers) or the task's own; `quiet`, the window stays on
    /// what you look at. The automatic review of before is closed once the
    /// new one is asked: they would pile up under the task.
    pub(super) fn start_reviewer(&mut self, root: &Path, prompt: String, title: String, quiet: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((pi, _)) = self.find(root) else { return };
        let reviewer = self.projects[pi].values().reviewer.trim().to_string();
        let profile = if reviewer.is_empty() { self.find(root).and_then(|(pi, ti)| self.projects[pi].tasks[ti].sessions.last()).map(|s| s.profile.clone()).unwrap_or_default() } else { reviewer };
        let then: questions::AskedThen = Box::new(move |this: &mut Workspace, path: &Path, asked: Option<u32>, window: &mut Window, cx: &mut Context<Workspace>| {
            let Some(view) = this.find(path).and_then(|(pi, ti)| this.projects[pi].tasks[ti].live.view.clone()) else { return };
            let before = view.update(cx, |t, cx| t.reviewer_asked(asked, cx));
            if let Some(before) = before.filter(|before| Some(*before) != asked) {
                this.close_question(path, before, window, cx);
            }
            this.save_later(cx);
        });
        self.ask_in_task(root, prompt, title, profile, quiet, Some(then), window, cx);
    }

    /// Every few seconds: the transcripts of agents at work whose plan is
    /// read from there (Codex's), so a step done is taken soon after it is.
    pub(super) fn follow_working_plans(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let working: std::collections::HashSet<PathBuf> = self
            .projects
            .iter()
            .flat_map(|p| &p.tasks)
            .filter(|t| {
                t.live.view.as_ref().is_some_and(|v| {
                    let v = v.read(cx);
                    v.agent.status == agent::AgentStatus::Working && v.agent.launch.as_ref().is_some_and(|l| l.profile.adapter().plan_in_transcript())
                })
            })
            .map(|t| t.path.clone())
            .collect();
        if !working.is_empty() {
            self.refresh_usage_of(Some(working), window, cx);
        }
    }
}

#[cfg(test)]
mod tests;
