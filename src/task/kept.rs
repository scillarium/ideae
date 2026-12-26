// ---------------------------------------------------------------- kept

//! Tabs shown in the sidebar under their task, as its questions are: a file
//! or a page, gone to from there while a click on the task goes to its agent.
//! Kept by what they show, not by their tab: one closed opens again.

use super::*;
use crate::state::{Kept, Turn};

/// How a kept tab is, for the mark after its name in the sidebar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeptState {
    Quiet,
    Running,
    Failed,
    Done,
}

/// How much of a prompt names its turn in the sidebar.
const ASKED_CHARS: usize = 80;

/// The turns before its last a result says it was changed in.
const PAST_MOST: usize = 10;

impl Turn {
    fn new(asked: Option<&str>, at: Option<u64>) -> Self {
        Self { at: at.unwrap_or_else(ideae_core::cut::now), since: None, asked: asked.map(|a| ideae_core::said::lead(a, ASKED_CHARS)).unwrap_or_default() }
    }

    /// `kept` made, changed or shown in it.
    fn takes(&self, kept: &mut Kept) {
        if kept.turn == self.at {
            return;
        }
        if kept.turn > 0 {
            kept.past.push(kept.turn);
            let over = kept.past.len().saturating_sub(PAST_MOST);
            kept.past.drain(..over);
        }
        kept.turn = self.at;
        kept.asked = self.asked.clone();
    }
}

/// A row's × (or Unpin): the user's own goes, one its agent made goes back
/// to its results, a result is taken away for good.
pub fn take_away(all: &mut Vec<Kept>, kept: &Kept) {
    let Some(at) = all.iter().position(|k| same(k, kept)) else { return };
    if all[at].is_result() {
        all[at].hidden = true;
    } else if all[at].made() {
        all[at].pinned = false;
    } else {
        all.remove(at);
    }
}

/// The user's own first, as they were kept; then the results: the last turn's
/// first, in a turn those its agent showed, the last changed first.
fn arrange(all: &mut [Kept]) {
    use std::cmp::Reverse;
    all.sort_by_key(|k| k.is_result().then_some((Reverse(k.turn), !k.shown, Reverse(k.at))));
}

/// When each file was last changed (milliseconds), none for one not there; one
/// that could not be asked about is left out. Nothing where the worktree
/// itself is not there: its files did not go one by one. Not for the UI thread.
fn look(root: &std::path::Path, paths: impl IntoIterator<Item = String>) -> HashMap<String, Option<u64>> {
    let mut seen = HashMap::new();
    if crate::hostfs::stat(root).is_err() {
        return seen;
    }
    for path in paths {
        match crate::hostfs::stat(&root.join(&path)) {
            Ok(stat) => seen.insert(path, Some((stat.modified / 1_000_000) as u64)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => seen.insert(path, None),
            Err(_) => None,
        };
    }
    seen
}

/// Which row of a task the sidebar marks as the one in view.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FrontRow {
    Own,
    Question(u32),
    /// Its place in the task's kept tabs.
    Kept(usize),
    /// A subagent's transcript, by [`child_key`] of its id.
    Child(u64),
}

/// A subagent's id as [`FrontRow::Child`] keeps it.
pub fn child_key(id: &str) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}

/// One kept tab and another: a file by its path, a page by where it is
/// served (a login or a redirect moves it on the same site).
fn same(a: &Kept, b: &Kept) -> bool {
    match (&a.url, &b.url) {
        (Some(x), Some(y)) => origin(x) == origin(y),
        _ => a.path == b.path && a.url.is_none() && b.url.is_none(),
    }
}

/// An address's scheme, host and port: what comes before its path.
fn origin(url: &str) -> &str {
    let rest = url.find("://").map_or(0, |at| at + 3);
    match url.get(rest..).and_then(|r| r.find(['/', '?', '#'])) {
        Some(end) => url.get(..rest + end).unwrap_or(url),
        None => url,
    }
}

impl TaskView {
    pub fn kept(&self) -> &[Kept] {
        &self.kept
    }

    /// What a tab would be kept as: a file's or a page's; none for the rest.
    pub(super) fn kept_of(&self, tab: &TabItem, cx: &App) -> Option<Kept> {
        match &tab.kind {
            // With `/` on every system: the state is the same, and the name is after the last one.
            TabKind::File(file) => Some(Kept { path: Some(self.rel_path(&file.read(cx).path)), ..Default::default() }),
            TabKind::Binary(view) => Some(Kept { path: Some(self.rel_path(&view.read(cx).path)), ..Default::default() }),
            // The user's own Chrome's pages are theirs, signed in there: not opened again in the task's.
            TabKind::Browser(view) if !view.read(cx).is_user() => {
                let view = view.read(cx);
                Some(Kept { url: Some(view.url()), title: view.whole_title().to_string(), ..Default::default() })
            }
            _ => None,
        }
    }

    /// On a row of the user's own.
    pub(super) fn is_pinned(&self, kept: &Kept) -> bool {
        self.kept.iter().any(|k| same(k, kept) && !k.is_result())
    }

    /// Those with a row in the sidebar, with their places.
    pub fn kept_listed(&self) -> impl Iterator<Item = (usize, &Kept)> {
        self.kept.iter().enumerate().filter(|(_, k)| k.is_listed())
    }

    /// Sorted as they are listed; how a turn no longer there was folded forgotten.
    pub(super) fn arrange_kept(&mut self) {
        arrange(&mut self.kept);
        let kept = &self.kept;
        self.results_fold.turns.retain(|turn, _| kept.iter().any(|k| k.turn == *turn));
    }

    fn kept_changed(&mut self, cx: &mut Context<Self>) {
        self.arrange_kept();
        cx.emit(TaskEvent::Kept);
        cx.notify();
    }

    /// On a row of its own in the sidebar, or no longer.
    pub fn toggle_kept(&mut self, kept: Kept, cx: &mut Context<Self>) {
        if self.is_pinned(&kept) {
            return self.unkeep(&kept, cx);
        }
        // Last of the user's own.
        let mut kept = match self.kept.iter().position(|k| same(k, &kept)) {
            Some(at) => self.kept.remove(at),
            None => kept,
        };
        (kept.pinned, kept.hidden) = (true, false);
        self.kept.push(kept);
        self.check_kept(cx);
        self.kept_changed(cx);
    }

    pub fn unkeep(&mut self, kept: &Kept, cx: &mut Context<Self>) {
        take_away(&mut self.kept, kept);
        self.kept_changed(cx);
    }

    /// Its results listed or folded: all of them, or one turn's.
    pub fn fold_results(&mut self, turn: Option<u64>, open: bool, cx: &mut Context<Self>) {
        match turn {
            Some(turn) => drop(self.results_fold.turns.insert(turn, open)),
            None => self.results_fold.open = Some(open),
        }
        cx.emit(TaskEvent::Kept);
        cx.notify();
    }

    /// A kept file to the trash, as the Files panel puts it there.
    pub fn delete_kept(&mut self, kept: &Kept, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = &kept.path {
            self.delete_entry(path.clone().into(), window, cx);
        }
    }

    /// Its agent was given a prompt (`at`: when, one heard of later); one
    /// `automatic` (a command in the background ended) goes on with the turn before.
    pub fn turn_begins(&mut self, asked: Option<&str>, automatic: bool, at: Option<u64>, cx: &mut Context<Self>) {
        let now = at.unwrap_or_else(ideae_core::cut::now);
        // Interrupted, or told more in the midst of it: what was made till now is not looked at yet.
        let since = self.turn.as_ref().and_then(|t| t.since).unwrap_or(now);
        if !automatic || self.turn.is_none() {
            // A chat's hooks do not tell its words: its conversation does.
            let chat = asked.is_none().then(|| self.chat_prompt(cx)).flatten();
            let turn = Turn::new(asked.or(chat.as_deref()), at);
            // Heard again after a restart, it is the one saved.
            if at.is_none() || self.turn.as_ref().is_none_or(|t| t.asked != turn.asked) {
                self.turn = Some(turn);
            }
        }
        if let Some(turn) = &mut self.turn {
            turn.since = Some(since);
        }
        // Saved with the task: the window may be closed before its end.
        cx.emit(TaskEvent::Kept);
    }

    #[cfg(all(test, unix))]
    pub fn rename_for_test(&mut self, from: PathBuf, to: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.renamed(from, to, window, cx);
    }

    fn chat_prompt(&self, cx: &App) -> Option<String> {
        let TabKind::Chat(chat) = &self.tabs[self.agent_ix(Who::Main)?].kind else { return None };
        chat.read(cx).thread.entries.iter().rev().find_map(|e| match e {
            crate::acp::thread::Entry::User { text } => Some(text.clone()),
            _ => None,
        })
    }

    /// A question's agent was given a prompt: what it shows is of that, not of the task's agent's turn.
    pub fn question_turn_begins(&mut self, n: u32, asked: Option<&str>, at: Option<u64>) {
        self.question_turns.insert(n, Turn::new(asked, at));
    }

    /// In front of a pane of the task in view: looked at.
    fn kept_in_sight(&self, kept: &Kept, cx: &App) -> bool {
        self.visible && self.tabs.iter().any(|tab| self.is_shown(tab.id) && self.shows_kept(tab, kept, cx))
    }

    /// Those looked at now are new no longer.
    pub(super) fn see_kept(&mut self, cx: &mut Context<Self>) {
        let seen: Vec<usize> = self.kept.iter().enumerate().filter(|(_, k)| k.fresh && self.kept_in_sight(k, cx)).map(|(at, _)| at).collect();
        if seen.is_empty() {
            return;
        }
        for at in seen {
            self.kept[at].fresh = false;
        }
        cx.emit(TaskEvent::Kept);
        cx.notify();
    }

    /// Its tab, if open: asked on every frame of the sidebar, so a file's path is compared in place.
    fn kept_tab(&self, kept: &Kept, cx: &App) -> Option<usize> {
        self.tabs.iter().position(|tab| self.shows_kept(tab, kept, cx))
    }

    fn shows_kept(&self, tab: &TabItem, kept: &Kept, cx: &App) -> bool {
        let file = |path: &std::path::Path| kept.path.as_deref().is_some_and(|p| path.strip_prefix(&self.root).is_ok_and(|rel| rel == std::path::Path::new(p)));
        match &tab.kind {
            TabKind::File(f) => file(&f.read(cx).path),
            TabKind::Binary(v) => file(&v.read(cx).path),
            TabKind::Browser(v) => kept.url.is_some() && !v.read(cx).is_user() && self.kept_of(tab, cx).is_some_and(|k| same(&k, kept)),
            _ => false,
        }
    }

    /// The row of the sidebar that stands for the tab in the focused pane:
    /// a question's or a kept tab's has it, any other tab the task's own.
    pub fn front_row(&self, cx: &App) -> FrontRow {
        let Some(tab) = self.focused_ix().and_then(|ix| self.tabs.get(ix)) else { return FrontRow::Own };
        if let Some(Who::Question(n)) = tab.agent {
            return FrontRow::Question(n);
        }
        if let TabKind::Child(view) = &tab.kind {
            return FrontRow::Child(child_key(view.read(cx).id()));
        }
        match self.kept_listed().find(|(_, k)| self.shows_kept(tab, k, cx)) {
            Some((at, _)) => FrontRow::Kept(at),
            None => FrontRow::Own,
        }
    }

    /// Its tab in front: the one open, else opened again.
    pub fn show_kept(&mut self, kept: &Kept, window: &mut Window, cx: &mut Context<Self>) {
        // The tabs of before are still being opened: then, or it would open a second.
        if self.restoring.is_some() {
            self.kept_wanted = Some(kept.clone());
            return;
        }
        if let Some(ix) = self.kept_tab(kept, cx) {
            return self.activate(ix, window, cx);
        }
        if let Some(path) = kept.path.clone() {
            // Looked for first, off the UI thread: the check of the task's files may not have come yet.
            let file = self.root.join(&path);
            let look = file.clone();
            cx.spawn_in(window, async move |this, cx| {
                let gone = cx.background_spawn(async move { matches!(crate::hostfs::stat(&look), Err(e) if e.kind() == std::io::ErrorKind::NotFound) }).await;
                let _ = this.update_in(cx, |this, window, cx| {
                    if gone {
                        window.push_notification(Notification::warning(format!("{path} is no longer there: deleted or moved.")), cx);
                        return this.check_kept(cx);
                    }
                    this.open_file_as(file, 0, 0, OpenAs::Kept, window, cx);
                });
            })
            .detach();
        } else if let Some(url) = &kept.url {
            self.open_browser(url, window, cx);
        }
    }

    /// The one asked for while the tabs of before opened.
    pub(super) fn show_kept_wanted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(kept) = self.kept_wanted.take() {
            self.show_kept(&kept, window, cx);
        }
    }

    pub fn kept_state(&self, kept: &Kept, cx: &App) -> KeptState {
        let Some(ix) = self.kept_tab(kept, cx) else { return KeptState::Quiet };
        let TabKind::File(file) = &self.tabs[ix].kind else { return KeptState::Quiet };
        let file = file.read(cx);
        let outcome = match &file.sql {
            Some(sql) => sql.outcome,
            None => file.http_outcome(),
        };
        match outcome {
            super::sql::Outcome::None => KeptState::Quiet,
            super::sql::Outcome::Running => KeptState::Running,
            super::sql::Outcome::Failed => KeptState::Failed,
            super::sql::Outcome::Done => KeptState::Done,
        }
    }

    /// Its tab's own icon (a page's), when it is open.
    pub fn kept_icon(&self, kept: &Kept, cx: &App) -> Option<AnyElement> {
        let ix = self.kept_tab(kept, cx)?;
        matches!(self.tabs[ix].kind, TabKind::Browser(_)).then(|| self.tab_icon(&self.tabs[ix], cx)).flatten()
    }

    fn kept_paths(&self) -> Vec<String> {
        self.kept.iter().filter_map(|k| k.path.clone()).collect()
    }

    /// Which kept files are no longer there, read off the UI thread: at the
    /// start, when one is kept, when the task's files come or go (git does
    /// not tell of the results folder's) and when it comes into view.
    pub(super) fn check_kept(&mut self, cx: &mut Context<Self>) {
        let paths = self.kept_paths();
        if paths.is_empty() {
            return;
        }
        let root = self.root.clone();
        self._kept_check = cx.spawn(async move |this, cx| {
            let seen = cx.background_spawn(async move { look(&root, paths) }).await;
            let _ = this.update(cx, |this, cx| {
                if this.mark_gone(&seen) {
                    this.kept_changed(cx);
                }
            });
        });
    }

    /// One whose file went has no row, and has it again if the file is back
    /// (Undo, another branch). Whether any changed.
    fn mark_gone(&mut self, seen: &HashMap<String, Option<u64>>) -> bool {
        let mut changed = false;
        for kept in &mut self.kept {
            if let Some(at) = kept.path.as_ref().and_then(|p| seen.get(p)) {
                changed |= kept.gone != at.is_none();
                kept.gone = at.is_none();
            }
        }
        changed
    }
}

/// A file an agent presented, as the task keeps it: its path in the
/// worktree, one elsewhere copied into `.ideae/out/` first (not one
/// there already, nor one too large). Not for the UI thread.
fn presented(root: &std::path::Path, given: &str) -> Result<(String, Option<String>), String> {
    const MOST: u64 = 64 << 20;
    let given = given.trim();
    if given.is_empty() {
        return Err("an empty path".into());
    }
    let printed = std::path::PathBuf::from(given);
    let file = if printed.is_absolute() { crate::hostfs::rekey(root, printed) } else { root.join(given) };
    let stat = crate::hostfs::stat(&file).map_err(|e| format!("{given}: {e}"))?;
    if stat.dir {
        return Err(format!("{given} is a folder: present its files"));
    }
    if let Ok(rel) = file.strip_prefix(root) {
        if rel.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
            return Ok((rel.to_string_lossy().replace('\\', "/"), None));
        }
    }
    if stat.len > MOST {
        return Err(format!("{given} is larger than {} MB: not copied", MOST >> 20));
    }
    let bytes = crate::hostfs::read(&file).map_err(|e| format!("{given}: {e}"))?;
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| format!("{given}: no file name"))?;
    let out = root.join(ideae_core::out::OUT);
    if crate::hosts::is_remote(root) {
        crate::hostfs::run(root, "mkdir", &["-p", ideae_core::out::OUT], &[], None).map_err(|e| e.to_string())?;
    } else {
        std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        ideae_core::out::ensure_excluded(root);
    }
    // The same name taken by another file: "report-2.html".
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), format!(".{ext}")),
        _ => (name.clone(), String::new()),
    };
    for n in 1..100 {
        let candidate = if n == 1 { name.clone() } else { format!("{stem}-{n}{ext}") };
        let target = out.join(&candidate);
        match crate::hostfs::read(&target) {
            Ok(there) if there != bytes => continue,
            Ok(_) => {}
            Err(_) => crate::hostfs::write(&target, &bytes).map_err(|e| format!("{}: {e}", target.display()))?,
        }
        return Ok((format!("{}/{candidate}", ideae_core::out::OUT), Some(given.to_string())));
    }
    Err(format!("{given}: too many files named {name} in {}", ideae_core::out::OUT))
}

impl TaskView {
    /// Files an agent presents (`present_files`): kept under the task in the
    /// sidebar, the first opened when the user looks at the task.
    pub fn mcp_present(&mut self, paths: Vec<String>, who: Who, in_view: bool, answer: async_channel::Sender<crate::mcp::Answer>, window: &mut Window, cx: &mut Context<Self>) {
        if paths.is_empty() {
            let _ = answer.try_send(crate::mcp::Answer::error("No paths given."));
            return;
        }
        let root = self.root.clone();
        cx.spawn_in(window, async move |this, cx| {
            let (placed, seen) = cx
                .background_spawn(async move {
                    let placed: Vec<Result<(String, Option<String>), String>> = paths.iter().map(|p| presented(&root, p)).collect();
                    let seen = look(&root, placed.iter().flatten().map(|(rel, _)| rel.clone()));
                    (placed, seen)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let mut told = Vec::new();
                let mut first = None;
                let turn = match who {
                    Who::Main => this.turn.get_or_insert_with(|| Turn::new(None, None)).clone(),
                    Who::Question(n) => this.question_turns.entry(n).or_insert_with(|| Turn::new(None, None)).clone(),
                };
                for place in &placed {
                    match place {
                        Ok((rel, copied)) => {
                            let mut kept = Kept { path: Some(rel.clone()), ..Default::default() };
                            let before = this.kept.iter().position(|k| same(k, &kept));
                            if let Some(at) = before {
                                kept = this.kept[at].clone();
                                // The user's own as builds of before kept it: that it is shown does not make it a result.
                                kept.pinned |= !kept.made();
                            }
                            (kept.shown, kept.found, kept.hidden, kept.gone) = (true, false, false, false);
                            kept.fresh = !this.kept_in_sight(&kept, cx);
                            kept.at = seen.get(rel).copied().flatten().unwrap_or(kept.at);
                            turn.takes(&mut kept);
                            match before {
                                Some(at) => this.kept[at] = kept.clone(),
                                None => this.kept.push(kept.clone()),
                            }
                            first.get_or_insert(kept);
                            told.push(match copied {
                                Some(from) => format!("{rel} (copied from {from})"),
                                None => rel.clone(),
                            });
                        }
                        Err(e) => told.push(format!("not shown: {e}")),
                    }
                }
                if let Some(first) = first.clone() {
                    this.check_kept(cx);
                    this.kept_changed(cx);
                    if in_view {
                        this.show_kept(&first, window, cx);
                    }
                }
                let text = format!("{} under the task in ideae's sidebar:\n{}", if first.is_some() { "Shown to the user" } else { "Nothing shown" }, told.join("\n"));
                let _ = answer.try_send(if first.is_some() { crate::mcp::Answer::ok(text) } else { crate::mcp::Answer::error(text) });
            });
        })
        .detach();
    }
}

/// Results found, the latest this many at most (as [`arrange`] has them):
/// the older leave the list, their files stay. As many with no row (taken away, their file gone) are remembered.
const FOUND_MOST: usize = 50;

fn cap_found(kept: &mut Vec<Kept>) {
    let (mut listed, mut hidden) = (0, 0);
    kept.retain(|k| {
        let n = match (k.is_result(), k.is_listed()) {
            (true, false) => &mut hidden,
            (true, true) if k.found => &mut listed,
            _ => return true,
        };
        *n += 1;
        *n <= FOUND_MOST
    });
}

/// An approved plan's text as the app writes it (task/steps.rs): `plan-<time>.md` at the folder's top.
fn is_plan_file(rel: &str) -> bool {
    rel.strip_prefix(ideae_core::out::OUT)
        .and_then(|r| r.strip_prefix("/plan-"))
        .and_then(|r| r.strip_suffix(".md"))
        .is_some_and(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
}

/// How much the clock of `root`'s machine is ahead of this one's, in seconds. Not for the UI thread.
fn clock_ahead(root: &std::path::Path) -> i64 {
    if !crate::hosts::is_remote(root) {
        return 0;
    }
    let told = crate::hostfs::run(root, "date", &["+%s"], &[], None).ok().and_then(|out| String::from_utf8_lossy(&out.stdout).trim().parse::<i64>().ok());
    told.map_or(0, |there| there - ideae_core::cut::now() as i64)
}

/// What of `.ideae/out/` changed since `since` (seconds since the epoch):
/// its files relative to the worktree, the most recent few. Not for the UI
/// thread.
fn new_results(root: &std::path::Path, since: u64) -> Vec<String> {
    const MOST: usize = 20;
    let out = root.join(ideae_core::out::OUT);
    let mut found: Vec<(u64, String)> = Vec::new();
    if crate::hosts::is_remote(root) {
        // By the host's own clock (it may differ from this machine's), and as BSD's find asks too.
        let minutes = (ideae_core::cut::now().saturating_sub(since) / 60 + 1).to_string();
        let Ok(listed) = crate::hostfs::run(root, "find", &[ideae_core::out::OUT, "-maxdepth", "3", "-type", "f", "-mmin", &format!("-{minutes}")], &[], None) else { return Vec::new() };
        found = String::from_utf8_lossy(&listed.stdout).lines().filter(|l| !l.trim().is_empty()).map(|l| (0, l.trim().trim_start_matches("./").to_string())).collect();
    } else {
        let mut dirs = vec![(out, 0)];
        while let Some((dir, depth)) = dirs.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten().take(500) {
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_dir() {
                    if depth < 2 {
                        dirs.push((entry.path(), depth + 1));
                    }
                    continue;
                }
                let at = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                if at >= since {
                    if let Ok(rel) = entry.path().strip_prefix(root) {
                        found.push((at, rel.to_string_lossy().replace('\\', "/")));
                    }
                }
            }
        }
    }
    // A file being written, an editor's swap: not a result.
    found.retain(|(_, rel)| !rel.rsplit('/').next().unwrap_or_default().starts_with('.'));
    found.sort();
    found.into_iter().rev().take(MOST).rev().map(|(_, rel)| rel).collect()
}

impl TaskView {
    /// At the end of a turn, what the agent put in `.ideae/out/` since the
    /// last is listed with its results, as `present_files` would (it may not
    /// have called it), without opening it; those it changed again are of
    /// this turn now.
    pub fn pick_up_results(&mut self, cx: &mut Context<Self>) {
        let (root, since) = (self.root.clone(), self.results_since);
        self.results_since = ideae_core::cut::now();
        // It stays the last: an agent that goes on by itself goes on with it.
        let turn = self.turn.get_or_insert_with(|| Turn::new(None, None));
        // Changed since its agent went to work: what the user saved before that is not its doing.
        let worked = turn.since.take().unwrap_or(since);
        let turn = turn.clone();
        let paths = self.kept_paths();
        cx.spawn(async move |this, cx| {
            let (found, seen, worked) = cx
                .background_spawn(async move {
                    let found = new_results(&root, since);
                    let seen = look(&root, paths.into_iter().chain(found.iter().cloned()));
                    (found, seen, worked.saturating_add_signed(clock_ahead(&root)))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let mut changed = this.mark_gone(&seen);
                for at in 0..this.kept.len() {
                    let k = &this.kept[at];
                    let Some(Some(now)) = k.path.as_ref().and_then(|p| seen.get(p)).copied() else { continue };
                    if now == k.at {
                        continue;
                    }
                    let again = k.made() && !k.hidden && now / 1000 >= worked;
                    let fresh = again && (k.fresh || !this.kept_in_sight(k, cx));
                    let k = &mut this.kept[at];
                    k.at = now;
                    if again {
                        k.fresh = fresh;
                        turn.takes(k);
                    }
                    changed = true;
                }
                // The approved plans the app keeps there are the Plan panel's.
                let plans: Vec<&str> = std::iter::once(this.steps.file.as_str()).chain(this.steps.past.iter().map(|p| p.file.as_str())).filter(|f| !f.is_empty()).collect();
                let found: Vec<String> = found.into_iter().filter(|rel| !plans.contains(&rel.as_str()) && !is_plan_file(rel)).collect();
                for rel in found {
                    let Some(Some(at)) = seen.get(&rel).copied() else { continue };
                    let mut kept = Kept { path: Some(rel), found: true, at, ..Default::default() };
                    if this.kept.iter().any(|k| same(k, &kept)) {
                        continue;
                    }
                    kept.fresh = !this.kept_in_sight(&kept, cx);
                    turn.takes(&mut kept);
                    this.kept.push(kept);
                    changed = true;
                }
                if changed {
                    arrange(&mut this.kept);
                    cap_found(&mut this.kept);
                    this.kept_changed(cx);
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use crate::state::Kept;

    /// A file of the worktree is shown where it is; one elsewhere is copied
    /// into `.ideae/out/`, a second of the same name beside it.
    /// What changed in `.ideae/out/` since a moment: its files, not the
    /// older ones nor a hidden one being written.
    #[test]
    fn the_results_of_a_turn_are_the_files_it_changed() {
        let root = std::env::temp_dir().join(format!("ideae-results-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let out = root.join(".ideae/out");
        std::fs::create_dir_all(out.join("shots")).unwrap();
        std::fs::write(out.join("old.md"), "before").unwrap();
        let old = std::fs::File::options().write(true).open(out.join("old.md")).unwrap();
        old.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(600)).unwrap();
        std::fs::write(out.join("report.md"), "now").unwrap();
        std::fs::write(out.join("shots/a.png"), "png").unwrap();
        std::fs::write(out.join(".report.md.swp"), "x").unwrap();
        let since = ideae_core::cut::now() - 60;
        let mut found = super::new_results(&root, since);
        found.sort();
        assert_eq!(found, [".ideae/out/report.md", ".ideae/out/shots/a.png"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_presented_file_is_kept_in_the_task_s_folder() {
        let dir = std::env::temp_dir().join(format!("ideae-present-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (root, elsewhere) = (dir.join("t"), dir.join("tmp"));
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::create_dir_all(elsewhere.join("b")).unwrap();
        std::fs::write(root.join("docs/plan.md"), "# plan").unwrap();
        std::fs::write(elsewhere.join("report.html"), "one").unwrap();
        std::fs::write(elsewhere.join("b/report.html"), "two").unwrap();
        assert_eq!(super::presented(&root, "docs/plan.md").unwrap(), ("docs/plan.md".to_string(), None));
        let abs = root.join("docs/plan.md").display().to_string();
        assert_eq!(super::presented(&root, &abs).unwrap().0, "docs/plan.md");
        let one = elsewhere.join("report.html").display().to_string();
        assert_eq!(super::presented(&root, &one).unwrap(), (".ideae/out/report.html".to_string(), Some(one.clone())));
        assert_eq!(super::presented(&root, &one).unwrap().0, ".ideae/out/report.html", "the same file again: the same copy");
        let two = elsewhere.join("b/report.html").display().to_string();
        assert_eq!(super::presented(&root, &two).unwrap().0, ".ideae/out/report-2.html");
        assert_eq!(std::fs::read_to_string(root.join(".ideae/out/report-2.html")).unwrap(), "two");
        assert!(super::presented(&root, "nowhere.md").is_err());
        assert!(super::presented(&root, "docs").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Found results are the latest few; those kept or shown stay whatever their number.
    #[test]
    fn found_results_are_the_latest() {
        let file = |n: usize, found: bool| Kept { path: Some(format!(".ideae/out/{n}.png")), found, shown: !found, at: n as u64, ..Default::default() };
        let mut kept: Vec<Kept> = (0..super::FOUND_MOST + 5).map(|n| file(n, n != 2)).collect();
        super::arrange(&mut kept);
        super::cap_found(&mut kept);
        assert_eq!(kept.iter().filter(|k| k.found).count(), super::FOUND_MOST);
        assert!(kept.contains(&file(2, false)), "one shown stays");
        assert!(!kept.contains(&file(0, true)) && kept.contains(&file(super::FOUND_MOST + 4, true)), "the oldest go");
    }

    /// The user's own stay above, as they were kept; results go by turn, those shown first, the last changed first.
    #[test]
    fn results_are_listed_after_the_user_s_own_the_last_turn_first() {
        let result = |name: &str, turn: u64, shown: bool, at: u64| Kept { path: Some(format!(".ideae/out/{name}")), shown, found: !shown, turn, at, ..Default::default() };
        let own = |name: &str| Kept { path: Some(name.into()), ..Default::default() };
        let mut kept = vec![result("old", 1, true, 9), own("z.sql"), result("scrap", 2, false, 8), result("a", 2, true, 3), result("b", 2, true, 5), Kept { pinned: true, ..result("plan", 1, true, 1) }];
        super::arrange(&mut kept);
        assert_eq!(kept.iter().map(Kept::name).collect::<Vec<_>>(), ["z.sql", "plan", "b", "a", "scrap", "old"]);
    }

    /// A × takes the user's own away, gives a pinned result back to the others, and a result is not listed again.
    #[test]
    fn taking_away_depends_on_whose_it_is() {
        let own = Kept { path: Some("a.sql".into()), pinned: true, ..Default::default() };
        let result = Kept { path: Some(".ideae/out/r.md".into()), found: true, pinned: true, ..Default::default() };
        let mut kept = vec![own.clone(), result.clone()];
        super::take_away(&mut kept, &own);
        assert_eq!(kept, [result.clone()]);
        super::take_away(&mut kept, &result);
        assert!(kept[0].is_result() && !kept[0].hidden);
        super::take_away(&mut kept, &result);
        assert!(kept[0].hidden);
    }

    /// Changed again, a result is of the new turn, and says which it was changed in before.
    #[test]
    fn a_result_is_of_the_last_turn_that_changed_it() {
        let mut k = Kept::default();
        for at in 1..=super::PAST_MOST as u64 + 3 {
            let turn = super::Turn::new(Some("Compare the players\nand more"), Some(at));
            turn.takes(&mut k);
            turn.takes(&mut k);
        }
        assert_eq!((k.turn, k.past.len(), k.past.last().copied()), (13, super::PAST_MOST, Some(12)));
        assert!(k.asked.starts_with("Compare the players"));
    }

    /// The app's own approved plans are the Plan panel's: not found as results.
    #[test]
    fn an_approved_plan_is_no_result() {
        assert!(super::is_plan_file(".ideae/out/plan-1765400000.md"));
        assert!(!super::is_plan_file(".ideae/out/plan-of-the-login.md"));
        assert!(!super::is_plan_file(".ideae/out/shots/plan-1765400000.md"));
        assert!(!super::is_plan_file(".ideae/out/plan-.md"));
    }

    #[test]
    fn a_kept_tab_is_named_by_its_file_or_its_page() {
        let file = Kept { path: Some("queries/daily report.sql".into()), ..Default::default() };
        assert_eq!(file.name(), "daily report.sql");
        let page = Kept { url: Some("http://localhost:3000/".into()), title: "Dashboard".into(), ..Default::default() };
        assert_eq!(page.name(), "Dashboard");
        let untitled = Kept { url: Some("http://localhost:3000/".into()), ..Default::default() };
        assert_eq!(untitled.name(), "http://localhost:3000/");
        assert!(super::same(&file, &Kept { path: Some("queries/daily report.sql".into()), title: "other".into(), ..Default::default() }));
        // A page moved on its site is the same one kept: logged in, redirected.
        let moved = Kept { url: Some("http://localhost:3000/dashboard?tab=1".into()), ..Default::default() };
        assert!(super::same(&page, &moved));
        assert!(!super::same(&page, &Kept { url: Some("http://localhost:3001/".into()), ..Default::default() }));
        assert!(!super::same(&file, &page));
        assert_eq!(super::origin("https://example.com"), "https://example.com");
        assert_eq!(super::origin("https://exämple.com:8443/päth"), "https://exämple.com:8443");
    }
}
