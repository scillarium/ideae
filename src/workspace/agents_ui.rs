//! Choosing agents: which one a task, a variant or a project's new tasks
//! run, and a task carried on by another agent. Nothing of it shows while
//! there is one agent profile.

use std::{cell::RefCell, path::Path, rc::Rc};

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    notification::Notification,
    v_flex,
};
use gpui_kit::*;

use super::Workspace;
use crate::{agents, state};

/// A button with the chosen agent's name; its menu has the others.
pub fn picker(id: impl Into<ElementId>, chosen: Rc<RefCell<String>>) -> impl IntoElement {
    picker_then(id, chosen, |_, _| {})
}

/// The same, `then` told when another agent is chosen.
pub fn picker_then(id: impl Into<ElementId>, chosen: Rc<RefCell<String>>, then: impl Fn(&mut Window, &mut App) + 'static) -> impl IntoElement {
    let profiles = state::with_settings(|s| s.agents.clone());
    let name = profiles.iter().find(|p| p.id == *chosen.borrow()).map_or_else(|| "Agent".to_string(), |p| p.name.clone());
    let then = Rc::new(then);
    Button::new(id).xsmall().outline().label(format!("{name} ▾")).tooltip("The agent that runs it").dropdown_menu(move |mut menu, _, _| {
        for profile in &profiles {
            let (id, chosen, then) = (profile.id.clone(), chosen.clone(), then.clone());
            let checked = *chosen.borrow() == id;
            menu = menu.item(PopupMenuItem::new(profile.name.clone()).checked(checked).on_click(move |_, window, cx| {
                let other = *chosen.borrow() != id;
                *chosen.borrow_mut() = id.clone();
                if other {
                    then(window, cx);
                }
                window.refresh();
            }));
        }
        menu
    })
}

/// An agent picked in the new-task dialog: its profile id, with a chat
/// agent's model for this task after a tab (`claude\tmodel=sonnet`).
pub fn pick_profile(pick: &str) -> String {
    pick.split('\t').next().unwrap_or_default().to_string()
}

pub fn pick_choices(pick: &str) -> Vec<(String, String)> {
    pick.split('\t').skip(1).filter_map(|c| c.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// The model a chat agent's new task starts with, when that agent has
/// shown its models before: none for one that has not, or a terminal one.
pub fn model_picker(id: impl Into<ElementId>, chosen: Rc<RefCell<String>>) -> Option<impl IntoElement> {
    let pick = chosen.borrow().clone();
    let profile = state::with_settings(|s| s.profile(&pick_profile(&pick)).cloned())?;
    let option = profile.offered.iter().find(|o| o.category == "model").filter(|_| profile.acp)?.clone();
    let picked = pick_choices(&pick).into_iter().find(|(k, _)| *k == option.id).map(|(_, v)| v);
    let usual = profile.choices.get(&option.id).cloned().unwrap_or_else(|| option.current.clone());
    let values = Rc::new(option.values.clone());
    let name_of = {
        let values = values.clone();
        move |value: &str| values.iter().find(|v| v.value == value).map_or(value.to_string(), |v| v.name.clone())
    };
    let label = match &picked {
        Some(value) => name_of(value),
        None => format!("{} (as last time)", name_of(&usual)),
    };
    let profile_id = profile.id.clone();
    Some(Button::new(id).xsmall().ghost().label(format!("{label} ▾")).tooltip("The model this task starts with; the agent's own default is what you chose last in its chat").dropdown_menu(move |mut menu, _, _| {
        menu = menu.scrollable(true).max_h(px(420.));
        let (as_before, chosen_before) = (profile_id.clone(), chosen.clone());
        menu = menu.item(PopupMenuItem::new(format!("As last time: {}", name_of(&usual))).checked(picked.is_none()).on_click(move |_, window, _| {
            *chosen_before.borrow_mut() = as_before.clone();
            window.refresh();
        }));
        menu = menu.separator();
        for value in values.iter() {
            let (chosen, set) = (chosen.clone(), format!("{}\t{}={}", profile_id, option.id, value.value));
            menu = menu.item(PopupMenuItem::new(value.name.clone()).checked(picked.as_deref() == Some(value.value.as_str())).on_click(move |_, window, _| {
                *chosen.borrow_mut() = set.clone();
                window.refresh();
            }));
        }
        menu
    }))
}

/// What the agent that carries a task on is told first: the task, what
/// the one before said last, and where to look for what was done.
pub fn handoff(title: &str, prompt: &str, before: &str, said: Option<&str>, base: Option<&str>) -> String {
    let mut text = format!(
        "You are continuing a task that another agent ({before}) started in this worktree; it has stopped. Its work so far is in this branch: read `git log` and `git diff {}` (and `git status` for what is not committed) to see what was done before you go on.\n\nThe task: {title}\n",
        base.unwrap_or("the branch's base")
    );
    if !prompt.trim().is_empty() && prompt.trim() != title.trim() {
        text.push_str(&format!("\nAs it was given:\n<task>\n{}\n</task>\n", prompt.trim()));
    }
    if let Some(said) = said.map(str::trim).filter(|s| !s.is_empty()) {
        text.push_str(&format!("\nWhat {before} said last:\n<previous>\n{said}\n</previous>\n"));
    }
    text.push_str("\nCarry on from where it stopped; say first, in a few lines, what you found done and what is left.");
    text
}

impl Workspace {
    /// The agent new tasks of a project run, by profile id: its own
    /// choice, else its space's, else the default.
    pub fn project_agent(&self, pi: usize) -> String {
        let chosen = self.projects.get(pi).map(|p| p.values().agent.clone());
        state::with_settings(|s| chosen.filter(|id| s.profile(id).is_some()).or_else(|| s.default_profile().map(|p| p.id.clone())).unwrap_or_default())
    }

    /// The project's own choice of agent; none for its space's or the default.
    pub fn set_project_agent(&mut self, pi: usize, agent: Option<String>, cx: &mut Context<Self>) {
        let Some(p) = self.projects.get(pi) else { return };
        let settings = crate::layers::Overrides { agent, ..p.settings.clone() };
        self.set_project_settings(pi, settings, cx);
    }

    /// Which agent a task runs now.
    pub fn task_profile(&self, path: &Path, cx: &App) -> Option<agents::Profile> {
        let (pi, ti) = self.find(path)?;
        self.task_profile_at(pi, ti, cx)
    }

    /// As `task_profile`, for a row the list has in hand.
    pub fn task_profile_at(&self, pi: usize, ti: usize, cx: &App) -> Option<agents::Profile> {
        let t = self.projects.get(pi)?.tasks.get(ti)?;
        if let Some(launch) = t.live.view.as_ref().and_then(|v| v.read(cx).agent.launch.clone()) {
            return Some(launch.profile);
        }
        let last = t.sessions.last().map(|s| s.profile.clone()).unwrap_or_default();
        let project = self.projects[pi].values().agent.clone();
        let (all, default) = agents::profiles_for(&t.path);
        agents::resolve(&all, &[&last, &t.agent], Some(&project), &default).cloned()
    }

    /// Asks which agent carries the task on.
    pub fn continue_with_dialog(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.task_profile(path, cx);
        let others: Vec<agents::Profile> = state::with_settings(|s| s.agents.iter().filter(|p| Some(&p.id) != current.as_ref().map(|c| &c.id)).cloned().collect());
        // The profiles that can go on with the session itself.
        let session = self.task_session(path, cx);
        let same: std::collections::HashSet<String> = others.iter().filter(|p| session.is_some() && current.as_ref().is_some_and(|c| agents::shares_sessions(c, p))).map(|p| p.id.clone()).collect();
        if others.is_empty() {
            return;
        }
        let chosen = Rc::new(RefCell::new(others[0].id.clone()));
        let (this, path) = (cx.weak_entity(), path.to_path_buf());
        let now = current.map_or_else(|| "No agent".to_string(), |c| c.name);
        window.open_dialog(cx, move |dialog, _, cx| {
            let muted = cx.theme().muted_foreground;
            let (chosen, this, path, now, same) = (chosen.clone(), this.clone(), path.clone(), now.clone(), same.clone());
            let picked = chosen.clone();
            dialog
                .title("Continue with another agent")
                .w(px(560.))
                .content(move |content, _, _| {
                    let native = same.contains(chosen.borrow().as_str());
                    content.child(
                        v_flex()
                            .gap_3()
                            .child(h_flex().gap_2().items_center().child(div().text_sm().child(format!("{now} stops; carrying on:"))).child(picker("continue-with", chosen.clone())))
                            .child(div().text_xs().text_color(muted).child(if native {
                                "The same agent, as a chat or in a terminal: it goes on with the same session, the whole conversation in its memory. If it cannot load it, it starts anew and is told where the work stands."
                            } else {
                                "The new agent starts a session of its own in the same worktree. It is told the task, what the one before said last, and that git log and git diff show what was done. The earlier session stays recorded with the task."
                            })),
                    )
                })
                .footer(h_flex().justify_end().child(Button::new("continue-with-start").primary().label("Continue").on_click(move |_, window, cx| {
                    let id = picked.borrow().clone();
                    window.close_dialog(cx);
                    let _ = this.update(cx, |w, cx| w.continue_with(&path, &id, window, cx));
                })))
        });
    }

    /// The session the task's agent runs, when it is known.
    fn task_session(&self, path: &Path, cx: &App) -> Option<String> {
        let (pi, ti) = self.find(path)?;
        let t = &self.projects[pi].tasks[ti];
        let launched = t.live.view.as_ref().and_then(|v| v.read(cx).agent.launch.as_ref().and_then(|l| l.session_id()));
        launched.or_else(|| t.sessions.last().and_then(|s| s.id.clone()))
    }

    /// Stops the task's agent and starts the profile `id` in its place,
    /// in a new session, told where the work stands.
    pub fn continue_with(&mut self, path: &Path, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = agents::profile_of(path, id) else { return };
        let before = self.task_profile(path, cx);
        // The same agent's session, gone on with rather than told about.
        let resume = self.task_session(path, cx).filter(|_| before.as_ref().is_some_and(|b| agents::shares_sessions(b, &profile)));
        let Some((pi, ti)) = self.find(path) else { return };
        let t = &self.projects[pi].tasks[ti];
        let (title, prompt, base) = (t.label(), t.prompt.clone(), Some(t.base.clone()).filter(|b| !b.is_empty()));
        let said = t.live.view.as_ref().and_then(|v| v.read(cx).agent.said.as_ref().map(|s| s.whole.to_string()));
        let who = t.session_ref();
        let unasked = !t.group.is_empty();
        let before_name = before.map_or_else(|| "another agent".to_string(), |p| p.name);
        let root = path.to_path_buf();
        cx.spawn_in(window, async move |this, cx| {
            // Its last words: as heard, else from its session's file.
            let said = match said {
                Some(said) => Some(said),
                None => {
                    let root = root.clone();
                    cx.background_spawn(async move { who.and_then(|who| who.last_answer(&root)) }).await
                }
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let text = handoff(&title, &prompt, &before_name, said.as_deref(), base.as_deref());
                let Some(entry) = this.find(&root).map(|(pi, ti)| &mut this.projects[pi].tasks[ti]) else { return };
                let (session, start) = match resume.clone() {
                    Some(id) => (Some(id.clone()), agents::Start::Resume(id)),
                    None => {
                        let session = profile.adapter().chooses_session_id().then(agents::uuid);
                        (session.clone(), agents::Start::New(session))
                    }
                };
                entry.sessions.push(state::AgentSession { profile: profile.id.clone(), id: session.clone(), started: state::now() });
                let launch = agents::Launch { unasked, ..agents::Launch::new(profile.clone(), start, crate::hosts::split(&root).map(|(host, _)| host)) };
                let view = match entry.live.view.clone() {
                    Some(view) => view,
                    None => {
                        // Not running: it starts with the new agent, in a new
                        // session or (not fresh) going on with the last.
                        entry.fresh = resume.is_none();
                        match this.load(&root, window, cx) {
                            Some(view) => view,
                            None => return,
                        }
                    }
                };
                let fresh = view.read(cx).agent.launch.as_ref() != Some(&launch);
                // Told once it is there: a new agent starts after the old one's conversation is gone.
                let resumed = resume.is_some();
                let tell: crate::task::Then = Box::new(move |t, window, cx| match resumed {
                    // Its own session: it knows; a chat that cannot load it is told.
                    true => t.otherwise_tell(text, cx),
                    false => t.queue_prompt(text, true, window, cx),
                });
                view.update(cx, |t, cx| match fresh {
                    true => t.switch_agent(launch, tell, window, cx),
                    false => tell(t, window, cx),
                });
                this.switch(&root, window, cx);
                let how = if resumed { " in the same session" } else { "" };
                window.push_notification(Notification::info(format!("{} carries the task on{how}.", profile.name)), cx);
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
