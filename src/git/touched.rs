//! The files a task changed since its base.

use super::*;

/// Everything the task changed: from where it forked off `base` to the
/// worktree as it is now, uncommitted work included.
pub fn touched_files(root: &Path, base: &str) -> Option<std::collections::BTreeSet<String>> {
    let fork = git(root, &["merge-base", "HEAD", base]).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())?;
    let changed = git(root, &["diff", "--name-only", "--no-renames", "-z", &fork])?;
    let untracked = git(root, &["ls-files", "--others", "--exclude-standard", "-z"]).unwrap_or_default();
    Some(
        changed
            .split('\0')
            .chain(untracked.split('\0'))
            .filter(|f| !f.is_empty() && !is_lockfile(f))
            .map(str::to_string)
            .collect(),
    )
}

/// What `touched_files` finds of tasks not loaded, kept between asks: a
/// task's worktree is read again only when its index, its HEAD or its
/// base moved, or some minutes later (an edit not staged moves none).
#[derive(Default)]
pub struct TouchedCache {
    /// Each project's base branch, asked again now and then.
    bases: std::collections::HashMap<PathBuf, (std::time::Instant, Option<String>)>,
    tasks: std::collections::HashMap<PathBuf, TouchedRead>,
}

pub(super) struct TouchedRead {
    key: (Stamp, Stamp, Stamp, String),
    at: std::time::Instant,
    /// The files committed since the fork, by HEAD and the base's commit.
    committed: (String, String, Option<Arc<std::collections::BTreeSet<String>>>),
    files: Option<std::collections::BTreeSet<String>>,
}

impl TouchedCache {
    /// `tasks`: each task's worktree, its project's, its base as its request or project names it (none: the
    /// project's default branch), and whether it is to be read whatever was read of it before.
    pub fn read(&mut self, tasks: &[(PathBuf, PathBuf, Option<String>, bool)]) -> Vec<(std::collections::BTreeSet<String>, PathBuf)> {
        use std::time::{Duration, Instant};
        const AGAIN: Duration = Duration::from_secs(300);
        // Not asked for this time (a loaded task, read from its view) is not gone.
        self.tasks.retain(|path, read| read.at.elapsed() < 2 * AGAIN || tasks.iter().any(|(task, ..)| task == path));
        self.bases.retain(|project, _| tasks.iter().any(|(_, p, ..)| p == project));
        // A project's base and its commit, asked once for all its tasks; a base a task names, once for all that do.
        let mut tips: std::collections::HashMap<(PathBuf, Option<String>), Option<(String, String)>> = Default::default();
        let mut found = Vec::new();
        for (path, project, hint, force) in tasks {
            let bases = &mut self.bases;
            let tip = tips
                .entry((project.clone(), hint.clone()))
                .or_insert_with(|| {
                    if let Some(named) = hint.as_deref().and_then(|hint| hinted_branch(project, hint)) {
                        return Some(named);
                    }
                    let (at, base) = bases.entry(project.clone()).or_insert_with(|| (Instant::now(), base_ref(project)));
                    if at.elapsed() >= AGAIN {
                        (*at, *base) = (Instant::now(), base_ref(project));
                    }
                    let base = base.clone()?;
                    let oid = git(project, &["rev-parse", "--verify", "-q", &format!("{base}^{{commit}}")]).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())?;
                    Some((base, oid))
                })
                .clone();
            let Some((base, base_oid)) = tip else { continue };
            let dir = git_dir_of(path);
            let at = |name: &str| dir.as_ref().and_then(|dir| stamp(&dir.join(name)));
            let key = (at("index"), at("HEAD"), at("logs/HEAD"), base_oid.clone());
            let seen = self.tasks.get(path).filter(|read| !force && read.key == key && read.key.0.is_some() && read.at.elapsed() < AGAIN);
            if let Some(read) = seen {
                found.extend(read.files.clone().map(|files| (files, path.clone())));
                continue;
            }
            let read = self.read_task(path, &base, &base_oid, key);
            found.extend(read.files.clone().map(|files| (files, path.clone())));
            self.tasks.insert(path.clone(), read);
        }
        found
    }

    /// As `touched_files`: the files committed since the fork, asked again
    /// only when HEAD or the base moved, and those the status names.
    fn read_task(&mut self, path: &Path, base: &str, base_oid: &str, key: (Stamp, Stamp, Stamp, String)) -> TouchedRead {
        let at = std::time::Instant::now();
        let Some(raw) = git(path, &["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all", "--ignored=no"]).filter(|raw| !raw.is_empty()) else {
            return TouchedRead { key, at, committed: Default::default(), files: None };
        };
        let status = parse_status(&raw);
        let committed = match self.tasks.remove(path).map(|read| read.committed) {
            Some(seen) if seen.0 == status.oid && seen.1 == base_oid && seen.2.is_some() => seen,
            _ => {
                let names = git(path, &["merge-base", "HEAD", base])
                    .map(|s| s.trim().to_string())
                    .filter(|fork| !fork.is_empty())
                    .and_then(|fork| git(path, &["diff", "--name-only", "--no-renames", "-z", &fork, "HEAD"]))
                    .map(|names| Arc::new(names.split('\0').filter(|f| !f.is_empty()).map(str::to_string).collect()));
                (status.oid.clone(), base_oid.to_string(), names)
            }
        };
        let files = committed.2.as_ref().map(|names| {
            let mut files = (**names).clone();
            files.extend(status.changed.iter().chain(&status.untracked).cloned());
            files.retain(|f| !is_lockfile(f));
            files
        });
        TouchedRead { key, at, committed, files }
    }
}

pub fn is_lockfile(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.ends_with(".lock") || matches!(name, "package-lock.json" | "pnpm-lock.yaml" | "go.sum")
}
