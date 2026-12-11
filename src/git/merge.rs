//! Rebases, merges, conflicts foreseen between tasks.

use super::*;

/// Brings in the upstream without ever leaving a mess: a fast-forward when
/// there is nothing local, else a rebase that is aborted on any conflict.
/// Uncommitted work is stashed around it either way.
/// Why a rebase onto the base did not happen.
#[derive(Debug)]
pub enum RebaseError {
    /// These files conflict; the rebase was undone.
    Conflicts(Vec<String>),
    Failed(String),
}

/// Takes a commit of elsewhere into this branch (`revert` false), or
/// commits its opposite. On a conflict nothing changes and the files that
/// conflict are told.
pub fn replay_commit(root: &Path, hash: &str, revert: bool) -> Result<String, RebaseError> {
    let (verb, args): (&str, &[&str]) = if revert { ("revert", &["revert", "--no-edit"]) } else { ("cherry-pick", &["cherry-pick"]) };
    let mut all = args.to_vec();
    all.push(hash);
    match git_said(root, &all) {
        Ok(_) => Ok(if revert { format!("Reverted {}", hash.get(..8).unwrap_or(hash)) } else { format!("Picked {}", hash.get(..8).unwrap_or(hash)) }),
        Err(e) => {
            let conflicts: Vec<String> = git(root, &["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default().lines().map(str::to_string).collect();
            let _ = git_said(root, &[verb, "--abort"]);
            match conflicts.is_empty() {
                true => Err(RebaseError::Failed(e.lines().find(|line| line.starts_with("error") || line.starts_with("fatal")).unwrap_or(e.lines().next().unwrap_or_default()).to_string())),
                false => Err(RebaseError::Conflicts(conflicts)),
            }
        }
    }
}

/// A worktree with a new branch at a commit, where a new task's would be:
/// the app then shows it as a task.
pub fn commit_worktree(root: &Path, hash: &str, copy_env: bool) -> Result<PathBuf, String> {
    let repo = main_worktree(root).ok_or("not a git repository")?;
    worktree_at(&repo, &format!("from-{}", hash.get(..8).unwrap_or(hash)), hash, copy_env)
}

/// Fetches the base and rebases the branch onto it, uncommitted changes
/// stashed and put back. On a conflict nothing changes.
pub fn rebase_onto(root: &Path, base: &str) -> Result<String, RebaseError> {
    if let Some((remote, branch)) = base.split_once('/') {
        let _ = git_said(root, &["fetch", remote, branch]);
    }
    // What is not committed is set aside and put back after: where it
    // would not fit back, git leaves its conflict in the files, under an
    // agent that may be writing them. Tried on trees first, and not begun.
    if worktree_commit(root).is_some_and(|commit| commit != "HEAD") {
        if let Some(files) = merge_conflicts(root, None, base).filter(|files| !files.is_empty()) {
            return Err(RebaseError::Conflicts(files));
        }
    }
    match git_said(root, &["rebase", "--autostash", base]) {
        Ok(_) => Ok(format!("Rebased onto {base}")),
        Err(e) => {
            let conflicts: Vec<String> = git(root, &["diff", "--name-only", "--diff-filter=U"])
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect();
            let _ = git_said(root, &["rebase", "--abort"]);
            if conflicts.is_empty() {
                Err(RebaseError::Failed(e.lines().next().unwrap_or_default().to_string()))
            } else {
                Err(RebaseError::Conflicts(conflicts))
            }
        }
    }
}

/// What the worktree `theirs` has that `ours` has not, in the files named:
/// a patch as `git diff` makes one, of two folders as they are on disk,
/// files no commit knows of among them. Files the same in both are left out.
pub fn between(ours: &Path, theirs: &Path, files: &[String]) -> String {
    let mut patch = String::new();
    for file in files {
        let (a, b) = (std::fs::read(ours.join(file)).ok(), std::fs::read(theirs.join(file)).ok());
        if a == b {
            continue;
        }
        let text = |side: &Option<Vec<u8>>| String::from_utf8(side.clone().unwrap_or_default()).ok().filter(|text| !text.contains('\0'));
        let (old, new) = (text(&a), text(&b));
        // Whitespace left out: git tells what else differs, or that nothing does.
        if ignore_whitespace() && a.is_some() && b.is_some() && old.is_some() && new.is_some() {
            let (left, right) = (ours.join(file), theirs.join(file));
            let args = ["diff", "--no-index", "--no-color", "--no-ext-diff", "--ignore-all-space", "--ignore-blank-lines", "--unified=3"];
            let out = git(ours, &[&args[..], &[&*left.to_string_lossy(), &*right.to_string_lossy()]].concat()).unwrap_or_default();
            if let Some(at) = out.find("\n@@") {
                patch.push_str(&format!("diff --git a/{file} b/{file}\n--- a/{file}\n+++ b/{file}\n{}", &out[at + 1..]));
            }
            continue;
        }
        patch.push_str(&format!("diff --git a/{file} b/{file}\n"));
        match (&a, &b) {
            (None, _) => patch.push_str("new file mode 100644\n"),
            (_, None) => patch.push_str("deleted file mode 100644\n"),
            _ => {}
        }
        let (Some(old), Some(new)) = (old, new) else {
            patch.push_str(&format!("Binary files a/{file} and b/{file} differ\n"));
            continue;
        };
        let (from, to) = (if a.is_some() { format!("a/{file}") } else { "/dev/null".into() }, if b.is_some() { format!("b/{file}") } else { "/dev/null".into() });
        let diff = similar::TextDiff::from_lines(&old, &new);
        patch.push_str(&diff.unified_diff().context_radius(3).header(&from, &to).to_string());
    }
    patch
}

/// The files that would be left in conflict by taking in the upstream:
/// the merge is made of trees only, nothing in the worktree or the index
/// moves. What is not committed counts as it is on disk. None when git is
/// too old to tell (before 2.38) or there is no upstream.
pub fn pull_conflicts(root: &Path) -> Option<Vec<String>> {
    merge_conflicts(root, None, "@{u}")
}

/// The same for any commit taken into the worktree; `base` is what both
/// sides are compared with when it is not their common ancestor.
pub(super) fn merge_conflicts(root: &Path, base: Option<&str>, theirs: &str) -> Option<Vec<String>> {
    let written = worktree_commit(root)?;
    let mine = written.as_str();
    let merged = match base {
        None => merge_tree(root, &[], mine, theirs)?,
        Some(base) => match merge_tree(root, &["--merge-base", base], mine, theirs) {
            // Git before 2.40 (macOS's own) has no --merge-base: the two sides
            // made children of the base alone, which is then theirs in common.
            Some(merged) if merged.code != Some(129) => merged,
            _ => merge_tree(root, &[], &on_base(root, mine, base)?, &on_base(root, theirs, base)?)?,
        },
    };
    tree_conflicts(&merged)
}

pub(super) fn merge_tree(root: &Path, extra: &[&str], mine: &str, theirs: &str) -> Option<crate::hostfs::Out> {
    let mut args = vec!["-c", "core.quotePath=false", "merge-tree", "--write-tree", "--name-only", "--no-messages"];
    args.extend_from_slice(extra);
    args.extend([mine, theirs]);
    Git::new(root, &args).out().ok()
}

/// What `merge_tree` could not merge: none when it merged, None when git
/// could not tell.
pub(super) fn tree_conflicts(merged: &crate::hostfs::Out) -> Option<Vec<String>> {
    match merged.code {
        Some(0) => Some(Vec::new()),
        // The tree it made, then the files it could not merge.
        Some(1) => {
            let files: std::collections::BTreeSet<String> = String::from_utf8_lossy(&merged.stdout).lines().skip(1).filter(|line| !line.is_empty()).map(str::to_string).collect();
            Some(files.into_iter().collect())
        }
        _ => None,
    }
}

/// Which files two worktrees of one repository would conflict in, were
/// they merged as they are now: what is not committed counts as on disk,
/// files git does not follow yet too. A worktree is written down again
/// only when its index, its HEAD or one of the files it shares moved, two
/// such writings merged again only when one of them is new.
#[derive(Default)]
pub struct ClashCache {
    /// Each worktree's writing: what it was made of, and its commit.
    pub(super) made: std::collections::HashMap<PathBuf, (Vec<Stamp>, Option<String>)>,
    merged: std::collections::HashMap<(String, String), Arc<Vec<String>>>,
}

impl ClashCache {
    /// `pairs`: two worktrees and the files both changed. Back, for each
    /// pair: the files that would conflict, None when git cannot tell
    /// (before 2.38).
    pub fn read(&mut self, pairs: &[(PathBuf, PathBuf, Arc<Vec<String>>)]) -> Vec<Option<Arc<Vec<String>>>> {
        let mut shares: std::collections::HashMap<&Path, std::collections::BTreeSet<&str>> = Default::default();
        for (a, b, files) in pairs {
            for at in [a, b] {
                shares.entry(at.as_path()).or_default().extend(files.iter().map(String::as_str));
            }
        }
        self.made.retain(|path, _| shares.contains_key(path.as_path()));
        for (path, files) in &shares {
            let dir = git_dir_of(path);
            let at = |name: &str| dir.as_ref().and_then(|dir| stamp(&dir.join(name)));
            let mut key = vec![at("index"), at("HEAD"), at("logs/HEAD")];
            key.extend(files.iter().map(|file| stamp(&path.join(file))));
            if self.made.get(*path).is_some_and(|(seen, commit)| *seen == key && commit.is_some()) {
                continue;
            }
            // A clean worktree's writing is its HEAD, named so only there.
            let commit = worktree_snapshot(path, true).and_then(|made| match made.as_str() {
                "HEAD" => git(path, &["rev-parse", "HEAD"]).map(|oid| oid.trim().to_string()).filter(|oid| !oid.is_empty()),
                _ => Some(made),
            });
            self.made.insert(path.to_path_buf(), (key, commit));
        }
        let commit = |path: &PathBuf| self.made.get(path).and_then(|(_, commit)| commit.clone());
        let wanted: Vec<Option<(String, String)>> = pairs.iter().map(|(a, b, _)| Some((commit(a)?, commit(b)?))).collect();
        self.merged.retain(|key, _| wanted.iter().flatten().any(|w| w == key));
        let mut found = Vec::new();
        for ((a, b, _), key) in pairs.iter().zip(wanted) {
            let Some(key) = key else {
                found.push(None);
                continue;
            };
            if let Some(seen) = self.merged.get(&key) {
                found.push(Some(seen.clone()));
                continue;
            }
            let merged = merge_tree(a, &[], &key.0, &key.1);
            if merged.as_ref().and_then(|merged| merged.code) == Some(128) {
                // A writing pruned by gc: made again next time.
                self.made.remove(a);
                self.made.remove(b);
            }
            let conflicts = merged.as_ref().and_then(tree_conflicts).map(Arc::new);
            if let Some(conflicts) = &conflicts {
                self.merged.insert(key, conflicts.clone());
            }
            found.push(conflicts);
        }
        found
    }
}

/// A commit by ideae, whoever the user is to git, or nobody: shown to no one.
pub(super) fn as_ideae(git: Git<'_>) -> Git<'_> {
    git.env("GIT_AUTHOR_NAME", "ideae").env("GIT_AUTHOR_EMAIL", "ideae@localhost").env("GIT_COMMITTER_NAME", "ideae").env("GIT_COMMITTER_EMAIL", "ideae@localhost")
}

/// `rev`'s files as a commit whose one parent is `base`, kept nowhere.
pub(super) fn on_base(root: &Path, rev: &str, base: &str) -> Option<String> {
    let tree = format!("{rev}^{{tree}}");
    let made = as_ideae(Git::new(root, &["commit-tree", &tree, "-p", base, "-m", "ideae"])).text().ok()?;
    Some(made.trim().to_string())
}

/// A commit of the worktree as it is, kept nowhere: HEAD when it is clean.
/// Made in an index of its own, a copy of the repository's: `git stash
/// create` takes the index's lock and writes the index, which fails an
/// agent's `git add` at that moment and has every watcher look again.
pub(super) fn worktree_commit(root: &Path) -> Option<String> {
    worktree_snapshot(root, false)
}

/// `worktree_commit`, with files git does not follow yet when `new` (not
/// those it ignores).
pub(super) fn worktree_snapshot(root: &Path, new: bool) -> Option<String> {
    // In its git folder, on the machine the worktree is on: git there reads it by its path there.
    let git_dir = PathBuf::from(git(root, &["rev-parse", "--absolute-git-dir"])?.trim());
    let (from, there) = (git_dir.join("index"), git_dir.join(format!("ideae-index-{}", crate::hostfs::unique())));
    let index = crate::hostfs::rekey(root, there.clone());
    let copied = match crate::hosts::split(root) {
        Some(_) => crate::hostfs::run(root, "cp", &[&from.to_string_lossy(), &there.to_string_lossy()], &[], None).is_ok_and(|out| out.success()),
        None => std::fs::copy(&from, &index).is_ok(),
    };
    if !copied {
        return None;
    }
    let index_file = there.to_str()?;
    let run = |args: &[&str]| Some(as_ideae(Git::new(root, args).env("GIT_INDEX_FILE", index_file)).text().ok()?.trim().to_string());
    let made = (|| {
        run(&["add", if new { "-A" } else { "-u" }])?;
        let tree = run(&["write-tree"])?;
        if run(&["rev-parse", "HEAD^{tree}"])? == tree {
            return Some("HEAD".to_string());
        }
        run(&["commit-tree", &tree, "-p", "HEAD", "-m", "worktree"])
    })();
    let _ = crate::hostfs::remove(&index);
    made
}

/// The files of a patch that have a conflict left in them, as markers at
/// the start of added lines, and the line of the first.
pub fn conflict_marked(patch: &str) -> Vec<(String, u32)> {
    let mut found: Vec<(String, u32)> = Vec::new();
    let (mut path, mut line, mut opened) = (String::new(), 0u32, None);
    for text in patch.lines() {
        if text.starts_with("diff --git ") {
            (path, opened) = (String::new(), None);
        } else if let Some(name) = text.strip_prefix("+++ b/") {
            path = name.trim_end_matches('\t').to_string();
        } else if let Some(at) = text.strip_prefix("@@ -") {
            line = at.split(" +").nth(1).and_then(|new| new.split([',', ' ']).next()).and_then(|n| n.parse().ok()).unwrap_or(0);
        } else if text.starts_with('+') {
            if text.starts_with("+<<<<<<< ") {
                opened = Some(line);
            } else if text.starts_with("+>>>>>>> ") {
                if let Some(at) = opened.take().filter(|_| !path.is_empty() && found.last().is_none_or(|(last, _)| *last != path)) {
                    found.push((path.clone(), at));
                }
            }
            line += 1;
        } else if text.starts_with(' ') {
            line += 1;
        }
    }
    found
}

pub fn pull_safe(root: &Path) -> Result<String, String> {
    git_said(root, &["fetch", "--prune"])?;
    let ahead = git_said(root, &["rev-list", "--count", "@{u}..HEAD"])?.trim().parse::<u32>().unwrap_or(0);
    let behind = git_said(root, &["rev-list", "--count", "HEAD..@{u}"])?.trim().parse::<u32>().unwrap_or(0);
    if behind == 0 {
        return Ok("Already up to date".into());
    }
    // Not tried at all then: what is written but not committed would come
    // back out of the stash with the conflict in it, and nothing undoes that.
    if let Some(files) = pull_conflicts(root).filter(|files| !files.is_empty()) {
        return Err(format!("would conflict in {}, nothing changed", files.join(", ")));
    }
    if ahead == 0 {
        git_said(root, &["merge", "--ff-only", "--autostash", "@{u}"])?;
        return Ok(format!("Fast-forwarded {behind} commit{}", if behind == 1 { "" } else { "s" }));
    }
    match git_said(root, &["rebase", "--autostash", "@{u}"]) {
        Ok(_) => Ok(format!("Rebased {ahead} local commit{} onto {behind} new", if ahead == 1 { "" } else { "s" })),
        Err(e) => {
            let _ = git_said(root, &["rebase", "--abort"]);
            Err(format!("conflicts, nothing changed: {}", e.lines().next().unwrap_or_default()))
        }
    }
}
