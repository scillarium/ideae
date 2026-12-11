//! Tasks of a project that changed the same files: which, and of those
//! which a merge of the two would leave in conflict, found in the
//! background by merging them as they are, in trees only.

use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::*;

use super::{Workspace, base_hint};

/// Two tasks and what both changed: the files, and of them those that
/// would conflict (None until told, or when git cannot tell).
pub struct Pair {
    pub files: Arc<Vec<String>>,
    pub conflicts: Option<Arc<Vec<String>>>,
}

/// A task's, for its row: made when what tasks changed is read, not as
/// the list is drawn.
#[derive(Default)]
pub struct Overlaps {
    pub with: Vec<(PathBuf, Pair)>,
    /// Files changed in another task too, each once.
    pub files: usize,
    /// Of all those told, the files that would conflict, each once.
    pub conflicts: Option<usize>,
}

impl Overlaps {
    /// Each other task's files, the conflicting first, folders of many
    /// summed up; `label` names a task.
    pub fn tip(&self, label: impl Fn(&Path) -> String) -> String {
        let room = (12 / self.with.len().max(1)).clamp(4, 10);
        let mut text = Vec::new();
        for (task, pair) in &self.with {
            let task = label(task);
            let mut section = |head: String, files: &[String]| {
                text.push(head);
                text.extend(summarize(files, room).into_iter().map(|line| format!("  {line}")));
            };
            match pair.conflicts.as_deref().map(Vec::as_slice) {
                None => section(format!("Also changed in {task}:"), &pair.files),
                Some([]) => section(format!("Also changed in {task}, merges cleanly:"), &pair.files),
                Some(conflicts) => {
                    section(format!("Would conflict with {task}:"), conflicts);
                    let clean: Vec<String> = pair.files.iter().filter(|f| !conflicts.contains(f)).cloned().collect();
                    if !clean.is_empty() {
                        section("Also changed there, merges cleanly:".into(), &clean);
                    }
                }
            }
        }
        text.join("\n")
    }
}

/// Files as at most `room` lines: one each while they fit, else a folder
/// of many as one line with its count and two of its names. Files alone
/// come first: the work done beside a mass of generated or translated
/// ones is there.
pub fn summarize(files: &[String], room: usize) -> Vec<String> {
    let room = room.max(2);
    if files.len() <= room {
        return files.to_vec();
    }
    struct Line<'a> {
        key: &'a str,
        files: Vec<&'a str>,
        folder: bool,
    }
    fn up(path: &str) -> Option<&str> {
        path.rsplit_once('/').map(|(dir, _)| dir)
    }
    fn under(key: &str, dir: &str) -> bool {
        key.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'))
    }
    fn collapse<'a>(lines: &mut Vec<Line<'a>>, dir: &'a str) {
        let mut files = Vec::new();
        lines.retain_mut(|line| {
            let inside = under(line.key, dir) || (line.folder && line.key == dir);
            if inside {
                files.append(&mut line.files);
            }
            !inside
        });
        files.sort_unstable();
        lines.push(Line { key: dir, files, folder: true });
    }
    let mut lines: Vec<Line> = files.iter().map(|f| Line { key: f, files: vec![f.as_str()], folder: false }).collect();
    // The folders that hold many files themselves, the fullest first.
    let mut direct: HashMap<&str, usize> = HashMap::new();
    for file in files {
        if let Some(dir) = up(file) {
            *direct.entry(dir).or_default() += 1;
        }
    }
    let mut direct: Vec<(&str, usize)> = direct.into_iter().filter(|(_, n)| *n >= 3).collect();
    direct.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    for (dir, _) in direct {
        if lines.len() <= room {
            break;
        }
        collapse(&mut lines, dir);
    }
    // Still too many: the deepest folder over two lines or more, so the
    // nearest are put together before the far apart.
    for _ in 0..64 {
        if lines.len() <= room {
            break;
        }
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for line in &lines {
            let mut at = up(line.key);
            while let Some(dir) = at {
                *counts.entry(dir).or_default() += 1;
                at = up(dir);
            }
        }
        let depth = |dir: &str| dir.matches('/').count();
        let Some((dir, _)) = counts
            .into_iter()
            .filter(|(_, n)| *n >= 2)
            .max_by(|a, b| depth(a.0).cmp(&depth(b.0)).then(a.1.cmp(&b.1)).then(b.0.cmp(a.0)))
        else {
            break;
        };
        collapse(&mut lines, dir);
    }
    lines.sort_by(|a, b| a.folder.cmp(&b.folder).then(b.files.len().cmp(&a.files.len())).then(a.key.cmp(b.key)));
    let mut shown: Vec<String> = lines
        .iter()
        .map(|line| {
            if !line.folder {
                return line.key.to_string();
            }
            let names: Vec<&str> = line.files.iter().take(2).map(|f| f.strip_prefix(line.key).and_then(|f| f.strip_prefix('/')).unwrap_or(f)).collect();
            let more = if line.files.len() > 2 { ", …" } else { "" };
            format!("{}/  {} files: {}{more}", line.key, line.files.len(), names.join(", "))
        })
        .collect();
    if shown.len() > room {
        let rest: usize = lines[room - 1..].iter().map(|line| line.files.len()).sum();
        shown.truncate(room - 1);
        shown.push(format!("… {rest} more"));
    }
    shown
}

impl Workspace {
    /// What other tasks of its project changed that this one did too.
    pub fn overlaps(&self, path: &Path) -> Option<Arc<Overlaps>> {
        self.overlap.overlaps.get(path).cloned()
    }

    /// The files each task changed that another of its project changed
    /// too, with what is known of their conflicts: found when what they
    /// changed is read, not as the list is drawn.
    pub(super) fn find_shared(&mut self) {
        let mut pairs = Vec::new();
        // Chats are no project: what two of them wrote is their own (chats.rs).
        for project in self.projects.iter().filter(|p| !p.chats) {
            for (ix, a) in project.tasks.iter().enumerate() {
                let Some(mine) = self.overlap.touched.get(&a.path).filter(|mine| !mine.is_empty()) else { continue };
                for b in &project.tasks[ix + 1..] {
                    // Variants of one task change the same files by design.
                    if !a.group.is_empty() && a.group == b.group {
                        continue;
                    }
                    let Some(theirs) = self.overlap.touched.get(&b.path) else { continue };
                    let both: Vec<String> = mine.intersection(theirs).cloned().collect();
                    if !both.is_empty() {
                        pairs.push((a.path.clone(), b.path.clone(), Arc::new(both)));
                    }
                }
            }
        }
        let mut overlaps: HashMap<PathBuf, Overlaps> = HashMap::new();
        for (a, b, files) in &pairs {
            let conflicts = self.overlap.clashes.get(&(a.clone(), b.clone())).cloned();
            for (me, other) in [(a, b), (b, a)] {
                overlaps.entry(me.clone()).or_default().with.push((other.clone(), Pair { files: files.clone(), conflicts: conflicts.clone() }));
            }
        }
        self.overlap.overlaps = overlaps
            .into_iter()
            .map(|(path, mut o)| {
                o.files = o.with.iter().flat_map(|(_, p)| p.files.iter()).collect::<BTreeSet<_>>().len();
                let told: Vec<&Arc<Vec<String>>> = o.with.iter().filter_map(|(_, p)| p.conflicts.as_ref()).collect();
                o.conflicts = (!told.is_empty()).then(|| told.iter().flat_map(|c| c.iter()).collect::<BTreeSet<_>>().len());
                (path, Arc::new(o))
            })
            .collect();
        self.overlap.pairs = pairs;
    }

    /// Merges the tasks that changed the same files, in the background,
    /// for which of those would conflict. Skipped while one is still at it.
    pub(super) fn check_clashes(&mut self, cx: &mut Context<Self>) {
        if self.overlap.pairs.is_empty() {
            if !self.overlap.clashes.is_empty() {
                self.overlap.clashes.clear();
                self.find_shared();
                cx.notify();
            }
            return;
        }
        let pairs = self.overlap.pairs.clone();
        let read = self.overlap.clash_read.clone();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    let mut read = read.try_lock().ok()?;
                    let found = read.read(&pairs);
                    Some(pairs.into_iter().zip(found).filter_map(|((a, b, _), c)| Some(((a, b), c?))).collect::<HashMap<_, _>>())
                })
                .await;
            let Some(found) = found else { return };
            let _ = this.update(cx, |this, cx| {
                if found != this.overlap.clashes {
                    this.note_clashes(&found);
                    this.overlap.clashes = found;
                    this.find_shared();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Asks git what each task changed, in projects with more than one task.
    /// `now`: a turn just ended or a group came into view, and what the
    /// loaded tasks have read may be of before: git is asked for them. One
    /// not loaded is read again when its index, HEAD or base moved.
    pub(super) fn refresh_touched(&mut self, now: bool, window: &mut Window, cx: &mut Context<Self>) {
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
}

/// What is known of the tasks' changed files and their overlaps.
#[derive(Default)]
pub(crate) struct Tracked {
    /// What each task changed since its fork, by worktree path: tasks of
    /// a project that touch the same files are marked before they clash.
    pub touched: std::collections::HashMap<PathBuf, std::collections::BTreeSet<String>>,
    /// What was read of the tasks not loaded, for `refresh_touched`.
    pub(crate) touched_read: std::sync::Arc<std::sync::Mutex<crate::git::TouchedCache>>,
    /// Of those, the ones two tasks of a project both changed, by task.
    pub(crate) overlaps: std::collections::HashMap<PathBuf, std::sync::Arc<Overlaps>>,
    /// The tasks that changed files in common, and those files.
    pub(crate) pairs: Vec<(PathBuf, PathBuf, std::sync::Arc<Vec<String>>)>,
    /// Of those pairs, the files a merge of the two would leave in conflict.
    pub(crate) clashes: std::collections::HashMap<(PathBuf, PathBuf), std::sync::Arc<Vec<String>>>,
    pub(crate) clash_read: std::sync::Arc<std::sync::Mutex<crate::git::ClashCache>>,
}

#[cfg(test)]
mod tests {
    use super::summarize;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn few_files_are_listed_as_they_are() {
        let files = names(&["a/x.rs", "a/y.rs", "b.rs"]);
        assert_eq!(summarize(&files, 8), files);
    }

    #[test]
    fn a_folder_of_translations_is_one_line_and_the_work_beside_it_shows() {
        let mut files: Vec<String> = (0..211).map(|n| format!("tv/l10n/locales/{n:03}.json")).collect();
        files.extend(names(&["tv/l10n/l10n.lock.json", "tv/src/player.ts", "core/auth/session.rs", "README.md"]));
        files.sort();
        assert_eq!(
            summarize(&files, 8),
            names(&["README.md", "core/auth/session.rs", "tv/l10n/l10n.lock.json", "tv/src/player.ts", "tv/l10n/locales/  211 files: 000.json, 001.json, …"])
        );
    }

    #[test]
    fn many_folders_are_put_together_from_the_deepest() {
        let files: Vec<String> = ["app/a", "app/b", "lib/c", "lib/d", "lib/e/f", "lib/e/g", "top"]
            .iter()
            .flat_map(|dir| (0..2).map(move |n| format!("{dir}/{n}.rs")))
            .collect();
        let lines = summarize(&files, 4);
        assert!(lines.len() <= 4, "{lines:?}");
        assert!(lines.iter().any(|l| l.starts_with("lib/")), "{lines:?}");
    }

    #[test]
    fn what_does_not_fit_is_counted() {
        let files: Vec<String> = (0..30).map(|n| format!("f{n:02}.rs")).collect();
        let lines = summarize(&files, 5);
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[4], "… 26 more");
    }
}
