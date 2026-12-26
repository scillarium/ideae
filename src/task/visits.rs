//! What an agent did in the user's own browser, kept for them to look at
//! after: one visit for each time it was let in (`web_agent.rs`), its steps
//! in words, what the user allowed, and pictures of the page before and
//! after each press they allowed. In the state's folder, not in the
//! worktree (its agent does not read it), gone with the task or one at a
//! time; pictures only where Settings keeps them, never of a sign-in.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::*;

const FILE: &str = "visit.json";
/// Visits kept for a task, the oldest gone first.
const MOST: usize = 50;
const MOST_LINES: usize = 500;
const MOST_PICTURES: usize = 80;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub(super) struct Visit {
    /// Seconds since the epoch.
    pub at: u64,
    pub hosts: Vec<String>,
    pub goal: String,
    pub act: bool,
    pub lines: Vec<Line>,
    /// How it ended; empty while it goes on.
    pub ended: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub(super) struct Line {
    pub at: u64,
    pub text: String,
    /// The user allowed it.
    pub allowed: bool,
    /// Pictures beside the file, by name.
    pub pictures: Vec<String>,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A visit under way: written as it goes on, off the UI thread, one write at a time.
pub(super) struct Book {
    pub visit: Visit,
    dir: PathBuf,
    writes: Arc<Mutex<u64>>,
    version: u64,
    pictures: usize,
}

impl Book {
    pub fn new(root: &Path, hosts: Vec<String>, goal: String, act: bool) -> Self {
        static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nth = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let at = now();
        Book { visit: Visit { at, hosts, goal, act, ..Default::default() }, dir: crate::browser::visits_of(root).join(format!("{at}-{}-{nth}", std::process::id())), writes: Default::default(), version: 0, pictures: 0 }
    }

    pub fn note(&mut self, text: String, allowed: bool, pictures: Vec<Vec<u8>>, cx: &App) {
        let pictures: Vec<(String, Vec<u8>)> = pictures
            .into_iter()
            .filter(|_| crate::state::with_settings(|s| s.web_visit_pictures))
            .take(MOST_PICTURES.saturating_sub(self.pictures))
            .map(|bytes| {
                self.pictures += 1;
                (format!("{}.jpg", self.pictures), bytes)
            })
            .collect();
        if self.visit.lines.len() < MOST_LINES {
            self.visit.lines.push(Line { at: now(), text, allowed, pictures: pictures.iter().map(|(name, _)| name.clone()).collect() });
        }
        self.write(pictures, cx);
    }

    pub fn end(&mut self, how: &str, cx: &App) {
        self.visit.ended = how.to_string();
        self.write(Vec::new(), cx);
    }

    fn write(&mut self, pictures: Vec<(String, Vec<u8>)>, cx: &App) {
        self.version += 1;
        let (dir, visit, writes, version) = (self.dir.clone(), self.visit.clone(), self.writes.clone(), self.version);
        cx.background_spawn(async move {
            let mut written = writes.lock().unwrap_or_else(|e| e.into_inner());
            if *written == 0 {
                let Some(all) = dir.parent() else { return };
                let _ = std::fs::create_dir_all(all);
                close(all);
                let _ = std::fs::create_dir_all(&dir);
                let mut old: Vec<PathBuf> = std::fs::read_dir(all).into_iter().flatten().flatten().map(|e| e.path()).collect();
                old.sort();
                for gone in old.iter().take(old.len().saturating_sub(MOST)) {
                    let _ = std::fs::remove_dir_all(gone);
                }
            }
            // Deleted by the user (or gone with its task) while it goes on: not made again.
            for (name, bytes) in pictures {
                let _ = std::fs::write(dir.join(name), bytes);
            }
            if version > *written {
                *written = version;
                let _ = std::fs::write(dir.join(FILE), serde_json::to_vec(&visit).unwrap_or_default());
            }
        })
        .detach();
    }
}

/// The user's alone.
fn close(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// The task's visits, the latest first.
pub(super) fn read_all(root: &Path) -> Vec<(PathBuf, Visit)> {
    let dirs = std::fs::read_dir(crate::browser::visits_of(root)).into_iter().flatten().flatten().map(|e| e.path());
    let mut all: Vec<(PathBuf, Visit)> = dirs.filter_map(|dir| Some((dir.clone(), serde_json::from_slice(&std::fs::read(dir.join(FILE)).ok()?).ok()?))).collect();
    all.sort_by_key(|(dir, v)| (std::cmp::Reverse(v.at), std::cmp::Reverse(dir.clone())));
    all
}

/// The visits in a dialog: one open at a time, each deleted by itself.
struct Visits {
    root: PathBuf,
    all: Option<Vec<(PathBuf, Visit)>>,
    open: usize,
    /// Pictures shown so far: let go of with the dialog.
    drawn: HashSet<PathBuf>,
}

impl Visits {
    fn load(&mut self, cx: &mut Context<Self>) {
        let root = self.root.clone();
        cx.spawn(async move |this, cx| {
            let all = cx.background_spawn(async move { read_all(&root) }).await;
            let _ = this.update(cx, |this, cx| {
                this.open = this.open.min(all.len().saturating_sub(1));
                this.all = Some(all);
                this.note_drawn();
                cx.notify();
            });
        })
        .detach();
    }

    fn note_drawn(&mut self) {
        if let Some((dir, visit)) = self.all.as_ref().and_then(|all| all.get(self.open)) {
            self.drawn.extend(visit.lines.iter().flat_map(|l| &l.pictures).map(|name| dir.join(name)));
        }
    }

    fn delete(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_spawn(async move { std::fs::remove_dir_all(dir) }).await.ok();
            let _ = this.update(cx, |this, cx| this.load(cx));
        })
        .detach();
    }
}

/// A moment as the machine's clock shows it.
fn told_at(at: u64) -> String {
    crate::local_time::full(at)
}

impl Render for Visits {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, border, good) = (cx.theme().muted_foreground, cx.theme().border, crate::theme::signals(cx).good);
        let Some(all) = &self.all else { return div().text_sm().text_color(muted).child("Reading…").into_any_element() };
        if all.is_empty() {
            return div().id("visits-none").test_support().text_sm().text_color(muted).child("No agent of this task worked in your own browser yet.").into_any_element();
        }
        let mut list = v_flex().id("visits").test_support().gap_2().max_h(px(620.)).overflow_y_scroll().pr_2();
        for (ix, (dir, visit)) in all.iter().enumerate() {
            let open = ix == self.open;
            let gone = dir.clone();
            let mut one = v_flex().rounded(px(6.)).border_1().border_color(border).child(
                h_flex()
                    .id(("visit", ix))
                    .px_3()
                    .py_2()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open = if this.open == ix { usize::MAX } else { ix };
                        this.note_drawn();
                        cx.notify();
                    }))
                    .child(svg().path(if open { "side-icons/chevron-down.svg" } else { "side-icons/chevron-right.svg" }).flex_none().size(px(14.)).text_color(muted))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().truncate().child(if visit.goal.is_empty() { "No goal told".to_string() } else { visit.goal.clone() }))
                            .child(div().text_xs().truncate().text_color(muted).child(format!("{} · {} · {}", told_at(visit.at), visit.hosts.join(", "), if visit.act { "worked, saves asked first" } else { "only looked" }))),
                    )
                    .child(Button::new(("visit-delete", ix)).xsmall().ghost().label("Delete").on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.delete(gone.clone(), cx);
                    }))),
            );
            if open {
                let mut lines = v_flex().px_3().pb_3().gap_1().text_sm();
                for line in &visit.lines {
                    lines = lines.child(
                        h_flex()
                            .items_start()
                            .gap_2()
                            .child(div().flex_none().w(px(14.)).pt(px(3.)).when(line.allowed, |d| d.child(svg().path("side-icons/check.svg").size(px(12.)).text_color(good))))
                            .child(div().flex_1().min_w_0().whitespace_normal().child(line.text.clone())),
                    );
                    if !line.pictures.is_empty() {
                        lines = lines.child(h_flex().pl(px(22.)).gap_2().items_start().children(line.pictures.iter().map(|name| {
                            img(dir.join(name)).max_w(relative(0.48)).max_h(px(260.)).object_fit(ObjectFit::Contain).rounded(px(4.)).border_1().border_color(border)
                        })));
                    }
                }
                one = one.child(lines.child(div().pl(px(22.)).text_xs().text_color(muted).child(if visit.ended.is_empty() { "It goes on, or ideae was closed in the midst of it.".to_string() } else { visit.ended.clone() })));
            }
            list = list.child(one);
        }
        list.into_any_element()
    }
}

impl TaskView {
    /// What agents of this task did in the user's browser, in a dialog.
    pub fn show_visits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.root.clone();
        let view = cx.new(|cx| {
            let mut visits = Visits { root, all: None, open: 0, drawn: Default::default() };
            visits.load(cx);
            cx.on_release(|this: &mut Visits, cx| {
                for picture in this.drawn.drain() {
                    crate::picture::release(&picture.into(), cx);
                }
            })
            .detach();
            visits
        });
        window.open_dialog(cx, move |dialog, _, _| dialog.title("What agents did in your browser, in this task").w(px(820.)).child(view.clone()));
    }
}
