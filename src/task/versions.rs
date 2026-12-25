//! File history: a file's versions through its renames, and what the one
//! chosen changed in that file alone; the whole commit is a click away.

use super::*;
use gpui_kit::component::scroll::Scrollbar;

/// The versions read at first, and four times as many with each "older".
const FIRST: usize = 500;

pub(crate) struct VersionsView {
    root: PathBuf,
    /// The file's name now, from the worktree's root.
    pub(super) path: String,
    task: WeakEntity<TaskView>,
    versions: Rc<Vec<git::FileVersion>>,
    /// The versions' rows; what is not committed is one too.
    pub(super) rows: Rc<Vec<git::Commit>>,
    pub(super) selected: Option<usize>,
    pub(super) diff: Entity<DiffState>,
    scroll: UniformListScrollHandle,
    limit: usize,
    /// HEAD and the file on the disk as last seen: other ones read it again.
    known: Option<Seen>,
    /// Read when drawn: a tab behind another costs nothing.
    stale: bool,
    loaded: bool,
    /// There may be versions older than those read.
    more: bool,
    /// Git did not answer: asked again at the next refresh.
    failed: bool,
    _load: Task<()>,
    _show: Task<()>,
    _whitespace: Subscription,
}

/// HEAD, and the file's time and size (none: it is gone).
type Seen = (String, Option<(u128, u64)>);

impl VersionsView {
    fn new(root: PathBuf, path: String, task: WeakEntity<TaskView>, cx: &mut Context<Self>) -> Self {
        let mode = if crate::state::with_settings(|s| s.diff_unified) { DiffMode::Unified } else { DiffMode::Split };
        let diff = cx.new(|cx| DiffState::new([], cx).with_mode(mode).with_file_frames(crate::style::look().plates));
        cx.observe(&diff, |_, _, cx| cx.notify()).detach();
        let _whitespace = cx.observe_global::<DiffWhitespace>(|this: &mut Self, cx| {
            if let Some(ix) = this.selected {
                this.show(ix, cx);
            }
        });
        Self {
            root,
            path,
            task,
            versions: Rc::default(),
            rows: Rc::default(),
            selected: None,
            diff,
            scroll: UniformListScrollHandle::new(),
            limit: FIRST,
            known: None,
            stale: true,
            loaded: false,
            more: false,
            failed: false,
            _load: Task::ready(()),
            _show: Task::ready(()),
            _whitespace,
        }
    }

    fn sync(&mut self, seen: Seen, cx: &mut Context<Self>) {
        if self.failed || self.known.as_ref() != Some(&seen) {
            self.known = Some(seen);
            self.stale = true;
            cx.notify();
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.stale = false;
        let (root, path, limit) = (self.root.clone(), self.path.clone(), self.limit);
        self._load = cx.spawn(async move |this, cx| {
            let versions = cx.background_spawn(async move { git::file_versions(&root, &path, limit) }).await;
            let _ = this.update(cx, |this, cx| match versions {
                Some(versions) => this.set_versions(versions, cx),
                // What was read before stays.
                None => {
                    this.failed = true;
                    cx.notify();
                }
            });
        });
    }

    fn set_versions(&mut self, git::FileVersions { list: versions, more }: git::FileVersions, cx: &mut Context<Self>) {
        (self.more, self.failed) = (more, false);
        let hash = |v: &git::FileVersion| v.commit.as_ref().map(|c| c.hash.clone());
        // The one read stays the one shown.
        let shown = self.selected.and_then(|ix| self.versions.get(ix)).map(hash);
        self.rows = Rc::new(versions.iter().map(|v| v.commit.clone().unwrap_or_else(not_committed)).collect());
        self.versions = Rc::new(versions);
        self.loaded = true;
        let kept = shown.as_ref().and_then(|shown| self.versions.iter().position(|v| hash(v) == *shown));
        self.selected = kept.or((!self.versions.is_empty()).then_some(0));
        match self.selected {
            // A commit's diff does not change; the worktree's does.
            Some(ix) if kept.is_none() || self.versions[ix].commit.is_none() => self.show(ix, cx),
            Some(_) => {}
            None => self.diff.update(cx, |d, cx| d.set_files(Vec::new(), cx)),
        }
        cx.notify();
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.selected != Some(ix) {
            self.selected = Some(ix);
            self.show(ix, cx);
            cx.notify();
        }
    }

    fn show(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(version) = self.versions.get(ix).cloned() else { return };
        let root = self.root.clone();
        self._show = cx.spawn(async move |this, cx| {
            let files = cx
                .background_spawn(async move {
                    let mut files = DiffFile::parse(&git::file_version_patch(&root, &version)).unwrap_or_default();
                    // A name it had may be another file's by then: this one alone.
                    if files.iter().any(|f| f.path().as_ref() == version.path) {
                        files.retain(|f| f.path().as_ref() == version.path);
                    }
                    with_languages(files, &root)
                })
                .await;
            let _ = this.update(cx, |this, cx| this.diff.update(cx, |d, cx| d.set_files(files, cx)));
        });
    }

    fn render_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (rows, selected, owner) = (self.rows.clone(), self.selected, cx.weak_entity());
        let commits = self.versions.iter().filter(|v| v.commit.is_some()).count();
        v_flex()
            .w(relative(0.35))
            .min_w(px(200.))
            .max_w(px(340.))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .px_3()
                    .py_1()
                    .justify_between()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(match commits {
                        _ if self.failed => "Not read: git did not answer".to_string(),
                        _ if !self.loaded => "Reading…".to_string(),
                        0 => "No commits of this file".to_string(),
                        1 => "1 commit".to_string(),
                        n => format!("{n} commits"),
                    })
                    .when(self.more, |row| {
                        row.child(Button::new("older-versions").xsmall().ghost().label("older…").tooltip("Reads further back").on_click(cx.listener(|this, _, _, cx| {
                            this.limit *= 4;
                            this.stale = true;
                            cx.notify();
                        })))
                    }),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        uniform_list("versions", rows.len(), move |range, _, cx| {
                            range
                                .map(|ix| {
                                    let (commit, owner) = (&rows[ix], owner.clone());
                                    let row = crate::history::commit_row(ix, commit, selected == Some(ix), move |cx| {
                                        let _ = owner.update(cx, |this, cx| this.select(ix, cx));
                                    }, cx);
                                    let row = if commit.hash.is_empty() { row } else { crate::history::commit_menu(ix, commit, row) };
                                    div().id(("version", ix)).test_support().w_full().child(row).into_any_element()
                                })
                                .collect()
                        })
                        .size_full()
                        .track_scroll(&self.scroll),
                    )
                    .child(Scrollbar::vertical(&self.scroll)),
            )
    }

    fn render_head(&self, version: &git::FileVersion, cx: &mut Context<Self>) -> AnyElement {
        let mode = self.diff.read(cx).mode();
        let muted = cx.theme().muted_foreground;
        let (subject, meta) = match &version.commit {
            Some(c) => (c.subject.clone(), format!("{} · {} · {} · {}", c.short, c.author, c.date, c.when())),
            None => ("Not committed".to_string(), "What the file has that the last commit has not".to_string()),
        };
        let named = if version.before != version.path {
            Some(format!("{} → {}", version.before, version.path))
        } else {
            (version.path != self.path).then(|| format!("then {}", version.path))
        };
        v_flex()
            .px_3()
            .py_2()
            .gap_0p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().font_semibold().child(crate::copying::text("version-subject", subject)))
            .child(div().min_w_0().truncate().text_xs().text_color(muted).child(crate::copying::text("version-meta", meta)))
            .children(named.map(|named| div().min_w_0().truncate().text_xs().text_color(muted).child(crate::copying::text("version-name", named))))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_x_1()
                    .ml(px(-6.))
                    .when_some(version.commit.as_ref(), |row, commit| {
                        let (task, hash) = (self.task.clone(), commit.hash.clone());
                        row.child(Button::new("version-commit").xsmall().ghost().label("Show commit").tooltip("All that this commit changed, in History").on_click(move |_, window, cx| {
                            let _ = task.update(cx, |t, cx| t.show_commit(&hash, window, cx));
                        }))
                        // By another name then, git has nothing of it to compare the file with.
                        .when(version.path == self.path, |row| {
                            let (task, hash, path) = (self.task.clone(), commit.hash.clone(), self.path.clone());
                            row.child(Button::new("version-compare").xsmall().ghost().label("Compare with now").tooltip("This version against the file as it is").on_click(move |_, window, cx| {
                                let _ = task.update(cx, |t, cx| t.compare_with(hash.clone(), Some(path.clone()), window, cx));
                            }))
                        })
                    })
                    .children([("version-split", "Split", DiffMode::Split), ("version-unified", "Unified", DiffMode::Unified)].map(|(id, label, to)| {
                        let diff = self.diff.clone();
                        Button::new(id).xsmall().ghost().label(label).selected(mode == to).on_click(move |_, _, cx| {
                            // The one choice of mode, as the Changes tab's buttons make it.
                            let mut settings = crate::state::settings();
                            settings.diff_unified = to == DiffMode::Unified;
                            crate::state::set_settings(settings);
                            diff.update(cx, |d, cx| d.set_mode(to, cx));
                        })
                    }))
                    .child(whitespace_button("version-whitespace").xsmall()),
            )
            .into_any_element()
    }
}

/// The row of what is not committed, of a commit's height.
fn not_committed() -> git::Commit {
    git::Commit {
        hash: String::new(),
        short: String::new(),
        author: "in the worktree".into(),
        date: String::new(),
        time: 0,
        subject: "Not committed".into(),
        refs: String::new(),
        merge: false,
    }
}

impl Render for VersionsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.stale {
            self.load(cx);
        }
        let version = self.selected.and_then(|ix| self.versions.get(ix)).cloned();
        // What is not committed is on the disk, not in git.
        let on_disk = version.as_ref().is_some_and(|v| v.commit.is_none());
        let root = self.root.clone();
        h_flex().size_full().child(self.render_list(cx)).child(
            v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .children(version.map(|version| self.render_head(&version, cx)))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .when(crate::style::look().plates, |diff| diff.bg(crate::theme::air_ground(cx)).px(px(12.)).pt(px(8.)))
                        .child(
                            marked(Diff::new(&self.diff))
                                .binary_content(move |file, split, window, cx| crate::image_diff::render(file, split, &root, on_disk, window, cx))
                                .line_number(true)
                                .soft_wrap(true)
                                .code_font_size(crate::zoom::size(crate::zoom::Kind::Changes, cx)),
                        ),
                ),
        )
    }
}

impl TaskView {
    /// The versions of the file in the editor.
    pub fn open_file_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(TabKind::File(file)) = self.focused_ix().map(|ix| &self.tabs[ix].kind) else { return };
        let Some(path) = self.rel(&file.read(cx).path) else {
            return window.push_notification(Notification::info("The file is outside this task's worktree: there is no history of it here."), cx);
        };
        self.show_file_history(path, window, cx)
    }

    /// The versions of the file at `path` (from the worktree's root), in a tab: the one it has, or a new one.
    pub(super) fn show_file_history(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.tabs.iter().position(|t| matches!(&t.kind, TabKind::Versions(view) if view.read(cx).path == path)) {
            return self.activate(ix, window, cx);
        }
        let label = format!("{} · history", path.rsplit('/').next().unwrap_or(&path));
        let (root, task) = (self.root.clone(), cx.weak_entity());
        let view = cx.new(|cx| VersionsView::new(root, path, task, cx));
        self.place_tab(TabItem::new(label, TabKind::Versions(view)), OpenAs::Kept, window, cx);
    }

    /// The histories open, each with its file.
    pub(super) fn versions_open(&self, cx: &App) -> (Vec<WeakEntity<VersionsView>>, Vec<PathBuf>) {
        self.tabs
            .iter()
            .filter_map(|tab| match &tab.kind {
                TabKind::Versions(view) => Some((view.downgrade(), self.root.join(&view.read(cx).path))),
                _ => None,
            })
            .unzip()
    }

    /// At each refresh git answered: a history whose file or HEAD is another one now is read again.
    pub(super) fn sync_versions(&mut self, open: Vec<WeakEntity<VersionsView>>, stats: Vec<Option<(u128, u64)>>, cx: &mut Context<Self>) {
        for (view, stat) in open.iter().zip(stats) {
            let seen = (self.branch_info.last_hash.clone(), stat);
            let _ = view.update(cx, |view, cx| view.sync(seen, cx));
        }
    }
}
