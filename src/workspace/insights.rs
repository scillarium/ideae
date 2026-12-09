//! Insights of a project: what its agents' past sessions show together
//! (ideae-core's sessions index), each finding with its evidence and a task
//! to do about it. Read in the background when opened; nothing is applied
//! by itself.

use super::*;
use ideae_core::sessions::{self, Finding};
use gpui_kit::component::StyledExt as _;

use crate::session_files::files_of;

impl Workspace {
    /// What finding the project's past sessions takes: its tasks' sessions
    /// and questions, what ideae put in their agents' input.
    pub fn sessions_wanted(&self, pi: usize) -> Option<crate::session_files::Wanted> {
        let p = self.projects.get(pi)?;
        let tasks = p.tasks.iter().map(|t| crate::session_files::TaskSessions { path: t.path.clone(), sessions: t.sessions.clone(), questions: t.questions.clone() }).collect();
        let put = p.tasks.iter().map(|t| t.prompt.clone()).filter(|t| !t.is_empty()).collect();
        Some(crate::session_files::Wanted::new(&p.path, tasks, put))
    }
}

impl Workspace {
    /// The project's insights, read and shown.
    pub fn insights(&mut self, pi: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.projects.get(pi) else { return };
        if crate::hosts::is_remote(&p.path) {
            return window.push_notification(Notification::info("Insights read agents' sessions on this machine: a project on another machine has none here."), cx);
        }
        let root = p.path.clone();
        let Some(wanted) = self.sessions_wanted(pi) else { return };
        let backfill = crate::state::with_settings(|s| s.offer_rules);
        cx.spawn_in(window, async move |this, cx| {
            let (found, read) = cx.background_spawn(async move { crate::session_files::read(&wanted, backfill) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(pi) = this.projects.iter().position(|p| p.path == root) {
                    this.insights_dialog(pi, found, read, window, cx);
                }
            });
        })
        .detach();
    }

    fn insights_dialog(&mut self, pi: usize, found: Vec<Finding>, read: usize, window: &mut Window, cx: &mut Context<Self>) {
        let p = &self.projects[pi];
        let (root, name) = (p.path.clone(), p.name.clone());
        let found = Rc::new(RefCell::new(found));
        let this = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let (found, root, this) = (found.clone(), root.clone(), this.clone());
            dialog.title(format!("Insights of {name}")).w(px(680.)).content(move |content, _, cx| {
                let muted = cx.theme().muted_foreground;
                let about = format!("What {read} of its agents' sessions show together (Claude Code's, on this machine), each with a task to do about it.");
                let content = content.child(div().text_xs().text_color(muted).child(about));
                let list = found.borrow().clone();
                if list.is_empty() {
                    return content.child(div().py_4().text_sm().text_color(muted).child("Nothing stands out: no command that fails again and again, no result too large, no file every task changes."));
                }
                let cards = list.into_iter().enumerate().map(|(ix, f)| {
                    let Some(sessions::Action::Task { title: task, prompt }) = f.actions.iter().find(|a| matches!(a, sessions::Action::Task { .. })).cloned() else { return div().into_any_element() };
                    let (make, hide) = ((this.clone(), root.clone(), (task, prompt)), (found.clone(), root.clone(), f.key.clone()));
                    v_flex()
                        .id(SharedString::from(format!("insight-{ix}")))
                        .gap_1()
                        .p_3()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().border)
                        .child(div().text_sm().font_semibold().child(f.title.clone()))
                        .children(f.lines.iter().map(|l| div().text_xs().text_color(muted).child(l.clone())))
                        .child(
                            h_flex()
                                .gap_2()
                                .pt_1()
                                .child(Button::new(SharedString::from(format!("insight-task-{ix}"))).xsmall().label("Make a task…").tooltip("A new task with this to do, its prompt written: change it before it starts").on_click(move |_, window, cx| {
                                    let (this, root, f) = (&make.0, &make.1, &make.2);
                                    window.close_dialog(cx);
                                    let _ = this.update(cx, |w, cx| {
                                        if let Some(pi) = w.projects.iter().position(|p| &p.path == root) {
                                            w.new_task_dialog_with(pi, Some(f.clone()), window, cx);
                                        }
                                    });
                                }))
                                .child(Button::new(SharedString::from(format!("insight-hide-{ix}"))).xsmall().ghost().label("Hide").tooltip("Not shown again for this project").on_click(move |_, window, cx| {
                                    let (found, root, key) = (&hide.0, &hide.1, hide.2.clone());
                                    found.borrow_mut().retain(|f| f.key != key);
                                    let file = files_of(root).1;
                                    cx.background_spawn(async move {
                                        use std::io::Write as _;
                                        if let Some(dir) = file.parent() {
                                            let _ = std::fs::create_dir_all(dir);
                                        }
                                        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&file) {
                                            let _ = writeln!(f, "{key}");
                                        }
                                    })
                                    .detach();
                                    window.refresh();
                                })),
                        )
                        .into_any_element()
                });
                content.child(v_flex().id("insights").gap_2().max_h(px(520.)).overflow_y_scroll().children(cards))
            })
        });
    }
}
