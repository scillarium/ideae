//! What agents used: read from their transcripts off the UI thread, summed for the title bar, told when over
//! the limit set.

use super::*;

impl Workspace {
    /// What the agents of the tasks that run have used: each transcript
    /// read again only when it was written to, off the UI thread.
    pub fn refresh_usage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_usage_of(None, window, cx);
    }

    /// What the agents' transcripts say they used (and Codex's plan): of
    /// all open tasks, or of `only` those.
    pub(super) fn refresh_usage_of(&mut self, only: Option<std::collections::HashSet<PathBuf>>, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.used.reading_usage, true) {
            return;
        }
        let mut aged_out = Vec::new();
        let known: Vec<(PathBuf, crate::agents::SessionRef, Option<std::time::SystemTime>)> = self
            .projects
            .iter()
            .flat_map(|p| &p.tasks)
            .filter(|t| !crate::hosts::is_remote(&t.path))
            .filter(|t| only.as_ref().is_none_or(|only| only.contains(&t.path)))
            .filter_map(|t| {
                // A day gone by since an answer it counts: read again, as if written to; a paused task's too, else
                // only those open.
                let now = state::now();
                let aged = self.used.usage.get(&t.path).is_some_and(|(_, u)| u.recent_ages != 0 && now >= u.recent_ages);
                if t.live.view.is_none() && !aged {
                    return None;
                }
                if aged {
                    aged_out.push(t.path.clone());
                }
                let before = self.used.usage.get(&t.path).filter(|_| !aged).and_then(|(written, _)| *written);
                Some((t.path.clone(), t.session_ref()?, before))
            })
            .collect();
        // Questions by their own sessions: how full each is, for its tab.
        let asked: Vec<(PathBuf, u32, crate::agents::SessionRef, Option<std::time::SystemTime>)> = self
            .projects
            .iter()
            .flat_map(|p| &p.tasks)
            .filter(|t| t.live.view.is_some() && only.is_none())
            .flat_map(|t| t.questions.iter().filter(|q| q.closed == 0).map(move |q| (t, q)))
            .filter_map(|(t, q)| {
                let profile = crate::agents::profile_of(&t.path, &q.profile)?;
                let who = crate::agents::SessionRef { profile, id: Some(q.session.clone()?) };
                Some((t.path.clone(), q.id, who, self.asides.question_usage.get(&(t.path.clone(), q.id)).copied().flatten()))
            })
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let fills = cx
                .background_spawn(async move {
                    asked
                        .into_iter()
                        .filter_map(|(path, n, who, before)| {
                            let transcript = who.own_transcript(&path)?;
                            let written = who.written(&transcript);
                            (written != before).then(|| who.profile.adapter().usage(&transcript)).flatten().map(|usage| (path, n, written, usage.fill(), usage.spent()))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let read = cx
                .background_spawn(async move {
                    known
                        .into_iter()
                        .filter_map(|(path, who, before)| {
                            let transcript = who.own_transcript(&path)?;
                            let written = who.written(&transcript);
                            (written != before)
                                .then(|| who.profile.adapter().usage(&transcript))
                                .flatten()
                                .map(|usage| (path, written, crate::usage::Usage { profile: who.profile.id.clone(), ..usage }))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            if std::env::var_os("IDEAE_DEBUG").is_some() {
                eprintln!("usage read: {:?}", read.iter().map(|(path, _, usage)| (path, usage.context, usage.recent)).collect::<Vec<_>>());
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.used.reading_usage = false;
                // What is kept by task goes when the task has left the list.
                let listed: std::collections::HashSet<PathBuf> = this.projects.iter().flat_map(|p| &p.tasks).map(|t| t.path.clone()).collect();
                this.used.usage.retain(|path, _| listed.contains(path));
                this.used.usage_warned.retain(|path| listed.contains(path));
                crate::project_config::retain_tasks(&listed);
                this.last_in_space.retain(|_, path| listed.contains(path));
                this.asides.question_usage.retain(|(path, n), _| this.projects.iter().flat_map(|p| &p.tasks).any(|t| t.path == *path && t.questions.iter().any(|q| q.id == *n && q.closed == 0)));
                for (path, n, written, fill, spent) in fills {
                    if let Some(view) = this.find(&path).and_then(|(pi, ti)| this.projects[pi].tasks[ti].live.view.clone()) {
                        view.update(cx, |t, cx| {
                            t.set_question_fill(n, fill, cx);
                            // A reviewer's run counts with the task's reviews.
                            if t.reviewer_used(n, Some(spent), None) {
                                cx.emit(crate::task::TaskEvent::Changed);
                                cx.notify();
                            }
                        });
                    }
                    this.asides.question_usage.insert((path, n), written);
                }
                // Aged and not read again (its transcript gone, its agent changed or no longer known): its day is taken
                // as gone, the count emptied, rather than kept for good and looked for at every refresh.
                for path in aged_out.iter().filter(|path| !read.iter().any(|(read, _, _)| read == *path)) {
                    if let Some((_, usage)) = this.used.usage.get_mut(path) {
                        (usage.recent, usage.recent_ages) = (0, 0);
                    }
                }
                let limit = u64::from(state::with_settings(|s| s.token_warn_k)) * 1000;
                for (path, written, usage) in read {
                    // Read of an agent the task has since left: the one it goes on with is read next time.
                    let now_with = this.find(&path).and_then(|(pi, ti)| this.projects[pi].tasks[ti].sessions.last().map(|s| s.profile.clone()));
                    if now_with.is_some_and(|id| id != usage.profile) {
                        continue;
                    }
                    // A new session of the task starts its count again.
                    if this.used.usage.get(&path).is_some_and(|(_, before)| before.spent() > usage.spent()) {
                        this.used.usage_warned.remove(&path);
                    }
                    // Read again only as the day passed, nothing new written: no news of its agent, nothing to warn of.
                    let aged = aged_out.contains(&path) && this.used.usage.get(&path).is_some_and(|(was, _)| *was == written);
                    if !aged && limit > 0 && usage.spent() >= limit && this.shows_path(&path) && this.used.usage_warned.insert(path.clone()) {
                        let name = this.find(&path).map(|(pi, ti)| format!("{} · {}", this.projects[pi].name, this.projects[pi].tasks[ti].label())).unwrap_or_default();
                        let told = format!("{name}: its agent has used {} tokens in this session.", crate::usage::tokens(usage.spent()));
                        window.push_notification(gpui_kit::component::notification::Notification::warning(told.clone()).title("Tokens"), cx);
                        if state::with_settings(|s| s.notifications) && !window.is_window_active() {
                            crate::desktop::notify("Tokens", &told);
                        }
                    }
                    let fill = usage.fill();
                    if let Some(view) = this.find(&path).and_then(|(pi, ti)| this.projects[pi].tasks[ti].live.view.clone()) {
                        view.update(cx, |t, cx| {
                            if t.context_fill != fill {
                                t.context_fill = fill;
                                cx.notify();
                            }
                            // An agent whose plan comes in its transcript (Codex's): its steps followed.
                            if let Some(plan) = usage.plan.clone() {
                                t.plan_changed(plan, crate::task::steps::PlanFrom::Kept("codex"), cx);
                            }
                        });
                    }
                    this.used.usage.insert(path, (written, usage));
                    cx.notify();
                }
                // Read now and then: a limit whose reset passed goes from the bar though no transcript changed.
                if this.recount_usage() {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The title bar's sums made again: after `usage` was read, the space switched, the settings (agents' names) changed.
    /// Whether what it shows changed.
    pub fn recount_usage(&mut self) -> bool {
        let limits: std::rc::Rc<[_]> = self.limits_told().into();
        let now = state::now();
        let live = limits.iter().map(|(_, at, l)| l.iter().filter(|l| !l.stale(*at, now)).count()).sum();
        let shown = UsageShown { tokens: self.tokens_of_the_day(), by_agent: self.tokens_by_agent().into(), limits, live };
        let changed = shown != self.used.usage_shown;
        self.used.usage_shown = shown;
        changed
    }

    /// What all the tasks' agents took in the last day.
    pub fn tokens_of_the_day(&self) -> u64 {
        // Of the space in the window: what the others took is theirs to show.
        self.used.usage.iter().filter(|(path, _)| self.find(path).is_some_and(|(pi, ti)| self.task_in_space(pi, ti))).map(|(_, (_, usage))| usage.recent).sum()
    }

    /// The plan's limits the agents last told (Claude Code's status line,
    /// Codex's counts), by agent: the latest of each, those past their reset
    /// left out.
    #[cfg(test)]
    pub fn limits(&self) -> Vec<(String, Vec<crate::meter::Limit>)> {
        let now = state::now();
        self.limits_told()
            .into_iter()
            .map(|(name, at, limits)| (name, limits.into_iter().filter(|l| !l.stale(at, now)).collect::<Vec<_>>()))
            .filter(|(_, limits)| !limits.is_empty())
            .collect()
    }

    /// The latest limits each agent told, with when, stale or not.
    fn limits_told(&self) -> Vec<(String, u64, Vec<crate::meter::Limit>)> {
        let mut by: std::collections::BTreeMap<String, (u64, &[crate::meter::Limit])> = Default::default();
        state::with_settings(|s| {
            for (path, (_, usage)) in self.used.usage.iter().filter(|(_, (_, usage))| !usage.limits.is_empty()) {
                if self.find(path).filter(|&(pi, ti)| self.task_in_space(pi, ti)).is_none() {
                    continue;
                }
                let name = s.profile(&usage.profile).map_or_else(|| "Agent".to_string(), |p| p.name.clone());
                let latest = by.entry(name).or_default();
                if usage.limits_at >= latest.0 {
                    *latest = (usage.limits_at, &usage.limits);
                }
            }
        });
        by.into_iter().map(|(name, (at, limits))| (name, at, limits.to_vec())).collect()
    }

    /// The same by agent, with more than one: by profile name.
    pub fn tokens_by_agent(&self) -> Vec<(String, u64)> {
        let mut by: std::collections::BTreeMap<String, u64> = Default::default();
        state::with_settings(|s| {
            if !s.several_agents() {
                return;
            }
            for (path, (_, usage)) in &self.used.usage {
                if self.find(path).filter(|&(pi, ti)| self.task_in_space(pi, ti)).is_none() {
                    continue;
                }
                let name = s.profile(&usage.profile).map_or_else(|| "Other".to_string(), |p| p.name.clone());
                *by.entry(name).or_default() += usage.recent;
            }
        });
        by.into_iter().filter(|(_, n)| *n > 0).collect()
    }
}

/// What the title bar tells of the agents' usage (`Workspace::recount_usage`).
#[derive(Default, PartialEq)]
pub struct UsageShown {
    /// Tokens of the last day.
    pub tokens: u64,
    /// The same by agent, with more than one.
    pub by_agent: std::rc::Rc<[(String, u64)]>,
    /// The plan's limits by agent, each with when it was told: those past their reset are left out where they are
    /// drawn, as time passes them.
    pub limits: std::rc::Rc<[(String, u64, Vec<crate::meter::Limit>)]>,
    /// How many of them hold now: one fewer, a reset passed, and the bar is drawn again.
    live: usize,
}

/// What agents used, by task, and what the title bar shows of it.
#[derive(Default)]
pub(crate) struct Used {
    /// What each task's agent has used, by worktree, with when the
    /// transcript it is read from was last written to.
    pub usage: std::collections::HashMap<PathBuf, (Option<std::time::SystemTime>, crate::usage::Usage)>,
    /// The title bar's sums of `usage` for the space in the window, made again when it, the space or the settings
    /// change (`recount_usage`), not at each frame.
    pub usage_shown: UsageShown,
    /// The tasks the sums were last made of, in the list's order (`tell_what_is_hidden`).
    pub(crate) usage_seen: Vec<PathBuf>,
    pub(crate) reading_usage: bool,
    /// Sessions already told of as over the limit set.
    pub(crate) usage_warned: std::collections::HashSet<PathBuf>,
}
