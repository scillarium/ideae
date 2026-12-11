//! The window: projects and their tasks in the sidebar, the task in view, and
//! the state saved between runs.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::component::{
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    notification::Notification,
    h_flex, v_flex,
};
use gpui_kit::*;

use crate::{
    agent, git, naming,
    state::{self, ProjectState, State, TaskSession, TaskState},
    task::{SidePanelWidth, TaskEvent, TaskView},
    theme::{self, Appearance},
};

pub mod agents_ui;
pub mod archive_ui;
mod repeats_ui;
pub mod chats;
pub mod children;
mod steps_ui;
mod insights;
mod elsewhere;
mod hosts_ui;
pub(crate) use hosts_ui::HostState;
mod merged_ui;
pub mod overlaps;
pub mod automation;
pub mod layered;
mod links_ui;
mod review_ui;
#[cfg(test)]
pub(crate) use review_ui::named_skill;
mod tickets_ui;
pub mod present;
pub mod questions;
mod crew;
pub mod side;
pub mod spaces;
mod start;
mod quit;
mod debug_aids;
mod hooks;
mod persist;
mod model;
mod new_task;
pub use model::{Project, TaskEntry, TaskLive};
pub mod variants;
pub mod welcome;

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

pub struct Workspace {
    pub projects: Vec<Project>,
    /// The task in view, by worktree path.
    pub active: Option<PathBuf>,
    pub(crate) sidebar: crate::sidebar::Sidebar,
    /// Set while the window is shown to others: what is left in it.
    pub presenting: Option<present::Presenting>,
    /// The spaces, the one in the window (none: all of them), and the
    /// task last looked at in each.
    pub spaces: Vec<spaces::Space>,
    pub space: Option<String>,
    last_in_space: std::collections::HashMap<Option<String>, PathBuf>,
    /// The agent given on the command line, over Settings.
    agent_override: Option<Option<String>>,
    hook_socket: Option<String>,
    /// Kept alive for the app's lifetime: dropping it removes the socket.
    _bridge: Option<agent::Bridge>,
    pub appearance: Appearance,
    /// Told that the battery runs low, this time it runs down.
    battery_told: bool,
    awake: crate::awake::Awake,
    /// When the window last lost the keyboard; None while it has it.
    window_left: Option<std::time::Instant>,
    /// In the GNOME dash; asked once, not while the menu opens.
    /// How the app stands with the desktop, and whether it was told once that it is not listed there.
    pub desk: crate::desktop::Standing,
    told_unlisted: bool,
    /// Taps of a modifier, for Search everywhere's Shift twice (watched in
    /// the window's keystrokes, not bound: see `everywhere::Taps`).
    pub(crate) taps: Rc<std::cell::RefCell<crate::everywhere::Taps>>,
    pub sysmon: Entity<crate::sysmon::SysMon>,
    /// How far down the window's buttons were last placed (macOS): Air's title bar is higher.
    pub(crate) window_buttons_y: Option<f32>,
    pub(crate) saves: persist::Saves,
    /// Tasks open in the last run and not loaded yet, the next one last.
    restoring: Vec<PathBuf>,
    /// Agents tasks' agents started (crew.rs).
    crew: crew::Crew,
    /// The machine's store this window opened (crate::machine): its saves go to that one alone.
    store: u64,
    pub(crate) hosts: hosts_ui::Hosts,
    /// The next task made sends its prompt: the dialog filled it, nobody
    /// has anything to add.
    send_next_prompt: bool,
    /// Tasks named by a ticket's key alone, named once from their agent.
    naming_tasks: std::collections::HashSet<PathBuf>,
    /// Conversations copied for a question to start from, until it has.
    fork_copies: std::collections::HashMap<(PathBuf, u32), Vec<PathBuf>>,
    /// What questions' sessions were last read at, for how full they are.
    question_usage: std::collections::HashMap<(PathBuf, u32), Option<std::time::SystemTime>>,
    /// An answer read from its row: the pointer stayed on it.
    answer_hover: Task<()>,
    _subscriptions: Vec<Subscription>,
    _tick: Task<()>,
    pub build: crate::build_watch::BuildWatch,
    /// Clicked notifications send their task here.
    /// A clicked notification: its task, and the question it was of.
    open_task_tx: async_channel::Sender<(PathBuf, Option<u32>)>,
    /// Where the window is, to open there next time.
    window_place: Option<state::WindowPlace>,
    /// Where the window was asked to open, and when: some window managers
    /// place it a fixed offset away (frame or shadow insets), which would
    /// otherwise add up with every restart.
    requested_origin: Option<(Point<Pixels>, std::time::Instant)>,
    origin_offset: Point<Pixels>,
    pub(crate) updates: crate::update::Updates,
    /// Quitting while the agents go on: a restart, or the window's ×.
    keep_terminals: bool,
    pub(crate) overlap: overlaps::Tracked,
    /// What Insights follows as it happens, and its new findings by project.
    pub(crate) insight: insights::Watch,
    /// When each project's base branch was last fetched in the background.
    fetched: std::collections::HashMap<PathBuf, std::time::Instant>,
    /// Integrations whose reading went wrong this run: told once, and left
    /// alone a while when the tracker asked to slow down.
    pub(crate) ticket_trouble: std::collections::HashMap<String, (crate::integrations::IntError, std::time::Instant)>,
    /// The group of variants whose screen is in view, in place of a task.
    pub active_group: Option<String>,
    /// On the group's screen, the variant the menu bar's task items act on: the one clicked last.
    pub group_card: Option<PathBuf>,
    pub(crate) groups: variants::Groups,
    /// What each task's agent has used, by worktree, with when the
    /// transcript it is read from was last written to.
    pub usage: std::collections::HashMap<PathBuf, (Option<std::time::SystemTime>, crate::usage::Usage)>,
    /// The title bar's sums of `usage` for the space in the window, made again when it, the space or the settings
    /// change (`recount_usage`), not at each frame.
    pub usage_shown: UsageShown,
    /// The tasks the sums were last made of, in the list's order (`tell_what_is_hidden`).
    usage_seen: Vec<PathBuf>,
    reading_usage: bool,
    /// Sessions already told of as over the limit set.
    usage_warned: std::collections::HashSet<PathBuf>,
    /// Subagents' files read again while some are at work (children.rs).
    children_poll: Task<()>,
    children_polling: bool,
    /// Setups, teardowns, checks and what they wait for.
    auto: automation::AutoState,
    /// Where tasks are archived (archive.rs).
    pub archive_dir: PathBuf,
    pub(crate) waking: archive_ui::Waking,
    /// Settings asked for and being opened (the language servers looked for first): asked again, nothing more.
    pub(crate) settings_opening: bool,
    /// Where agents' reports go, from this machine's daemon and others'.
    #[cfg_attr(not(unix), allow(dead_code))]
    hook_tx: async_channel::Sender<agent::HookEvent>,
}

impl Workspace {

    // ------------------------------------------------------------ lookup

    /// Why a new task cannot go to `path` on `branch`: a task is there
    /// already. Two rows of one path would be one task twice.
    pub(super) fn task_in_the_way(&self, project: usize, path: &Path, branch: &str) -> Option<String> {
        let there = self.projects.iter().flat_map(|p| &p.tasks).find(|t| t.path == path);
        let on_it = || self.projects.get(project)?.tasks.iter().find(|t| !t.main && t.branch == branch);
        let t = there.or_else(on_it)?;
        Some(format!("A task is on {branch} already: {}. Switch to it, or give the new one words of its own.", t.label()))
    }

    /// The row of a task that could not be made, and none other of its path.
    pub(super) fn drop_unmade(&mut self, path: &Path) {
        for p in &mut self.projects {
            if let Some(ti) = p.tasks.iter().rposition(|t| t.path == path && t.live.busy.is_some()) {
                p.tasks.remove(ti);
                return;
            }
        }
    }

    pub fn find(&self, path: &Path) -> Option<(usize, usize)> {
        self.projects.iter().enumerate().find_map(|(pi, p)| {
            p.tasks.iter().position(|t| t.path == path).map(|ti| (pi, ti))
        })
    }

    fn entry_mut(&mut self, path: &Path) -> Option<&mut TaskEntry> {
        let (pi, ti) = self.find(path)?;
        Some(&mut self.projects[pi].tasks[ti])
    }

    pub fn views(&self) -> Vec<Entity<TaskView>> {
        self.projects.iter().flat_map(|p| &p.tasks).filter_map(|t| t.live.view.clone()).collect()
    }

    pub fn active_view(&self) -> Option<Entity<TaskView>> {
        let (pi, ti) = self.find(self.active.as_ref()?)?;
        self.projects[pi].tasks[ti].live.view.clone()
    }

    /// The project of the task in view; a chat's is none (chats.rs).
    pub fn active_project(&self) -> Option<usize> {
        self.active.as_ref().and_then(|a| self.find(a)).map(|(pi, _)| pi).filter(|&pi| !self.projects[pi].chats)
    }

    // ------------------------------------------------------------ tasks

    /// Starts a task: its terminals, agent and watchers.
    fn load(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<TaskView>> {
        self.restoring.retain(|p| p != path);
        if self.entry_mut(path).is_some_and(|e| e.live.view.is_none()) && self.waits_for_host(path, false, window, cx) {
            return None;
        }
        let socket = self.hook_socket.clone();
        let entry = self.entry_mut(path)?;
        if let Some(view) = &entry.live.view {
            return Some(view.clone());
        }
        if entry.live.busy.is_some() {
            return None;
        }
        let launch = self.launch_for(path);
        let slot = self.port_slot_for(path);
        if let Some((pi, _)) = self.find(path) {
            crate::project_config::register(path, &self.projects[pi].path);
            // Added since the layers were last put together: what applies to it, before its task reads it.
            if !self.projects[pi].resolved_once {
                self.resolve_projects(cx);
            }
        }
        let entry = self.entry_mut(path)?;
        let (root, branch, session, pr, links, review) = (entry.path.clone(), entry.branch.clone(), entry.session.clone(), entry.live.pr.clone(), entry.links.clone(), entry.review);
        let commit_key = self.find(path).and_then(|(pi, ti)| self.commit_key(pi, ti));
        let fill = self.usage.get(path).map_or(0., |(_, usage)| usage.fill());
        let main = self.entry_mut(path).is_some_and(|entry| entry.main);
        let chat = self.find(path).is_some_and(|(pi, _)| self.projects[pi].chats);
        let kept: Vec<String> = self.find(path).map(|(pi, _)| self.projects[pi].hints_off.iter().filter_map(|key| key.strip_prefix(automation::KEPT_BRANCH)).map(str::to_string).collect()).unwrap_or_default();
        let lsp_off = self.find(path).is_some_and(|(pi, _)| !self.projects[pi].values().language_servers);
        let review_steps = self.find(path).map(|(pi, _)| (crate::task::reviewer::ReviewWhen::of(&self.projects[pi].values().review_steps), self.projects[pi].values().review_to_agent));
        let hint = self.find(path).filter(|_| !main).and_then(|(pi, _)| base_hint(pr.as_ref(), &self.projects[pi].values().base));
        // Its agent goes on as the task opens when it ran when this was saved
        // (the last run's, coming back) or the task is new; paused or asleep,
        // it starts when its tab is in front (`TaskView::wake_agent`). The main
        // thread never opened is paused until then.
        let slept = session.tabs.iter().any(|tab| tab.kind == "slept-agent");
        let start = session.agent_runs() && !(main && session.tabs.is_empty());
        // Never shown yet: a review's first look is laid out for it.
        let first_look = review && session.tabs.is_empty();
        let view = cx.new(|cx| {
            let mut t = TaskView::new(root, branch, launch, start, socket, slot, links, window, cx);
            // Put to sleep in the last run: it resumes when the task is shown.
            t.set_agent_slept(slept);
            t.context_fill = fill;
            // Servers start when the task comes into view (switch).
            t.lsp_asleep = true;
            // Before the tabs: a question's is restored by what is known of it.
            if let Some(entry) = self.find(path).map(|(pi, ti)| &self.projects[pi].tasks[ti]) {
                self.give_questions(entry, &mut t);
            }
            t.set_commit_key(commit_key, window, cx);
            t.restore(&session, window, cx);
            t.set_base_hint(hint);
            t.pr = pr;
            t.review = review;
            t.main_thread = main;
            t.set_chat(chat, cx);
            t.kept_branches = kept;
            t.lsp_off = lsp_off;
            if let Some((when, rounds)) = review_steps {
                t.set_review(when, rounds);
            }
            t
        });
        cx.subscribe_in(&view, window, |this, view, event: &TaskEvent, window, cx| this.on_task_event(view, event, window, cx)).detach();
        if first_look {
            let beside = state::settings().review_changes_beside;
            view.update(cx, |t, cx| t.lay_out_review(beside, window, cx));
        }
        let entry = self.entry_mut(path)?;
        entry.live.view = Some(view.clone());
        self.show_side_child(path, &view, window, cx);
        let entry = self.entry_mut(path)?;
        // Come back while nobody looked: what a restore does on the spot.
        if let Some(told) = entry.woke.take() {
            if !told.is_empty() {
                view.update(cx, |t, cx| t.queue_prompt(told, true, window, cx));
            }
            self.task_made(path, window, cx);
            self.save_later(cx);
        }
        Some(view)
    }

    /// The task's port slot, given now if it has none: 0 for the main
    /// checkout, else the lowest one no other task of the project holds.
    fn port_slot_for(&mut self, path: &Path) -> u32 {
        let Some((pi, ti)) = self.find(path) else { return 0 };
        let tasks = &self.projects[pi].tasks;
        if tasks[ti].main || tasks[ti].port_slot > 0 {
            return tasks[ti].port_slot;
        }
        let taken: std::collections::HashSet<u32> = tasks.iter().map(|t| t.port_slot).collect();
        let slot = (1..).find(|s| !taken.contains(s)).unwrap_or(1);
        self.projects[pi].tasks[ti].port_slot = slot;
        slot
    }

    /// No task in the window: the one in hand goes out of view, and goes on.
    pub fn leave_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active_group = None;
        if let Some(old) = self.active_view() {
            old.update(cx, |t, cx| {
                t.autosave_all(cx);
                t.set_visible(false, window, cx)
            });
        }
        if let Some(old) = self.active.take().and_then(|a| self.entry_mut(&a)) {
            old.live.left_view = Some(std::time::Instant::now());
        }
        cx.notify();
    }

    /// The window came to the front or left it: what is in view was looked at
    /// until now, and on coming back is looked at again.
    fn looked_at_in_view(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = state::now();
        let looked: Vec<PathBuf> = match &self.active_group {
            Some(group) => self.members(group).into_iter().map(|(pi, ti)| self.projects[pi].tasks[ti].path.clone()).collect(),
            None => self.active.iter().cloned().collect(),
        };
        // A group's screen shows each variant's agent.
        let group = self.active_group.is_some();
        for path in looked {
            let Some(entry) = self.entry_mut(&path) else { continue };
            entry.seen_at = now;
            if let Some(view) = entry.live.view.clone().filter(|_| window.is_window_active()) {
                view.update(cx, |t, cx| {
                    // Behind a question's or a file's tab, what its agent did is not looked at.
                    if t.unseen && (group || t.agent_in_sight(crate::task::Who::Main) || t.agentless()) {
                        t.unseen = false;
                        cx.notify();
                    }
                });
            }
        }
    }

    /// The task in view, as it was left: its agent, paused or asleep, starts if its tab is in front.
    pub fn switch(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.switch_as(path, true, window, cx);
    }

    /// The task in view for a tab the caller brings to the front (a file kept
    /// in the sidebar, a question): its agent starts only if that is its own.
    pub(crate) fn switch_for_tab(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.switch_as(path, false, window, cx);
    }

    fn switch_as(&mut self, path: &Path, wake: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Another shown meanwhile: the one whose host is connecting stays out of view.
        self.hosts.host_shown = None;
        if self.entry_mut(path).is_some_and(|e| e.live.view.is_none()) && self.waits_for_host(path, true, window, cx) {
            return;
        }
        self.active_group = None;
        if self.active.as_deref() != Some(path) {
            if let Some(old) = self.active_view() {
                old.update(cx, |t, cx| {
                    t.autosave_all(cx);
                    t.set_visible(false, window, cx)
                });
            }
            if let Some(old) = self.active.clone().and_then(|a| self.entry_mut(&a)) {
                old.live.left_view = Some(std::time::Instant::now());
                if window.is_window_active() {
                    old.seen_at = state::now();
                }
            }
        }
        let Some(view) = self.load(path, window, cx) else { return };
        self.active = Some(path.to_path_buf());
        if let Some(entry) = self.entry_mut(path) {
            entry.last_active = state::now();
            entry.seen_at = state::now();
        }
        view.update(cx, |t, cx| {
            t.wake_language_servers(cx);
            if wake {
                t.wake_agent(window, cx);
            }
            t.set_visible(true, window, cx);
            t.warm_language_servers(cx);
            // Shown on a question's or a file's tab, what its agent did waits for its own.
            if t.agent_in_sight(crate::task::Who::Main) || t.agentless() {
                t.unseen = false;
            }
        });
        // A question in front is read by coming into view.
        let front = view.read(cx).questions_in_front();
        if let Some(entry) = self.entry_mut(path) {
            for q in entry.questions.iter_mut().filter(|q| front.contains(&q.id)) {
                q.unread = false;
            }
        }
        self.refresh_prs(true, window, cx);
        cx.notify();
    }

    /// Asks `gh` about the PRs of tasks: running ones every two minutes,
    /// the rest every ten, merged and closed ones hourly; `now` for the
    /// task just shown.
    fn refresh_prs(&mut self, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        use crate::pr::PrState;
        // Not while saving power: each asks GitHub. What is known stays on the rows.
        if crate::lsp::POWER_SAVING.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        use std::time::Duration;
        let mut due = Vec::new();
        let mut reviewed = Vec::new();
        // A remote project's too, once its host is connected: gh is asked here,
        // of the repository its origin there names.
        for p in self.projects.iter_mut().filter(|p| !p.chats && p.values().pull_requests && crate::hostfs::reachable(&p.path)) {
            // One task of the repository due, and those still open are asked with it, in
            // the one question for its branches: else each falls due on a tick of its own.
            let mut stale = Vec::with_capacity(p.tasks.len());
            for t in &p.tasks {
                let every = match &t.live.pr {
                    Some(pr) if matches!(pr.state, PrState::Merged | PrState::Closed) => Duration::from_secs(3600),
                    _ if t.live.view.is_some() => Duration::from_secs(120),
                    _ => Duration::from_secs(600),
                };
                let active = self.active.as_deref() == Some(t.path.as_path());
                let due = t.live.pr_checked.is_none_or(|at| at.elapsed() >= every || (now && active && at.elapsed() > Duration::from_secs(20)));
                stale.push(!t.main && t.live.busy.is_none() && due && (!now || active));
            }
            if !stale.contains(&true) {
                continue;
            }
            for (t, stale) in p.tasks.iter_mut().zip(stale) {
                if t.main || t.live.busy.is_some() {
                    continue;
                }
                let settled = t.live.pr.as_ref().is_some_and(|pr| matches!(pr.state, PrState::Merged | PrState::Closed));
                if stale || !settled {
                    t.live.pr_checked = Some(std::time::Instant::now());
                    due.push((p.path.clone(), t.path.clone(), t.branch.clone()));
                    // A review's branch is a colleague's: what they push since, fetched with it.
                    if t.review && stale {
                        reviewed.push(t.path.clone());
                    }
                }
            }
        }
        if due.is_empty() {
            return;
        }
        let reviewed_now = reviewed.clone();
        cx.spawn_in(window, async move |this, cx| {
            let found = cx
                .background_spawn(crate::procs::on_thread(move || {
                    for task in &reviewed {
                        let _ = crate::git::fetch_upstream(task);
                    }
                    // One question to GitHub for a repository's branches, not
                    // two for each; each on its own where that is not answered.
                    let mut found = Vec::with_capacity(due.len());
                    let mut by_repo: Vec<(PathBuf, Vec<(PathBuf, String)>)> = Vec::new();
                    for (repo, path, branch) in due {
                        match by_repo.iter_mut().find(|(known, _)| *known == repo) {
                            Some((_, tasks)) => tasks.push((path, branch)),
                            None => by_repo.push((repo, vec![(path, branch)])),
                        }
                    }
                    for (repo, tasks) in by_repo {
                        let branches: Vec<String> = tasks.iter().map(|(_, branch)| branch.clone()).collect();
                        match crate::pr::lookup_all(&repo, &branches) {
                            Some(prs) => found.extend(tasks.into_iter().map(|(path, _)| path).zip(prs)),
                            None => found.extend(tasks.into_iter().map(|(path, branch)| {
                                let pr = crate::pr::lookup(&path, &branch);
                                (path, pr)
                            })),
                        }
                    }
                    found
                }))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Fetched: the branch bar tells what came (Review again).
                for task in &reviewed_now {
                    if let Some(view) = this.entry_mut(task).and_then(|e| e.live.view.clone()) {
                        view.read(cx).wake_refresh();
                    }
                }
                for (path, pr) in found {
                    this.note_ci(&path, pr.as_ref());
                    if let Some(old) = this.find(&path).and_then(|(pi, ti)| this.projects[pi].tasks[ti].live.pr.clone()) {
                        this.request_changed(&path, &old, pr.as_ref(), window, cx);
                    }
                    // A PR merged since: its branch may be left on origin.
                    let merged = |pr: &Option<crate::pr::Pr>| pr.as_ref().is_some_and(|pr| pr.state == PrState::Merged);
                    if merged(&pr) && this.entry_mut(&path).is_some_and(|entry| !merged(&entry.live.pr)) {
                        if let Some((pi, _)) = this.find(&path) {
                            this.projects[pi].merged_checked = None;
                        }
                    }
                    let hint = this.find(&path).and_then(|(pi, _)| base_hint(pr.as_ref(), &this.projects[pi].values().base));
                    if let Some(entry) = this.entry_mut(&path) {
                        if let Some(pr) = &pr {
                            entry.set_pr_link(pr);
                        }
                        if let Some(view) = &entry.live.view {
                            let links = entry.links.clone();
                            view.update(cx, |t, cx| {
                                t.set_base_hint(hint);
                                t.pr = pr.clone();
                                t.links = links;
                                cx.notify();
                            });
                        }
                        entry.live.pr = pr;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Fetches the base branch of projects with a remote, each as often as
    /// Settings say; the task views see the new refs on their next poll.
    fn fetch_bases(&mut self, cx: &mut Context<Self>) {
        let minutes = state::settings().fetch_minutes;
        // Not while saving power: a fetch wakes the network for every project.
        if minutes == 0 || crate::lsp::POWER_SAVING.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let every = std::time::Duration::from_secs(u64::from(minutes) * 60);
        let now = std::time::Instant::now();
        // With each project, the other bases its tasks have (a request's branch, its New tasks from).
        let due: Vec<(PathBuf, Vec<String>)> = self
            .projects
            .iter()
            .filter(|p| !crate::hosts::is_remote(&p.path))
            .filter(|p| self.fetched.get(&p.path).is_none_or(|at| now.duration_since(*at) >= every))
            .map(|p| {
                let mut bases: Vec<String> = p.tasks.iter().filter(|t| !t.main).filter_map(|t| base_hint(t.live.pr.as_ref(), &p.values().base)).collect();
                bases.sort();
                bases.dedup();
                (p.path.clone(), bases)
            })
            .collect();
        if due.is_empty() {
            return;
        }
        for (path, _) in &due {
            self.fetched.insert(path.clone(), now);
        }
        cx.background_spawn(crate::procs::on_thread(move || {
            for (repo, bases) in due {
                if let Err(e) = git::fetch_base(&repo) {
                    if std::env::var_os("IDEAE_DEBUG").is_some() {
                        eprintln!("fetch {}: {e}", repo.display());
                    }
                }
                git::fetch_task_bases(&repo, &bases);
            }
        }))
        .detach();
    }

    /// Asks git what each task changed, in projects with more than one task.
    /// `now`: a turn just ended or a group came into view, and what the
    /// loaded tasks have read may be of before: git is asked for them. One
    /// not loaded is read again when its index, HEAD or base moved.
    fn refresh_touched(&mut self, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        let due: Vec<(PathBuf, PathBuf, Option<String>)> = self
            .projects
            .iter()
            .filter(|p| !crate::hosts::is_remote(&p.path) && p.tasks.iter().filter(|t| !t.main).count() > 1)
            .flat_map(|p| p.tasks.iter().filter(|t| !t.main && t.live.busy.is_none()).map(|t| (t.path.clone(), p.path.clone(), base_hint(t.live.pr.as_ref(), &p.values().base))))
            .collect();
        // A loaded task has read its changes already: git is asked for the others.
        let mut known = Vec::new();
        let mut ask = Vec::new();
        for (path, project, hint) in due {
            match self.find(&path).and_then(|(pi, ti)| self.projects[pi].tasks[ti].live.view.clone()) {
                Some(view) if !now => known.extend(view.read(cx).touched(cx).map(|files| (files, path))),
                loaded => ask.push((path, project, hint, loaded.is_some())),
            }
        }
        let read = self.overlap.touched_read.clone();
        cx.spawn_in(window, async move |this, cx| {
            let found = cx.background_spawn(async move { read.lock().unwrap_or_else(|e| e.into_inner()).read(&ask) }).await;
            let _ = this.update(cx, |this, cx| {
                let touched: std::collections::HashMap<_, _> = found.into_iter().chain(known).map(|(files, path)| (path, files)).collect();
                if touched != this.overlap.touched {
                    this.overlap.touched = touched;
                    this.find_shared();
                    cx.notify();
                }
                this.check_clashes(cx);
            });
        })
        .detach();
    }

    /// The load readout is in the title bar: chosen, and not while saving
    /// power (its numbers are not read then) nor presenting with readouts hidden.
    pub fn load_shown(&self, settings: &state::Settings) -> bool {
        settings.show_load
            && !(self.is_presenting() && settings.present_hide_readouts)
            && !crate::lsp::POWER_SAVING.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The readout samples only while it is seen in a window in use.
    pub fn sync_sysmon(&self, settings: &state::Settings, window: &Window, cx: &mut App) {
        let (seen, active) = (self.load_shown(settings), window.is_window_active());
        self.sysmon.update(cx, |m, _| m.show(seen, active));
    }

    /// Language servers of tasks out of view this long go to sleep;
    /// IDEAE_LSP_IDLE_SECS shortens it for tests.
    fn lsp_idle() -> std::time::Duration {
        let secs = std::env::var("IDEAE_LSP_IDLE_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(u64::from(state::settings().lsp_idle_minutes.max(1)) * 60);
        std::time::Duration::from_secs(secs)
    }

    /// Chat agents of tasks out of view this long stop; IDEAE_AGENT_IDLE_SECS
    /// shortens it for tests. Zero: they run on.
    fn agent_idle() -> std::time::Duration {
        let secs = std::env::var("IDEAE_AGENT_IDLE_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(u64::from(state::settings().agent_idle_minutes) * 60);
        std::time::Duration::from_secs(secs)
    }

    /// A server that ended by itself starts again, as the files that had it ask.
    fn restart_lost_language_servers(&mut self, cx: &mut Context<Self>) {
        for view in self.views() {
            if view.read(cx).lost_a_language_server() {
                view.update(cx, |t, cx| t.restart_lost_language_servers(cx));
            }
        }
    }

    fn sleep_idle_language_servers(&mut self, cx: &mut Context<Self>) {
        for view in self.views() {
            view.update(cx, |t, cx| t.drop_unused_language_servers(Self::lsp_idle(), cx));
        }
        // The window left as long: the task in view sleeps too, a rust-analyzer
        // holds gigabytes for nobody. Not while its agent works: it may ask them of problems.
        if self.window_left.is_some_and(|left| left.elapsed() >= Self::lsp_idle())
            && let Some(view) = self.active_view()
            && !view.read(cx).agent_busy()
            && !view.read(cx).question_busy()
            && !view.read(cx).asked_of_lately(Self::lsp_idle())
            && view.read(cx).has_language_servers()
        {
            view.update(cx, |t, cx| t.put_language_servers_to_sleep(cx));
        }
        for p in &self.projects {
            for t in &p.tasks {
                let (Some(view), Some(left)) = (&t.live.view, t.live.left_view) else { continue };
                if self.active.as_deref() != Some(t.path.as_path()) && left.elapsed() >= Self::lsp_idle() {
                    if view.read(cx).has_language_servers() && !view.read(cx).asked_of_lately(Self::lsp_idle()) {
                        view.update(cx, |t, cx| t.put_language_servers_to_sleep(cx));
                    }
                    // Its browser too, unless its agent may be driving a page right now.
                    if !view.read(cx).agent_busy() && !view.read(cx).question_busy() {
                        view.update(cx, |t, cx| t.put_pages_to_sleep(cx));
                    }
                }
                let agent_idle = Self::agent_idle();
                if !agent_idle.is_zero() && self.active.as_deref() != Some(t.path.as_path()) && left.elapsed() >= agent_idle {
                    view.update(cx, |t, cx| t.put_agent_to_sleep(cx));
                }
            }
        }
    }

    /// Pauses a task: its agent, terminals and servers stop, its teardown
    /// runs; its worktree and tabs stay for the next start, a click away.
    pub fn close_task(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.find(path).and_then(|(pi, ti)| self.projects[pi].tasks[ti].live.view.clone()) else {
            return;
        };
        let files = view.read(cx).sql_at_risk(cx);
        let again = path.to_path_buf();
        if self.ask_losing_sql(files, window, cx, move |w, window, cx| w.stop(&again, window, cx)) {
            return;
        }
        let (own, note) = (view.read(cx).agent_busy(), view.read(cx).question_pause_note());
        if own || note.is_some() {
            let mut told = String::new();
            if own {
                told.push_str("It is in the middle of a turn. ");
            }
            told.push_str("The task's terminals are stopped too.");
            if let Some(note) = note {
                told.push(' ');
                told.push_str(note);
            }
            let told = SharedString::from(told);
            let this = cx.weak_entity();
            let path = path.to_path_buf();
            window.open_alert_dialog(cx, move |dialog, _, _| {
                let (this, path) = (this.clone(), path.clone());
                dialog
                    .confirm()
                    .title("Stop the agent?")
                    .description(told.clone())
                    .ok_text("Stop")
                    .on_ok(move |_, window, cx| {
                        let _ = this.update(cx, |this, cx| this.stop(&path, window, cx));
                        true
                    })
            });
            return;
        }
        self.stop(path, window, cx);
    }

    pub(super) fn stop(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some((pi, ti)) = self.find(path) else { return };
        let entry = &mut self.projects[pi].tasks[ti];
        let Some(view) = entry.live.view.take() else { return };
        entry.session = view.read(cx).session(cx);
        entry.session.pause_agent();
        // What runs for its group ends with it: a check in it, a judge reading it.
        let group = entry.group.clone();
        if !group.is_empty() {
            self.stop_runs(&group, window, cx);
        }
        let entry = &mut self.projects[pi].tasks[ti];
        view.update(cx, |t, cx| t.shut_down(cx));
        // Their agents end with it; each goes on when its question is opened.
        for q in entry.questions.iter_mut().filter(|q| q.closed == 0) {
            q.asleep = true;
        }
        // Their subagents end with them: no rows left of them, none "at work".
        // Nor found again in their files when it goes on.
        for row in entry.live.children.drain(..) {
            entry.live.children_gone.insert(row.child.id);
        }
        // Nor waited for: a turn of before does not end when it goes on.
        entry.live.waiting.clear();
        entry.live.child_readers.clear();
        entry.live.child_plans.clear();
        // Paused as any task is, the main thread too: the branch work starts
        // from is one click away, with its tabs.
        if !entry.main {
            self.teardown(path, window, cx);
        }
        if self.active.as_deref() == Some(path) {
            self.active = None;
            // Not one out of the window: another space's, or left out of a presentation.
            let next = self
                .projects
                .iter()
                .enumerate()
                .flat_map(|(pi, p)| p.tasks.iter().enumerate().map(move |(ti, t)| (pi, ti, t)))
                .filter(|(pi, ti, t)| t.live.view.is_some() && self.shows(*pi, *ti))
                .map(|(_, _, t)| t)
                .max_by_key(|t| t.last_active);
            if let Some(next) = next.map(|t| t.path.clone()) {
                self.switch(&next, window, cx);
            }
        }
        self.save_later(cx);
        crate::procs::trim_memory_later();
        cx.notify();
    }

    /// A new title for a task; its branch and worktree stay as they are.
    pub fn rename_task_dialog(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.entry_mut(path) else { return };
        // The main thread unnamed shows its agent's name or its branch: kept as a title, it would not follow them.
        let current = if entry.main { entry.title.clone() } else { entry.label() };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Task title"));
        input.update(cx, |i, cx| {
            i.set_value(current, window, cx);
            i.select_all(window, cx);
        });
        let path = path.to_path_buf();
        let apply = {
            let (input, path) = (input.clone(), path.clone());
            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                // Empty: named as by default again (by its agent, its branch).
                let title = input.read(cx).value().trim().to_string();
                // The variants of a task are one task by name.
                let group = this.entry_mut(&path).map(|entry| entry.group.clone()).unwrap_or_default();
                for entry in this.projects.iter_mut().flat_map(|p| &mut p.tasks) {
                    if entry.path == path || (!group.is_empty() && entry.group == group) {
                        entry.title = title.clone();
                    }
                }
                this.save_later(cx);
                window.close_dialog(cx);
                cx.notify();
            }
        };
        let this = cx.weak_entity();
        let focused = std::rc::Rc::new(std::cell::Cell::new(false));
        window.open_dialog(cx, move |dialog, _, _| {
            let (input, focused, this, apply) = (input.clone(), focused.clone(), this.clone(), apply.clone());
            dialog
                .title("Rename task")
                .w(px(480.))
                // Enter in the input reaches the dialog.
                .on_ok({
                    let (this, apply) = (this.clone(), apply.clone());
                    move |_, window, cx| {
                        let _ = this.update(cx, |this, cx| apply(this, window, cx));
                        false
                    }
                })
                .content(move |content, window, cx| {
                    if !focused.replace(true) {
                        let input = input.clone();
                        window.defer(cx, move |window, cx| input.read(cx).focus_handle(cx).focus(window, cx));
                    }
                    content.child(
                        v_flex()
                            .gap_1()
                            .child(Input::new(&input))
                            .child(div().text_xs().text_color(cx.theme().muted_foreground).child("The branch keeps its name. Empty: the name its agent gives it.")),
                    )
                })
                .footer(h_flex().justify_end().child(Button::new("rename-task").primary().label("Rename").on_click(
                    move |_, window, cx| {
                        let apply = apply.clone();
                        let _ = this.update(cx, |w, cx| apply(w, window, cx));
                    },
                )))
        });
    }

    /// One of the tasks of the last run, its view still to be made.
    pub(crate) fn coming_back(&self, path: &Path) -> bool {
        self.restoring.iter().any(|p| p == path)
    }

    /// Classes, files, symbols, commands and text in one list (Shift
    /// twice): the task in view's, the window's commands without one.
    pub fn search_everywhere(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<crate::everywhere::Everywhere> {
        let entries = self.palette_entries(cx);
        let task = self.active_view();
        let (root, files, symbols) = match &task {
            Some(task) => {
                let (root, files, symbols) = task.read(cx).search_sources();
                (Some(root), files, symbols)
            }
            None => (None, Default::default(), None),
        };
        let task = task.map(|t| t.downgrade()).unwrap_or_else(WeakEntity::new_invalid);
        crate::everywhere::open(root, files, symbols, entries, task, window, cx)
    }

    /// A task marked a review by hand, or not one any more: one made outside
    /// Review… is a colleague's branch too. Push then asks first, and Review
    /// again and Mark reviewed are offered.
    pub fn toggle_review(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(entry) = self.entry_mut(path) else { return };
        entry.review = !entry.review;
        let (review, view) = (entry.review, entry.live.view.clone());
        if let Some(view) = view {
            view.update(cx, |t, cx| t.set_as_review(review, cx));
        }
        self.save_later(cx);
        cx.notify();
    }

    pub fn toggle_star(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(entry) = self.entry_mut(path) {
            entry.starred = !entry.starred;
        }
        self.save_later(cx);
        cx.notify();
    }

    /// Opens the project's own worktree as a task, adding it to the list.
    pub fn open_main(&mut self, project: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.projects.get_mut(project) else { return };
        if !p.tasks.iter().any(|t| t.main) {
            p.tasks.insert(
                0,
                TaskEntry {
                    path: p.path.clone(),
                    // The task tells its branch once it has read it.
                    branch: String::new(),
                    title: String::new(),
                    main: true,
                    starred: false,
                    last_active: 0,
                    session: TaskSession::default(),
                    port_slot: 0,
                    ..Default::default()
                },
            );
        }
        p.collapsed = false;
        let path = p.path.clone();
        self.switch(&path, window, cx);
        if let Some(view) = self.active_view() {
            view.update(cx, |t, cx| t.show_view(0, window, cx));
        }
        // Its branch, for the list.
        self.sync_worktrees(window, cx);
    }

    /// `given`: its prompt is sent, not left for you to finish.
    pub(super) fn create_worktree_task(&mut self, project: usize, title: String, prompt: String, notes: Vec<String>, agents: Vec<String>, given: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Variants are sent their prompt anyway.
        if notes.len() > 1 {
            return self.create_variants(project, title, prompt, notes, agents, window, cx);
        }
        // A colleague's request pasted: a task on its branch.
        if let Some((kind, number, url)) = title.split_whitespace().find_map(|w| crate::integrations::request_of_url(w).map(|(k, n)| (k, n, w.to_string()))) {
            return self.create_request_task(project, kind, number, url, prompt, agents, given, window, cx);
        }
        let Some(p) = self.projects.get(project) else { return };
        let branch = naming::branch_name_as(&title, &p.values().branch);
        self.create_task_on_branch(project, branch, title, prompt, agents, given, false, window, cx);
    }

    /// A task on `branch`: origin's of that name when it has one (git), else
    /// a new one from the base. `review`: on a colleague's branch, to review.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn create_task_on_branch(
        &mut self,
        project: usize,
        branch: String,
        title: String,
        prompt: String,
        agents: Vec<String>,
        given: bool,
        review: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.projects.get(project) else { return };
        let (repo, base) = (p.path.clone(), p.values().base.clone());
        let path = git::task_worktree_dir(&repo, &branch);
        if let Some(why) = self.task_in_the_way(project, &path, &branch) {
            window.push_notification(Notification::error(why).title("Could not create the task"), cx);
            return;
        }
        let p = &mut self.projects[project];
        p.collapsed = false;
        let links = crate::integrations::tickets::links_for_task(&title, &prompt, &crate::integrations::of_resolved(&p.resolved));
        p.tasks.push(TaskEntry {
            path: path.clone(),
            branch: branch.clone(),
            links,
            links_read: true,
            title,
            last_active: state::now(),
            live: TaskLive { busy: Some("creating…".into()), ..Default::default() },
            prompt: prompt.clone(),
            created: state::now(),
            agent: agents_ui::pick_profile(agents.first().map_or("", String::as_str)),
            choices: agents_ui::pick_choices(agents.first().map_or("", String::as_str)),
            fresh: true,
            review,
            ..Default::default()
        });
        if let Some(link) = self.projects[project].tasks.last().and_then(|t| t.ticket().cloned()) {
            self.ask_for_integration(project, &link, window, cx);
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let copy_env = state::settings().copy_env;
            let result = cx
                .background_spawn(async move {
                    let copy = crate::project_config::resolve(&repo).config.task.copy;
                    let copy_env = copy_env && copy.is_none();
                    // A review is of a branch there is, never a new one from the base.
                    let made = if review { git::review_worktree(&repo, &branch, copy_env) } else { git::new_task_worktree(&repo, &branch, &base, copy_env) };
                    if let (Ok((dir, _)), Some(copy)) = (&made, copy) {
                        crate::project_config::copy_ignored(&repo, dir, &copy);
                    }
                    made
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok((_, told)) => {
                        if let Some(entry) = this.entry_mut(&path) {
                            entry.live.busy = None;
                        }
                        // Not from the base: on origin's branch of its name, or one here.
                        if let Some(told) = told {
                            window.push_notification(Notification::info(told).title("On a branch there was already").autohide(false), cx);
                        }
                        // One an agent started runs out of view: what you look at stays.
                        let spawned = this.entry_mut(&path).is_some_and(|entry| entry.spawned_by.is_some());
                        if spawned {
                            this.load(&path, window, cx);
                        } else {
                            this.switch(&path, window, cx);
                        }
                        this.task_made(&path, window, cx);
                        this.check_ticket(&path, window, cx);
                        // To its own agent: the task in view is another when the switch did not happen.
                        let view = this.entry_mut(&path).and_then(|entry| entry.live.view.clone());
                        if let (false, Some(view)) = (prompt.is_empty(), view) {
                            // Sent when Settings say so, and always when nobody is there to press Enter (IDEAE_NEW_TASK,
                            // an agent's task) or there is nothing to finish (a prompt the dialog filled).
                            let send = state::settings().send_new_prompt || spawned || given || std::env::var_os("IDEAE_NEW_TASK").is_some();
                            view.update(cx, |t, cx| t.queue_prompt(prompt, send, window, cx));
                        }
                    }
                    Err(e) => {
                        this.drop_unmade(&path);
                        window.push_notification(Notification::error(e).title("Could not create the task"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A binary downloaded and run is in no list of applications, and
    /// cannot be found there or pinned: said once, with the way to add it.
    /// Not written by itself: files in the home folder are the user's to ask for.
    fn tell_unlisted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A run on a scratch state is a test: the launcher is the user's own.
        if self.desk.listed || self.told_unlisted || cfg!(test) || std::env::var_os("IDEAE_STATE").is_some() {
            return;
        }
        self.told_unlisted = true;
        self.save_later(cx);
        let this = cx.weak_entity();
        let note = Notification::info("It is not in the list of applications yet: it cannot be found there or pinned. Window → Add to Applications does the same later.")
            .title("Add ideae to your applications?")
            .autohide(false)
            .action(move |_, _, cx| {
                let (this, me) = (this.clone(), cx.entity().downgrade());
                gpui_kit::component::button::Button::new("list-app").xsmall().outline().label("Add to Applications").on_click(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.list_app(window, cx));
                    let _ = me.update(cx, |note, cx| note.dismiss(window, cx));
                })
            });
        window.push_notification(note, cx);
    }

    /// Lists the app with the applications: a launcher entry and its icon,
    /// or a Start menu shortcut. Off the UI thread, and told how it went.
    pub fn list_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let (done, desk) = cx.background_spawn(async { (crate::desktop::install(), crate::desktop::standing()) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.desk = desk;
                let note = match done {
                    Ok(told) => Notification::info(told),
                    Err(why) => Notification::error(why),
                };
                window.push_notification(note.title("Add to Applications"), cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Pins the app to the GNOME dash, or takes it off; the entry is
    /// written first when there is none.
    pub fn toggle_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pinned = self.desk.pinned;
        cx.spawn_in(window, async move |this, cx| {
            let (done, desk) = cx
                .background_spawn(async move {
                    let done = if pinned { Ok(crate::desktop::unpin()) } else { crate::desktop::pin() };
                    (done, crate::desktop::standing())
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.desk = desk;
                if let Err(why) = done {
                    window.push_notification(Notification::error(why).title("Pin to dash"), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ projects

    /// Adds a repository (by any path inside it) and returns its index.
    /// Not the chats' folder: it is no project (chats.rs).
    pub fn add_project(&mut self, path: &Path) -> Option<usize> {
        Some(self.add_project_root(project_root(path).filter(|root| !chats::holds(root))?))
    }

    fn add_project_root(&mut self, root: PathBuf) -> usize {
        if let Some(ix) = self.projects.iter().position(|p| p.path == root) {
            return ix;
        }
        // A project added while a space is in the window is one of that space.
        let mut project = Project::new(root);
        project.space = self.space.clone();
        self.projects.push(project);
        self.projects.len() - 1
    }

    pub fn add_project_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Add".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match picked.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) => return,
                // No folder picker (no desktop portal): say how else to add one.
                _ => {
                    let _ = this.update_in(cx, |_, window, cx| {
                        let told = "The folder picker is not available here. Start ideae with the repository instead: ideae /path/to/repo";
                        window.push_notification(Notification::error(told).title("Add project"), cx);
                    });
                    return;
                }
            };
            let picked_any = !paths.is_empty();
            // The chats' folder is not one to add: a chat goes into a project from its line over the tabs.
            let (roots, of_chats) = cx
                .background_spawn(async move {
                    let (of_chats, rest): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|path| chats::holds(path));
                    (rest.iter().filter_map(|path| project_root(path)).filter(|root| !chats::holds(root)).inspect(|root| { git::adopt(root); }).collect::<Vec<_>>(), !of_chats.is_empty())
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if of_chats {
                    window.push_notification(Notification::info("That is ideae's own folder of chats, not a project: a chat goes on in a project from To a project… over its tabs.").title("Add project"), cx);
                } else if picked_any && roots.is_empty() {
                    window.push_notification(Notification::error("Not in a git repository: a project is a git repository's folder.").title("Add project"), cx);
                }
                for root in roots {
                    this.add_project_root(root);
                }
                this.sync_worktrees(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn remove_project(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.projects.get(ix) else { return };
        let running: Vec<PathBuf> = p.tasks.iter().filter(|t| t.live.view.is_some()).map(|t| t.path.clone()).collect();
        let name = p.name.clone();
        let path = p.path.clone();
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (this, running, path) = (this.clone(), running.clone(), path.clone());
            dialog
                .confirm()
                .title(format!("Remove {name} from the list?"))
                .description(if crate::hosts::is_remote(&path) {
                    "It stays on its machine, with its tasks, for its own window and others; running tasks here are stopped. Shown again from its machine's row below the projects."
                } else {
                    "Its files and worktrees stay on disk; running tasks are stopped."
                })
                .ok_text("Remove")
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        for task in &running {
                            this.stop(task, window, cx);
                        }
                        this.projects.retain(|p| p.path != path);
                        // Another machine's stays there, with its deferred tasks: shown no more here, offered again.
                        if let Some((host, _)) = crate::hosts::split(&path) {
                            #[cfg(unix)]
                            this.find_more_elsewhere(&host);
                            let _ = host;
                        } else {
                            // Its deferred tasks no longer come back: archives like the others.
                            let (root, project) = (this.archive_dir.clone(), path.clone());
                            cx.background_spawn(async move { crate::archive::undefer_project(&root, &project) }).detach();
                        }
                        cx.notify();
                    });
                    true
                })
        });
    }

    /// Brings the task list in line with `git worktree list`: worktrees made
    /// outside the app appear, removed ones go.
    pub fn sync_worktrees(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A remote project's worktrees are listed on its host, once it is connected.
        let repos: Vec<(PathBuf, std::collections::BTreeMap<PathBuf, PathBuf>)> = self
            .projects
            .iter()
            .filter(|p| !crate::hosts::is_remote(&p.path) || crate::hostfs::reachable(&p.path))
            .map(|p| (p.path.clone(), p.made_by_agents.clone()))
            .collect();
        // The branch each task owns, and since when.
        let owned: std::collections::HashMap<PathBuf, (String, u64)> =
            self.projects.iter().flat_map(|p| &p.tasks).filter(|t| t.owns_branch()).map(|t| (t.path.clone(), (t.branch.clone(), t.created))).collect();
        cx.spawn_in(window, async move |this, cx| {
            let lists = cx
                .background_spawn(async move {
                    repos
                        .into_iter()
                        .map(|(r, made)| {
                            let worktrees = git::worktrees(&r);
                            // Where each task's worktree is, and whether a branch it is on is its own work renamed.
                            let heads: std::collections::HashMap<PathBuf, (git::Head, bool)> = worktrees
                                .iter()
                                .skip(1)
                                .filter_map(|w| {
                                    let (own, since) = owned.get(&w.path)?;
                                    let head = git::head_of(&w.path, &w.branch);
                                    let grew = head.doing.is_none() && !head.branch.is_empty() && git::grew_from(&w.path, own, &head.branch, *since);
                                    Some((w.path.clone(), (head, grew)))
                                })
                                .collect();
                            let all: Vec<PathBuf> = worktrees.iter().map(|w| w.path.clone()).collect();
                            // An agent's worktrees, with what they hold beyond the branch they came from.
                            let sides: std::collections::HashMap<PathBuf, side::Side> = worktrees
                                .iter()
                                .skip(1)
                                .filter(|w| !w.in_use())
                                .filter_map(|w| {
                                    // Whose it is, as its agent's hook told, before what its place says.
                                    let parent = made
                                        .get(&w.path)
                                        .map(|task| all.contains(task).then(|| task.clone()))
                                        .or_else(|| side::made_by_agent(&w.path, &all))?;
                                    let from = parent.as_ref().unwrap_or(&all[0]);
                                    let base = worktrees.iter().find(|o| &o.path == from).map(|o| o.branch.clone()).unwrap_or_default();
                                    let (ahead, dirty) = git::work_beyond_kept(&w.path, &base);
                                    // Claude Code's notes of it are on its machine.
                                    let child = if crate::hosts::is_remote(&w.path) { None } else { side::subagent(&w.path, from) };
                                    let about = child.as_ref().and_then(|c| c.about.clone());
                                    Some((w.path.clone(), side::Side { parent, ahead, dirty, about, child }))
                                })
                                .collect();
                            // Removed since: forgotten. One not made yet (its hook comes
                            // before the command runs) is not on disk either way.
                            let gone: Vec<PathBuf> = made.keys().filter(|path| !all.contains(path) && crate::hostfs::stat(path).is_err()).cloned().collect();
                            (worktrees, sides, r, gone, heads)
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let restoring = this.restoring.clone();
                for (worktrees, mut sides, repo, gone, mut heads) in lists {
                    let Some(p) = this.projects.iter_mut().find(|p| p.path == repo) else { continue };
                    for path in gone {
                        p.made_by_agents.remove(&path);
                    }
                    // Not readable now (unmounted, git missing): leave it be.
                    if worktrees.first().is_none_or(|w| w.path != repo) {
                        continue;
                    }
                    // Not a repository, or git cannot read it now: its tasks stay.
                    if worktrees[0].branch == git::NO_GIT {
                        match p.tasks.iter_mut().find(|t| t.main) {
                            Some(main) => main.branch.clear(),
                            None => p.tasks.insert(0, TaskEntry { path: p.path.clone(), main: true, ..Default::default() }),
                        }
                        continue;
                    }
                    // Worktrees locked by a live process (Claude Code subagents)
                    // are that process's for now: not tasks.
                    let worktrees: Vec<_> = worktrees.into_iter().enumerate().filter(|(i, w)| *i == 0 || !w.in_use()).map(|(_, w)| w).collect();
                    for wt in worktrees.iter().skip(1) {
                        // One the user made a task of keeps being theirs.
                        let side = sides.remove(&wt.path);
                        match p.tasks.iter_mut().find(|t| t.path == wt.path) {
                            Some(t) => {
                                let was = t.branch.clone();
                                match heads.remove(&wt.path).filter(|_| t.owns_branch()) {
                                    Some((head, grew)) => {
                                        if grew {
                                            t.branch = head.branch.clone();
                                        }
                                        t.live.head = head.off(&t.branch).is_some().then_some(head);
                                    }
                                    None => {
                                        t.branch = wt.branch.clone();
                                        t.live.head = None;
                                    }
                                }
                                // Renamed: how far its review was read goes with the name.
                                if !was.is_empty() && !t.branch.is_empty() && was != t.branch {
                                    let (path, new) = (t.path.clone(), t.branch.clone());
                                    cx.background_spawn(async move { git::rename_review_mark(&path, &was, &new) }).detach();
                                }
                                if let Some(view) = t.live.view.clone() {
                                    let (own, off) = (t.branch.clone(), t.live.head.as_ref().and_then(|h| h.off(&t.branch)));
                                    view.update(cx, |v, cx| v.set_own_branch(own, off, cx));
                                }
                                t.live.locked = wt.locked.clone();
                                t.live.side = side.filter(|_| t.title.is_empty() && t.group.is_empty() && t.prompt.is_empty());
                            }
                            None => p.tasks.push(TaskEntry {
                                path: wt.path.clone(),
                                branch: wt.branch.clone(),
                                title: String::new(),
                                main: false,
                                starred: false,
                                last_active: 0,
                                session: TaskSession::default(),
                                port_slot: 0,
                                live: TaskLive { locked: wt.locked.clone(), side, ..Default::default() },
                                ..Default::default()
                            }),
                        }
                    }
                    // Every project has its main thread, paused until opened.
                    if !p.tasks.iter().any(|t| t.main) {
                        p.tasks.insert(0, TaskEntry { path: p.path.clone(), main: true, ..Default::default() });
                    }
                    if let Some(main) = p.tasks.iter_mut().find(|t| t.main) {
                        main.branch = worktrees[0].branch.clone();
                    }
                    // One of the last run not loaded yet is as good as loaded:
                    // dropped here, its terminals would be ended as nobody's.
                    p.tasks.retain(|t| {
                        t.main || t.live.busy.is_some() || t.live.view.is_some() || restoring.contains(&t.path) || worktrees.iter().any(|w| w.path == t.path)
                    });
                }
                this.dissolve_lonely_groups();
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ order

    pub fn move_project(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from == to || from >= self.projects.len() || to > self.projects.len() {
            return;
        }
        let p = self.projects.remove(from);
        let to = if to > from { to - 1 } else { to };
        self.projects.insert(to.min(self.projects.len()), p);
        cx.notify();
    }

    /// Moves a task within its project to just before `to` (or the end).
    pub fn move_task(&mut self, path: &Path, project: usize, to: Option<usize>, cx: &mut Context<Self>) {
        let Some((pi, from)) = self.find(path) else { return };
        if pi != project {
            return;
        }
        let tasks = &mut self.projects[pi].tasks;
        let task = tasks.remove(from);
        let to = to.map_or(tasks.len(), |to| if to > from { to - 1 } else { to }).min(tasks.len());
        tasks.insert(to, task);
        cx.notify();
    }

    /// What the agent of a task said, as far as it is to be shown: not
    /// while presenting, not when turned off. Whole, for a notification.
    pub fn said_shown(&self, view: &Entity<crate::task::TaskView>, cx: &App) -> Option<SharedString> {
        if self.is_presenting() || !state::with_settings(|s| s.show_said) {
            return None;
        }
        view.read(cx).agent.shown_said().map(|said| said.whole.clone())
    }

    /// Power saving: stops every language server and starts none until
    /// turned off, when the open files get theirs again.
    /// What the agents of the tasks that run have used: each transcript
    /// read again only when it was written to, off the UI thread.
    pub fn refresh_usage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_usage_of(None, window, cx);
    }

    /// Every few seconds: the transcripts of agents at work whose plan is
    /// read from there (Codex's), so a step done is taken soon after it is.
    fn follow_working_plans(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    /// What the agents' transcripts say they used (and Codex's plan): of
    /// all open tasks, or of `only` those.
    fn refresh_usage_of(&mut self, only: Option<std::collections::HashSet<PathBuf>>, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.reading_usage, true) {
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
                let aged = self.usage.get(&t.path).is_some_and(|(_, u)| u.recent_ages != 0 && now >= u.recent_ages);
                if t.live.view.is_none() && !aged {
                    return None;
                }
                if aged {
                    aged_out.push(t.path.clone());
                }
                let before = self.usage.get(&t.path).filter(|_| !aged).and_then(|(written, _)| *written);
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
                Some((t.path.clone(), q.id, who, self.question_usage.get(&(t.path.clone(), q.id)).copied().flatten()))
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
                this.reading_usage = false;
                // What is kept by task goes when the task has left the list.
                let listed: std::collections::HashSet<PathBuf> = this.projects.iter().flat_map(|p| &p.tasks).map(|t| t.path.clone()).collect();
                this.usage.retain(|path, _| listed.contains(path));
                this.usage_warned.retain(|path| listed.contains(path));
                crate::project_config::retain_tasks(&listed);
                this.last_in_space.retain(|_, path| listed.contains(path));
                this.question_usage.retain(|(path, n), _| this.projects.iter().flat_map(|p| &p.tasks).any(|t| t.path == *path && t.questions.iter().any(|q| q.id == *n && q.closed == 0)));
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
                    this.question_usage.insert((path, n), written);
                }
                // Aged and not read again (its transcript gone, its agent changed or no longer known): its day is taken
                // as gone, the count emptied, rather than kept for good and looked for at every refresh.
                for path in aged_out.iter().filter(|path| !read.iter().any(|(read, _, _)| read == *path)) {
                    if let Some((_, usage)) = this.usage.get_mut(path) {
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
                    if this.usage.get(&path).is_some_and(|(_, before)| before.spent() > usage.spent()) {
                        this.usage_warned.remove(&path);
                    }
                    // Read again only as the day passed, nothing new written: no news of its agent, nothing to warn of.
                    let aged = aged_out.contains(&path) && this.usage.get(&path).is_some_and(|(was, _)| *was == written);
                    if !aged && limit > 0 && usage.spent() >= limit && this.shows_path(&path) && this.usage_warned.insert(path.clone()) {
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
                    this.usage.insert(path, (written, usage));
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
        let changed = shown != self.usage_shown;
        self.usage_shown = shown;
        changed
    }

    /// What all the tasks' agents took in the last day.
    pub fn tokens_of_the_day(&self) -> u64 {
        // Of the space in the window: what the others took is theirs to show.
        self.usage.iter().filter(|(path, _)| self.find(path).is_some_and(|(pi, ti)| self.task_in_space(pi, ti))).map(|(_, (_, usage))| usage.recent).sum()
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
            for (path, (_, usage)) in self.usage.iter().filter(|(_, (_, usage))| !usage.limits.is_empty()) {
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
            for (path, (_, usage)) in &self.usage {
                if self.find(path).filter(|&(pi, ti)| self.task_in_space(pi, ti)).is_none() {
                    continue;
                }
                let name = s.profile(&usage.profile).map_or_else(|| "Other".to_string(), |p| p.name.clone());
                *by.entry(name).or_default() += usage.recent;
            }
        });
        by.into_iter().filter(|(_, n)| *n > 0).collect()
    }

    /// The system kept from sleeping while a task works, as the settings say.
    fn keep_awake(&mut self, cx: &mut Context<Self>) {
        let (on, battery) = state::with_settings(|s| (s.keep_awake, s.keep_awake_on_battery));
        // Agents of this machine: another's keeps itself up (its daemon), this one need not.
        let working = on && self.projects.iter().flat_map(|p| &p.tasks).any(|t| !crate::hosts::is_remote(&t.path) && t.live.view.as_ref().is_some_and(|v| v.read(cx).at_work()));
        self.awake.want(working, !battery);
    }

    /// The battery low and in use, and power not saved: said once as it
    /// runs down, with the way to save. Read off the UI thread.
    fn look_at_battery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !state::with_settings(|s| s.battery_hint) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let read = cx.background_spawn(async { crate::battery::read() }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let (tell, told) = crate::battery::tell(read, this.battery_told);
                this.battery_told = told;
                if !tell || crate::lsp::POWER_SAVING.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                let full = read.map_or(0, |(full, _)| full);
                let this = cx.weak_entity();
                let note = Notification::info(format!("The battery is at {full}%. Power save mode stops the language servers, the background fetch, the pull request status and the load readout; File → Power Save Mode, or the battery in the title bar."))
                    .title("Save power?")
                    .autohide(false)
                    .action(move |_, _, cx| {
                        let (this, me) = (this.clone(), cx.entity().downgrade());
                        gpui_kit::component::button::Button::new("battery-save").xsmall().outline().label("Turn it on").on_click(move |_, window, cx| {
                            let _ = this.update(cx, |this, cx| {
                                if !crate::lsp::POWER_SAVING.load(std::sync::atomic::Ordering::Relaxed) {
                                    this.toggle_power_saving(cx);
                                }
                            });
                            let _ = me.update(cx, |note, cx| note.dismiss(window, cx));
                        })
                    });
                window.push_notification(note, cx);
            });
        })
        .detach();
    }

    /// The interface text a point larger or smaller, or as the system's (Ctrl+Alt+=, -, 0).
    pub fn step_interface_text(&mut self, by: Option<f32>, cx: &mut Context<Self>) {
        let mut settings = state::settings();
        crate::ui_scale::step(&mut settings, by);
        self.apply_settings(settings, cx);
    }

    pub fn toggle_power_saving(&mut self, cx: &mut Context<Self>) {
        let on = !crate::lsp::POWER_SAVING.load(std::sync::atomic::Ordering::Relaxed);
        crate::lsp::POWER_SAVING.store(on, std::sync::atomic::Ordering::Relaxed);
        for view in self.views() {
            view.update(cx, |t, cx| t.set_language_servers(!on, cx));
        }
        crate::predict::power_saving(on, cx);
        cx.notify();
    }

    fn check_build(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(exe) = self.build.check() else { return };
        cx.spawn_in(window, async move |this, cx| {
            let version = cx.background_spawn(async move { crate::build_watch::probe(exe) }).await;
            let _ = this.update(cx, |this, cx| {
                this.build.found(version);
                cx.notify();
            });
        })
        .detach();
    }

    /// What starts the agent of a task, and its session recorded: a task
    /// just made begins one (under an id the app chooses, when the agent
    /// takes one); another resumes its latest, by id when known, else the
    /// latest in its folder. The command line's agent goes over Settings;
    /// an agent's own worktree gets none, a shell for looking.
    fn launch_for(&mut self, path: &Path) -> Option<crate::agents::Launch> {
        use crate::agents::{Launch, Start};
        let (pi, ti) = self.find(path)?;
        let project_agent = self.projects[pi].values().agent.clone();
        let t = &mut self.projects[pi].tasks[ti];
        if t.live.side.is_some() {
            return None;
        }
        // The variants of a task: the same question in every one of them is what nobody sits through.
        let unasked = !t.group.is_empty();
        let profile = match &self.agent_override {
            Some(None) => return None,
            Some(Some(command)) => crate::agents::Profile { id: String::new(), ..crate::agents::Profile::from_command(command) },
            None => {
                let (agents, default) = crate::agents::profiles_for(&t.path);
                let last = t.sessions.last().map(|s| s.profile.clone()).unwrap_or_default();
                crate::agents::resolve(&agents, &[&last, &t.agent], Some(&project_agent), &default)?.clone()
            }
        };
        let same = t.sessions.last().is_some_and(|s| s.profile == profile.id);
        let start = if t.fresh && same {
            // Recorded already and never run (Continue with another agent).
            Start::New(t.sessions.last().and_then(|s| s.id.clone()))
        } else if same && t.asked > 0 && t.sessions.last().is_some_and(|s| s.id.is_none()) {
            // The latest session in the folder may be a question's.
            Start::New(None)
        } else if same {
            crate::agents::start_of(t.sessions.last())
        } else if !t.fresh && t.sessions.is_empty() && t.asked == 0 {
            // A task of before sessions were kept: as then, and its id is learned from the agent.
            t.sessions.push(state::AgentSession { profile: profile.id.clone(), id: None, started: state::now() });
            Start::Last
        } else {
            let id = profile.adapter().chooses_session_id().then(crate::agents::uuid);
            t.sessions.push(state::AgentSession { profile: profile.id.clone(), id: id.clone(), started: state::now() });
            Start::New(id)
        };
        t.fresh = false;
        Some(Launch { unasked, options: t.choices.clone(), ..Launch::new(profile, start, crate::hosts::split(path).map(|(host, _)| host)) })
    }

    /// New settings: they go to the state, and what they change now
    /// changes (new tasks' agent, language servers of open files).
    pub fn apply_settings(&mut self, mut new: state::Settings, cx: &mut Context<Self>) {
        let old = state::settings();
        let licence = new.lsp_licence.take().map(|key| key.trim().to_string()).filter(|key| key != crate::agents::MASK);
        let licence_changed = licence.as_ref().is_some_and(|key| crate::secrets::get(crate::lsp::INTELEPHENSE_LICENCE).as_ref() != Some(key));
        match licence.as_deref() {
            Some("") => crate::secrets::remove(crate::lsp::INTELEPHENSE_LICENCE),
            Some(key) => crate::secrets::set(crate::lsp::INTELEPHENSE_LICENCE, key),
            None => {}
        }
        state::set_settings(new.clone());
        self.resolve_projects(cx);
        // The keys of profiles that are gone.
        for scope in crate::secrets::scopes() {
            if scope.starts_with("lsp:") || crate::integrations::secret_store::is_token_scope(&scope) {
                continue;
            }
            let (profile, name) = scope.split_once('/').unwrap_or_default();
            if !new.agents.iter().any(|p| p.id == profile && p.secrets.contains(name)) {
                crate::secrets::remove(&scope);
            }
        }
        self.on_settings_changed(&old, &new, licence_changed, cx);
        let _ = self.recount_usage();
        self.save_later(cx);
        cx.notify();
    }

    /// What changes now when settings change, here or in another window
    /// (elsewhere.rs): the look, keys, language servers, agents' settings.
    /// `servers_again`: the language servers start again whatever changed.
    pub(crate) fn on_settings_changed(&mut self, old: &state::Settings, new: &state::Settings, servers_again: bool, cx: &mut Context<Self>) {
        if !cfg!(test) {
            gpui_kit::base::input::HUMP_WORDS.store(new.hump_words, std::sync::atomic::Ordering::Relaxed);
        }
        if (old.theme.as_str(), old.dark_theme(), old.color_blind) != (new.theme.as_str(), new.dark_theme(), new.color_blind) {
            theme::choose(&new.theme, new.dark_theme(), cx);
            theme::set_color_blind(new.color_blind);
            theme::apply_everywhere(self.appearance, cx);
        }
        if old.inlay_hints != new.inlay_hints || old.blame_at_line_end != new.blame_at_line_end || old.line_blame != new.line_blame {
            for view in self.views() {
                view.update(cx, |t, cx| t.code_settings_changed(cx));
            }
        }
        if old.notices_at != new.notices_at {
            theme::place_notices(cx);
        }
        if old.code_font != new.code_font {
            theme::set_code_font(&new.code_font, cx);
        }
        if old.ligatures != new.ligatures {
            theme::set_ligatures(new.ligatures, cx);
        }
        if old.interface_text != new.interface_text {
            let size = crate::ui_scale::interface_text(&new);
            // Out of this window's update: every window is told, this one too.
            cx.defer(move |cx| crate::ui_scale::set(size, cx));
        }
        if theme::terminal_appearance(&old) != theme::terminal_appearance(&new) {
            let appearance = theme::terminal_appearance(&new);
            for view in self.views() {
                view.update(cx, |t, cx| t.set_terminal_appearance(&appearance, cx));
            }
        }
        if old.tabs_in_side != new.tabs_in_side {
            for view in self.views() {
                view.update(cx, |t, cx| t.tabs_panel_setting(cx));
            }
        }
        if old.gutter_since_base != new.gutter_since_base {
            for view in self.views() {
                view.update(cx, |t, cx| t.reload_gutters(cx));
            }
        }
        if old.style != new.style {
            for view in self.views() {
                view.update(cx, |t, cx| t.style_changed(cx));
            }
            cx.refresh_windows();
        }
        if old.diff_ignore_whitespace != new.diff_ignore_whitespace {
            cx.set_global(crate::task::DiffWhitespace);
        }
        if old.diff_expand_lines != new.diff_expand_lines {
            cx.set_global(gpui_kit::component::diff::DiffExpansionLines(new.diff_expand_lines as usize));
            cx.refresh_windows();
        }
        if old.keys != new.keys {
            crate::keymap::rebind(&old, cx);
            // Out of this window's update: the menus read the window.
            cx.defer(crate::menu::install);
        }
        if old.agent_lsp != new.agent_lsp {
            if let Some(bridge) = &self._bridge {
                let _ = bridge.write_settings();
            }
        }
        if old.lsp_off != new.lsp_off || old.lsp_choice != new.lsp_choice || old.lsp_separate != new.lsp_separate || servers_again {
            for view in self.views() {
                view.update(cx, |t, cx| {
                    t.set_language_servers(false, cx);
                    if !crate::lsp::POWER_SAVING.load(std::sync::atomic::Ordering::Relaxed) {
                        t.set_language_servers(true, cx);
                    }
                });
            }
        }
        crate::predict::settings_changed(&old, &new, cx);
    }

    /// A tab shown in the sidebar under its task: the task in view, the tab in front.
    pub fn show_kept(&mut self, path: &Path, kept: &state::Kept, window: &mut Window, cx: &mut Context<Self>) {
        if self.find(path).is_none() {
            return;
        }
        self.switch_for_tab(path, window, cx);
        // Not switched to (its host still connecting, the task busy): not shown in the task in view instead.
        if self.active.as_deref() != Some(path) {
            return;
        }
        if let Some(view) = self.active_view() {
            view.update(cx, |t, cx| t.show_kept(kept, window, cx));
        }
    }

    /// No longer shown in the sidebar, from its row there.
    pub fn unkeep(&mut self, path: &Path, kept: &state::Kept, cx: &mut Context<Self>) {
        let Some(entry) = self.entry_mut(path) else { return };
        match entry.live.view.clone() {
            Some(view) => view.update(cx, |t, cx| t.unkeep(kept, cx)),
            None => {
                entry.session.kept.retain(|k| k.path != kept.path || k.url != kept.url);
                self.save_later(cx);
                cx.notify();
            }
        }
    }

    /// Shows the task at `path` with its agent in front; one with no agent
    /// running (paused, or none of its own) as it was left, the tab last in
    /// front: its work is a file or a page.
    pub fn focus_task(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some((pi, ti)) = self.find(path) else { return };
        // A group that is done is looked at as a whole; a variant that asks
        // something is answered in its own agent.
        let entry = &self.projects[pi].tasks[ti];
        let asks = entry.live.view.as_ref().is_some_and(|v| matches!(v.read(cx).agent.status, agent::AgentStatus::NeedsInput(_)));
        if !entry.group.is_empty() && !asks {
            let group = entry.group.clone();
            return self.open_group(&group, window, cx);
        }
        self.show_task(path, window, cx);
    }

    /// The tab of every process, in the task in view: the window's one, so
    /// another task's is closed.
    pub fn show_resources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.active_view() else { return };
        for other in self.projects.iter().flat_map(|p| &p.tasks).filter_map(|t| t.live.view.clone()).filter(|v| *v != view) {
            other.update(cx, |t, cx| t.drop_resources(window, cx));
        }
        let (mon, me) = (self.sysmon.clone(), cx.weak_entity());
        view.update(cx, |t, cx| t.show_resources(mon, me, window, cx));
    }

    /// The task in view, its agent in front; one with no agent running as it was left.
    pub fn show_task(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some((pi, ti)) = self.find(path) else { return };
        let entry = &self.projects[pi].tasks[ti];
        // A task of the last run not opened yet is not paused: its agent starts as it opens.
        let agentless = (entry.paused() && !self.coming_back(path)) || entry.live.view.as_ref().is_some_and(|v| v.read(cx).agentless());
        self.switch(path, window, cx);
        if agentless {
            return;
        }
        if let Some(view) = self.active_view() {
            view.update(cx, |t, cx| t.show_view(0, window, cx));
        }
    }

    pub fn placed_at(&mut self, origin: Option<Point<Pixels>>) {
        self.requested_origin = origin.map(|o| (o, std::time::Instant::now()));
    }

    /// A newer release, or new commits for the checkout this was built
    /// from. `asked`: from the menu, so the answer is told either way.
    pub fn check_update(&mut self, asked: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !asked && (!state::settings().check_updates || crate::lsp::POWER_SAVING.load(std::sync::atomic::Ordering::Relaxed)) {
            return;
        }
        let tell = move |window: &mut Window, cx: &mut App, said: String, error: bool| {
            if asked {
                let n = if error { Notification::error(said) } else { Notification::info(said) };
                window.push_notification(n.title("Updates"), cx);
            }
        };
        if crate::update::enabled() {
            cx.spawn_in(window, async move |this, cx| {
                let found = cx.background_spawn(crate::procs::on_thread(crate::update::newer)).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if found.is_none() {
                        tell(window, cx, format!("{} is the latest release.", crate::build_watch::version()), false);
                    }
                    this.updates.update = found;
                    cx.notify();
                });
            })
            .detach();
        } else if let Some(dir) = crate::update::source() {
            cx.spawn_in(window, async move |this, cx| {
                let found = cx.background_spawn(crate::procs::on_thread(move || crate::update::behind(&dir))).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    match &found {
                        Ok(None) => tell(window, cx, format!("This build has all of main ({}).", crate::build_watch::version()), false),
                        Ok(Some(b)) => tell(window, cx, format!("{} new commits on {}: ↓ in the title bar pulls and builds them.", b.commits, b.base), false),
                        Err(e) => tell(window, cx, e.clone(), true),
                    }
                    if let Ok(behind) = found {
                        this.updates.behind = behind;
                    }
                    cx.notify();
                });
            })
            .detach();
        } else {
            tell(
                window,
                cx,
                "This build updates neither from a release nor from a checkout: the folder it was built in is gone, or it is a debug build.".into(),
                false,
            );
        }
    }

    /// Pulls the new commits into the checkout and builds them over this
    /// binary: the new-build notice then offers the restart.
    pub fn rebuild_from_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = crate::update::source() else { return };
        if self.updates.rebuilding {
            return;
        }
        self.updates.rebuilding = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(crate::procs::on_thread(move || crate::update::rebuild(&dir))).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.updates.rebuilding = false;
                match result {
                    Ok(()) => {
                        this.updates.behind = None;
                        window.push_notification(Notification::info("Built. ↻ new build in the title bar restarts into it.").title("Update"), cx);
                    }
                    Err(e) => window.push_notification(Notification::error(e).title("Update"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Downloads the newer release over this binary and restarts into it.
    pub fn install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(release) = self.updates.update.clone() else { return };
        if self.updates.updating {
            return;
        }
        self.updates.updating = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(crate::procs::on_thread(move || { crate::update::install(&release) })).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.updates.updating = false;
                match result {
                    Ok(_) => this.restart(window, cx),
                    Err(e) => window.push_notification(Notification::error(e).title("Update"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Draws with a theme at once, and keeps it as the one set for the side
    /// drawn now, light or dark: for the list that shows each as it is gone
    /// through.
    pub fn use_theme(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut settings = state::settings();
        let dark = cx.theme().mode.is_dark();
        let (mut light_side, mut dark_side) = (settings.theme.clone(), settings.dark_theme().to_string());
        *if dark { &mut dark_side } else { &mut light_side } = name.to_string();
        theme::choose(&light_side, &dark_side, cx);
        theme::apply(self.appearance, window, cx);
        if (settings.theme.as_str(), settings.dark_theme()) != (light_side.as_str(), dark_side.as_str()) {
            settings.dark_theme = if dark_side == light_side { String::new() } else { dark_side };
            settings.theme = light_side;
            state::set_settings(settings);
            self.save_later(cx);
        }
        cx.notify();
    }

    /// The themes in a list: each shows as it is gone through; Enter
    /// keeps the one reached, Esc goes back to the one there was.
    pub fn theme_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_kit::component::command::{Command, CommandItem, CommandState};
        let before = theme::family(cx);
        let command = cx.new(|cx| CommandState::new(window, cx));
        let this = cx.weak_entity();
        let focused = Rc::new(std::cell::Cell::new(false));
        window.open_dialog(cx, move |dialog, _, _| {
            let (command, this, focused) = (command.clone(), this.clone(), focused.clone());
            dialog.close_button(false).p_0().w(px(360.)).content(move |content, window, cx| {
                if !focused.replace(true) {
                    let command = command.clone();
                    window.defer(cx, move |window, cx| command.read(cx).focus_handle(cx).focus(window, cx));
                }
                let now = theme::family(cx);
                let (shown, back) = (this.clone(), this.clone());
                content.child(
                    Command::new(&command)
                        .bordered(false)
                        .placeholder("Theme…")
                        .items(theme::FAMILIES.iter().map(|family| CommandItem::new().label(family.name).checked(family.name == now)))
                        .on_select(move |index, window, cx| {
                            if let Some(family) = theme::FAMILIES.get(index.row) {
                                let _ = shown.update(cx, |w, cx| w.use_theme(family.name, window, cx));
                            }
                        })
                        .on_confirm(|_, window, cx| window.close_dialog(cx))
                        .on_cancel(move |window, cx| {
                            let _ = back.update(cx, |w, cx| w.use_theme(before, window, cx));
                        }),
                )
            })
        });
    }

    pub fn set_appearance(&mut self, appearance: Appearance, window: &mut Window, cx: &mut Context<Self>) {
        self.appearance = appearance;
        theme::apply(appearance, window, cx);
        self.save_later(cx);
        cx.notify();
    }
}

/// The base of a task's work: the branch its request goes into, else the one its project's new tasks start from;
/// none for the remote's default branch.
fn base_hint(pr: Option<&crate::pr::Pr>, project_base: &str) -> Option<String> {
    pr.map(|pr| pr.target.trim())
        .filter(|target| !target.is_empty())
        .or(Some(project_base.trim()).filter(|base| !base.is_empty()))
        .map(str::to_string)
}

/// The repository a path is in: its main worktree, or the path itself.
fn project_root(path: &Path) -> Option<PathBuf> {
    let path = std::fs::canonicalize(path).ok()?;
    Some(git::main_worktree(&path).unwrap_or(path))
}

/// Lets what else waits for the UI thread (a frame, input) go first.
fn yield_now() -> impl std::future::Future<Output = ()> {
    let mut yielded = false;
    std::future::poll_fn(move |cx| {
        if std::mem::replace(&mut yielded, true) {
            return std::task::Poll::Ready(());
        }
        cx.waker().wake_by_ref();
        std::task::Poll::Pending
    })
}

use gpui_kit::component::{ActiveTheme as _, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;

#[cfg(test)]
mod base_hint_tests {
    use crate::pr::{Checks, Pr, PrState};

    /// A task's base: the branch its request goes into, else its project's for new tasks, else none (the remote's
    /// default).
    #[test]
    fn a_task_s_base_is_its_request_s_then_its_project_s() {
        let pr = |target: &str| Pr { number: 1, url: "u".into(), state: PrState::Open, checks: Checks::None, open_feedback: 0, open_threads: 0, review: Default::default(), conflicts: false, target: target.into(), failed: Vec::new() };
        assert_eq!(super::base_hint(Some(&pr("production")), "develop").as_deref(), Some("production"));
        assert_eq!(super::base_hint(Some(&pr("")), " develop ").as_deref(), Some("develop"), "a request that does not say");
        assert_eq!(super::base_hint(None, "develop").as_deref(), Some("develop"));
        assert_eq!(super::base_hint(None, " "), None);
    }
}

#[cfg(test)]
mod paused_tests {
    use super::TaskEntry;
    use crate::state::{TabSession, TaskSession, TaskState};

    /// A task not open when the app stopped comes back paused: its agent waits
    /// for its tab in front; one open then goes on as it opens.
    #[test]
    fn a_task_not_open_at_the_last_stop_is_paused() {
        let session = TaskSession { tabs: vec![TabSession { kind: "agent".into(), ..Default::default() }, TabSession { kind: "file".into(), ..Default::default() }], ..Default::default() };
        let task = |open| TaskEntry::of_saved(&TaskState { open, session: session.clone(), ..Default::default() });
        assert!(task(true).session.agent_runs());
        assert!(!task(false).session.agent_runs());
        assert_eq!(task(false).session.tabs[0].kind, "paused-agent");
        assert!(TaskSession::default().agent_runs(), "a new task's starts");
    }
}
